//! NMS 网段发现：从 LibreNMS 只读 API 提取网段、接口地址与 ARP 观测，
//! 与 IPAM 规划网段比对生成候选清单，并提供人工确认导入与 ARP 证据回填。
//!
//! LibreNMS 是「设备接口视角」，会包含 loopback、互联 /30、公网与单地址别名段，
//! 因此本模块只产出建议与证据，绝不自动改写 IPAM 主数据中的使用人/备注/人工状态。

use crate::api::{AppState, audit};
use crate::error::ApiError;
use crate::ipam::{Cidr, MAX_HOSTS_PER_NETWORK};
use crate::nms::client_from_db;
use crate::nms::librenms::{ArpRow, IpAddressRow, IpNetworkRow};
use axum::Json;
use axum::extract::{Query, State};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;

const MAX_IMPORT_CIDRS: usize = 50;
const MIN_ARP_DEFAULT: usize = 2;
const MAX_BACKFILL_ROWS: usize = 2000;

/// LibreNMS 侧一次只读快照，按短 TTL 缓存，避免每次点击都拉取 4000+ 条 ARP。
#[derive(Clone, Default)]
pub struct SubnetSource {
    pub networks: Vec<IpNetworkRow>,
    pub addresses: Vec<IpAddressRow>,
    pub arp: Vec<ArpRow>,
    pub fetched_at: String,
}

#[derive(Deserialize)]
pub struct DiscoverQuery {
    #[serde(default = "default_status")]
    pub status: String,
    #[serde(default)]
    pub min_arp: Option<usize>,
    #[serde(default)]
    pub refresh: Option<bool>,
}

fn default_status() -> String {
    "all".into()
}

#[derive(Deserialize)]
pub struct ImportRequest {
    #[serde(default)]
    pub cidrs: Vec<String>,
    #[serde(default)]
    pub name_prefix: Option<String>,
    #[serde(default)]
    pub site: Option<String>,
    #[serde(default)]
    pub vlan: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub backfill: Option<bool>,
}

#[derive(Deserialize)]
pub struct BackfillRequest {
    #[serde(default)]
    pub cidr: Option<String>,
}

/// 将 12 位十六进制 MAC 转成 IPAM 使用的冒号小写格式。
pub fn format_mac_colons(hex: &str) -> String {
    if hex.len() != 12 || !hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return String::new();
    }
    (0..6)
        .map(|index| &hex[index * 2..index * 2 + 2])
        .collect::<Vec<_>>()
        .join(":")
}

fn normalize_mac(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .filter(|ch| !matches!(ch, ':' | '-' | '.' | ' '))
        .flat_map(|ch| ch.to_lowercase())
        .collect();
    format_mac_colons(&cleaned)
}

/// 判断 IPv4 地址在网段发现中的用途类别，用于过滤非业务网段。
pub fn address_family(address: &str) -> &'static str {
    let Ok(ip) = address.parse::<Ipv4Addr>() else {
        return "invalid";
    };
    let octets = ip.octets();
    let rfc1918 = octets[0] == 10
        || (octets[0] == 172 && (16..=31).contains(&octets[1]))
        || (octets[0] == 192 && octets[1] == 168);
    if ip.is_loopback() {
        "loopback"
    } else if ip.is_link_local() || ip.is_unspecified() || ip.is_multicast() {
        "special"
    } else if rfc1918 {
        "rfc1918"
    } else {
        "public"
    }
}

/// 单个 IP 在 ARP 中的去重 MAC 列表；长度 >1 表示存在冲突或网关多观测。
fn build_arp_index(arp: &[ArpRow]) -> HashMap<String, Vec<String>> {
    let mut by_ip: HashMap<String, HashSet<String>> = HashMap::new();
    for row in arp {
        if row.mac.is_empty() {
            continue;
        }
        by_ip
            .entry(row.address.clone())
            .or_default()
            .insert(row.mac.clone());
    }
    by_ip
        .into_iter()
        .map(|(ip, set)| {
            let mut macs: Vec<String> = set.into_iter().collect();
            macs.sort();
            (ip, macs)
        })
        .collect()
}

fn parse_distinct_ips(by_ip: &HashMap<String, Vec<String>>) -> Vec<Ipv4Addr> {
    let mut ips: Vec<Ipv4Addr> = by_ip
        .keys()
        .filter_map(|text| text.parse::<Ipv4Addr>().ok())
        .collect();
    ips.sort_unstable();
    ips.dedup();
    ips
}

fn hosts_in_prefix(prefix: u8) -> u64 {
    if prefix >= 31 {
        1_u64 << (32 - prefix)
    } else {
        (1_u64 << (32 - prefix)) - 2
    }
}

fn load_ipam_cidrs(db: &Connection) -> Result<Vec<(String, Cidr)>, ApiError> {
    let mut statement = db.prepare("SELECT cidr FROM ipam_networks ORDER BY cidr")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let mut result = Vec::new();
    for row in rows {
        let cidr = row?;
        if let Ok(parsed) = Cidr::parse(&cidr) {
            result.push((cidr, parsed));
        }
    }
    Ok(result)
}

/// 核心分类逻辑（纯函数，便于单测）：输出每个 NMS 网段的匹配/候选/过滤结论。
pub fn classify_source(
    source: &SubnetSource,
    ipam_cidrs: &[(String, Cidr)],
    min_arp: usize,
) -> Value {
    let arp_by_ip = build_arp_index(&source.arp);
    let arp_ips = parse_distinct_ips(&arp_by_ip);
    let mut address_count: HashMap<i64, usize> = HashMap::new();
    let mut sample_ip: HashMap<i64, String> = HashMap::new();
    for row in &source.addresses {
        *address_count.entry(row.network_id).or_default() += 1;
        sample_ip
            .entry(row.network_id)
            .or_insert_with(|| row.address.clone());
    }
    let mut device_ids: HashMap<String, HashSet<i64>> = HashMap::new();
    for row in &source.arp {
        if row.device_id > 0 {
            device_ids
                .entry(row.address.clone())
                .or_default()
                .insert(row.device_id);
        }
    }

    let mut items = Vec::new();
    let mut matched = 0usize;
    let mut new = 0usize;
    let mut filtered = 0usize;

    for network in &source.networks {
        let Ok(cidr) = Cidr::parse(&network.cidr) else {
            continue;
        };
        let network_address = network.cidr.split('/').next().unwrap_or("");
        let family = address_family(network_address);
        let prefix = cidr.prefix();
        let mut arp_hosts = 0usize;
        let mut devices = HashSet::new();
        for ip in &arp_ips {
            if cidr.contains(std::net::IpAddr::V4(*ip)) {
                arp_hosts += 1;
                if let Some(ids) = device_ids.get(&ip.to_string()) {
                    devices.extend(ids.iter().copied());
                }
            }
        }
        let overlaps: Vec<String> = ipam_cidrs
            .iter()
            .filter(|(_, existing)| existing.overlaps(&cidr))
            .map(|(text, _)| text.clone())
            .collect();
        let exact = overlaps.iter().any(|text| text == &network.cidr);
        let (status, reason) = if family != "rfc1918" {
            ("filtered", family)
        } else if prefix >= 29 {
            ("filtered", "interconnect")
        } else if prefix > 24 {
            ("filtered", "small_subnet")
        } else if exact {
            ("matched", "")
        } else if !overlaps.is_empty() {
            ("filtered", "ipam_overlap")
        } else if arp_hosts < min_arp {
            ("filtered", "sparse_arp")
        } else {
            ("new", "")
        };
        match status {
            "matched" => matched += 1,
            "new" => new += 1,
            _ => filtered += 1,
        }
        let mut device_list: Vec<i64> = devices.into_iter().collect();
        device_list.sort_unstable();
        items.push(json!({
            "cidr": network.cidr,
            "nms_network_id": network.id,
            "status": status,
            "reason": reason,
            "arp_hosts": arp_hosts,
            "interface_addresses": address_count.get(&network.id).copied().unwrap_or(0),
            "sample_interface_ip": sample_ip.get(&network.id).cloned().unwrap_or_default(),
            "device_ids": device_list,
            "overlap_cidrs": overlaps,
            "capacity": hosts_in_prefix(prefix),
        }));
    }
    items.sort_by(|a, b| {
        let rank = |item: &Value| match item["status"].as_str() {
            Some("new") => 0,
            Some("matched") => 1,
            _ => 2,
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| {
                b["arp_hosts"]
                    .as_u64()
                    .unwrap_or(0)
                    .cmp(&a["arp_hosts"].as_u64().unwrap_or(0))
            })
            .then_with(|| {
                a["cidr"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(b["cidr"].as_str().unwrap_or(""))
            })
    });

    let nms_cidrs: HashSet<String> = source.networks.iter().map(|row| row.cidr.clone()).collect();
    let ipam_only: Vec<Value> = ipam_cidrs
        .iter()
        .filter(|(cidr, _)| !nms_cidrs.contains(cidr))
        .map(|(cidr, _)| json!({ "cidr": cidr }))
        .collect();

    json!({
        "items": items,
        "matched": matched,
        "new": new,
        "filtered": filtered,
        "ipam_only": ipam_only,
        "arp_by_ip": arp_by_ip,
    })
}

/// 统计 ARP 对 IPAM 已占用地址的 MAC 补全潜力。
fn arp_potential(
    db: &Connection,
    source: &SubnetSource,
    ipam_cidrs: &[(String, Cidr)],
) -> Result<Value, ApiError> {
    let arp_by_ip = build_arp_index(&source.arp);
    let arp_ips = parse_distinct_ips(&arp_by_ip);
    let mut arp_in_ipam = 0usize;
    for ip in &arp_ips {
        if ipam_cidrs
            .iter()
            .any(|(_, cidr)| cidr.contains(std::net::IpAddr::V4(*ip)))
        {
            arp_in_ipam += 1;
        }
    }
    let mut statement =
        db.prepare("SELECT address, status, mac FROM ipam_addresses WHERE status='allocated'")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut fillable = 0usize;
    let mut ambiguous = 0usize;
    let mut conflicting = 0usize;
    for row in rows {
        let (address, _status, mac) = row?;
        let Some(macs) = arp_by_ip.get(&address) else {
            continue;
        };
        if macs.len() > 1 {
            ambiguous += 1;
            continue;
        }
        let observed = normalize_mac(&macs[0]);
        if observed.is_empty() {
            continue;
        }
        let existing = normalize_mac(&mac);
        if existing.is_empty() {
            fillable += 1;
        } else if existing != observed {
            conflicting += 1;
        }
    }
    let registered: HashSet<String> = {
        let mut statement = db.prepare("SELECT address FROM ipam_addresses")?;
        statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<HashSet<_>, _>>()?
    };
    let arp_unallocated: usize = arp_ips
        .iter()
        .filter(|ip| {
            ipam_cidrs
                .iter()
                .any(|(_, cidr)| cidr.contains(std::net::IpAddr::V4(**ip)))
                && !registered.contains(&ip.to_string())
        })
        .count();
    Ok(json!({
        "arp_in_ipam": arp_in_ipam,
        "arp_fillable": fillable,
        "arp_ambiguous": ambiguous,
        "arp_mac_conflict": conflicting,
        "arp_unallocated": arp_unallocated,
    }))
}

async fn load_source(state: &AppState, refresh: bool) -> Result<(SubnetSource, bool), ApiError> {
    if !refresh && let Some(source) = state.nms.cached_subnet_source() {
        return Ok((source, true));
    }
    let client = {
        let db = state
            .database
            .lock()
            .map_err(|_| ApiError::internal("数据库锁已失效"))?;
        client_from_db(&db, &state.nms)?
    };
    let (networks, addresses, arp) = tokio::try_join!(
        client.ip_networks(),
        client.ip_addresses(),
        client.arp_all()
    )?;
    let source = SubnetSource {
        networks,
        addresses,
        arp,
        fetched_at: crate::nms::now_text(),
    };
    state.nms.set_subnet_source(source.clone());
    Ok((source, false))
}

pub async fn discover(
    State(state): State<AppState>,
    Query(query): Query<DiscoverQuery>,
) -> Result<Json<Value>, ApiError> {
    let min_arp = query.min_arp.unwrap_or(MIN_ARP_DEFAULT).clamp(1, 1000);
    let (source, cached) = load_source(&state, query.refresh.unwrap_or(false)).await?;
    let status = query.status.trim().to_owned();
    let analysis = state
        .with_database(move |db| {
            let ipam_cidrs = load_ipam_cidrs(db)?;
            let result = classify_source(&source, &ipam_cidrs, min_arp);
            let potential = arp_potential(db, &source, &ipam_cidrs)?;
            let items = result["items"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|item| status == "all" || item["status"].as_str() == Some(status.as_str()))
                .collect::<Vec<_>>();
            Ok(json!({
                "status": status,
                "min_arp": min_arp,
                "source": {
                    "networks": source.networks.len(),
                    "addresses": source.addresses.len(),
                    "arp": source.arp.len(),
                    "cached": cached,
                    "fetched_at": source.fetched_at,
                },
                "summary": {
                    "nms_total": result["matched"].as_u64().unwrap_or(0)
                        + result["new"].as_u64().unwrap_or(0)
                        + result["filtered"].as_u64().unwrap_or(0),
                    "ipam_total": ipam_cidrs.len(),
                    "matched": result["matched"],
                    "new": result["new"],
                    "filtered": result["filtered"],
                    "ipam_only": result["ipam_only"].as_array().map(|items| items.len()).unwrap_or(0),
                    "arp_fillable": potential["arp_fillable"],
                    "arp_ambiguous": potential["arp_ambiguous"],
                    "arp_mac_conflict": potential["arp_mac_conflict"],
                    "arp_in_ipam": potential["arp_in_ipam"],
                    "arp_unallocated": potential["arp_unallocated"],
                },
                "items": items,
                "ipam_only": result["ipam_only"],
            }))
        })
        .await?;
    Ok(Json(analysis))
}

/// 将 LibreNMS ARP 证据回填到 IPAM：仅补空 MAC 与可用地址的占用状态，不覆盖人工维护值。
pub fn apply_arp_backfill(
    db: &Connection,
    source: &SubnetSource,
    cidr_filter: Option<&str>,
    now: &str,
) -> Result<Value, ApiError> {
    let filter = match cidr_filter {
        Some(text) if !text.trim().is_empty() => {
            let parsed = Cidr::parse(text).map_err(ApiError::bad_request)?;
            if !parsed.address().is_ipv4() {
                return Err(ApiError::bad_request("仅支持 IPv4 网段过滤"));
            }
            Some(parsed)
        }
        _ => None,
    };
    let arp_by_ip = build_arp_index(&source.arp);
    let mut statement =
        db.prepare("SELECT id, address, status, mac, probe_method FROM ipam_addresses")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
        ))
    })?;
    let mut updates: Vec<(String, &'static str, String, i64)> = Vec::new();
    let mut mac_filled = 0usize;
    let mut status_allocated = 0usize;
    let mut ambiguous = 0usize;
    let mut conflicting = 0usize;
    for row in rows {
        let (id, address, status, mac, probe_method) = row?;
        if let Some(filter) = filter {
            if let Ok(ip) = address.parse() {
                if !filter.contains(ip) {
                    continue;
                }
            } else {
                continue;
            }
        }
        let Some(macs) = arp_by_ip.get(&address) else {
            continue;
        };
        if macs.len() > 1 {
            ambiguous += 1;
            continue;
        }
        let observed = normalize_mac(&macs[0]);
        if observed.is_empty() {
            continue;
        }
        let existing = normalize_mac(&mac);
        if !existing.is_empty() {
            if existing != observed && status == "allocated" {
                conflicting += 1;
            }
            continue;
        }
        if status != "available" && status != "allocated" {
            continue;
        }
        let method = if probe_method.trim().is_empty() {
            "nms_arp".to_owned()
        } else {
            probe_method
        };
        let next_status = if status == "available" {
            status_allocated += 1;
            "allocated"
        } else {
            mac_filled += 1;
            "allocated"
        };
        updates.push((observed, next_status, method, id));
        if updates.len() >= MAX_BACKFILL_ROWS {
            break;
        }
    }
    drop(statement);
    let transaction = db.unchecked_transaction()?;
    {
        let mut update = transaction.prepare(
            "UPDATE ipam_addresses SET mac=?1, status=?2, probe_method=?3, updated_at=?4 WHERE id=?5 AND mac=''",
        )?;
        for (mac, status, method, id) in &updates {
            update.execute(params![mac, status, method, now, id])?;
        }
    }
    transaction.commit()?;
    let result = json!({
        "mac_filled": mac_filled,
        "status_allocated": status_allocated,
        "ambiguous": ambiguous,
        "conflicting": conflicting,
        "truncated": updates.len() >= MAX_BACKFILL_ROWS,
    });
    audit(
        db,
        "nms.arp.backfill",
        cidr_filter.unwrap_or("all"),
        &format!(
            "mac_filled={} status_allocated={} ambiguous={} conflicting={}",
            mac_filled, status_allocated, ambiguous, conflicting
        ),
    )?;
    Ok(result)
}

pub async fn backfill(
    State(state): State<AppState>,
    Json(body): Json<BackfillRequest>,
) -> Result<Json<Value>, ApiError> {
    let (source, _) = load_source(&state, false).await?;
    let result = state
        .with_database(move |db| {
            apply_arp_backfill(db, &source, body.cidr.as_deref(), &crate::nms::now_text())
        })
        .await?;
    state.nms.invalidate_access_summary();
    Ok(Json(result))
}

pub async fn import(
    State(state): State<AppState>,
    Json(body): Json<ImportRequest>,
) -> Result<Json<Value>, ApiError> {
    if body.cidrs.is_empty() || body.cidrs.len() > MAX_IMPORT_CIDRS {
        return Err(ApiError::bad_request(format!(
            "一次需选择 1 到 {MAX_IMPORT_CIDRS} 个网段"
        )));
    }
    let mut parsed = Vec::with_capacity(body.cidrs.len());
    for text in &body.cidrs {
        let cidr = Cidr::parse(text).map_err(ApiError::bad_request)?;
        let address = cidr.address().to_string();
        if !cidr.address().is_ipv4() || address_family(&address) != "rfc1918" || cidr.prefix() > 24
        {
            return Err(ApiError::bad_request(format!(
                "{text} 不是可导入的 RFC1918 业务网段（需 ≤/24）"
            )));
        }
        parsed.push((cidr.to_string(), cidr));
    }
    let (source, _) = load_source(&state, false).await?;
    let discovered: HashSet<String> = source
        .networks
        .iter()
        .filter(|row| {
            Cidr::parse(&row.cidr)
                .map(|cidr| {
                    cidr.prefix() <= 24 && address_family(&cidr.address().to_string()) == "rfc1918"
                })
                .unwrap_or(false)
        })
        .map(|row| Cidr::parse(&row.cidr).unwrap().to_string())
        .collect();
    for (cidr, _) in &parsed {
        if !discovered.contains(cidr) {
            return Err(ApiError::bad_request(format!(
                "{cidr} 不在 LibreNMS 已发现的候选网段中"
            )));
        }
    }
    let name_prefix = body
        .name_prefix
        .unwrap_or_else(|| "NMS 发现 ".to_owned())
        .trim()
        .to_owned();
    let site = body.site.unwrap_or_default().trim().to_owned();
    let vlan = body.vlan.unwrap_or_default().trim().to_owned();
    let description = body.description.unwrap_or_default().trim().to_owned();
    let do_backfill = body.backfill.unwrap_or(true);
    let arp_by_ip = build_arp_index(&source.arp);

    let outcome = state
        .with_database(move |db| {
            let existing = load_ipam_cidrs(db)?;
            let now = crate::nms::now_text();
            let mut imported = Vec::new();
            let mut skipped_existing = Vec::new();
            let mut skipped_overlap = Vec::new();
            let mut hosts_created = 0usize;
            for (cidr_text, cidr) in &parsed {
                if existing.iter().any(|(text, _)| text == cidr_text) {
                    skipped_existing.push(cidr_text.clone());
                    continue;
                }
                let overlaps: Vec<String> = existing
                    .iter()
                    .filter(|(_, other)| other.overlaps(cidr))
                    .map(|(text, _)| text.clone())
                    .collect();
                if !overlaps.is_empty() {
                    skipped_overlap.push(json!({ "cidr": cidr_text, "overlaps": overlaps }));
                    continue;
                }
                let arp_hosts = arp_by_ip
                    .keys()
                    .filter_map(|ip| ip.parse::<Ipv4Addr>().ok())
                    .filter(|ip| cidr.contains(std::net::IpAddr::V4(*ip)))
                    .count();
                let name = format!("{name_prefix}{cidr_text}");
                let name: String = name.chars().take(128).collect();
                let desc = if description.is_empty() {
                    format!("由 LibreNMS 网段发现导入（ARP 主机 {arp_hosts} 台）")
                } else {
                    description.clone()
                };
                let (hosts, truncated) = cidr.hosts(MAX_HOSTS_PER_NETWORK);
                let transaction = db.unchecked_transaction()?;
                transaction.execute(
                    "INSERT INTO ipam_networks(cidr,name,site,vlan,description,created_at)
                     VALUES(?1,?2,?3,?4,?5,?6)",
                    params![cidr_text, name, site, vlan, desc, now],
                )?;
                let network_id = transaction.last_insert_rowid();
                {
                    let mut insert = transaction.prepare(
                        "INSERT OR IGNORE INTO ipam_addresses(address,network_id,status,updated_at)
                         VALUES(?1,?2,'available',?3)",
                    )?;
                    for host in &hosts {
                        insert.execute(params![host.to_string(), network_id, now])?;
                    }
                }
                transaction.commit()?;
                audit(
                    db,
                    "nms.subnet.import",
                    cidr_text,
                    &format!("hosts={} arp_hosts={} truncated={}", hosts.len(), arp_hosts, truncated),
                )?;
                hosts_created += hosts.len();
                imported.push(json!({
                    "cidr": cidr_text,
                    "network_id": network_id,
                    "hosts_created": hosts.len(),
                    "truncated": truncated,
                    "arp_hosts": arp_hosts,
                }));
            }
            let backfill_result = if do_backfill {
                let mut combined = json!({
                    "mac_filled": 0, "status_allocated": 0, "ambiguous": 0, "conflicting": 0, "truncated": false
                });
                for item in &imported {
                    let single = apply_arp_backfill(db, &source, Some(item["cidr"].as_str().unwrap_or("")), &now)?;
                    for key in ["mac_filled", "status_allocated", "ambiguous", "conflicting"] {
                        let sum = combined[key].as_u64().unwrap_or(0) + single[key].as_u64().unwrap_or(0);
                        combined[key] = json!(sum);
                    }
                    combined["truncated"] = json!(
                        combined["truncated"].as_bool().unwrap_or(false) || single["truncated"].as_bool().unwrap_or(false)
                    );
                }
                combined
            } else {
                Value::Null
            };
            Ok(json!({
                "imported": imported,
                "skipped_existing": skipped_existing,
                "skipped_overlap": skipped_overlap,
                "hosts_created": hosts_created,
                "backfill": backfill_result,
            }))
        })
        .await?;
    state.nms.invalidate_access_summary();
    Ok(Json(outcome))
}
