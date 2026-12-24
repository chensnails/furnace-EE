//! 终端 → 接入交换机端口定位（只读融合查询）。
//!
//! 融合 LibreNMS FDB（端口 MAC 学习表）与 Furnace 的终端网卡绑定、IPAM 地址台账、
//! 终端↔资产关联与 IT 资产台账，回答「某台电脑 / 某个 IP / 某个 MAC 接在哪个交换机端口、
//! 归谁使用」，并给出证据链、端口置信度与人员匹配置信度。
//! 所有查询只读，不修改 LibreNMS 或本地业务数据。

use crate::error::ApiError;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;

#[derive(Debug, Clone, Default)]
struct Identity {
    client_ids: BTreeSet<String>,
    ip_addresses: BTreeSet<String>,
    hostnames: BTreeSet<String>,
    asset_names: BTreeSet<String>,
    owners: BTreeSet<String>,
    owner_codes: BTreeSet<String>,
    owner_departments: BTreeSet<String>,
    owner_emails: BTreeSet<String>,
    client_asset_codes: BTreeSet<String>,
    owner_evidence: BTreeSet<String>,
    owner_match: String,
    owner_confidence: i64,
    evidence: BTreeSet<String>,
    confidence: i64,
    last_seen: String,
}

#[derive(Debug, Clone)]
struct AssetOwner {
    names: BTreeSet<String>,
    codes: BTreeSet<String>,
    departments: BTreeSet<String>,
    emails: BTreeSet<String>,
    asset_codes: BTreeSet<String>,
    search_names: BTreeSet<String>,
    evidence: String,
    match_label: String,
    confidence: i64,
    updated_at: String,
}

#[derive(Debug, Clone)]
struct IpamIdentity {
    address: String,
    hostname: String,
    owner: String,
    notes: String,
    mac: String,
    updated_at: String,
}

#[derive(Debug, Clone)]
struct FdbHit {
    id: i64,
    device_id: i64,
    port_id: i64,
    mac: String,
    vlan: i64,
    updated_at: String,
    port_name: String,
    port_description: String,
    oper_status: String,
    speed_bps: i64,
    is_physical: bool,
    device_name: String,
    device_ip: String,
    device_asset_code: String,
    device_asset_name: String,
    mac_count: i64,
}

fn normalize_mac(value: &str) -> Option<String> {
    let mac = crate::nms::librenms::normalize_mac(value);
    if mac.is_empty() { None } else { Some(mac) }
}

fn format_mac(mac: &str) -> String {
    let mut parts = Vec::with_capacity(6);
    for chunk in mac.as_bytes().chunks(2) {
        parts.push(String::from_utf8_lossy(chunk).to_ascii_lowercase());
    }
    parts.join(":")
}

/// 汇总 FDB 与终端定位覆盖率；仅使用轻量集合化 SQL 聚合，供总览 30 秒轮询调用。
///
/// 注意：此处避免「对每个 FDB MAC 相关子查询扫描 device_ip_bindings / ipam_addresses」，
/// 因为 MAC 归一化表达式 `lower(replace(replace(mac,':',''),'-',''))` 不可走索引，
/// 在 3 万条 FDB / 近万条 IPAM 下会退化为数千万次字符串运算（线上实测 8 秒以上）。
/// 改为先一次性物化归一化 MAC 集合，再用 `IN` 走 `idx_nms_fdb_mac` 索引（实测约 10 ms）。
pub fn access_summary(db: &Connection) -> Result<Value, ApiError> {
    let (fdb_entries, mac_addresses, active_ports, fdb_synced_at): (i64, i64, i64, String) = db
        .query_row(
            "SELECT count(*), count(DISTINCT mac), count(DISTINCT port_id), coalesce(max(synced_at),'')
             FROM nms_fdb",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap_or((0, 0, 0, String::new()));
    let known_macs: i64 = db
        .query_row(
            "SELECT count(DISTINCT f.mac) FROM nms_fdb f
             WHERE f.mac IN (
                 SELECT lower(replace(replace(mac,':',''),'-',''))
                 FROM device_ip_bindings WHERE mac<>'' AND state<>'released'
             ) OR f.mac IN (
                 SELECT lower(replace(replace(mac,':',''),'-',''))
                 FROM ipam_addresses WHERE mac<>''
             )",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let total_clients: i64 = db
        .query_row(
            "SELECT count(DISTINCT lower(replace(replace(mac,':',''),'-','')))
             FROM device_ip_bindings WHERE mac<>'' AND state<>'released'",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let owner_matched_macs: i64 = db
        .query_row(
            "WITH fdb_macs AS (SELECT DISTINCT mac FROM nms_fdb),
             bind_macs AS (
                 SELECT DISTINCT lower(replace(replace(b.mac,':',''),'-','')) AS mac,
                        b.address, b.client_id
                 FROM device_ip_bindings b WHERE b.mac<>'' AND b.state<>'released'
             ),
             owner_clients AS (
                 SELECT DISTINCT l.client_id FROM device_asset_links l
                 JOIN it_assets a ON a.epandian_id=l.epandian_id AND a.user_name<>''
                 WHERE l.state<>'released'
             ),
             ipam_owner_macs AS (
                 SELECT DISTINCT lower(replace(replace(i.mac,':',''),'-','')) AS mac
                 FROM ipam_addresses i WHERE i.mac<>'' AND i.owner<>''
             ),
             ipam_owner_ips AS (
                 SELECT DISTINCT address FROM ipam_addresses WHERE owner<>'' AND address<>''
             )
             SELECT count(*) FROM fdb_macs f
             WHERE f.mac IN (
                 SELECT bm.mac FROM bind_macs bm
                 JOIN owner_clients oc ON oc.client_id=bm.client_id
             ) OR f.mac IN (SELECT mac FROM ipam_owner_macs)
               OR f.mac IN (
                 SELECT bm.mac FROM bind_macs bm
                 JOIN ipam_owner_ips ip ON ip.address=bm.address
             )",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let coverage = if total_clients > 0 {
        (known_macs as f64 / total_clients as f64 * 1000.0).round() / 10.0
    } else {
        0.0
    };
    Ok(json!({
        "fdb_entries": fdb_entries,
        "mac_addresses": mac_addresses,
        "active_ports": active_ports,
        "known_macs": known_macs,
        "total_client_macs": total_clients,
        "owner_matched_macs": owner_matched_macs,
        "coverage_percent": coverage,
        "fdb_synced_at": fdb_synced_at,
    }))
}

/// 从终端 ↔ 资产关联与 IT 资产台账读取使用人；同一终端多条关联时按「人工确认 > 自动建议 > 历史」择优。
fn load_asset_owners(db: &Connection) -> Result<HashMap<String, AssetOwner>, ApiError> {
    let mut result: HashMap<String, AssetOwner> = HashMap::new();
    let mut stmt = db.prepare(
        "SELECT coalesce(l.client_id,''), coalesce(l.asset_code,''), coalesce(l.source,''),
                coalesce(l.state,''), coalesce(l.confidence,0), coalesce(l.updated_at,''),
                coalesce(a.asset_code,''), coalesce(a.asset_name,''),
                coalesce(a.user_name,''), coalesce(a.user_code,''),
                coalesce(a.user_email,''), coalesce(a.user_department,'')
         FROM device_asset_links l
         JOIN it_assets a ON a.epandian_id=l.epandian_id
         WHERE l.state<>'released'",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, String>(8)?,
            row.get::<_, String>(9)?,
            row.get::<_, String>(10)?,
            row.get::<_, String>(11)?,
        ))
    })?;
    for row in rows {
        let (
            client_id,
            link_asset_code,
            source,
            state,
            link_confidence,
            updated_at,
            asset_code,
            asset_name,
            user_name,
            user_code,
            user_email,
            user_department,
        ) = row?;
        if client_id.is_empty()
            || (user_name.is_empty()
                && user_code.is_empty()
                && user_email.is_empty()
                && user_department.is_empty())
        {
            continue;
        }
        let (match_label, confidence) = match (state.as_str(), source.as_str()) {
            ("confirmed", "manual") => ("人工确认", 98),
            ("confirmed", _) => ("人工确认", 94),
            ("stale", _) => ("历史关联", 70),
            (_, "manual") => ("自动建议", 90),
            _ => ("自动建议", 82),
        };
        let evidence = format!("资产使用人（{match_label}）");
        let mut codes = BTreeSet::new();
        for code in [asset_code, link_asset_code] {
            if !code.is_empty() {
                codes.insert(code);
            }
        }
        let mut search_names = non_empty_set(asset_name);
        search_names.extend(codes.iter().cloned());
        let owner = AssetOwner {
            names: non_empty_set(user_name),
            codes: non_empty_set(user_code),
            departments: non_empty_set(user_department),
            emails: non_empty_set(user_email),
            asset_codes: codes,
            search_names,
            evidence,
            match_label: match_label.into(),
            confidence,
            updated_at,
        };
        let priority = confidence * 1000 + link_confidence.clamp(0, 100);
        result
            .entry(client_id)
            .and_modify(|current| {
                let current_priority = current.confidence * 1000;
                if priority > current_priority
                    || (priority == current_priority && owner.updated_at > current.updated_at)
                {
                    *current = owner.clone();
                }
            })
            .or_insert(owner);
    }
    Ok(result)
}

fn non_empty_set(value: String) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    if !value.is_empty() {
        set.insert(value);
    }
    set
}

fn apply_owner(identity: &mut Identity, owner: &AssetOwner) {
    identity.owners.extend(owner.names.iter().cloned());
    identity.owner_codes.extend(owner.codes.iter().cloned());
    identity
        .owner_departments
        .extend(owner.departments.iter().cloned());
    identity.owner_emails.extend(owner.emails.iter().cloned());
    identity
        .client_asset_codes
        .extend(owner.asset_codes.iter().cloned());
    identity
        .asset_names
        .extend(owner.search_names.iter().cloned());
    identity.owner_evidence.insert(owner.evidence.clone());
    if owner.confidence > identity.owner_confidence {
        identity.owner_confidence = owner.confidence;
        identity.owner_match = owner.match_label.clone();
    }
}

fn load_ipam(db: &Connection) -> Result<Vec<IpamIdentity>, ApiError> {
    let mut stmt = db.prepare(
        "SELECT coalesce(address,''), coalesce(hostname,''), coalesce(owner,''),
                coalesce(notes,''), coalesce(mac,''), coalesce(updated_at,'')
         FROM ipam_addresses",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(IpamIdentity {
            address: row.get(0)?,
            hostname: row.get(1)?,
            owner: row.get(2)?,
            notes: row.get(3)?,
            mac: row.get(4)?,
            updated_at: row.get(5)?,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(ApiError::from)
}

fn merge_ipam(identity: &mut Identity, ipam: &IpamIdentity, by_ip: bool) {
    identity.evidence.insert("IPAM 地址台账".into());
    identity.confidence = identity.confidence.max(90);
    if !ipam.address.is_empty() {
        identity.ip_addresses.insert(ipam.address.clone());
    }
    if !ipam.hostname.is_empty() {
        identity.hostnames.insert(ipam.hostname.clone());
    }
    if !ipam.notes.is_empty() {
        identity.asset_names.insert(ipam.notes.clone());
    }
    if !ipam.owner.is_empty() {
        identity.owners.insert(ipam.owner.clone());
        identity.owner_evidence.insert(if by_ip {
            "IPAM 使用人（按 IP 匹配）".into()
        } else {
            "IPAM 使用人".into()
        });
        if 90 > identity.owner_confidence {
            identity.owner_confidence = 90;
            identity.owner_match = "IPAM 登记".into();
        }
    }
    if ipam.updated_at > identity.last_seen {
        identity.last_seen = ipam.updated_at.clone();
    }
}

fn load_identities(db: &Connection) -> Result<HashMap<String, Identity>, ApiError> {
    let mut result: HashMap<String, Identity> = HashMap::new();
    let asset_owners = load_asset_owners(db)?;
    let ipam_rows = load_ipam(db)?;
    {
        let mut stmt = db.prepare(
            "SELECT coalesce(b.client_id,''), coalesce(b.address,''), b.mac,
                    coalesce(b.source,''), coalesce(b.state,''), coalesce(b.confidence,0),
                    coalesce(b.last_seen,''), coalesce(c.hostname,''), coalesce(c.manufacturer,''),
                    coalesce(c.model,'')
             FROM device_ip_bindings b
             LEFT JOIN clients c ON c.client_id=b.client_id
             WHERE b.mac<>'' AND b.state<>'released'",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, String>(9)?,
            ))
        })?;
        for row in rows {
            let (
                client_id,
                address,
                mac,
                source,
                state,
                confidence,
                last_seen,
                hostname,
                manufacturer,
                model,
            ) = row?;
            let Some(mac) = normalize_mac(&mac) else {
                continue;
            };
            let entry = result.entry(mac).or_default();
            if !client_id.is_empty() {
                entry.client_ids.insert(client_id.clone());
                if let Some(owner) = asset_owners.get(&client_id) {
                    apply_owner(entry, owner);
                }
            }
            if !address.is_empty() {
                entry.ip_addresses.insert(address);
            }
            if !hostname.is_empty() {
                entry.hostnames.insert(hostname);
            }
            if state == "conflict" {
                entry.evidence.insert("终端绑定冲突".into());
            } else {
                entry.evidence.insert("终端网卡绑定".into());
            }
            let source_conf = match source.as_str() {
                "agent" => 95,
                "manual" => 92,
                "arp" => 84,
                _ => 80,
            };
            entry.confidence = entry.confidence.max(source_conf.min(confidence.max(60)));
            if last_seen > entry.last_seen {
                entry.last_seen = last_seen;
            }
            if !manufacturer.is_empty() {
                if !model.is_empty() {
                    entry.asset_names.insert(format!("{manufacturer} {model}"));
                }
                entry.asset_names.insert(manufacturer);
            }
        }
    }
    for ipam in &ipam_rows {
        let Some(mac) = normalize_mac(&ipam.mac) else {
            continue;
        };
        merge_ipam(result.entry(mac).or_default(), ipam, false);
    }
    // IPAM 未登记 MAC 时，可用「终端 IP 绑定 → IPAM 地址」补一次人员关联。
    let ipam_by_ip: HashMap<&str, Vec<&IpamIdentity>> = {
        let mut map: HashMap<&str, Vec<&IpamIdentity>> = HashMap::new();
        for ipam in &ipam_rows {
            if !ipam.address.is_empty() && (!ipam.owner.is_empty() || !ipam.notes.is_empty()) {
                map.entry(ipam.address.as_str()).or_default().push(ipam);
            }
        }
        map
    };
    let macs: Vec<String> = result.keys().cloned().collect();
    for mac in macs {
        let identity = result.get_mut(&mac).unwrap();
        let ips = identity.ip_addresses.clone();
        for ip in ips {
            if let Some(rows) = ipam_by_ip.get(ip.as_str()) {
                for ipam in rows {
                    merge_ipam(identity, ipam, true);
                }
            }
        }
    }
    Ok(result)
}

const FDB_SELECT: &str = "SELECT f.id, f.device_id, f.port_id, f.mac, f.vlan, f.updated_at,
                      coalesce(i.name,''), coalesce(i.description,''), coalesce(i.oper_status,'unknown'),
                      coalesce(i.speed_bps,0), coalesce(i.is_physical,1),
                      coalesce(d.display_name,''), coalesce(d.mgmt_ip,''),
                      coalesce(d.asset_code,''), coalesce(d.asset_name,'')
               FROM nms_fdb f
               LEFT JOIN nms_interfaces i ON i.id=f.port_id
               LEFT JOIN nms_devices d ON d.id=f.device_id";

fn port_mac_counts(db: &Connection) -> Result<HashMap<i64, i64>, ApiError> {
    let mut counts = HashMap::new();
    let mut stmt = db.prepare("SELECT port_id, count(*) FROM nms_fdb GROUP BY port_id")?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
    for row in rows {
        let (port_id, count) = row?;
        counts.insert(port_id, count);
    }
    Ok(counts)
}

fn load_fdb(db: &Connection, device_id: Option<i64>) -> Result<Vec<FdbHit>, ApiError> {
    let port_counts = port_mac_counts(db)?;
    let sql = format!("{FDB_SELECT} WHERE (?1 IS NULL OR f.device_id=?1)");
    let mut stmt = db.prepare(&sql)?;
    let rows = stmt.query_map(params![device_id], fdb_row)?;
    let mut hits = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    for hit in &mut hits {
        hit.mac_count = port_counts.get(&hit.port_id).copied().unwrap_or(1);
    }
    Ok(hits)
}

/// 按候选 MAC 精确取 FDB 行，命中 `idx_nms_fdb_mac`，避免有查询词时全量加载数万条记录。
fn load_fdb_macs(db: &Connection, macs: &[String]) -> Result<Vec<FdbHit>, ApiError> {
    if macs.is_empty() {
        return Ok(Vec::new());
    }
    let port_counts = port_mac_counts(db)?;
    let mut hits = Vec::new();
    for chunk in macs.chunks(400) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!("{FDB_SELECT} WHERE f.mac IN ({placeholders})");
        let bound: Vec<&dyn rusqlite::ToSql> = chunk
            .iter()
            .map(|mac| mac as &dyn rusqlite::ToSql)
            .collect();
        let mut stmt = db.prepare(&sql)?;
        let rows = stmt.query_map(bound.as_slice(), fdb_row)?;
        hits.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    for hit in &mut hits {
        hit.mac_count = port_counts.get(&hit.port_id).copied().unwrap_or(1);
    }
    Ok(hits)
}

fn fdb_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<FdbHit> {
    Ok(FdbHit {
        id: row.get(0)?,
        device_id: row.get(1)?,
        port_id: row.get(2)?,
        mac: row.get(3)?,
        vlan: row.get(4)?,
        updated_at: row.get(5)?,
        port_name: row.get(6)?,
        port_description: row.get(7)?,
        oper_status: row.get(8)?,
        speed_bps: row.get(9)?,
        is_physical: row.get::<_, i64>(10)? != 0,
        device_name: row.get(11)?,
        device_ip: row.get(12)?,
        device_asset_code: row.get(13)?,
        device_asset_name: row.get(14)?,
        mac_count: 1,
    })
}

fn hit_confidence(base: i64, hit: &FdbHit, multi_port: bool) -> i64 {
    let mut score = base;
    if hit.oper_status != "up" {
        score -= 15;
    }
    if !hit.is_physical {
        score -= 20;
    }
    if multi_port {
        score -= 5;
    }
    // 上联/聚合口会学习到成百上千个终端 MAC；学习规模越大，越不可能是终端直连接入口。
    if hit.mac_count > 50 {
        let ratio = (hit.mac_count as f64 / 50.0).log2().ceil() as i64;
        score -= ratio.min(20);
    }
    score.clamp(30, 99)
}

fn confidence_label(score: i64) -> &'static str {
    if score >= 90 {
        "高"
    } else if score >= 70 {
        "中"
    } else {
        "低"
    }
}

fn hit_json(hit: &FdbHit, identity: Option<&Identity>, score: i64, primary: bool) -> Value {
    let mut evidence: BTreeSet<String> = identity
        .map(|item| item.evidence.clone())
        .unwrap_or_default();
    evidence.insert("LibreNMS FDB".into());
    let (client_id, hostname, ip_addresses) = match identity {
        Some(item) => (
            item.client_ids.iter().next().cloned().unwrap_or_default(),
            item.hostnames.iter().next().cloned().unwrap_or_default(),
            item.ip_addresses.iter().cloned().collect::<Vec<_>>(),
        ),
        None => (String::new(), String::new(), Vec::new()),
    };
    let (
        owner,
        owner_department,
        owner_email,
        owner_code,
        client_asset_code,
        owner_match,
        owner_confidence,
        owner_evidence,
    ) = match identity {
        Some(item) => (
            item.owners.iter().next().cloned().unwrap_or_default(),
            item.owner_departments
                .iter()
                .next()
                .cloned()
                .unwrap_or_default(),
            item.owner_emails.iter().next().cloned().unwrap_or_default(),
            item.owner_codes.iter().next().cloned().unwrap_or_default(),
            item.client_asset_codes
                .iter()
                .next()
                .cloned()
                .unwrap_or_default(),
            if item.owners.len() > 1 {
                "多使用人候选"
            } else if !item.owners.is_empty() && !item.owner_match.is_empty() {
                item.owner_match.as_str()
            } else if !item.owners.is_empty() {
                "IPAM 登记"
            } else {
                "未匹配"
            },
            if item.owners.is_empty() {
                0
            } else {
                item.owner_confidence
            },
            item.owner_evidence.iter().cloned().collect::<Vec<_>>(),
        ),
        None => (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            "未匹配",
            0,
            Vec::new(),
        ),
    };
    json!({
        "fdb_id": hit.id,
        "mac": hit.mac,
        "mac_formatted": format_mac(&hit.mac),
        "client_id": client_id,
        "hostname": hostname,
        "ip_addresses": ip_addresses,
        "owner": owner,
        "owner_department": owner_department,
        "owner_email": owner_email,
        "owner_code": owner_code,
        "client_asset_code": client_asset_code,
        "owner_match": owner_match,
        "owner_confidence": owner_confidence,
        "owner_evidence": owner_evidence,
        "confidence": score,
        "confidence_label": confidence_label(score),
        "primary": primary,
        "evidence": evidence.into_iter().collect::<Vec<_>>(),
        "last_seen": identity.map(|item| item.last_seen.clone()).unwrap_or_default(),
        "port": {
            "id": hit.port_id,
            "device_id": hit.device_id,
            "device_name": hit.device_name,
            "device_ip": hit.device_ip,
            "device_asset_code": hit.device_asset_code,
            "device_asset_name": hit.device_asset_name,
            "name": hit.port_name,
            "description": hit.port_description,
            "oper_status": hit.oper_status,
            "speed_bps": hit.speed_bps,
            "vlan": hit.vlan,
            "is_physical": hit.is_physical,
            "mac_count": hit.mac_count,
            "fdb_updated_at": hit.updated_at,
        }
    })
}

fn matches_identity(identity: &Identity, needle: &str) -> bool {
    identity.ip_addresses.iter().any(|ip| ip == needle)
        || identity
            .hostnames
            .iter()
            .any(|text| text.to_ascii_lowercase().contains(needle))
        || identity
            .client_ids
            .iter()
            .any(|text| text.to_ascii_lowercase().contains(needle))
        || identity
            .owners
            .iter()
            .any(|text| text.to_ascii_lowercase().contains(needle))
        || identity
            .owner_codes
            .iter()
            .any(|text| text.to_ascii_lowercase().contains(needle))
        || identity
            .owner_departments
            .iter()
            .any(|text| text.to_ascii_lowercase().contains(needle))
        || identity
            .client_asset_codes
            .iter()
            .any(|text| text.to_ascii_lowercase().contains(needle))
        || identity
            .asset_names
            .iter()
            .any(|text| text.to_ascii_lowercase().contains(needle))
}

/// 按 IP / MAC / 主机名 / 资产或 IPAM 线索查询接入端口；空查询返回已识别终端与最近活跃的匿名 FDB 终端。
pub fn query_access(
    db: &Connection,
    query: &str,
    limit: usize,
    cached_summary: Option<Value>,
) -> Result<Value, ApiError> {
    let limit = limit.clamp(1, MAX_LIMIT);
    let summary = match cached_summary {
        Some(value) => value,
        None => access_summary(db)?,
    };
    let needle = query.trim().to_ascii_lowercase();
    let mac_query = normalize_mac(&needle);
    let identities = load_identities(db)?;

    // 有查询词时先由身份线索确定候选 MAC，只按索引读取对应 FDB 行；
    // 空查询需要展示最近活跃的匿名终端，才全量加载 FDB。
    let (fdb, selected_macs): (Vec<FdbHit>, Vec<String>) = if needle.is_empty() {
        let fdb = load_fdb(db, None)?;
        let mut by_mac: HashMap<&str, Vec<&FdbHit>> = HashMap::new();
        for hit in &fdb {
            by_mac.entry(hit.mac.as_str()).or_default().push(hit);
        }
        let mut macs: Vec<String> = identities
            .keys()
            .filter(|mac| by_mac.contains_key(mac.as_str()))
            .cloned()
            .collect();
        let mut unknown: Vec<(String, String)> = by_mac
            .iter()
            .filter(|(mac, _)| !identities.contains_key(**mac))
            .map(|(mac, hits)| {
                let updated = hits
                    .iter()
                    .map(|hit| hit.updated_at.as_str())
                    .max()
                    .unwrap_or("")
                    .to_owned();
                ((**mac).to_owned(), updated)
            })
            .collect();
        unknown.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        unknown.truncate(limit);
        macs.extend(unknown.into_iter().map(|(mac, _)| mac));
        (fdb, macs)
    } else {
        let macs = if let Some(mac) = mac_query {
            vec![mac]
        } else {
            let mut macs: Vec<String> = identities
                .iter()
                .filter(|(_, identity)| matches_identity(identity, &needle))
                .map(|(mac, _)| mac.clone())
                .collect();
            macs.sort();
            macs
        };
        let fdb = load_fdb_macs(db, &macs)?;
        (fdb, macs)
    };

    let mut by_mac: HashMap<String, Vec<&FdbHit>> = HashMap::new();
    for hit in &fdb {
        by_mac.entry(hit.mac.clone()).or_default().push(hit);
    }

    let mut candidates: Vec<(String, Option<&Identity>, &FdbHit, i64)> = Vec::new();
    for mac in selected_macs.into_iter().take(limit) {
        let identity = identities.get(&mac);
        let port_hits = by_mac.get(&mac).map(Vec::as_slice).unwrap_or(&[]);
        let multi_port = port_hits.len() > 1;
        let base = identity.map(|item| item.confidence).unwrap_or(70);
        for hit in port_hits {
            let score = hit_confidence(base, hit, multi_port);
            candidates.push((mac.clone(), identity, hit, score));
        }
    }
    // 同一 MAC 可能因上联/聚合口被多台交换机同时学习；按置信度与端口扇出选最佳接入端口。
    let mut best: HashMap<String, (i64, i64)> = HashMap::new();
    for (mac, _, hit, score) in &candidates {
        let key = (*score, -hit.mac_count);
        best.entry(mac.clone())
            .and_modify(|current| {
                if key > *current {
                    *current = key;
                }
            })
            .or_insert(key);
    }
    let mut hits: Vec<Value> = candidates
        .into_iter()
        .map(|(mac, identity, hit, score)| {
            let primary = best.get(&mac).is_some_and(|&(best_score, best_neg)| {
                (score, -hit.mac_count) == (best_score, best_neg)
            });
            hit_json(hit, identity, score, primary)
        })
        .collect();
    hits.sort_by(|left, right| {
        right["confidence"]
            .as_i64()
            .unwrap_or(0)
            .cmp(&left["confidence"].as_i64().unwrap_or(0))
            .then_with(|| {
                left["port"]["mac_count"]
                    .as_i64()
                    .unwrap_or(0)
                    .cmp(&right["port"]["mac_count"].as_i64().unwrap_or(0))
            })
            .then_with(|| {
                right["last_seen"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(left["last_seen"].as_str().unwrap_or(""))
            })
            .then_with(|| {
                left["port"]["device_name"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(right["port"]["device_name"].as_str().unwrap_or(""))
            })
            .then_with(|| {
                left["port"]["name"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(right["port"]["name"].as_str().unwrap_or(""))
            })
    });
    let total = hits.len();
    let primary_total = hits.iter().filter(|item| item["primary"] == true).count();
    hits.truncate(limit);
    Ok(json!({
        "query": query.trim(),
        "summary": summary,
        "total": total,
        "primary_total": primary_total,
        "items": hits,
    }))
}

/// 反向查询：某台交换机各端口学习到的终端与身份线索。
pub fn device_access(db: &Connection, device_id: i64, limit: usize) -> Result<Value, ApiError> {
    let limit = limit.clamp(1, MAX_LIMIT);
    let identities = load_identities(db)?;
    let fdb = load_fdb(db, Some(device_id))?;
    let mut by_mac: HashMap<String, Vec<&FdbHit>> = HashMap::new();
    for hit in &fdb {
        by_mac.entry(hit.mac.clone()).or_default().push(hit);
    }
    let mut hits: Vec<Value> = fdb
        .iter()
        .map(|hit| {
            let identity = identities.get(&hit.mac);
            let multi_port = by_mac.get(&hit.mac).is_some_and(|items| items.len() > 1);
            let base = identity.map(|item| item.confidence).unwrap_or(70);
            hit_json(hit, identity, hit_confidence(base, hit, multi_port), true)
        })
        .collect();
    hits.sort_by(|left, right| {
        let up = |item: &Value| item["port"]["oper_status"].as_str() == Some("up");
        up(right)
            .cmp(&up(left))
            .then_with(|| {
                left["port"]["name"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(right["port"]["name"].as_str().unwrap_or(""))
            })
            .then_with(|| {
                left["mac"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(right["mac"].as_str().unwrap_or(""))
            })
    });
    let ports: BTreeSet<i64> = fdb.iter().map(|hit| hit.port_id).collect();
    let total = hits.len();
    hits.truncate(limit);
    Ok(json!({
        "device_id": device_id,
        "total": total,
        "active_ports": ports.len(),
        "items": hits,
    }))
}

pub fn parse_limit(raw: Option<String>) -> usize {
    raw.and_then(|text| text.parse::<usize>().ok())
        .unwrap_or(DEFAULT_LIMIT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_summary_covers_all_owner_paths_without_correlated_scans() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE nms_fdb(id INTEGER PRIMARY KEY, device_id INTEGER, port_id INTEGER,
                                  mac TEXT, vlan INTEGER, updated_at TEXT, synced_at TEXT);
             CREATE TABLE device_ip_bindings(client_id TEXT, address TEXT, mac TEXT,
                                             state TEXT, confidence INTEGER, last_seen TEXT);
             CREATE TABLE ipam_addresses(address TEXT, hostname TEXT, owner TEXT,
                                         notes TEXT, mac TEXT, updated_at TEXT);
             CREATE TABLE device_asset_links(client_id TEXT, epandian_id TEXT, state TEXT);
             CREATE TABLE it_assets(epandian_id TEXT, user_name TEXT);",
        )
        .unwrap();
        db.execute_batch(
            "INSERT INTO nms_fdb VALUES
               (1,1,1,'aabbccddeeff',1,'','2026-12-24T00:00:00Z'),
               (2,1,2,'112233445566',1,'','2026-12-24T00:00:00Z'),
               (3,1,3,'998877665544',1,'','2026-12-24T00:00:00Z'),
               (4,1,4,'000000000001',1,'','2026-12-24T00:00:00Z');
             INSERT INTO device_ip_bindings VALUES
               ('CL1','10.0.0.1','AA:BB:CC:DD:EE:FF','active',100,''),
               ('CL2','10.0.0.3','99-88-77-66-55-44','active',100,''),
               ('CL3','10.0.0.4','00:00:00:00:00:01','released',100,'');
             INSERT INTO device_asset_links VALUES('CL1','A1','confirmed');
             INSERT INTO it_assets VALUES('A1','张三');
             INSERT INTO ipam_addresses VALUES
               ('10.0.0.2','','李四','','11:22:33:44:55:66',''),
               ('10.0.0.3','','王五','','','');",
        )
        .unwrap();
        let summary = access_summary(&db).unwrap();
        assert_eq!(summary["fdb_entries"], 4);
        assert_eq!(summary["mac_addresses"], 4);
        assert_eq!(summary["active_ports"], 4);
        assert_eq!(summary["known_macs"], 3);
        assert_eq!(summary["total_client_macs"], 2);
        assert_eq!(summary["owner_matched_macs"], 3);
        assert_eq!(summary["coverage_percent"], 150.0);
    }
}
