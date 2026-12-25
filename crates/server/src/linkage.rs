//! 跨子系统关联层：设备 ↔ 资产 ↔ IP。
//!
//! 三个子系统各自维护主数据，本模块只保存“关系、证据、置信度与时间”：
//! - `device_asset_links`：主机/部件资产关联（自动建议与人工确认，保留历史）；
//! - `device_ip_bindings`：设备地址观测与手工绑定（含 TTL 过期与冲突判定）；
//! - `linkage_anomalies`：联动异常（资产缺失但设备在线、序列号不一致、IP 冲突等）。
//!
//! 对账入口统一为 [`reconcile`]，在资产同步、IP 扫描、定时任务与手工操作后执行；
//! 遥测与快照上报通过 [`record_telemetry_observations`] / [`record_address_observation`]
//! 实时写入地址绑定，避免把高频写入扩散成全量对账。

#![allow(clippy::type_complexity)]

use crate::api::{AppState, JsonPath, JsonQuery, audit, canonical_asset_serial, serial_similarity};
use crate::error::ApiError;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

/// 地址绑定超过该天数未再观测即标记为 stale（保留历史）。
pub const IP_BINDING_TTL_DAYS: i64 = 7;
/// 同一物理 MAC 在多少小时内同时出现在多台设备上时提示 shared_mac（克隆/换插核对）。
const MAC_CONFLICT_WINDOW_HOURS: f64 = 2.0;
/// 视为“设备近期在线”的窗口，用于“资产缺失但设备在线”异常。
const RECENT_ONLINE_DAYS: i64 = 1;

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn parse_time(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

/// 与前端 `isOnline` 一致的在线判定：最近上报在 120 秒内。
fn online(last_seen: &str) -> bool {
    parse_time(last_seen).is_some_and(|time| (Utc::now() - time).num_seconds() <= 120)
}

fn like_pattern(query: &str) -> String {
    let escaped = query
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

fn useful_serial(raw: &str) -> Option<String> {
    let normalized = canonical_asset_serial(raw.trim());
    if normalized.len() >= 8
        && !matches!(
            normalized.as_str(),
            "DEFAULTSTRING"
                | "TOBEFILLEDBYOEM"
                | "SYSTEMSERIALNUMBER"
                | "NOTSPECIFIED"
                | "UNKNOWN"
                | "00000000"
                | "FFFFFFFF"
        )
    {
        Some(normalized)
    } else {
        None
    }
}

fn snapshot_serial(payload_json: Option<&str>) -> Option<String> {
    let text = payload_json?;
    let value: Value = serde_json::from_str(text).ok()?;
    value
        .pointer("/serials/computer/serial")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|serial| !serial.is_empty())
        .map(str::to_string)
}

fn parse_json_strings(text: Option<&str>) -> Vec<String> {
    text.and_then(|value| serde_json::from_str::<Vec<String>>(value).ok())
        .unwrap_or_default()
}

/// 旧库升级：缺少列时补齐（SQLite 不支持 `ADD COLUMN IF NOT EXISTS`）。
fn ensure_column(
    db: &Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<(), ApiError> {
    let exists = db
        .prepare(&format!("PRAGMA table_info({table})"))?
        .query_map([], |row| row.get::<_, String>(1))?
        .filter_map(Result::ok)
        .any(|name| name == column);
    if !exists {
        db.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition}"
        ))?;
    }
    Ok(())
}

/* ---------------- 建表与历史回填 ---------------- */

/// 创建关联层表结构，并做一次性的历史数据回填与首次对账。
pub fn migrate(connection: &Connection) -> Result<(), ApiError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS device_asset_links (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
            scope TEXT NOT NULL CHECK(scope IN ('host','component')),
            part_kind TEXT NOT NULL DEFAULT '',
            serial_norm TEXT NOT NULL DEFAULT '',
            epandian_id TEXT NOT NULL,
            asset_code TEXT,
            source TEXT NOT NULL DEFAULT 'auto' CHECK(source IN ('auto','manual')),
            confidence INTEGER NOT NULL DEFAULT 0,
            state TEXT NOT NULL DEFAULT 'suggested' CHECK(state IN ('suggested','confirmed','stale','conflict','released')),
            evidence_json TEXT NOT NULL DEFAULT '{}',
            confirmed_at TEXT,
            updated_at TEXT NOT NULL,
            merged_from TEXT NOT NULL DEFAULT '',
            UNIQUE(client_id, scope, part_kind, serial_norm)
        );
        CREATE INDEX IF NOT EXISTS idx_device_asset_links_asset ON device_asset_links(epandian_id);
        CREATE INDEX IF NOT EXISTS idx_device_asset_links_serial ON device_asset_links(serial_norm);
        CREATE INDEX IF NOT EXISTS idx_device_asset_links_client ON device_asset_links(client_id, state);
        CREATE TABLE IF NOT EXISTS device_ip_bindings (
            client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
            address TEXT NOT NULL,
            network_id INTEGER,
            mac TEXT NOT NULL DEFAULT '',
            adapter TEXT NOT NULL DEFAULT '',
            virtual INTEGER NOT NULL DEFAULT 0,
            source TEXT NOT NULL DEFAULT 'agent' CHECK(source IN ('agent','arp','manual')),
            confidence INTEGER NOT NULL DEFAULT 100,
            state TEXT NOT NULL DEFAULT 'active' CHECK(state IN ('active','stale','conflict','released')),
            first_seen TEXT NOT NULL,
            last_seen TEXT NOT NULL,
            merged_from TEXT NOT NULL DEFAULT '',
            PRIMARY KEY(client_id, address)
        );
        CREATE INDEX IF NOT EXISTS idx_device_ip_bindings_address ON device_ip_bindings(address);
        CREATE INDEX IF NOT EXISTS idx_device_ip_bindings_mac ON device_ip_bindings(mac);
        CREATE INDEX IF NOT EXISTS idx_device_ip_bindings_state ON device_ip_bindings(state, last_seen);
        CREATE TABLE IF NOT EXISTS linkage_anomalies (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL,
            severity TEXT NOT NULL DEFAULT 'warning',
            subject_type TEXT NOT NULL,
            subject_id TEXT NOT NULL,
            detail_json TEXT NOT NULL DEFAULT '{}',
            status TEXT NOT NULL DEFAULT 'open' CHECK(status IN ('open','resolved','ignored')),
            first_seen TEXT NOT NULL,
            last_seen TEXT NOT NULL,
            resolved_at TEXT,
            UNIQUE(kind, subject_type, subject_id)
        );
        CREATE INDEX IF NOT EXISTS idx_linkage_anomalies_status ON linkage_anomalies(status, kind);",
    )?;
    ensure_column(
        connection,
        "device_asset_links",
        "merged_from",
        "TEXT NOT NULL DEFAULT ''",
    )?;
    ensure_column(
        connection,
        "device_ip_bindings",
        "adapter",
        "TEXT NOT NULL DEFAULT ''",
    )?;
    ensure_column(
        connection,
        "device_ip_bindings",
        "virtual",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    ensure_column(
        connection,
        "device_ip_bindings",
        "merged_from",
        "TEXT NOT NULL DEFAULT ''",
    )?;
    let backfilled: Option<String> = connection
        .query_row(
            "SELECT value FROM meta WHERE key='linkage_backfill_version'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if backfilled.as_deref() != Some("1") {
        backfill_legacy(connection)?;
        connection.execute(
            "INSERT INTO meta(key,value) VALUES('linkage_backfill_version','1')
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [],
        )?;
    }
    reconcile(connection)?;
    Ok(())
}

/// 把旧的 `component_asset_links`、`client_assets` 与 `clients.asset_code_override`
/// 迁移为 `source=manual` 的已确认关联；旧字段保留为只读投影。
fn backfill_legacy(db: &Connection) -> Result<(), ApiError> {
    let now = now_rfc3339();
    let components: Vec<(String, String, String, String, Option<String>, String)> = db
        .prepare(
            "SELECT client_id, part_kind, serial, asset_id, asset_code, confirmed_at
             FROM component_asset_links",
        )?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (client_id, part_kind, serial, asset_id, asset_code, confirmed_at) in components {
        let scope = if part_kind == "computer" {
            "host"
        } else {
            "component"
        };
        let serial_norm = canonical_asset_serial(&serial);
        upsert_manual_link_row(
            db,
            &client_id,
            scope,
            &part_kind,
            &serial_norm,
            &asset_id,
            asset_code.as_deref(),
            &json!({"migrated_from": "component_asset_links"}),
            &confirmed_at,
            &now,
        )?;
    }

    let cached: Vec<(String, String, Option<String>, String)> = db
        .prepare(
            "SELECT a.client_id, t.epandian_id, t.asset_code, a.synced_at
             FROM client_assets a JOIN it_assets t ON t.asset_code = a.asset_code
             WHERE a.match_state = 'matched' AND a.asset_code IS NOT NULL AND a.asset_code <> ''",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (client_id, epandian_id, asset_code, synced_at) in cached {
        if has_active_host_link(db, &client_id)? {
            continue;
        }
        let serial = snapshot_serial(
            db.query_row(
                "SELECT payload_json FROM snapshots WHERE client_id=?1 ORDER BY id DESC LIMIT 1",
                params![client_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .as_deref(),
        );
        let serial_norm =
            host_serial_key(db, &client_id, serial.as_deref(), asset_code.as_deref())?;
        let key = (
            client_id.clone(),
            "host".to_string(),
            "computer".to_string(),
            serial_norm,
        );
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM device_asset_links WHERE client_id=?1 AND scope=?2 AND part_kind=?3 AND serial_norm=?4)",
            params![key.0, key.1, key.2, key.3],
            |row| row.get(0),
        )?;
        if exists {
            continue;
        }
        upsert_manual_link_row(
            db,
            &client_id,
            "host",
            "computer",
            &key.3,
            &epandian_id,
            asset_code.as_deref(),
            &json!({"migrated_from": "client_assets"}),
            &synced_at,
            &now,
        )?;
    }

    let overrides: Vec<(String, String, Option<String>)> = db
        .prepare(
            "SELECT c.client_id, c.asset_code_override,
                    (SELECT payload_json FROM snapshots s WHERE s.client_id=c.client_id ORDER BY s.id DESC LIMIT 1)
             FROM clients c
             WHERE c.deleted_at IS NULL AND c.asset_code_override <> ''",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    for (client_id, asset_code, payload_json) in overrides {
        if has_active_host_link(db, &client_id)? {
            continue;
        }
        let asset: Option<(String, Option<String>)> = db
            .query_row(
                "SELECT epandian_id, asset_code FROM it_assets WHERE asset_code=?1
                 ORDER BY CASE sync_presence WHEN 'present' THEN 0 ELSE 1 END, epandian_id LIMIT 1",
                params![asset_code],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((epandian_id, matched_code)) = asset else {
            continue;
        };
        let serial = snapshot_serial(payload_json.as_deref());
        let serial_norm =
            host_serial_key(db, &client_id, serial.as_deref(), matched_code.as_deref())?;
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM device_asset_links WHERE client_id=?1 AND scope='host' AND part_kind='computer' AND serial_norm=?2)",
            params![client_id, serial_norm],
            |row| row.get(0),
        )?;
        if exists {
            continue;
        }
        upsert_manual_link_row(
            db,
            &client_id,
            "host",
            "computer",
            &serial_norm,
            &epandian_id,
            matched_code.as_deref(),
            &json!({"migrated_from": "clients.asset_code_override"}),
            &now,
            &now,
        )?;
    }
    Ok(())
}

fn has_active_host_link(db: &Connection, client_id: &str) -> Result<bool, ApiError> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM device_asset_links WHERE client_id=?1 AND scope='host' AND state IN ('suggested','confirmed','stale'))",
        params![client_id],
        |row| row.get(0),
    )?)
}

/// 主机关联键：优先使用设备当前硬件序列号，其次资产序列号，最后退化为资产编码。
fn host_serial_key(
    db: &Connection,
    client_id: &str,
    serial: Option<&str>,
    asset_code: Option<&str>,
) -> Result<String, ApiError> {
    if let Some(value) = serial.and_then(useful_serial) {
        return Ok(value);
    }
    if let Some(payload) = db
        .query_row(
            "SELECT payload_json FROM snapshots WHERE client_id=?1 ORDER BY id DESC LIMIT 1",
            params![client_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        && let Some(value) = snapshot_serial(Some(&payload)).and_then(|raw| useful_serial(&raw))
    {
        return Ok(value);
    }
    Ok(format!(
        "CODE{}",
        canonical_asset_serial(asset_code.unwrap_or_default())
    ))
}

#[allow(clippy::too_many_arguments)]
fn upsert_manual_link_row(
    db: &Connection,
    client_id: &str,
    scope: &str,
    part_kind: &str,
    serial_norm: &str,
    epandian_id: &str,
    asset_code: Option<&str>,
    evidence: &Value,
    confirmed_at: &str,
    now: &str,
) -> Result<(), ApiError> {
    let evidence_json = serde_json::to_string(evidence).map_err(ApiError::internal)?;
    db.execute(
        "INSERT INTO device_asset_links
            (client_id, scope, part_kind, serial_norm, epandian_id, asset_code, source,
             confidence, state, evidence_json, confirmed_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'manual', 100, 'confirmed', ?7, ?8, ?9)
         ON CONFLICT(client_id, scope, part_kind, serial_norm) DO UPDATE SET
            epandian_id = excluded.epandian_id,
            asset_code = excluded.asset_code,
            source = 'manual',
            confidence = 100,
            state = 'confirmed',
            evidence_json = excluded.evidence_json,
            confirmed_at = excluded.confirmed_at,
            updated_at = excluded.updated_at,
            merged_from = ''",
        params![
            client_id,
            scope,
            part_kind,
            serial_norm,
            epandian_id,
            asset_code,
            evidence_json,
            confirmed_at,
            now
        ],
    )?;
    Ok(())
}

/* ---------------- 观测写入 ---------------- */

fn network_for_address(db: &Connection, address: &str) -> Result<Option<i64>, ApiError> {
    Ok(db
        .query_row(
            "SELECT network_id FROM ipam_addresses WHERE address=?1 ORDER BY id LIMIT 1",
            params![address],
            |row| row.get(0),
        )
        .optional()?)
}

/// 虚拟网卡名称关键字：命中时视为虚拟/隧道/回环类接口，不参与 IP 冲突判定。
const VIRTUAL_INTERFACE_KEYWORDS: &[&str] = &[
    "vethernet",
    "vswitch",
    "hyper-v",
    "virtualbox",
    "host-only",
    "vmware",
    "vmnet",
    "loopback",
    "bluetooth",
    "蓝牙",
    "wsl",
    "docker",
    "veth",
    "virbr",
    "tap-windows",
    "wintun",
    "wireguard",
    "openvpn",
    "anyconnect",
    "globalprotect",
    "zerotier",
    "tailscale",
    "clash",
    "mihomo",
    "sing-box",
    "nordlynx",
    "radmin",
    "hamachi",
    "isatap",
    "teredo",
    "6to4",
    "ip-https",
    "wan miniport",
    "kernel debug",
    "parallels",
    "qemu",
    "xen",
    "npcap",
    "virtual",
    "虚拟",
    "vpn",
    "tunnel",
    "pseudo",
];

/// 虚拟化/隧道常用的 MAC 前缀（VirtualBox、VMware、Hyper-V、Xen、QEMU、Docker、TAP）。
const VIRTUAL_MAC_PREFIXES: &[&str] = &[
    "0a:00:27", "08:00:27", "00:50:56", "00:0c:29", "00:05:69", "00:1c:14", "00:15:5d", "00:16:3e",
    "52:54:00", "02:42:", "00:ff",
];

/// 判定网卡是否为虚拟/隧道类接口：名称关键字优先，其次看 MAC 厂商前缀。
/// 外接 USB 网卡使用真实厂商 MAC 与普通接口名，不会被误判。
pub fn is_virtual_interface(name: &str, mac: &str) -> bool {
    let lowered = name.trim().to_lowercase();
    if !lowered.is_empty()
        && VIRTUAL_INTERFACE_KEYWORDS
            .iter()
            .any(|keyword| lowered.contains(keyword))
    {
        return true;
    }
    let normalized = mac.trim().to_lowercase().replace('-', ":");
    VIRTUAL_MAC_PREFIXES
        .iter()
        .any(|prefix| normalized.starts_with(prefix))
}

#[derive(Clone, Default)]
struct AddressProbe {
    mac: String,
    adapter: String,
    virtual_nic: bool,
}

fn make_probe(adapter: &str, mac: &str) -> AddressProbe {
    AddressProbe {
        mac: mac.trim().to_lowercase(),
        adapter: adapter.trim().to_string(),
        virtual_nic: is_virtual_interface(adapter, mac),
    }
}

fn upsert_agent_binding(
    db: &Connection,
    client_id: &str,
    address: &str,
    probe: &AddressProbe,
    observed_at: &str,
) -> Result<(), ApiError> {
    let network_id = network_for_address(db, address)?;
    db.execute(
        "INSERT INTO device_ip_bindings
            (client_id, address, network_id, mac, adapter, virtual, source, confidence, state,
             first_seen, last_seen)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'agent', 100, 'active', ?7, ?7)
         ON CONFLICT(client_id, address) DO UPDATE SET
            network_id = COALESCE(excluded.network_id, device_ip_bindings.network_id),
            mac = CASE WHEN excluded.mac <> '' THEN excluded.mac ELSE device_ip_bindings.mac END,
            adapter = CASE WHEN excluded.adapter <> '' THEN excluded.adapter
                           WHEN excluded.mac <> '' AND excluded.mac <> device_ip_bindings.mac THEN ''
                           ELSE device_ip_bindings.adapter END,
            virtual = excluded.virtual,
            source = CASE WHEN device_ip_bindings.source = 'manual' THEN 'manual' ELSE 'agent' END,
            confidence = MAX(device_ip_bindings.confidence, excluded.confidence),
            state = CASE WHEN device_ip_bindings.state = 'released' THEN 'released' ELSE 'active' END,
            last_seen = CASE
                WHEN julianday(excluded.last_seen) >= julianday(device_ip_bindings.last_seen)
                THEN excluded.last_seen ELSE device_ip_bindings.last_seen END",
        params![
            client_id,
            address,
            network_id,
            probe.mac,
            probe.adapter,
            i64::from(probe.virtual_nic),
            observed_at
        ],
    )?;
    Ok(())
}

/// 同一地址在 TTL 内被多台设备同时观测时记录 IP 冲突异常。
/// 虚拟网卡（Hyper-V/WSL、VMware、VirtualBox、VPN 隧道等）各自使用隔离地址段，
/// 同一地址在不同机器上重复出现属于正常现象，不参与冲突判定。
fn check_address_conflict(db: &Connection, client_id: &str, address: &str) -> Result<(), ApiError> {
    let current_virtual: Option<i64> = db
        .query_row(
            "SELECT virtual FROM device_ip_bindings WHERE client_id=?1 AND address=?2",
            params![client_id, address],
            |row| row.get(0),
        )
        .optional()?;
    if current_virtual.unwrap_or(0) != 0 {
        return Ok(());
    }
    let ttl = format!("-{IP_BINDING_TTL_DAYS} days");
    let others: Vec<String> = db
        .prepare(
            "SELECT client_id FROM device_ip_bindings
             WHERE address=?1 AND client_id<>?2 AND state='active' AND virtual=0
               AND julianday(last_seen) >= julianday('now', ?3)
             ORDER BY client_id",
        )?
        .query_map(params![address, client_id, ttl], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if others.is_empty() {
        return Ok(());
    }
    let mut clients = vec![client_id.to_string()];
    clients.extend(others);
    let detail = json!({"address": address, "clients": clients});
    let mut detected = HashSet::new();
    upsert_anomaly(
        db,
        &mut detected,
        "ip_conflict",
        "warning",
        "address",
        address,
        &detail,
        &now_rfc3339(),
    )?;
    Ok(())
}

fn record_observations(
    db: &Connection,
    client_id: &str,
    ips: &[String],
    macs: &[String],
    probes: &HashMap<String, AddressProbe>,
    observed_at: &str,
) -> Result<Vec<String>, ApiError> {
    let fallback = if macs.len() == 1 {
        Some(make_probe("", &macs[0]))
    } else {
        None
    };
    let mut addresses = Vec::new();
    let mut seen = HashSet::new();
    for raw in ips {
        let Ok(parsed) = raw.trim().parse::<IpAddr>() else {
            continue;
        };
        if parsed.is_loopback() {
            continue;
        }
        let address = parsed.to_string();
        if !seen.insert(address.clone()) {
            continue;
        }
        let mut probe = match (probes.get(&address), &fallback) {
            (Some(found), Some(extra)) => AddressProbe {
                mac: if found.mac.is_empty() {
                    extra.mac.clone()
                } else {
                    found.mac.clone()
                },
                adapter: found.adapter.clone(),
                virtual_nic: found.virtual_nic,
            },
            (Some(found), None) => found.clone(),
            (None, Some(extra)) => extra.clone(),
            (None, None) => AddressProbe::default(),
        };
        if !probe.mac.is_empty() && is_virtual_interface("", &probe.mac) {
            probe.virtual_nic = true;
        }
        upsert_agent_binding(db, client_id, &address, &probe, observed_at)?;
        addresses.push(address);
    }
    for address in &addresses {
        check_address_conflict(db, client_id, address)?;
    }
    Ok(addresses)
}

/// 快照或地址列表上报时写入绑定；没有网卡配对信息时，仅在只有一个 MAC 时回填。
pub fn record_address_observation(
    db: &Connection,
    client_id: &str,
    ips: &[String],
    macs: &[String],
    observed_at: &str,
) -> Result<(), ApiError> {
    if ips.is_empty() {
        return Ok(());
    }
    let probes = HashMap::new();
    record_observations(db, client_id, ips, macs, &probes, observed_at)?;
    Ok(())
}

/// 提取遥测中的地址、网卡名称与 MAC 对应关系；虚拟网卡标志随网卡一线写入绑定。
fn collect_telemetry_addresses(
    payload: &furnace_protocol::TelemetryPayload,
) -> (Vec<String>, HashMap<String, AddressProbe>) {
    let mut probes: HashMap<String, AddressProbe> = HashMap::new();
    let mut addresses: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |address: String| {
        if seen.insert(address.clone()) {
            addresses.push(address);
        }
    };
    for network in &payload.network {
        let mac = network.mac_address.as_deref().unwrap_or("");
        let probe = make_probe(&network.name, mac);
        for ip in &network.ip_addresses {
            if let Ok(parsed) = ip.trim().parse::<IpAddr>()
                && !parsed.is_loopback()
            {
                let address = parsed.to_string();
                probes.insert(address.clone(), probe.clone());
                push(address);
            }
        }
    }
    for ip in &payload.ip_addresses {
        if let Ok(parsed) = ip.trim().parse::<IpAddr>()
            && !parsed.is_loopback()
        {
            push(parsed.to_string());
        }
    }
    (addresses, probes)
}

/// 快照硬件网卡（物理网卡）提供地址与网卡名对应关系，作为遥测缺失时的补充。
fn snapshot_probes(snapshot_json: Option<&str>) -> HashMap<String, AddressProbe> {
    let Some(value) = snapshot_json.and_then(|text| serde_json::from_str::<Value>(text).ok())
    else {
        return HashMap::new();
    };
    let mut probes = HashMap::new();
    let Some(adapters) = value.pointer("/hardware/network").and_then(Value::as_array) else {
        return probes;
    };
    for adapter in adapters {
        let name = adapter.get("name").and_then(Value::as_str).unwrap_or("");
        let mac = adapter
            .get("mac_address")
            .and_then(Value::as_str)
            .unwrap_or("");
        let probe = make_probe(name, mac);
        let Some(ips) = adapter.get("ip_addresses").and_then(Value::as_array) else {
            continue;
        };
        for ip in ips {
            if let Some(parsed) = ip
                .as_str()
                .and_then(|raw| raw.trim().parse::<IpAddr>().ok())
                .filter(|parsed| !parsed.is_loopback())
            {
                probes.insert(parsed.to_string(), probe.clone());
            }
        }
    }
    probes
}

/// 遥测上报时按网卡配对 MAC 与网卡名后写入绑定；`payload.network` 提供 IP、MAC 与接口名。
pub fn record_telemetry_observations(
    db: &Connection,
    client_id: &str,
    payload: &furnace_protocol::TelemetryPayload,
    observed_at: &str,
) -> Result<(), ApiError> {
    let (addresses, probes) = collect_telemetry_addresses(payload);
    if addresses.is_empty() {
        return Ok(());
    }
    record_observations(
        db,
        client_id,
        &addresses,
        &payload.mac_addresses,
        &probes,
        observed_at,
    )?;
    Ok(())
}

/* ---------------- 汇总对账 ---------------- */

struct AssetLite {
    epandian_id: String,
    asset_code: Option<String>,
    asset_name: Option<String>,
    serial_no: Option<String>,
    present: bool,
}

struct DeviceInfo {
    client_id: String,
    last_seen: String,
    computer_serial: Option<String>,
    serial_norm: String,
    ips: Vec<String>,
    macs: Vec<String>,
    snapshot_json: Option<String>,
    telemetry_json: Option<String>,
    telemetry_at: Option<String>,
    user_name: Option<String>,
}

struct LinkRow {
    id: i64,
    scope: String,
    serial_norm: String,
    epandian_id: String,
    source: String,
    state: String,
}

/// 统一对账：资产/设备关联、IP 绑定过期与冲突、联动异常检测与恢复。
pub fn reconcile(db: &Connection) -> Result<Value, ApiError> {
    let now = now_rfc3339();

    // 已删除（含历史软删除/合并源）设备不再保留活跃关联与绑定，避免幽灵数据持续刷新。
    // 合并时迁移到存活设备的手工关联已归属于目标设备，不受影响。
    db.execute(
        "UPDATE device_asset_links SET state='released', updated_at=?1
         WHERE state <> 'released'
           AND client_id IN (SELECT client_id FROM clients WHERE deleted_at IS NOT NULL)",
        params![now],
    )?;
    db.execute(
        "UPDATE device_ip_bindings SET state='released'
         WHERE state <> 'released'
           AND client_id IN (SELECT client_id FROM clients WHERE deleted_at IS NOT NULL)",
        [],
    )?;

    // 1. 资产存在状态投影到关联表：缺失标 stale，恢复后回到原状态。
    db.execute(
        "UPDATE device_asset_links SET state='stale', updated_at=?1
         WHERE state IN ('suggested','confirmed')
           AND NOT EXISTS (
               SELECT 1 FROM it_assets a
               WHERE a.epandian_id=device_asset_links.epandian_id AND a.sync_presence='present'
           )",
        params![now],
    )?;
    db.execute(
        "UPDATE device_asset_links
         SET state=CASE WHEN source='manual' THEN 'confirmed' ELSE 'suggested' END, updated_at=?1
         WHERE state='stale'
           AND EXISTS (
               SELECT 1 FROM it_assets a
               WHERE a.epandian_id=device_asset_links.epandian_id AND a.sync_presence='present'
           )",
        params![now],
    )?;
    db.execute(
        "UPDATE device_asset_links
         SET asset_code=COALESCE(
             (SELECT asset_code FROM it_assets a WHERE a.epandian_id=device_asset_links.epandian_id),
             asset_code)
         WHERE asset_code IS NULL OR asset_code <> COALESCE(
             (SELECT asset_code FROM it_assets a WHERE a.epandian_id=device_asset_links.epandian_id),
             asset_code)",
        [],
    )?;

    // 2. 载入资产目录与设备快照序列号。
    let asset_rows: Vec<AssetLite> = db
        .prepare(
            "SELECT epandian_id, asset_code, asset_name, serial_no, sync_presence
             FROM it_assets",
        )?
        .query_map([], |row| {
            let presence: String = row.get(4)?;
            Ok(AssetLite {
                epandian_id: row.get(0)?,
                asset_code: row.get(1)?,
                asset_name: row.get(2)?,
                serial_no: row.get(3)?,
                present: presence == "present",
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut asset_by_id: HashMap<String, AssetLite> = HashMap::new();
    let mut assets_by_serial: HashMap<String, Vec<String>> = HashMap::new();
    for asset in asset_rows {
        if asset.present
            && let Some(norm) = asset.serial_no.as_deref().and_then(useful_serial)
        {
            assets_by_serial
                .entry(norm)
                .or_default()
                .push(asset.epandian_id.clone());
        }
        asset_by_id.insert(asset.epandian_id.clone(), asset);
    }

    let devices: Vec<DeviceInfo> = db
        .prepare(
            "SELECT c.client_id,
                    c.last_seen,
                    (SELECT payload_json FROM snapshots s WHERE s.client_id=c.client_id ORDER BY s.id DESC LIMIT 1),
                    c.ip_addresses,
                    c.mac_addresses,
                    (SELECT payload_json FROM telemetry_latest t WHERE t.client_id=c.client_id),
                    (SELECT received_at FROM telemetry_latest t WHERE t.client_id=c.client_id),
                    COALESCE(NULLIF(c.user_name_override,''), ca.user_name)
             FROM clients c
             LEFT JOIN client_assets ca ON ca.client_id=c.client_id
             WHERE c.deleted_at IS NULL",
        )?
        .query_map([], |row| {
            let snapshot_json: Option<String> = row.get(2)?;
            let computer_serial = snapshot_serial(snapshot_json.as_deref());
            let serial_norm = computer_serial
                .as_deref()
                .and_then(useful_serial)
                .unwrap_or_default();
            Ok(DeviceInfo {
                client_id: row.get(0)?,
                last_seen: row.get(1)?,
                computer_serial,
                serial_norm,
                ips: parse_json_strings(row.get::<_, Option<String>>(3)?.as_deref()),
                macs: parse_json_strings(row.get::<_, Option<String>>(4)?.as_deref()),
                snapshot_json,
                telemetry_json: row.get(5)?,
                telemetry_at: row.get(6)?,
                user_name: row.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let device_by_id: HashMap<&str, &DeviceInfo> = devices
        .iter()
        .map(|device| (device.client_id.as_str(), device))
        .collect();
    let mut serial_counts: HashMap<&str, usize> = HashMap::new();
    for device in &devices {
        if !device.serial_norm.is_empty() {
            *serial_counts
                .entry(device.serial_norm.as_str())
                .or_default() += 1;
        }
    }

    // 3. 主机资产建议：唯一精确序列号匹配生成 suggested，人工确认优先。
    for device in &devices {
        let target = if !device.serial_norm.is_empty()
            && serial_counts
                .get(device.serial_norm.as_str())
                .copied()
                .unwrap_or(0)
                == 1
        {
            assets_by_serial
                .get(&device.serial_norm)
                .filter(|ids| ids.len() == 1)
                .map(|ids| ids[0].clone())
        } else {
            None
        };
        let links: Vec<LinkRow> = db
            .prepare(
                "SELECT id, scope, serial_norm, epandian_id, source, state
                 FROM device_asset_links WHERE client_id=?1",
            )?
            .query_map(params![device.client_id], |row| {
                Ok(LinkRow {
                    id: row.get(0)?,
                    scope: row.get(1)?,
                    serial_norm: row.get(2)?,
                    epandian_id: row.get(3)?,
                    source: row.get(4)?,
                    state: row.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let manual_host = links.iter().any(|link| {
            link.scope == "host" && link.source == "manual" && link.state == "confirmed"
        });
        let mut linked_target = false;
        for link in links.iter().filter(|link| {
            link.scope == "host"
                && link.source == "auto"
                && matches!(link.state.as_str(), "suggested" | "confirmed")
        }) {
            if manual_host
                || target.as_deref() != Some(link.epandian_id.as_str())
                || link.serial_norm != device.serial_norm
            {
                db.execute(
                    "UPDATE device_asset_links SET state='released', updated_at=?1 WHERE id=?2",
                    params![now, link.id],
                )?;
            } else {
                linked_target = true;
            }
        }
        if manual_host {
            continue;
        }
        let Some(asset_id) = target else {
            continue;
        };
        let Some(asset) = asset_by_id.get(&asset_id) else {
            continue;
        };
        if linked_target {
            let evidence = serde_json::to_string(&json!({
                "matched": "computer_serial",
                "serial": device.computer_serial,
                "asset_serial": asset.serial_no,
                "asset_name": asset.asset_name,
            }))
            .map_err(ApiError::internal)?;
            db.execute(
                "UPDATE device_asset_links
                 SET asset_code=?1, confidence=100, state='suggested', evidence_json=?2, updated_at=?3
                 WHERE client_id=?4 AND scope='host' AND source='auto' AND state IN ('suggested','confirmed')",
                params![asset.asset_code, evidence, now, device.client_id],
            )?;
        } else {
            let manual_same_key: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM device_asset_links
                 WHERE client_id=?1 AND scope='host' AND part_kind='computer'
                   AND serial_norm=?2 AND source='manual')",
                params![device.client_id, device.serial_norm],
                |row| row.get(0),
            )?;
            if manual_same_key {
                continue;
            }
            let evidence = serde_json::to_string(&json!({
                "matched": "computer_serial",
                "serial": device.computer_serial,
                "asset_serial": asset.serial_no,
                "asset_name": asset.asset_name,
            }))
            .map_err(ApiError::internal)?;
            db.execute(
                "INSERT INTO device_asset_links
                    (client_id, scope, part_kind, serial_norm, epandian_id, asset_code, source,
                     confidence, state, evidence_json, confirmed_at, updated_at)
                 VALUES (?1, 'host', 'computer', ?2, ?3, ?4, 'auto', 100, 'suggested', ?5, NULL, ?6)
                 ON CONFLICT(client_id, scope, part_kind, serial_norm) DO UPDATE SET
                    epandian_id = excluded.epandian_id,
                    asset_code = excluded.asset_code,
                    source = 'auto',
                    confidence = 100,
                    state = 'suggested',
                    evidence_json = excluded.evidence_json,
                    updated_at = excluded.updated_at",
                params![
                    device.client_id,
                    device.serial_norm,
                    asset.epandian_id,
                    asset.asset_code,
                    evidence,
                    now
                ],
            )?;
        }
    }

    // 4. 设备地址观测写入绑定并刷新过期状态。
    for device in &devices {
        let mut probes = snapshot_probes(device.snapshot_json.as_deref());
        if let Some(payload) = device
            .telemetry_json
            .as_deref()
            .and_then(|text| serde_json::from_str::<furnace_protocol::TelemetryPayload>(text).ok())
        {
            let (_, telemetry_probes) = collect_telemetry_addresses(&payload);
            probes.extend(telemetry_probes);
        }
        let observed_at = device
            .telemetry_at
            .as_deref()
            .unwrap_or(device.last_seen.as_str());
        let _ = record_observations(
            db,
            &device.client_id,
            &device.ips,
            &device.macs,
            &probes,
            observed_at,
        )?;
    }
    let ttl = format!("-{IP_BINDING_TTL_DAYS} days");
    db.execute(
        "UPDATE device_ip_bindings SET state='stale'
         WHERE state='active' AND source <> 'manual'
           AND julianday(last_seen) < julianday('now', ?1)",
        params![ttl],
    )?;

    // 5. 联动异常检测。
    let mut detected: HashSet<(String, String, String)> = HashSet::new();

    // 4.1 同一物理 MAC 的跨设备接管：外接网卡（USB/Type-C）换插到另一台机器后，
    // DHCP 常把同一地址继续分给这块网卡。一个 MAC 同一时刻只属于最近观测它的设备：
    // 旧持有者的绑定置为 stale，不再参与 5.1 的 IP 冲突；若多台设备在短时间内都
    // 观测到该 MAC（疑似克隆镜像或快速换插），额外记录 shared_mac 供人工核对。
    let mac_rows: Vec<(String, String, String, f64, Option<String>)> = db
        .prepare(
            "SELECT mac, client_id, MAX(last_seen), MAX(julianday(last_seen)),
                    (SELECT GROUP_CONCAT(DISTINCT b2.address) FROM device_ip_bindings b2
                     WHERE b2.mac=device_ip_bindings.mac AND b2.client_id=device_ip_bindings.client_id
                       AND b2.state='active' AND b2.virtual=0)
             FROM device_ip_bindings
             WHERE state='active' AND virtual=0 AND mac<>''
             GROUP BY mac, client_id
             ORDER BY mac, MAX(julianday(last_seen)) DESC, client_id",
        )?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut mac_groups: Vec<(&str, Vec<&(String, String, String, f64, Option<String>)>)> =
        Vec::new();
    for row in &mac_rows {
        match mac_groups.last_mut() {
            Some((mac, rows)) if *mac == row.0.as_str() => rows.push(row),
            _ => mac_groups.push((row.0.as_str(), vec![row])),
        }
    }
    let mac_window_days = MAC_CONFLICT_WINDOW_HOURS / 24.0;
    for (mac, group) in mac_groups {
        if group.len() < 2 {
            continue;
        }
        let newest = group[0].3;
        let mut overlapping: Vec<&(String, String, String, f64, Option<String>)> = Vec::new();
        for row in &group {
            if newest - row.3 <= mac_window_days {
                overlapping.push(row);
            } else {
                db.execute(
                    "UPDATE device_ip_bindings SET state='stale'
                     WHERE mac=?1 AND client_id=?2 AND state='active' AND virtual=0",
                    params![mac, row.1],
                )?;
            }
        }
        if overlapping.len() >= 2 {
            let clients: Vec<&str> = overlapping.iter().map(|row| row.1.as_str()).collect();
            let addresses: Vec<String> =
                overlapping.iter().filter_map(|row| row.4.clone()).collect();
            let detail = json!({
                "mac": mac,
                "clients": clients,
                "addresses": addresses,
                "newest_seen": group[0].2,
                "window_hours": MAC_CONFLICT_WINDOW_HOURS,
            });
            upsert_anomaly(
                db,
                &mut detected,
                "shared_mac",
                "warning",
                "mac",
                mac,
                &detail,
                &now,
            )?;
        }
    }

    // 5.1 IP 冲突：活跃绑定中同一地址被多台设备观测（排除虚拟/隧道网卡）。
    let binding_rows: Vec<(String, String)> = db
        .prepare(
            "SELECT address, client_id FROM device_ip_bindings
             WHERE state='active' AND virtual=0 ORDER BY address, client_id",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut grouped: Vec<(String, Vec<String>)> = Vec::new();
    for (address, client_id) in binding_rows {
        match grouped.last_mut() {
            Some((current, clients)) if current == &address => clients.push(client_id),
            _ => grouped.push((address, vec![client_id])),
        }
    }
    for (address, clients) in grouped {
        if clients.len() > 1 {
            upsert_anomaly(
                db,
                &mut detected,
                "ip_conflict",
                "warning",
                "address",
                &address,
                &json!({"address": address, "clients": clients}),
                &now,
            )?;
        }
    }

    // 5.2 资产缺失但设备近期在线。
    let missing_online: Vec<(
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
    )> = db
        .prepare(
            "SELECT l.epandian_id, l.client_id,
                    COALESCE(NULLIF(c.note,''), NULLIF(c.hostname,''), c.client_id),
                    c.last_seen, a.asset_code, a.asset_name
             FROM device_asset_links l
             JOIN clients c ON c.client_id=l.client_id AND c.deleted_at IS NULL
             JOIN it_assets a ON a.epandian_id=l.epandian_id
             WHERE l.state='stale' AND a.sync_presence='missing'
               AND julianday(c.last_seen) >= julianday('now', ?1)",
        )?
        .query_map(params![format!("-{RECENT_ONLINE_DAYS} days")], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (epandian_id, client_id, device_name, last_seen, asset_code, asset_name) in missing_online {
        upsert_anomaly(
            db,
            &mut detected,
            "asset_missing_online",
            "warning",
            "asset",
            &epandian_id,
            &json!({
                "client_id": client_id,
                "device_name": device_name,
                "last_seen": last_seen,
                "asset_code": asset_code,
                "asset_name": asset_name,
            }),
            &now,
        )?;
    }

    // 5.3 序列号与使用人不一致。
    let host_links: Vec<(
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
    )> = db
        .prepare(
            "SELECT l.client_id, l.epandian_id, l.serial_norm, a.serial_no, a.user_name,
                    COALESCE(a.asset_code, '')
             FROM device_asset_links l
             JOIN clients c ON c.client_id=l.client_id AND c.deleted_at IS NULL
             JOIN it_assets a ON a.epandian_id=l.epandian_id
             WHERE l.scope='host' AND l.state IN ('suggested','confirmed')",
        )?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (client_id, epandian_id, serial_norm, asset_serial, asset_user, asset_code) in host_links {
        let Some(device) = device_by_id.get(client_id.as_str()) else {
            continue;
        };
        let asset_serial_norm = asset_serial
            .as_deref()
            .and_then(useful_serial)
            .unwrap_or_default();
        let device_serial_norm = device.serial_norm.clone();
        if !device_serial_norm.is_empty()
            && (device_serial_norm != serial_norm
                || (!asset_serial_norm.is_empty() && asset_serial_norm != device_serial_norm))
        {
            upsert_anomaly(
                db,
                &mut detected,
                "serial_mismatch",
                "warning",
                "device",
                &client_id,
                &json!({
                    "epandian_id": epandian_id,
                    "asset_code": asset_code,
                    "linked_serial": serial_norm,
                    "device_serial": device_serial_norm,
                    "asset_serial": asset_serial_norm,
                }),
                &now,
            )?;
        }
        let asset_user = asset_user.unwrap_or_default();
        let device_user = device.user_name.clone().unwrap_or_default();
        if !asset_user.trim().is_empty()
            && !device_user.trim().is_empty()
            && asset_user.trim().to_lowercase() != device_user.trim().to_lowercase()
        {
            upsert_anomaly(
                db,
                &mut detected,
                "asset_user_mismatch",
                "info",
                "device",
                &client_id,
                &json!({
                    "epandian_id": epandian_id,
                    "asset_code": asset_code,
                    "asset_user": asset_user,
                    "device_user": device_user,
                }),
                &now,
            )?;
        }
    }

    // 6. 未再被检出的异常自动恢复。
    let open_rows: Vec<(i64, String, String, String)> = db
        .prepare(
            "SELECT id, kind, subject_type, subject_id FROM linkage_anomalies WHERE status='open'",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, kind, subject_type, subject_id) in open_rows {
        if !detected.contains(&(kind, subject_type, subject_id)) {
            db.execute(
                "UPDATE linkage_anomalies SET status='resolved', resolved_at=?1
                 WHERE id=?2 AND status='open'",
                params![now, id],
            )?;
        }
    }

    let active_links: i64 = db.query_row(
        "SELECT count(*) FROM device_asset_links WHERE state IN ('suggested','confirmed')",
        [],
        |row| row.get(0),
    )?;
    let active_bindings: i64 = db.query_row(
        "SELECT count(*) FROM device_ip_bindings WHERE state='active'",
        [],
        |row| row.get(0),
    )?;
    let open_anomalies: i64 = db.query_row(
        "SELECT count(*) FROM linkage_anomalies WHERE status='open'",
        [],
        |row| row.get(0),
    )?;
    Ok(json!({
        "generated_at": now,
        "links": active_links,
        "bindings": active_bindings,
        "anomalies": open_anomalies,
    }))
}

#[allow(clippy::too_many_arguments)]
fn upsert_anomaly(
    db: &Connection,
    detected: &mut HashSet<(String, String, String)>,
    kind: &str,
    severity: &str,
    subject_type: &str,
    subject_id: &str,
    detail: &Value,
    now: &str,
) -> Result<(), ApiError> {
    detected.insert((
        kind.to_string(),
        subject_type.to_string(),
        subject_id.to_string(),
    ));
    let detail_json = serde_json::to_string(detail).map_err(ApiError::internal)?;
    db.execute(
        "INSERT INTO linkage_anomalies
            (kind, severity, subject_type, subject_id, detail_json, status, first_seen, last_seen)
         VALUES (?1, ?2, ?3, ?4, ?5, 'open', ?6, ?6)
         ON CONFLICT(kind, subject_type, subject_id) DO UPDATE SET
            severity = excluded.severity,
            detail_json = excluded.detail_json,
            last_seen = excluded.last_seen,
            status = CASE WHEN linkage_anomalies.status='ignored' THEN 'ignored' ELSE 'open' END,
            first_seen = CASE WHEN linkage_anomalies.status='resolved' THEN excluded.first_seen
                              ELSE linkage_anomalies.first_seen END,
            resolved_at = CASE WHEN linkage_anomalies.status='ignored'
                               THEN linkage_anomalies.resolved_at ELSE NULL END",
        params![kind, severity, subject_type, subject_id, detail_json, now],
    )?;
    Ok(())
}

/* ---------------- 关联摘要查询 ---------------- */

/// 资产列表关联摘要：主关联设备、在线状态与当前 IP。
pub fn asset_links_for(
    db: &Connection,
    epandian_ids: &[String],
) -> Result<HashMap<String, Value>, ApiError> {
    let mut result = HashMap::new();
    for id in epandian_ids {
        let row: Option<(String, String, String, i64, String, Option<String>)> = db
            .query_row(
                "SELECT l.client_id, l.state, l.source, l.confidence,
                        COALESCE(NULLIF(c.note,''), NULLIF(c.hostname,''), c.client_id), c.last_seen
                 FROM device_asset_links l
                 JOIN clients c ON c.client_id=l.client_id AND c.deleted_at IS NULL
                 WHERE l.epandian_id=?1 AND l.state <> 'released'
                 ORDER BY CASE l.state WHEN 'confirmed' THEN 0 WHEN 'suggested' THEN 1
                                       WHEN 'stale' THEN 2 ELSE 3 END,
                          l.updated_at DESC
                 LIMIT 1",
                params![id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((client_id, state, source, confidence, device_name, last_seen)) = row else {
            continue;
        };
        let last_seen = last_seen.unwrap_or_default();
        let ip: Option<String> = db
            .query_row(
                "SELECT address FROM device_ip_bindings
                 WHERE client_id=?1 AND state='active'
                 ORDER BY CASE
                              WHEN address LIKE 'fe80:%' THEN 3
                              WHEN address LIKE '%:%' THEN 2
                              ELSE 1
                          END,
                          last_seen DESC
                 LIMIT 1",
                params![client_id],
                |row| row.get(0),
            )
            .optional()?;
        result.insert(
            id.clone(),
            json!({
                "client_id": client_id,
                "device_name": device_name,
                "online": online(&last_seen),
                "state": state,
                "source": source,
                "confidence": confidence,
                "ip": ip,
            }),
        );
    }
    Ok(result)
}

/// IPAM 地址列表关联信息：设备、在线状态、主机资产与使用人、证据来源与时间。
pub fn address_links(
    db: &Connection,
    addresses: &[String],
) -> Result<HashMap<String, Value>, ApiError> {
    let mut result = HashMap::new();
    for address in addresses {
        let binding: Option<(String, String, String, i64, String, String, String, String, i64)> = db
            .query_row(
                "SELECT b.client_id, b.mac, b.source, b.confidence, b.state, b.first_seen, b.last_seen,
                        b.adapter, b.virtual
                 FROM device_ip_bindings b
                 WHERE b.address=?1 AND b.state <> 'released'
                 ORDER BY CASE b.state WHEN 'active' THEN 0 ELSE 1 END,
                          b.last_seen DESC
                 LIMIT 1",
                params![address],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            client_id,
            mac,
            source,
            confidence,
            state,
            first_seen,
            last_seen,
            adapter,
            virtual_nic,
        )) = binding
        else {
            continue;
        };
        let device: Option<(String, String)> = db
            .query_row(
                "SELECT COALESCE(NULLIF(c.note,''), NULLIF(c.hostname,''), c.client_id), c.last_seen
                 FROM clients c WHERE c.client_id=?1 AND c.deleted_at IS NULL",
                params![client_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((device_name, device_last_seen)) = device else {
            continue;
        };
        let asset: Option<(String, Option<String>, Option<String>, Option<String>)> = db
            .query_row(
                "SELECT l.epandian_id, l.asset_code, a.asset_name, a.user_name
                 FROM device_asset_links l
                 LEFT JOIN it_assets a ON a.epandian_id=l.epandian_id
                 WHERE l.client_id=?1 AND l.scope='host' AND l.state IN ('confirmed','suggested','stale')
                 ORDER BY CASE l.state WHEN 'confirmed' THEN 0 WHEN 'suggested' THEN 1 ELSE 2 END,
                          l.updated_at DESC
                 LIMIT 1",
                params![client_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let (epandian_id, asset_code, asset_name, asset_user) = match asset {
            Some((id, code, name, user)) => (Some(id), code, name, user),
            None => (None, None, None, None),
        };
        result.insert(
            address.clone(),
            json!({
                "client_id": client_id,
                "device_name": device_name,
                "online": online(&device_last_seen),
                "mac": mac,
                "adapter": adapter,
                "virtual": virtual_nic != 0,
                "source": source,
                "confidence": confidence,
                "state": state,
                "first_seen": first_seen,
                "last_seen": last_seen,
                "asset_epandian_id": epandian_id,
                "asset_code": asset_code,
                "asset_name": asset_name,
                "asset_user": asset_user,
            }),
        );
    }
    Ok(result)
}

fn device_bindings(db: &Connection, client_id: &str) -> Result<(Vec<Value>, Vec<Value>), ApiError> {
    let rows: Vec<(
        String,
        Option<i64>,
        String,
        String,
        String,
        i64,
        String,
        String,
        i64,
        String,
        String,
    )> = db
        .prepare(
            "SELECT b.address, b.network_id, COALESCE(n.cidr,''), b.mac, b.source, b.confidence,
                    b.state, b.adapter, b.virtual, b.first_seen, b.last_seen
             FROM device_ip_bindings b
             LEFT JOIN ipam_networks n ON n.id=b.network_id
             WHERE b.client_id=?1
             ORDER BY b.last_seen DESC",
        )?
        .query_map(params![client_id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut current = Vec::new();
    let mut history = Vec::new();
    for (
        address,
        network_id,
        network,
        mac,
        source,
        confidence,
        state,
        adapter,
        virtual_nic,
        first_seen,
        last_seen,
    ) in rows
    {
        let item = json!({
            "address": address,
            "network_id": network_id,
            "network": network,
            "mac": mac,
            "adapter": adapter,
            "virtual": virtual_nic != 0,
            "source": source,
            "confidence": confidence,
            "state": state,
            "first_seen": first_seen,
            "last_seen": last_seen,
        });
        if state == "active" {
            current.push(item);
        } else {
            history.push(item);
        }
    }
    Ok((current, history))
}

fn device_anomalies(db: &Connection, client_id: &str) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<(i64, String, String, String, String, String)> = db
        .prepare(
            "SELECT id, kind, severity, detail_json, first_seen, last_seen
             FROM linkage_anomalies
             WHERE status='open' AND (
                 (subject_type='device' AND subject_id=?1)
                 OR (subject_type='address' AND kind='ip_conflict'
                     AND EXISTS (
                         SELECT 1 FROM json_each(linkage_anomalies.detail_json, '$.clients')
                         WHERE json_each.value=?1
                     ))
             )
             ORDER BY CASE severity WHEN 'warning' THEN 0 ELSE 1 END, id DESC",
        )?
        .query_map(params![client_id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = Vec::new();
    for (id, kind, severity, detail_json, first_seen, last_seen) in rows {
        let mut detail = serde_json::from_str::<Value>(&detail_json).unwrap_or(Value::Null);
        if kind == "ip_conflict"
            && let Some(clients) = detail.get("clients").and_then(Value::as_array)
        {
            let mut names = Vec::new();
            for client in clients {
                let Some(value) = client.as_str() else {
                    continue;
                };
                let name: Option<String> = db
                    .query_row(
                        "SELECT COALESCE(NULLIF(note,''), NULLIF(hostname,''), client_id)
                         FROM clients WHERE client_id=?1",
                        params![value],
                        |row| row.get(0),
                    )
                    .optional()?;
                names.push(name.unwrap_or_else(|| value.to_string()));
            }
            if let Some(object) = detail.as_object_mut() {
                object.insert("client_names".into(), json!(names));
            }
        }
        result.push(json!({
            "id": id,
            "kind": kind,
            "severity": severity,
            "detail": detail,
            "first_seen": first_seen,
            "last_seen": last_seen,
        }));
    }
    Ok(result)
}

fn host_candidates(
    db: &Connection,
    client_id: &str,
    raw_serial: Option<&str>,
    exclude: &HashSet<String>,
) -> Result<Vec<Value>, ApiError> {
    let Some(raw) = raw_serial else {
        return Ok(Vec::new());
    };
    let Some(local) = useful_serial(raw) else {
        return Ok(Vec::new());
    };
    let assets: Vec<(
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = db
        .prepare(
            "SELECT epandian_id, asset_code, asset_name, serial_no, user_name
             FROM it_assets WHERE sync_presence='present'",
        )?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut candidates = Vec::new();
    for (epandian_id, asset_code, asset_name, serial_no, user_name) in assets {
        if exclude.contains(&epandian_id) {
            continue;
        }
        let Some(remote_raw) = serial_no.as_deref() else {
            continue;
        };
        let remote = canonical_asset_serial(remote_raw);
        if remote.len() < 8 {
            continue;
        }
        let longest = local.len().max(remote.len());
        if local.len().abs_diff(remote.len()) * 100 > longest * 15 {
            continue;
        }
        let score = serial_similarity(raw, remote_raw);
        if score >= 85 {
            candidates.push(json!({
                "epandian_id": epandian_id,
                "asset_code": asset_code,
                "asset_name": asset_name,
                "serial_no": serial_no,
                "user_name": user_name,
                "score": score,
                "reason": if remote == local { "序列号一致，待确认" } else { "序列号相似" },
                "client_id": client_id,
            }));
        }
    }
    candidates.sort_by_key(|item| std::cmp::Reverse(item["score"].as_i64().unwrap_or_default()));
    candidates.truncate(10);
    // 附带候选资产当前关联摘要，前端可提前拦截「已被其他设备人工确认」的 409 冲突。
    let ids: Vec<String> = candidates
        .iter()
        .filter_map(|item| item["epandian_id"].as_str().map(str::to_string))
        .collect();
    let links = asset_links_for(db, &ids)?;
    for item in &mut candidates {
        if let Some(id) = item["epandian_id"].as_str()
            && let Some(link) = links.get(id)
        {
            item["linkage"] = link.clone();
        }
    }
    Ok(candidates)
}

/// 设备 360 视图：主机资产、部件关联、候选资产、当前/历史 IP 与联动异常。
pub fn device_entity_value(db: &Connection, client_id: &str) -> Result<Value, ApiError> {
    let row: Option<(
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = db
        .query_row(
            "SELECT c.client_id,
                    COALESCE(NULLIF(c.note,''), NULLIF(c.hostname,''), c.client_id),
                    c.hostname,
                    c.client_kind,
                    c.last_seen,
                    c.ip_addresses,
                    c.mac_addresses,
                    COALESCE(NULLIF(c.asset_code_override,''), ca.asset_code),
                    COALESCE(NULLIF(c.user_name_override,''), ca.user_name)
             FROM clients c
             LEFT JOIN client_assets ca ON ca.client_id=c.client_id
             WHERE c.client_id=?1 AND c.deleted_at IS NULL",
            params![client_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                ))
            },
        )
        .optional()?;
    let Some((client_id, name, hostname, client_kind, last_seen, ips, macs, asset_code, user_name)) =
        row
    else {
        return Err(ApiError::not_found("设备"));
    };

    let links: Vec<(
        String,
        String,
        String,
        String,
        Option<String>,
        String,
        i64,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
    )> = db
        .prepare(
            "SELECT l.scope, l.part_kind, l.serial_norm, l.epandian_id, l.asset_code, l.source,
                    l.confidence, l.state, l.evidence_json, l.confirmed_at, l.updated_at,
                    a.asset_name, COALESCE(a.sync_presence, 'unknown')
             FROM device_asset_links l
             LEFT JOIN it_assets a ON a.epandian_id=l.epandian_id
             WHERE l.client_id=?1 AND l.state <> 'released'
             ORDER BY CASE l.scope WHEN 'host' THEN 0 ELSE 1 END, l.updated_at DESC",
        )?
        .query_map(params![client_id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
                row.get(11)?,
                row.get(12)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut host_assets = Vec::new();
    let mut components = Vec::new();
    let mut linked_ids: HashSet<String> = HashSet::new();
    for (
        scope,
        part_kind,
        serial_norm,
        epandian_id,
        asset_code,
        source,
        confidence,
        state,
        evidence_json,
        confirmed_at,
        updated_at,
        asset_name,
        sync_presence,
    ) in links
    {
        linked_ids.insert(epandian_id.clone());
        let item = json!({
            "scope": scope,
            "part_kind": part_kind,
            "serial_norm": serial_norm,
            "epandian_id": epandian_id,
            "asset_code": asset_code,
            "asset_name": asset_name,
            "source": source,
            "confidence": confidence,
            "state": state,
            "evidence": serde_json::from_str::<Value>(&evidence_json).unwrap_or(Value::Null),
            "confirmed_at": confirmed_at,
            "updated_at": updated_at,
            "sync_presence": sync_presence,
        });
        if scope == "host" {
            host_assets.push(item);
        } else {
            components.push(item);
        }
    }

    let snapshot_json: Option<String> = db
        .query_row(
            "SELECT payload_json FROM snapshots WHERE client_id=?1 ORDER BY id DESC LIMIT 1",
            params![client_id],
            |row| row.get(0),
        )
        .optional()?;
    let computer_serial = snapshot_serial(snapshot_json.as_deref());
    let candidates = host_candidates(db, &client_id, computer_serial.as_deref(), &linked_ids)?;
    let (current_ips, history_ips) = device_bindings(db, &client_id)?;
    let anomalies = device_anomalies(db, &client_id)?;
    let component_count = components.len();

    Ok(json!({
        "device": {
            "client_id": client_id,
            "name": name,
            "hostname": hostname,
            "client_kind": client_kind,
            "online": online(&last_seen),
            "last_seen": last_seen,
            "ip_addresses": parse_json_strings(ips.as_deref()),
            "mac_addresses": parse_json_strings(macs.as_deref()),
            "asset_code": asset_code,
            "user_name": user_name,
            "computer_serial": computer_serial,
        },
        "host_assets": host_assets,
        "component_count": component_count,
        "components": components,
        "candidate_assets": candidates,
        "current_ips": current_ips,
        "history_ips": history_ips,
        "anomalies": anomalies,
    }))
}

fn asset_anomalies(db: &Connection, epandian_id: &str) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<(i64, String, String, String, String, String)> = db
        .prepare(
            "SELECT id, kind, severity, detail_json, first_seen, last_seen
             FROM linkage_anomalies
             WHERE status='open' AND (
                 (subject_type='asset' AND subject_id=?1)
                 OR (subject_type='device' AND kind IN ('serial_mismatch','asset_user_mismatch')
                     AND json_extract(detail_json, '$.epandian_id')=?1)
             )
             ORDER BY id DESC",
        )?
        .query_map(params![epandian_id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .map(|(id, kind, severity, detail_json, first_seen, last_seen)| {
            json!({
                "id": id,
                "kind": kind,
                "severity": severity,
                "detail": serde_json::from_str::<Value>(&detail_json).unwrap_or(Value::Null),
                "first_seen": first_seen,
                "last_seen": last_seen,
            })
        })
        .collect())
}

/// 资产 360 关联：绑定设备（在线状态、当前 IP、使用人比对）与联动异常。
pub fn asset_relation(db: &Connection, epandian_id: &str) -> Result<Value, ApiError> {
    let asset_user: Option<String> = db
        .query_row(
            "SELECT user_name FROM it_assets WHERE epandian_id=?1",
            params![epandian_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("资产"))?;
    let links: Vec<(
        String,
        String,
        String,
        String,
        String,
        i64,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = db
        .prepare(
            "SELECT l.client_id, l.scope, l.part_kind, l.source, l.state, l.confidence,
                    COALESCE(NULLIF(c.note,''), NULLIF(c.hostname,''), c.client_id), c.hostname,
                    c.last_seen, COALESCE(NULLIF(c.user_name_override,''), ca.user_name),
                    COALESCE(NULLIF(c.asset_code_override,''), ca.asset_code)
             FROM device_asset_links l
             JOIN clients c ON c.client_id=l.client_id AND c.deleted_at IS NULL
             LEFT JOIN client_assets ca ON ca.client_id=c.client_id
             WHERE l.epandian_id=?1 AND l.state <> 'released'
             ORDER BY CASE l.state WHEN 'confirmed' THEN 0 WHEN 'suggested' THEN 1
                                   WHEN 'stale' THEN 2 ELSE 3 END,
                      l.updated_at DESC",
        )?
        .query_map(params![epandian_id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut devices = Vec::new();
    for (
        client_id,
        scope,
        part_kind,
        source,
        state,
        confidence,
        device_name,
        hostname,
        last_seen,
        device_user,
        device_asset_code,
    ) in links
    {
        let last_seen = last_seen.unwrap_or_default();
        let bindings: Vec<(String, String, String, i64, String, String)> = db
            .prepare(
                "SELECT address, mac, state, confidence, source, last_seen
                 FROM device_ip_bindings
                 WHERE client_id=?1 AND state <> 'released'
                 ORDER BY CASE state WHEN 'active' THEN 0 ELSE 1 END,
                          CASE WHEN address LIKE 'fe80:%' THEN 3
                               WHEN address LIKE '%:%' THEN 2
                               ELSE 1
                          END,
                          last_seen DESC
                 LIMIT 5",
            )?
            .query_map(params![client_id], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let current_ips: Vec<Value> = bindings
            .iter()
            .filter(|(_, _, state, _, _, _)| state == "active")
            .map(|(address, mac, state, confidence, source, last_seen)| {
                json!({
                    "address": address,
                    "mac": mac,
                    "state": state,
                    "confidence": confidence,
                    "source": source,
                    "last_seen": last_seen,
                })
            })
            .collect();
        let last_ip = bindings
            .first()
            .map(|(address, _, _, _, _, _)| address.clone());
        let asset_user_clean = asset_user.as_deref().unwrap_or_default().trim();
        let device_user_clean = device_user.as_deref().unwrap_or_default().trim();
        let user_mismatch = !asset_user_clean.is_empty()
            && !device_user_clean.is_empty()
            && asset_user_clean.to_lowercase() != device_user_clean.to_lowercase();
        devices.push(json!({
            "client_id": client_id,
            "device_name": device_name,
            "hostname": hostname,
            "scope": scope,
            "part_kind": part_kind,
            "source": source,
            "state": state,
            "confidence": confidence,
            "online": online(&last_seen),
            "last_seen": last_seen,
            "user_name": device_user,
            "asset_code": device_asset_code,
            "user_mismatch": user_mismatch,
            "current_ips": current_ips,
            "last_ip": last_ip,
        }));
    }
    let anomalies = asset_anomalies(db, epandian_id)?;
    Ok(json!({"devices": devices, "anomalies": anomalies}))
}

/// 资产实体：资产主数据 + 关联设备与异常。
pub fn asset_entity_value(db: &Connection, epandian_id: &str) -> Result<Value, ApiError> {
    let asset: Option<Value> = db
        .query_row(
            "SELECT epandian_id, asset, asset_code, asset_name, category, brand, model, serial_no,
                    user_name, user_email, user_department, asset_status, device_status, location,
                    purchase_date, receive_date, synced_at, sync_presence
             FROM it_assets WHERE epandian_id=?1",
            params![epandian_id],
            |row| {
                Ok(json!({
                    "epandian_id": row.get::<_, String>(0)?,
                    "asset": row.get::<_, Option<String>>(1)?,
                    "asset_code": row.get::<_, Option<String>>(2)?,
                    "asset_name": row.get::<_, Option<String>>(3)?,
                    "category": row.get::<_, Option<String>>(4)?,
                    "brand": row.get::<_, Option<String>>(5)?,
                    "model": row.get::<_, Option<String>>(6)?,
                    "serial_no": row.get::<_, Option<String>>(7)?,
                    "user_name": row.get::<_, Option<String>>(8)?,
                    "user_email": row.get::<_, Option<String>>(9)?,
                    "user_department": row.get::<_, Option<String>>(10)?,
                    "asset_status": row.get::<_, Option<String>>(11)?,
                    "device_status": row.get::<_, Option<String>>(12)?,
                    "location": row.get::<_, Option<String>>(13)?,
                    "purchase_date": row.get::<_, Option<String>>(14)?,
                    "receive_date": row.get::<_, Option<String>>(15)?,
                    "synced_at": row.get::<_, String>(16)?,
                    "sync_presence": row.get::<_, String>(17)?,
                }))
            },
        )
        .optional()?;
    let Some(asset) = asset else {
        return Err(ApiError::not_found("资产"));
    };
    let relation = asset_relation(db, epandian_id)?;
    Ok(json!({"asset": asset, "linkage": relation}))
}

/* ---------------- 全局搜索 ---------------- */

#[derive(Deserialize)]
pub struct SearchQuery {
    q: Option<String>,
}

pub fn search_value(db: &Connection, raw_query: &str) -> Result<Value, ApiError> {
    let query = raw_query.trim();
    if query.is_empty() {
        return Ok(json!({"q": "", "devices": [], "assets": [], "addresses": []}));
    }
    let pattern = like_pattern(query);
    let p = pattern.as_str();

    let device_rows: Vec<(String, String, Option<String>, String, String, String)> = db
        .prepare(
            "SELECT c.client_id,
                    COALESCE(NULLIF(c.note,''), NULLIF(c.hostname,''), c.client_id),
                    c.hostname, c.last_seen, c.ip_addresses,
                    COALESCE(NULLIF(c.user_name_override,''), ca.user_name, '')
             FROM clients c
             LEFT JOIN client_assets ca ON ca.client_id=c.client_id
             WHERE c.deleted_at IS NULL AND (
                c.client_id LIKE ?1 ESCAPE '\\' OR c.hostname LIKE ?1 ESCAPE '\\'
                OR c.note LIKE ?1 ESCAPE '\\' OR c.ip_addresses LIKE ?1 ESCAPE '\\'
                OR c.mac_addresses LIKE ?1 ESCAPE '\\' OR ca.user_name LIKE ?1 ESCAPE '\\'
                OR c.user_name_override LIKE ?1 ESCAPE '\\'
                OR EXISTS (SELECT 1 FROM device_ip_bindings b
                           WHERE b.client_id=c.client_id AND b.address LIKE ?1 ESCAPE '\\')
             )
             ORDER BY c.last_seen DESC LIMIT 8",
        )?
        .query_map(params![p], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let devices: Vec<Value> = device_rows
        .into_iter()
        .map(|(client_id, name, hostname, last_seen, ips, user_name)| {
            json!({
                "client_id": client_id,
                "name": name,
                "hostname": hostname,
                "online": online(&last_seen),
                "last_seen": last_seen,
                "ip_addresses": parse_json_strings(Some(&ips)),
                "user_name": user_name,
            })
        })
        .collect();

    let asset_rows: Vec<(String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, String)> = db
        .prepare(
            "SELECT epandian_id, asset_code, asset_name, serial_no, user_name, category, sync_presence
             FROM it_assets
             WHERE asset_name LIKE ?1 ESCAPE '\\' OR asset_code LIKE ?1 ESCAPE '\\'
                OR serial_no LIKE ?1 ESCAPE '\\' OR user_name LIKE ?1 ESCAPE '\\'
                OR epandian_id LIKE ?1 ESCAPE '\\'
             ORDER BY CASE sync_presence WHEN 'present' THEN 0 ELSE 1 END, asset_name
             LIMIT 8",
        )?
        .query_map(params![p], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let assets: Vec<Value> = asset_rows
        .into_iter()
        .map(
            |(epandian_id, asset_code, asset_name, serial_no, user_name, category, presence)| {
                json!({
                    "epandian_id": epandian_id,
                    "asset_code": asset_code,
                    "asset_name": asset_name,
                    "serial_no": serial_no,
                    "user_name": user_name,
                    "category": category,
                    "sync_presence": presence,
                })
            },
        )
        .collect();

    let address_rows: Vec<(i64, String, i64, String, String, String, String, String)> = db
        .prepare(
            "SELECT a.id, a.address, a.network_id, COALESCE(n.cidr,''), a.status,
                    a.hostname, a.owner, a.mac
             FROM ipam_addresses a
             LEFT JOIN ipam_networks n ON n.id=a.network_id
             WHERE a.address LIKE ?1 ESCAPE '\\' OR a.mac LIKE ?1 ESCAPE '\\'
                OR a.hostname LIKE ?1 ESCAPE '\\' OR a.owner LIKE ?1 ESCAPE '\\'
             ORDER BY CASE WHEN a.status NOT IN ('available','free') THEN 0 ELSE 1 END, a.address
             LIMIT 8",
        )?
        .query_map(params![p], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let addresses: Vec<String> = address_rows
        .iter()
        .map(|(_, address, _, _, _, _, _, _)| address.clone())
        .collect();
    let links = address_links(db, &addresses)?;
    let addresses: Vec<Value> = address_rows
        .into_iter()
        .map(
            |(id, address, network_id, network, status, hostname, owner, mac)| {
                json!({
                    "id": id,
                    "address": address,
                    "network_id": network_id,
                    "network": network,
                    "status": status,
                    "hostname": hostname,
                    "owner": owner,
                    "mac": mac,
                    "link": links.get(&address).cloned().unwrap_or(Value::Null),
                })
            },
        )
        .collect();

    Ok(json!({
        "q": query,
        "devices": devices,
        "assets": assets,
        "addresses": addresses,
    }))
}

/* ---------------- 手工操作 ---------------- */

#[derive(Deserialize)]
pub struct ConfirmLinkRequest {
    client_id: String,
    epandian_id: String,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    part_kind: Option<String>,
    #[serde(default)]
    serial: Option<String>,
}

#[derive(Deserialize)]
pub struct ReleaseLinkRequest {
    client_id: String,
    epandian_id: String,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    part_kind: Option<String>,
    #[serde(default)]
    serial: Option<String>,
}

#[derive(Deserialize)]
pub struct BindAddressRequest {
    client_id: String,
    address: String,
    #[serde(default)]
    network_id: Option<i64>,
    #[serde(default)]
    mac: Option<String>,
}

#[derive(Deserialize)]
pub struct ReleaseAddressRequest {
    client_id: String,
    address: String,
}

fn confirm_link_sync(db: &Connection, request: &ConfirmLinkRequest) -> Result<Value, ApiError> {
    let client_id = request.client_id.trim();
    let epandian_id = request.epandian_id.trim();
    if client_id.is_empty() || epandian_id.is_empty() {
        return Err(ApiError::bad_request("设备和资产不能为空"));
    }
    let client_exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM clients WHERE client_id=?1 AND deleted_at IS NULL)",
        params![client_id],
        |row| row.get(0),
    )?;
    if !client_exists {
        return Err(ApiError::not_found("设备"));
    }
    let asset: Option<(Option<String>, Option<String>, Option<String>)> = db
        .query_row(
            "SELECT asset_code, asset_name, serial_no FROM it_assets WHERE epandian_id=?1",
            params![epandian_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((asset_code, asset_name, asset_serial)) = asset else {
        return Err(ApiError::not_found("资产"));
    };
    let scope = match request.scope.as_deref() {
        Some("host") => "host",
        Some("component") => "component",
        Some(_) => return Err(ApiError::bad_request("关联范围无效")),
        None => {
            if request.part_kind.as_deref() == Some("computer") {
                "host"
            } else {
                "component"
            }
        }
    };
    let part_kind = if scope == "host" {
        "computer".to_string()
    } else {
        request
            .part_kind
            .clone()
            .unwrap_or_else(|| "display".to_string())
    };
    if part_kind.trim().is_empty() || part_kind.chars().count() > 32 {
        return Err(ApiError::bad_request("部件类型无效"));
    }
    if scope == "host" {
        let conflict: Option<String> = db
            .query_row(
                "SELECT COALESCE(NULLIF(c.note,''), NULLIF(c.hostname,''), l.client_id)
                 FROM device_asset_links l
                 LEFT JOIN clients c ON c.client_id = l.client_id
                 WHERE l.epandian_id=?1 AND l.scope='host' AND l.state='confirmed'
                   AND l.source='manual' AND l.client_id <> ?2
                 LIMIT 1",
                params![epandian_id, client_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(owner_name) = conflict {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                format!("资产已人工关联设备「{owner_name}」，请先解除原关联后再关联"),
            ));
        }
    }
    let snapshot_serial = snapshot_serial(
        db.query_row(
            "SELECT payload_json FROM snapshots WHERE client_id=?1 ORDER BY id DESC LIMIT 1",
            params![client_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .as_deref(),
    );
    let serial_norm = if let Some(raw) = request.serial.as_deref() {
        canonical_asset_serial(raw)
    } else if scope == "host" {
        host_serial_key(
            db,
            client_id,
            snapshot_serial.as_deref(),
            asset_code.as_deref(),
        )?
    } else {
        asset_serial
            .as_deref()
            .and_then(useful_serial)
            .unwrap_or_default()
    };
    let now = now_rfc3339();
    let evidence = json!({"via": "manual"});
    let evidence_json = serde_json::to_string(&evidence).map_err(ApiError::internal)?;
    let tx = db.unchecked_transaction()?;
    if scope == "host" {
        tx.execute(
            "UPDATE device_asset_links SET state='released', updated_at=?1
             WHERE client_id=?2 AND scope='host' AND state <> 'released'
               AND NOT (part_kind='computer' AND serial_norm=?3 AND epandian_id=?4)",
            params![now, client_id, serial_norm, epandian_id],
        )?;
    }
    tx.execute(
        "INSERT INTO device_asset_links
            (client_id, scope, part_kind, serial_norm, epandian_id, asset_code, source,
             confidence, state, evidence_json, confirmed_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'manual', 100, 'confirmed', ?7, ?8, ?8)
         ON CONFLICT(client_id, scope, part_kind, serial_norm) DO UPDATE SET
            epandian_id = excluded.epandian_id,
            asset_code = excluded.asset_code,
            source = 'manual',
            confidence = 100,
            state = 'confirmed',
            evidence_json = excluded.evidence_json,
            confirmed_at = excluded.confirmed_at,
            updated_at = excluded.updated_at,
            merged_from = ''",
        params![
            client_id,
            scope,
            part_kind,
            serial_norm,
            epandian_id,
            asset_code,
            evidence_json,
            now
        ],
    )?;
    let asset_user: Option<String> = tx
        .query_row(
            "SELECT user_name FROM it_assets WHERE epandian_id=?1",
            params![epandian_id],
            |row| row.get(0),
        )
        .optional()?;
    if scope == "host" {
        tx.execute(
            "UPDATE clients SET asset_code_override=?2, user_name_override=?3
             WHERE client_id=?1 AND deleted_at IS NULL",
            params![
                client_id,
                asset_code.clone().unwrap_or_default(),
                asset_user.clone().unwrap_or_default()
            ],
        )?;
    }
    if let Some(raw_serial) = request
        .serial
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            (scope == "host")
                .then_some(snapshot_serial.as_deref())
                .flatten()
        })
        .or(asset_serial.as_deref())
    {
        tx.execute(
            "DELETE FROM component_asset_links WHERE client_id=?1 AND part_kind=?2
               AND upper(replace(replace(replace(serial,'-',''),' ',''),'_','')) = upper(replace(replace(replace(?3,'-',''),' ',''),'_',''))",
            params![client_id, part_kind, raw_serial],
        )?;
        tx.execute(
            "INSERT INTO component_asset_links
                (client_id, part_kind, serial, asset_id, asset_code, user_name, asset_serial, confirmed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                client_id,
                part_kind,
                raw_serial,
                epandian_id,
                asset_code,
                asset_user,
                asset_serial,
                now
            ],
        )?;
    }
    tx.commit()?;
    audit(
        db,
        "linkage.device_asset.confirm",
        client_id,
        &format!("asset={epandian_id}, scope={scope}, part_kind={part_kind}"),
    )?;
    Ok(json!({
        "client_id": client_id,
        "epandian_id": epandian_id,
        "scope": scope,
        "part_kind": part_kind,
        "serial_norm": serial_norm,
        "asset_code": asset_code,
        "asset_name": asset_name,
        "state": "confirmed",
        "source": "manual",
    }))
}

fn release_link_sync(db: &Connection, request: &ReleaseLinkRequest) -> Result<Value, ApiError> {
    let client_id = request.client_id.trim();
    let epandian_id = request.epandian_id.trim();
    if client_id.is_empty() || epandian_id.is_empty() {
        return Err(ApiError::bad_request("设备和资产不能为空"));
    }
    let now = now_rfc3339();
    let tx = db.unchecked_transaction()?;
    let rows: Vec<(i64, String, String, String, String)> = tx
        .prepare(
            "SELECT id, scope, part_kind, serial_norm, source FROM device_asset_links
             WHERE client_id=?1 AND epandian_id=?2 AND state <> 'released'",
        )?
        .query_map(params![client_id, epandian_id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let targets: Vec<(i64, String, String, String, String)> = rows
        .into_iter()
        .filter(|(_, scope, part_kind, serial_norm, _)| {
            request.scope.as_deref().is_none_or(|value| value == scope)
                && request
                    .part_kind
                    .as_deref()
                    .is_none_or(|value| value == part_kind)
                && request
                    .serial
                    .as_deref()
                    .is_none_or(|value| canonical_asset_serial(value) == *serial_norm)
        })
        .collect();
    if targets.is_empty() {
        return Err(ApiError::not_found("关联"));
    }
    let auto_reattach = targets
        .iter()
        .any(|(_, scope, _, _, source)| scope == "host" && source == "auto");
    for (id, scope, part_kind, _, _) in &targets {
        tx.execute(
            "UPDATE device_asset_links SET state='released', updated_at=?1 WHERE id=?2",
            params![now, id],
        )?;
        tx.execute(
            "DELETE FROM component_asset_links
             WHERE client_id=?1 AND part_kind=?2 AND asset_id=?3",
            params![client_id, part_kind, epandian_id],
        )?;
        if scope == "host" {
            let code: String = tx
                .query_row(
                    "SELECT COALESCE(asset_code, '') FROM it_assets WHERE epandian_id=?1",
                    params![epandian_id],
                    |row| row.get(0),
                )
                .optional()?
                .flatten()
                .unwrap_or_default();
            tx.execute(
                "UPDATE clients SET asset_code_override='', user_name_override=''
                 WHERE client_id=?1 AND (asset_code_override=?2 OR ?2='')",
                params![client_id, code],
            )?;
            // client_assets 仍是设备详情与全局搜索的兜底来源，同步清理以免解除后旧编码/使用人回显。
            if !code.is_empty() {
                tx.execute(
                    "UPDATE client_assets SET asset_code='', user_name=''
                     WHERE client_id=?1 AND asset_code=?2",
                    params![client_id, code],
                )?;
            }
        }
    }
    tx.commit()?;
    audit(
        db,
        "linkage.device_asset.release",
        client_id,
        &format!("asset={epandian_id}"),
    )?;
    Ok(json!({
        "ok": true,
        "released": targets.len(),
        "auto_reattach": auto_reattach,
    }))
}

fn bind_address_sync(db: &Connection, request: &BindAddressRequest) -> Result<Value, ApiError> {
    let client_id = request.client_id.trim();
    let address = request
        .address
        .trim()
        .parse::<IpAddr>()
        .map_err(|_| ApiError::bad_request("IP 地址无效"))?
        .to_string();
    let client_exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM clients WHERE client_id=?1 AND deleted_at IS NULL)",
        params![client_id],
        |row| row.get(0),
    )?;
    if !client_exists {
        return Err(ApiError::not_found("设备"));
    }
    let mac = request
        .mac
        .as_deref()
        .map(|value| value.trim().to_lowercase())
        .unwrap_or_default();
    let now = now_rfc3339();
    let tx = db.unchecked_transaction()?;
    // 未传 MAC 的人工重绑必须沿用既有网卡属性，否则会把虚拟网卡降级成物理网卡，
    // 在下一次对账中产生假 ip_conflict / shared_mac。
    let (effective_mac, virtual_nic) = if mac.is_empty() {
        let existing: Option<(String, i64)> = tx
            .query_row(
                "SELECT mac, virtual FROM device_ip_bindings WHERE client_id=?1 AND address=?2",
                params![client_id, address],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        match existing {
            Some((old_mac, old_virtual)) => (old_mac, old_virtual),
            None => (String::new(), i64::from(is_virtual_interface("", ""))),
        }
    } else {
        (mac.clone(), i64::from(is_virtual_interface("", &mac)))
    };
    // 虚拟/隧道网卡不参与 IP 冲突判定，前置占用校验须与 check_address_conflict 同口径。
    if virtual_nic == 0
        && let Some(other) = tx
            .query_row(
                "SELECT client_id FROM device_ip_bindings
                 WHERE address=?1 AND client_id<>?2 AND state='active' AND virtual=0 LIMIT 1",
                params![address, client_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("该地址已绑定到设备 {other}，请先解除原绑定"),
        ));
    }
    let network_id = match request.network_id {
        Some(id) => {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM ipam_networks WHERE id=?1)",
                params![id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(ApiError::not_found("网段"));
            }
            Some(id)
        }
        None => network_for_address(&tx, &address)?,
    };
    tx.execute(
        "INSERT INTO device_ip_bindings
            (client_id, address, network_id, mac, adapter, virtual, source, confidence, state,
             first_seen, last_seen)
         VALUES (?1, ?2, ?3, ?4, '', ?5, 'manual', 100, 'active', ?6, ?6)
         ON CONFLICT(client_id, address) DO UPDATE SET
            network_id = excluded.network_id,
            mac = excluded.mac,
            virtual = excluded.virtual,
            source = 'manual',
            confidence = 100,
            state = 'active',
            first_seen = CASE WHEN device_ip_bindings.state='released' THEN excluded.first_seen
                              ELSE device_ip_bindings.first_seen END,
            last_seen = excluded.last_seen,
            merged_from = ''",
        params![
            client_id,
            address,
            network_id,
            effective_mac,
            virtual_nic,
            now
        ],
    )?;
    check_address_conflict(&tx, client_id, &address)?;
    tx.commit()?;
    audit(
        db,
        "linkage.device_address.bind",
        client_id,
        &format!("address={address}"),
    )?;
    Ok(json!({
        "client_id": client_id,
        "address": address,
        "network_id": network_id,
        "mac": effective_mac,
        "virtual": virtual_nic != 0,
        "state": "active",
        "source": "manual",
    }))
}

fn release_address_sync(
    db: &Connection,
    request: &ReleaseAddressRequest,
) -> Result<Value, ApiError> {
    let client_id = request.client_id.trim();
    let address = request
        .address
        .trim()
        .parse::<IpAddr>()
        .map_err(|_| ApiError::bad_request("IP 地址无效"))?
        .to_string();
    let updated = db.execute(
        "UPDATE device_ip_bindings SET state='released'
         WHERE client_id=?1 AND address=?2 AND state <> 'released'",
        params![client_id, address],
    )?;
    if updated == 0 {
        return Err(ApiError::not_found("地址绑定"));
    }
    audit(
        db,
        "linkage.device_address.release",
        client_id,
        &format!("address={address}"),
    )?;
    Ok(json!({"ok": true}))
}

/* ---------------- 设备删除与身份合并联动 ---------------- */

/// 设备被硬删除前清理其地址绑定、资产关联与设备级异常。
pub fn on_client_deleted(db: &Connection, client_id: &str) -> Result<(), ApiError> {
    db.execute(
        "DELETE FROM device_ip_bindings WHERE client_id=?1",
        params![client_id],
    )?;
    db.execute(
        "DELETE FROM device_asset_links WHERE client_id=?1",
        params![client_id],
    )?;
    db.execute(
        "DELETE FROM linkage_anomalies WHERE subject_type='device' AND subject_id=?1",
        params![client_id],
    )?;
    Ok(())
}

/// 已停用（软删除/合并源）设备仍在上报时拒绝写入，避免幽灵快照与绑定继续刷新。
pub fn reject_deleted_client(db: &Connection, client_id: &str) -> Result<(), ApiError> {
    let deleted: Option<Option<String>> = db
        .query_row(
            "SELECT deleted_at FROM clients WHERE client_id=?1",
            params![client_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(Some(_)) = deleted {
        return Err(ApiError::new(
            StatusCode::GONE,
            "设备已删除或已合并，停止接收该设备上报",
        ));
    }
    Ok(())
}

/// 身份合并：人工确认的资产关联与手工地址绑定迁移到目标设备（保留来源标记以便撤销）；
/// 自动建议与观测绑定释放，由合并后的对账依据目标设备数据重建。
pub fn on_identity_merge(db: &Connection, source: &str, target: &str) -> Result<(), ApiError> {
    let now = now_rfc3339();
    let links: Vec<(i64, String, String, String)> = db
        .prepare(
            "SELECT id, scope, part_kind, serial_norm FROM device_asset_links
             WHERE client_id=?1 AND source='manual' AND state <> 'released'",
        )?
        .query_map(params![source], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, scope, part_kind, serial_norm) in links {
        let occupied: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM device_asset_links
             WHERE client_id=?1 AND scope=?2 AND part_kind=?3 AND serial_norm=?4
               AND state <> 'released')",
            params![target, scope, part_kind, serial_norm],
            |row| row.get(0),
        )?;
        if occupied {
            db.execute(
                "UPDATE device_asset_links SET state='released', updated_at=?1 WHERE id=?2",
                params![now, id],
            )?;
        } else {
            db.execute(
                "DELETE FROM device_asset_links
                 WHERE client_id=?1 AND scope=?2 AND part_kind=?3 AND serial_norm=?4
                   AND state='released'",
                params![target, scope, part_kind, serial_norm],
            )?;
            db.execute(
                "UPDATE device_asset_links
                 SET client_id=?1, merged_from=?2, updated_at=?3 WHERE id=?4",
                params![target, source, now, id],
            )?;
        }
    }
    db.execute(
        "UPDATE device_asset_links SET state='released', updated_at=?1
         WHERE client_id=?2 AND state <> 'released'",
        params![now, source],
    )?;

    let bindings: Vec<String> = db
        .prepare(
            "SELECT address FROM device_ip_bindings
             WHERE client_id=?1 AND source='manual' AND state <> 'released'",
        )?
        .query_map(params![source], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for address in bindings {
        let existing: Option<String> = db
            .query_row(
                "SELECT state FROM device_ip_bindings WHERE client_id=?1 AND address=?2",
                params![target, address],
                |row| row.get(0),
            )
            .optional()?;
        match existing.as_deref() {
            Some(state) if state != "released" => {
                db.execute(
                    "UPDATE device_ip_bindings SET state='released'
                     WHERE client_id=?1 AND address=?2",
                    params![source, address],
                )?;
            }
            Some(_) => {
                db.execute(
                    "DELETE FROM device_ip_bindings WHERE client_id=?1 AND address=?2",
                    params![target, address],
                )?;
                db.execute(
                    "UPDATE device_ip_bindings
                     SET client_id=?1, merged_from=?2, state='active'
                     WHERE client_id=?3 AND address=?4",
                    params![target, source, source, address],
                )?;
            }
            None => {
                db.execute(
                    "UPDATE device_ip_bindings SET client_id=?1, merged_from=?2
                     WHERE client_id=?3 AND address=?4",
                    params![target, source, source, address],
                )?;
            }
        }
    }
    db.execute(
        "UPDATE device_ip_bindings SET state='released'
         WHERE client_id=?1 AND state <> 'released'",
        params![source],
    )?;
    Ok(())
}

/// 撤销身份合并：把合并时迁移的人工资产关联与手工地址绑定迁回源设备并清除来源标记；
/// 释放双方自动观测绑定，由随后对账按各自快照与遥测重建。
pub fn on_identity_undo(db: &Connection, source: &str, target: &str) -> Result<(), ApiError> {
    let now = now_rfc3339();
    let links: Vec<(i64, String, String, String)> = db
        .prepare(
            "SELECT id, scope, part_kind, serial_norm FROM device_asset_links
             WHERE client_id=?1 AND merged_from=?2 AND state <> 'released'",
        )?
        .query_map(params![target, source], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, scope, part_kind, serial_norm) in links {
        let occupied: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM device_asset_links
             WHERE client_id=?1 AND scope=?2 AND part_kind=?3 AND serial_norm=?4
               AND state <> 'released')",
            params![source, scope, part_kind, serial_norm],
            |row| row.get(0),
        )?;
        if occupied {
            db.execute(
                "UPDATE device_asset_links SET state='released', updated_at=?1 WHERE id=?2",
                params![now, id],
            )?;
        } else {
            db.execute(
                "DELETE FROM device_asset_links
                 WHERE client_id=?1 AND scope=?2 AND part_kind=?3 AND serial_norm=?4
                   AND state='released'",
                params![source, scope, part_kind, serial_norm],
            )?;
            db.execute(
                "UPDATE device_asset_links
                 SET client_id=?1, merged_from='', updated_at=?2 WHERE id=?3",
                params![source, now, id],
            )?;
        }
    }

    let bindings: Vec<String> = db
        .prepare(
            "SELECT address FROM device_ip_bindings
             WHERE client_id=?1 AND merged_from=?2 AND state <> 'released'",
        )?
        .query_map(params![target, source], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for address in bindings {
        let existing: Option<String> = db
            .query_row(
                "SELECT state FROM device_ip_bindings WHERE client_id=?1 AND address=?2",
                params![source, address],
                |row| row.get(0),
            )
            .optional()?;
        match existing.as_deref() {
            Some(state) if state != "released" => {
                db.execute(
                    "UPDATE device_ip_bindings SET state='released'
                     WHERE client_id=?1 AND address=?2",
                    params![target, address],
                )?;
            }
            Some(_) => {
                db.execute(
                    "DELETE FROM device_ip_bindings WHERE client_id=?1 AND address=?2",
                    params![source, address],
                )?;
                db.execute(
                    "UPDATE device_ip_bindings
                     SET client_id=?1, merged_from='', state='active'
                     WHERE client_id=?2 AND address=?3",
                    params![source, target, address],
                )?;
            }
            None => {
                db.execute(
                    "UPDATE device_ip_bindings SET client_id=?1, merged_from=''
                     WHERE client_id=?2 AND address=?3",
                    params![source, target, address],
                )?;
            }
        }
    }
    db.execute(
        "UPDATE device_ip_bindings SET state='released'
         WHERE client_id IN (?1, ?2) AND source <> 'manual' AND state='active'",
        params![source, target],
    )?;
    Ok(())
}

/* ---------------- 旧部件确认接口的联动投影 ---------------- */

/// 旧 `component_asset_links` 确认接口的联动投影：同步写入人工确认关联。
#[allow(clippy::too_many_arguments)]
pub fn sync_legacy_confirmation(
    db: &Connection,
    client_id: &str,
    part_kind: &str,
    serial: &str,
    asset_id: &str,
    asset_code: Option<&str>,
    _user_name: Option<&str>,
    _asset_serial: Option<&str>,
) -> Result<(), ApiError> {
    let scope = if part_kind == "computer" {
        "host"
    } else {
        "component"
    };
    let serial_norm = canonical_asset_serial(serial);
    let now = now_rfc3339();
    if scope == "host" {
        db.execute(
            "UPDATE device_asset_links SET state='released', updated_at=?1
             WHERE client_id=?2 AND scope='host' AND state <> 'released'
               AND NOT (part_kind=?3 AND serial_norm=?4 AND epandian_id=?5)",
            params![now, client_id, part_kind, serial_norm, asset_id],
        )?;
    }
    upsert_manual_link_row(
        db,
        client_id,
        scope,
        part_kind,
        &serial_norm,
        asset_id,
        asset_code,
        &json!({"via": "component_assets"}),
        &now,
        &now,
    )
}

/// 旧部件解除接口的联动投影：把对应人工关联标记为已解除。
pub fn release_legacy_confirmation(
    db: &Connection,
    client_id: &str,
    part_kind: &str,
    serial: &str,
) -> Result<(), ApiError> {
    let serial_norm = canonical_asset_serial(serial);
    db.execute(
        "UPDATE device_asset_links SET state='released', updated_at=?1
         WHERE client_id=?2 AND part_kind=?3 AND serial_norm=?4 AND state <> 'released'",
        params![now_rfc3339(), client_id, part_kind, serial_norm],
    )?;
    Ok(())
}

/* ---------------- HTTP 处理函数 ---------------- */

pub async fn device_entity(
    State(state): State<AppState>,
    JsonPath(client_id): JsonPath<String>,
) -> Result<Json<Value>, ApiError> {
    let value = state
        .with_database(move |db| device_entity_value(db, &client_id))
        .await?;
    Ok(Json(value))
}

pub async fn asset_entity(
    State(state): State<AppState>,
    JsonPath(epandian_id): JsonPath<String>,
) -> Result<Json<Value>, ApiError> {
    let value = state
        .with_database(move |db| asset_entity_value(db, &epandian_id))
        .await?;
    Ok(Json(value))
}

pub async fn search(
    State(state): State<AppState>,
    JsonQuery(query): JsonQuery<SearchQuery>,
) -> Result<Json<Value>, ApiError> {
    let q = query.q.unwrap_or_default();
    let value = state.with_database(move |db| search_value(db, &q)).await?;
    Ok(Json(value))
}

pub async fn reconcile_now(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let value = state
        .with_database(|db| {
            let summary = reconcile(db)?;
            audit(
                db,
                "linkage.reconcile",
                "manual",
                &format!(
                    "links={}, bindings={}, anomalies={}",
                    summary["links"], summary["bindings"], summary["anomalies"]
                ),
            )?;
            Ok(summary)
        })
        .await?;
    Ok(Json(value))
}

fn client_display_name(db: &Connection, client_id: &str) -> Result<String, ApiError> {
    Ok(db
        .query_row(
            "SELECT COALESCE(NULLIF(note,''), NULLIF(hostname,''), client_id)
             FROM clients WHERE client_id=?1",
            params![client_id],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_else(|| client_id.to_string()))
}

fn anomaly_subject_name(
    db: &Connection,
    subject_type: &str,
    subject_id: &str,
) -> Result<String, ApiError> {
    let name: Option<String> = match subject_type {
        "device" => client_display_name(db, subject_id).ok(),
        "asset" => db
            .query_row(
                "SELECT COALESCE(NULLIF(asset_name,''), NULLIF(asset_code,''), epandian_id)
                 FROM it_assets WHERE epandian_id=?1",
                params![subject_id],
                |row| row.get(0),
            )
            .optional()?,
        _ => None,
    };
    Ok(name.unwrap_or_else(|| subject_id.to_string()))
}

fn enrich_anomaly_detail(db: &Connection, kind: &str, detail: &mut Value) -> Result<(), ApiError> {
    if matches!(kind, "ip_conflict" | "shared_mac")
        && let Some(clients) = detail.get("clients").and_then(Value::as_array)
    {
        let mut names = Vec::new();
        for client in clients {
            if let Some(id) = client.as_str() {
                names.push(client_display_name(db, id)?);
            }
        }
        if let Some(object) = detail.as_object_mut() {
            object.insert("client_names".into(), json!(names));
        }
    }
    Ok(())
}

fn anomaly_list_value(db: &Connection, status: &str, limit: i64) -> Result<Value, ApiError> {
    let rows: Vec<(
        i64,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        Option<String>,
    )> = db
        .prepare(
            "SELECT id, kind, severity, subject_type, subject_id, detail_json, status,
                    first_seen, last_seen, resolved_at
             FROM linkage_anomalies
             WHERE (?1='all' OR status=?1)
             ORDER BY CASE status WHEN 'open' THEN 0 WHEN 'ignored' THEN 1 ELSE 2 END,
                      last_seen DESC, id DESC
             LIMIT ?2",
        )?
        .query_map(params![status, limit], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut items = Vec::new();
    for (
        id,
        kind,
        severity,
        subject_type,
        subject_id,
        detail_json,
        row_status,
        first_seen,
        last_seen,
        resolved_at,
    ) in rows
    {
        let mut detail = serde_json::from_str::<Value>(&detail_json).unwrap_or(Value::Null);
        enrich_anomaly_detail(db, &kind, &mut detail)?;
        let subject_name = anomaly_subject_name(db, &subject_type, &subject_id)?;
        items.push(json!({
            "id": id,
            "kind": kind,
            "severity": severity,
            "subject_type": subject_type,
            "subject_id": subject_id,
            "subject_name": subject_name,
            "detail": detail,
            "status": row_status,
            "first_seen": first_seen,
            "last_seen": last_seen,
            "resolved_at": resolved_at,
        }));
    }
    let total: i64 = db.query_row(
        "SELECT count(*) FROM linkage_anomalies WHERE (?1='all' OR status=?1)",
        params![status],
        |row| row.get(0),
    )?;
    Ok(json!({
        "items": items,
        "total": total,
        "limit": limit,
        "truncated": total > items.len() as i64,
    }))
}

pub async fn anomalies(
    State(state): State<AppState>,
    JsonQuery(query): JsonQuery<AnomalyQuery>,
) -> Result<Json<Value>, ApiError> {
    let status = query
        .status
        .as_deref()
        .filter(|value| matches!(*value, "open" | "resolved" | "ignored" | "all"))
        .unwrap_or("open")
        .to_string();
    let limit = query.limit.unwrap_or(200).clamp(1, 500);
    let value = state
        .with_database(move |db| anomaly_list_value(db, &status, limit))
        .await?;
    Ok(Json(value))
}

/// 异常状态流转：`open --ignore--> ignored --reopen--> open`，`open --reconcile--> resolved`。
/// `resolved` 是自动对账的历史终态，禁止再忽略或重新打开，避免把已恢复记录翻回待处理造成闪现。
fn set_anomaly_status_sync(db: &Connection, id: i64, ignore: bool) -> Result<Value, ApiError> {
    let current: Option<String> = db
        .query_row(
            "SELECT status FROM linkage_anomalies WHERE id=?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(current) = current else {
        return Err(ApiError::not_found("联动异常"));
    };
    let target = if ignore { "ignored" } else { "open" };
    if current == "resolved" {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "该异常已自动恢复，无需忽略或重新打开",
        ));
    }
    if current != target {
        let now = now_rfc3339();
        let updated = if ignore {
            db.execute(
                "UPDATE linkage_anomalies SET status='ignored', resolved_at=?1
                 WHERE id=?2 AND status='open'",
                params![now, id],
            )?
        } else {
            db.execute(
                "UPDATE linkage_anomalies SET status='open', resolved_at=NULL
                 WHERE id=?1 AND status='ignored'",
                params![id],
            )?
        };
        if updated == 0 {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "异常状态已变化，请刷新后重试",
            ));
        }
        let action = if ignore {
            "linkage.anomaly.ignore"
        } else {
            "linkage.anomaly.reopen"
        };
        audit(db, action, &id.to_string(), target)?;
    }
    Ok(json!({"ok": true, "id": id, "status": target}))
}

pub async fn ignore_anomaly(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    let value = state
        .with_database(move |db| set_anomaly_status_sync(db, id, true))
        .await?;
    Ok(Json(value))
}

pub async fn reopen_anomaly(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    let value = state
        .with_database(move |db| set_anomaly_status_sync(db, id, false))
        .await?;
    Ok(Json(value))
}

#[derive(Deserialize)]
pub struct AnomalyQuery {
    status: Option<String>,
    limit: Option<i64>,
}

pub async fn confirm_link(
    State(state): State<AppState>,
    Json(request): Json<ConfirmLinkRequest>,
) -> Result<Json<Value>, ApiError> {
    let value = state
        .with_database(move |db| confirm_link_sync(db, &request))
        .await?;
    Ok(Json(value))
}

pub async fn release_link(
    State(state): State<AppState>,
    Json(request): Json<ReleaseLinkRequest>,
) -> Result<Json<Value>, ApiError> {
    let value = state
        .with_database(move |db| release_link_sync(db, &request))
        .await?;
    Ok(Json(value))
}

pub async fn bind_address(
    State(state): State<AppState>,
    Json(request): Json<BindAddressRequest>,
) -> Result<Json<Value>, ApiError> {
    let value = state
        .with_database(move |db| bind_address_sync(db, &request))
        .await?;
    Ok(Json(value))
}

pub async fn release_address(
    State(state): State<AppState>,
    Json(request): Json<ReleaseAddressRequest>,
) -> Result<Json<Value>, ApiError> {
    let value = state
        .with_database(move |db| release_address_sync(db, &request))
        .await?;
    Ok(Json(value))
}

/// 每 5 分钟执行一次对账，负责 TTL 过期、缺失资产、异常恢复等周期性收敛。
pub fn start_scheduler(state: AppState) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(300)).await;
            let state = state.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(db) = state.database.lock()
                    && let Err(error) = reconcile(&db)
                {
                    eprintln!("联动对账失败：{}", error.message);
                }
            })
            .await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn temp_db() -> (tempfile::TempDir, Connection) {
        let temp = tempfile::tempdir().unwrap();
        let db = crate::db::open(&temp.path().join("test.db")).unwrap();
        (temp, db)
    }

    fn insert_client(db: &Connection, id: &str, hostname: &str, last_seen: &str) {
        db.execute(
            "INSERT INTO clients(client_id, hostname, first_seen, last_seen) VALUES(?1,?2,?3,?3)",
            params![id, hostname, last_seen],
        )
        .unwrap();
    }

    fn insert_snapshot(db: &Connection, client_id: &str, serial: &str) {
        let payload = json!({"serials": {"computer": {"serial": serial}}}).to_string();
        db.execute(
            "INSERT INTO snapshots(client_id, app_version, schema_version, uploaded_at, payload_json, payload_hash, changes_json)
             VALUES(?1, '1', 1, 'now', ?2, 'hash', '[]')",
            params![client_id, payload],
        )
        .unwrap();
    }

    fn insert_asset(db: &Connection, id: &str, code: &str, name: &str, serial: &str, user: &str) {
        db.execute(
            "INSERT INTO it_assets(epandian_id, asset, asset_code, asset_name, serial_no, user_name, synced_at, raw_json, sync_presence)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, 'now', '{}', 'present')",
            params![id, format!("{name}（{code}）"), code, name, serial, user],
        )
        .unwrap();
    }

    #[test]
    fn 主机资产按序列号生成建议并在缺失时标记待核对() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "DESKTOP-1", &now);
        insert_snapshot(&db, "c1", "SN-ABC-123456");
        insert_asset(&db, "a1", "IT-001", "台式机", "SN-ABC-123456", "张三");

        let summary = reconcile(&db).unwrap();
        assert_eq!(summary["links"], 1);
        let (state, source): (String, String) = db
            .query_row(
                "SELECT state, source FROM device_asset_links WHERE client_id='c1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(state, "suggested");
        assert_eq!(source, "auto");

        db.execute(
            "UPDATE it_assets SET sync_presence='missing' WHERE epandian_id='a1'",
            [],
        )
        .unwrap();
        reconcile(&db).unwrap();
        let state: String = db
            .query_row(
                "SELECT state FROM device_asset_links WHERE client_id='c1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(state, "stale");
        let anomaly: Option<String> = db
            .query_row(
                "SELECT kind FROM linkage_anomalies WHERE status='open' AND subject_type='asset' AND subject_id='a1'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        assert_eq!(anomaly.as_deref(), Some("asset_missing_online"));

        db.execute(
            "UPDATE it_assets SET sync_presence='present' WHERE epandian_id='a1'",
            [],
        )
        .unwrap();
        reconcile(&db).unwrap();
        let state: String = db
            .query_row(
                "SELECT state FROM device_asset_links WHERE client_id='c1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(state, "suggested");
        let open: i64 = db
            .query_row(
                "SELECT count(*) FROM linkage_anomalies WHERE status='open' AND subject_id='a1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(open, 0);
    }

    #[test]
    fn 手工确认优先于自动建议且解除后可重新建议() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "DESKTOP-1", &now);
        insert_snapshot(&db, "c1", "SN-ABC-123456");
        insert_asset(&db, "a1", "IT-001", "台式机", "SN-ABC-123456", "张三");
        insert_asset(&db, "a2", "IT-002", "笔记本", "SN-OTHER-9999", "李四");
        reconcile(&db).unwrap();
        confirm_link_sync(
            &db,
            &ConfirmLinkRequest {
                client_id: "c1".into(),
                epandian_id: "a1".into(),
                scope: Some("host".into()),
                part_kind: None,
                serial: None,
            },
        )
        .unwrap();
        reconcile(&db).unwrap();
        let (state, source, ep): (String, String, String) = db
            .query_row(
                "SELECT state, source, epandian_id FROM device_asset_links
                 WHERE client_id='c1' AND scope='host' AND state <> 'released'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (state.as_str(), source.as_str(), ep.as_str()),
            ("confirmed", "manual", "a1")
        );
        // 手工确认后自动建议不会覆盖。
        insert_asset(&db, "a3", "IT-003", "工作站", "SN-ABC-123456", "王五");
        reconcile(&db).unwrap();
        let confirmed: i64 = db
            .query_row(
                "SELECT count(*) FROM device_asset_links WHERE client_id='c1' AND source='manual' AND state='confirmed'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(confirmed, 1);
        release_link_sync(
            &db,
            &ReleaseLinkRequest {
                client_id: "c1".into(),
                epandian_id: "a1".into(),
                scope: None,
                part_kind: None,
                serial: None,
            },
        )
        .unwrap();
        let active: i64 = db
            .query_row(
                "SELECT count(*) FROM device_asset_links WHERE client_id='c1' AND state <> 'released'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(active, 0);
    }

    #[test]
    fn 地址观测写入绑定并检测冲突与过期() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "PC1", &now);
        insert_client(&db, "c2", "PC2", &now);
        record_address_observation(
            &db,
            "c1",
            &["10.0.0.5".to_string()],
            &["AA:BB:CC:DD:EE:01".to_string()],
            &now,
        )
        .unwrap();
        let (state, mac): (String, String) = db
            .query_row(
                "SELECT state, mac FROM device_ip_bindings WHERE client_id='c1' AND address='10.0.0.5'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(state, "active");
        assert_eq!(mac, "aa:bb:cc:dd:ee:01");

        record_address_observation(&db, "c2", &["10.0.0.5".to_string()], &[], &now).unwrap();
        reconcile(&db).unwrap();
        let conflict: Option<String> = db
            .query_row(
                "SELECT kind FROM linkage_anomalies WHERE status='open' AND subject_type='address' AND subject_id='10.0.0.5'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        assert_eq!(conflict.as_deref(), Some("ip_conflict"));

        release_address_sync(
            &db,
            &ReleaseAddressRequest {
                client_id: "c2".into(),
                address: "10.0.0.5".into(),
            },
        )
        .unwrap();
        reconcile(&db).unwrap();
        let open: i64 = db
            .query_row(
                "SELECT count(*) FROM linkage_anomalies WHERE status='open' AND subject_type='address' AND subject_id='10.0.0.5'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(open, 0);

        // 超过 TTL 未再观测的 agent 绑定变为 stale，历史仍可查询。
        let old = (Utc::now() - chrono::Duration::days(IP_BINDING_TTL_DAYS + 1))
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        db.execute(
            "UPDATE device_ip_bindings SET last_seen=?1 WHERE client_id='c1'",
            params![old],
        )
        .unwrap();
        reconcile(&db).unwrap();
        let state: String = db
            .query_row(
                "SELECT state FROM device_ip_bindings WHERE client_id='c1' AND address='10.0.0.5'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(state, "stale");
        let device = device_entity_value(&db, "c1").unwrap();
        assert_eq!(device["current_ips"].as_array().unwrap().len(), 0);
        assert_eq!(device["history_ips"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn 同一物理网卡换机后旧绑定失效且短时重叠才提示共享_mac() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        let older =
            (Utc::now() - chrono::Duration::hours(8)).to_rfc3339_opts(SecondsFormat::Millis, true);
        let newer =
            (Utc::now() - chrono::Duration::hours(2)).to_rfc3339_opts(SecondsFormat::Millis, true);
        insert_client(&db, "c1", "PC1", &now);
        insert_client(&db, "c2", "PC2", &now);
        // 同一块外接网卡先后插到两台机器，DHCP 给出同一个地址；观测时段不重叠。
        record_address_observation(
            &db,
            "c1",
            &["10.0.0.9".to_string()],
            &["6C:1F:F7:64:EA:EE".to_string()],
            &older,
        )
        .unwrap();
        record_address_observation(
            &db,
            "c2",
            &["10.0.0.9".to_string()],
            &["6C:1F:F7:64:EA:EE".to_string()],
            &newer,
        )
        .unwrap();
        reconcile(&db).unwrap();
        let states: Vec<(String, String)> = db
            .prepare("SELECT client_id, state FROM device_ip_bindings WHERE address='10.0.0.9' ORDER BY client_id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            states,
            vec![
                ("c1".to_string(), "stale".to_string()),
                ("c2".to_string(), "active".to_string())
            ],
            "旧持有者的绑定应失效，只保留最近观测设备"
        );
        let open_ip_conflict: i64 = db
            .query_row(
                "SELECT count(*) FROM linkage_anomalies WHERE kind='ip_conflict' AND status='open'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(open_ip_conflict, 0, "换插网卡不应持续报 IP 冲突");
        let shared: i64 = db
            .query_row(
                "SELECT count(*) FROM linkage_anomalies WHERE kind='shared_mac'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(shared, 0, "观测时段不重叠时只静默接管，不提示共享 MAC");

        // 第三台设备短时间内也观测到同一 MAC：提示 shared_mac 供核对克隆/换插。
        let close =
            (Utc::now() - chrono::Duration::hours(1)).to_rfc3339_opts(SecondsFormat::Millis, true);
        insert_client(&db, "c3", "PC3", &now);
        record_address_observation(
            &db,
            "c3",
            &["10.0.0.10".to_string()],
            &["6C:1F:F7:64:EA:EE".to_string()],
            &close,
        )
        .unwrap();
        reconcile(&db).unwrap();
        let shared: i64 = db
            .query_row(
                "SELECT count(*) FROM linkage_anomalies WHERE kind='shared_mac' AND status='open' AND subject_id='6c:1f:f7:64:ea:ee'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(shared, 1);
        let detail = anomaly_list_value(&db, "open", 50).unwrap();
        let anomaly = detail["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["kind"] == "shared_mac")
            .expect("应返回 shared_mac 异常");
        assert_eq!(
            anomaly["detail"]["client_names"].as_array().unwrap().len(),
            2
        );
    }

    #[test]
    fn 设备与资产视图及全局搜索返回三端关联() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "DESKTOP-001", &now);
        insert_snapshot(&db, "c1", "SN-ABC-123456");
        insert_asset(&db, "a1", "IT-001", "台式机", "SN-ABC-123456", "张三");
        record_address_observation(&db, "c1", &["10.0.0.8".to_string()], &[], &now).unwrap();
        reconcile(&db).unwrap();

        let device = device_entity_value(&db, "c1").unwrap();
        assert_eq!(device["host_assets"].as_array().unwrap().len(), 1);
        assert_eq!(
            device["current_ips"].as_array().unwrap()[0]["address"],
            "10.0.0.8"
        );

        let asset = asset_entity_value(&db, "a1").unwrap();
        assert_eq!(asset["asset"]["asset_code"], "IT-001");
        assert_eq!(asset["linkage"]["devices"].as_array().unwrap().len(), 1);
        assert_eq!(
            asset["linkage"]["devices"].as_array().unwrap()[0]["current_ips"][0]["address"],
            "10.0.0.8"
        );

        let found = search_value(&db, "10.0.0.8").unwrap();
        assert_eq!(found["devices"].as_array().unwrap().len(), 1);
        assert_eq!(found["addresses"].as_array().unwrap().len(), 0);
        let by_code = search_value(&db, "IT-001").unwrap();
        assert_eq!(by_code["assets"].as_array().unwrap().len(), 1);
        let by_serial = search_value(&db, "SN-ABC").unwrap();
        assert_eq!(by_serial["assets"].as_array().unwrap().len(), 1);

        record_address_observation(&db, "c1", &["fe80::1".to_string()], &[], &now).unwrap();
        reconcile(&db).unwrap();
        let summary = asset_links_for(&db, &["a1".to_string()]).unwrap();
        assert_eq!(summary.get("a1").unwrap()["ip"], "10.0.0.8");
    }

    #[test]
    fn 异常跨设备与资产视图互见并带设备名称() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "PC1", &now);
        insert_client(&db, "c2", "PC2", &now);
        insert_snapshot(&db, "c1", "SN-ABC-123456");
        insert_asset(&db, "a1", "IT-001", "台式机", "SN-ABC-123456", "张三");
        insert_asset(&db, "a2", "IT-002", "笔记本", "ZZZ-999999-0000", "张三");
        confirm_link_sync(
            &db,
            &ConfirmLinkRequest {
                client_id: "c1".into(),
                epandian_id: "a2".into(),
                scope: Some("host".into()),
                part_kind: None,
                serial: None,
            },
        )
        .unwrap();
        record_address_observation(&db, "c1", &["10.0.0.9".to_string()], &[], &now).unwrap();
        record_address_observation(&db, "c2", &["10.0.0.9".to_string()], &[], &now).unwrap();
        reconcile(&db).unwrap();

        let device = device_entity_value(&db, "c1").unwrap();
        let anomalies = device["anomalies"].as_array().unwrap();
        let kinds: Vec<&str> = anomalies
            .iter()
            .filter_map(|item| item["kind"].as_str())
            .collect();
        assert!(kinds.contains(&"serial_mismatch"));
        assert!(kinds.contains(&"ip_conflict"));
        let conflict = anomalies
            .iter()
            .find(|item| item["kind"] == "ip_conflict")
            .unwrap();
        let names: Vec<&str> = conflict["detail"]["client_names"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item.as_str())
            .collect();
        assert!(names.contains(&"PC1"));
        assert!(names.contains(&"PC2"));

        let asset = asset_entity_value(&db, "a2").unwrap();
        let asset_kinds: Vec<&str> = asset["linkage"]["anomalies"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["kind"].as_str())
            .collect();
        assert!(asset_kinds.contains(&"serial_mismatch"));
    }
    fn telemetry(
        client: &str,
        networks: Vec<(&str, &str, Vec<&str>)>,
    ) -> furnace_protocol::TelemetryPayload {
        use furnace_protocol::{NetworkTelemetry, TelemetryPayload};
        let mut ips = Vec::new();
        let mut macs = Vec::new();
        let network = networks
            .into_iter()
            .map(|(name, mac, addresses)| {
                if !mac.is_empty() {
                    macs.push(mac.to_string());
                }
                ips.extend(addresses.iter().map(|value| value.to_string()));
                NetworkTelemetry {
                    name: name.to_string(),
                    mac_address: (!mac.is_empty()).then(|| mac.to_string()),
                    ip_addresses: addresses.into_iter().map(str::to_string).collect(),
                    interface_index: 0,
                    interface_index_value: None,
                    received_bytes_total: 0,
                    sent_bytes_total: 0,
                    receive_bytes_per_second: 0,
                    send_bytes_per_second: 0,
                    link_speed_bps: 0,
                    link_speed_bps_value: None,
                }
            })
            .collect();
        TelemetryPayload {
            client_id: client.to_string(),
            network,
            ip_addresses: ips,
            mac_addresses: macs,
            ..Default::default()
        }
    }

    #[test]
    fn 虚拟网卡不产生冲突而外部网卡冲突仍被检出() {
        assert!(is_virtual_interface("vEthernet (WSL)", ""));
        assert!(is_virtual_interface("以太网 3", "0A:00:27:00:00:23"));
        assert!(is_virtual_interface("VMware Network Adapter VMnet8", ""));
        assert!(is_virtual_interface("WLAN", "00:15:5D:00:00:01"));
        assert!(!is_virtual_interface(
            "Realtek USB GbE Family Controller",
            "00:E0:4C:7C:6E:30"
        ));
        assert!(!is_virtual_interface("以太网", "90:65:84:E8:FD:41"));

        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "PC1", &now);
        insert_client(&db, "c2", "PC2", &now);
        insert_client(&db, "c3", "PC3", &now);
        insert_client(&db, "c4", "PC4", &now);
        record_telemetry_observations(
            &db,
            "c1",
            &telemetry(
                "c1",
                vec![(
                    "VirtualBox Host-Only Network",
                    "0A:00:27:00:00:23",
                    vec!["192.168.56.1"],
                )],
            ),
            &now,
        )
        .unwrap();
        record_telemetry_observations(
            &db,
            "c2",
            &telemetry(
                "c2",
                vec![("以太网 2", "0A:00:27:00:00:09", vec!["192.168.56.1"])],
            ),
            &now,
        )
        .unwrap();
        reconcile(&db).unwrap();
        let virtual_rows: i64 = db
            .query_row(
                "SELECT count(*) FROM device_ip_bindings
                 WHERE address='192.168.56.1' AND virtual=1 AND adapter<>''",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(virtual_rows, 2);
        let conflict: i64 = db
            .query_row(
                "SELECT count(*) FROM linkage_anomalies
                 WHERE kind='ip_conflict' AND subject_id='192.168.56.1' AND status='open'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(conflict, 0);

        record_telemetry_observations(
            &db,
            "c3",
            &telemetry(
                "c3",
                vec![("以太网", "00:E0:4C:11:22:33", vec!["10.20.30.40"])],
            ),
            &now,
        )
        .unwrap();
        record_telemetry_observations(
            &db,
            "c4",
            &telemetry(
                "c4",
                vec![("USB Ethernet", "00:E0:4C:44:55:66", vec!["10.20.30.40"])],
            ),
            &now,
        )
        .unwrap();
        reconcile(&db).unwrap();
        let conflict: i64 = db
            .query_row(
                "SELECT count(*) FROM linkage_anomalies
                 WHERE kind='ip_conflict' AND subject_id='10.20.30.40' AND status='open'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(conflict, 1);
    }

    #[test]
    fn 异常可忽略并在对账中保持与恢复() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "PC1", &now);
        insert_client(&db, "c2", "PC2", &now);
        record_address_observation(
            &db,
            "c1",
            &["10.0.0.5".to_string()],
            &["AA:BB:CC:DD:EE:01".to_string()],
            &now,
        )
        .unwrap();
        record_address_observation(&db, "c2", &["10.0.0.5".to_string()], &[], &now).unwrap();
        reconcile(&db).unwrap();
        let id: i64 = db
            .query_row(
                "SELECT id FROM linkage_anomalies
                 WHERE kind='ip_conflict' AND subject_id='10.0.0.5'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let ignored = set_anomaly_status_sync(&db, id, true).unwrap();
        assert_eq!(ignored["status"], "ignored");
        reconcile(&db).unwrap();
        let status: String = db
            .query_row(
                "SELECT status FROM linkage_anomalies WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(status, "ignored");

        let listed = anomaly_list_value(&db, "ignored", 50).unwrap();
        let item = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == id)
            .unwrap();
        assert_eq!(item["subject_name"], "10.0.0.5");
        assert_eq!(item["detail"]["client_names"].as_array().unwrap().len(), 2);
        let open = anomaly_list_value(&db, "open", 50).unwrap();
        assert_eq!(open["items"].as_array().unwrap().len(), 0);

        set_anomaly_status_sync(&db, id, false).unwrap();
        reconcile(&db).unwrap();
        let status: String = db
            .query_row(
                "SELECT status FROM linkage_anomalies WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(status, "open");
        assert!(set_anomaly_status_sync(&db, 999_999, true).is_err());
    }

    #[test]
    fn 身份合并迁移手工关联并支持撤销() {
        let (_temp, mut db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "PC1", &now);
        insert_client(&db, "c2", "PC2", &now);
        insert_snapshot(&db, "c1", "SN-ABC-123456");
        insert_asset(&db, "a1", "IT-001", "台式机", "SN-ABC-123456", "张三");
        confirm_link_sync(
            &db,
            &ConfirmLinkRequest {
                client_id: "c1".into(),
                epandian_id: "a1".into(),
                scope: Some("host".into()),
                part_kind: None,
                serial: None,
            },
        )
        .unwrap();
        bind_address_sync(
            &db,
            &BindAddressRequest {
                client_id: "c1".into(),
                address: "10.1.1.1".into(),
                network_id: None,
                mac: Some("00:E0:4C:11:11:11".into()),
            },
        )
        .unwrap();

        let merge = crate::db::merge_identity(&mut db, "c1", "c2").unwrap();
        let (client_id, merged_from, state): (String, String, String) = db
            .query_row(
                "SELECT client_id, merged_from, state FROM device_asset_links
                 WHERE epandian_id='a1' AND state <> 'released'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (client_id.as_str(), merged_from.as_str(), state.as_str()),
            ("c2", "c1", "confirmed")
        );
        let (bound_client, bound_from, bound_state): (String, String, String) = db
            .query_row(
                "SELECT client_id, merged_from, state FROM device_ip_bindings
                 WHERE address='10.1.1.1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (
                bound_client.as_str(),
                bound_from.as_str(),
                bound_state.as_str()
            ),
            ("c2", "c1", "active")
        );
        let source_active: i64 = db
            .query_row(
                "SELECT (SELECT count(*) FROM device_asset_links WHERE client_id='c1' AND state <> 'released')
                      + (SELECT count(*) FROM device_ip_bindings WHERE client_id='c1' AND state <> 'released')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(source_active, 0);

        crate::db::undo_identity_merge(&mut db, merge).unwrap();
        let (client_id, merged_from, state): (String, String, String) = db
            .query_row(
                "SELECT client_id, merged_from, state FROM device_asset_links
                 WHERE epandian_id='a1' AND state <> 'released'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (client_id.as_str(), merged_from.as_str(), state.as_str()),
            ("c1", "", "confirmed")
        );
        let (bound_client, bound_state): (String, String) = db
            .query_row(
                "SELECT client_id, state FROM device_ip_bindings WHERE address='10.1.1.1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            (bound_client.as_str(), bound_state.as_str()),
            ("c1", "active")
        );
    }

    #[test]
    fn 软删除设备残留绑定释放并阻止继续上报() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "PC1", &now);
        insert_client(&db, "ghost", "GHOST", &now);
        db.execute(
            "UPDATE clients SET deleted_at=?1 WHERE client_id='ghost'",
            params![now],
        )
        .unwrap();
        record_address_observation(
            &db,
            "ghost",
            &["10.9.9.9".to_string()],
            &["AA:BB:CC:DD:EE:99".to_string()],
            &now,
        )
        .unwrap();
        reconcile(&db).unwrap();
        let state: String = db
            .query_row(
                "SELECT state FROM device_ip_bindings WHERE client_id='ghost' AND address='10.9.9.9'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(state, "released");

        let rejected = reject_deleted_client(&db, "ghost").unwrap_err();
        assert_eq!(rejected.status, StatusCode::GONE);
        assert!(reject_deleted_client(&db, "c1").is_ok());

        record_address_observation(&db, "c1", &["10.9.9.8".to_string()], &[], &now).unwrap();
        on_client_deleted(&db, "c1").unwrap();
        let remaining: i64 = db
            .query_row(
                "SELECT count(*) FROM device_ip_bindings WHERE client_id='c1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(remaining, 0);
    }

    #[test]
    fn 手动关联资产阻止重复占用并允许解除后重分配() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "DESKTOP-1", &now);
        insert_client(&db, "c2", "DESKTOP-2", &now);
        insert_asset(&db, "a1", "IT-001", "台式机", "SN-UNIQUE-001", "张三");
        let request = |client_id: &str| ConfirmLinkRequest {
            client_id: client_id.into(),
            epandian_id: "a1".into(),
            scope: Some("host".into()),
            part_kind: None,
            serial: None,
        };
        confirm_link_sync(&db, &request("c1")).unwrap();
        let conflict = confirm_link_sync(&db, &request("c2")).unwrap_err();
        assert_eq!(conflict.status, StatusCode::CONFLICT);
        assert!(conflict.message.contains("DESKTOP-1"));
        let linked_c2: i64 = db
            .query_row(
                "SELECT count(*) FROM device_asset_links
                 WHERE client_id='c2' AND epandian_id='a1' AND state='confirmed'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(linked_c2, 0);
        release_link_sync(
            &db,
            &ReleaseLinkRequest {
                client_id: "c1".into(),
                epandian_id: "a1".into(),
                scope: Some("host".into()),
                part_kind: None,
                serial: None,
            },
        )
        .unwrap();
        confirm_link_sync(&db, &request("c2")).unwrap();
        let owner: String = db
            .query_row(
                "SELECT client_id FROM device_asset_links
                 WHERE epandian_id='a1' AND scope='host' AND state='confirmed' AND source='manual'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(owner, "c2");
    }

    #[test]
    fn 已恢复异常禁止忽略或重新打开且列表总数不受截断() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "PC1", &now);
        insert_client(&db, "c2", "PC2", &now);
        record_address_observation(&db, "c1", &["10.0.0.9".into()], &[], &now).unwrap();
        record_address_observation(&db, "c2", &["10.0.0.9".into()], &[], &now).unwrap();
        reconcile(&db).unwrap();
        let id: i64 = db
            .query_row(
                "SELECT id FROM linkage_anomalies WHERE kind='ip_conflict'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        // 冲突消失后自动恢复为历史终态。
        db.execute(
            "UPDATE device_ip_bindings SET state='released' WHERE client_id='c2'",
            [],
        )
        .unwrap();
        reconcile(&db).unwrap();
        let status: String = db
            .query_row(
                "SELECT status FROM linkage_anomalies WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(status, "resolved");

        assert_eq!(
            set_anomaly_status_sync(&db, id, true).unwrap_err().status,
            StatusCode::CONFLICT
        );
        assert_eq!(
            set_anomaly_status_sync(&db, id, false).unwrap_err().status,
            StatusCode::CONFLICT
        );
        let listed = anomaly_list_value(&db, "all", 1).unwrap();
        assert_eq!(listed["items"].as_array().unwrap().len(), 1);
        assert_eq!(listed["total"], 1);
        assert_eq!(listed["truncated"], false);
    }

    #[test]
    fn 人工重绑地址保留虚拟网卡标记且不产生假冲突() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "PC1", &now);
        insert_client(&db, "c2", "PC2", &now);
        // VirtualBox Host-Only 的 MAC 前缀，名称被 Windows 重命名为普通以太网口。
        record_address_observation(
            &db,
            "c1",
            &["10.0.0.7".into()],
            &["08:00:27:11:22:33".into()],
            &now,
        )
        .unwrap();
        record_address_observation(&db, "c2", &["10.0.0.7".into()], &[], &now).unwrap();
        let bound = bind_address_sync(
            &db,
            &BindAddressRequest {
                client_id: "c1".into(),
                address: "10.0.0.7".into(),
                network_id: None,
                mac: None,
            },
        )
        .unwrap();
        assert_eq!(bound["virtual"], true);
        let (virtual_nic, source): (i64, String) = db
            .query_row(
                "SELECT virtual, source FROM device_ip_bindings
                 WHERE client_id='c1' AND address='10.0.0.7'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(virtual_nic, 1);
        assert_eq!(source, "manual");
        reconcile(&db).unwrap();
        let conflicts: i64 = db
            .query_row(
                "SELECT count(*) FROM linkage_anomalies
                 WHERE kind='ip_conflict' AND status='open'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(conflicts, 0);
    }

    #[test]
    fn 解除人工主机关联同步清理旧表回显() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "DESKTOP-1", &now);
        insert_snapshot(&db, "c1", "SN-ABC-123456");
        insert_asset(&db, "a1", "IT-001", "台式机", "SN-ABC-123456", "张三");
        db.execute(
            "INSERT INTO client_assets(client_id, asset_code, user_name, match_state, synced_at)
             VALUES('c1', 'IT-001', '张三', 'matched', 'now')",
            [],
        )
        .unwrap();
        confirm_link_sync(
            &db,
            &ConfirmLinkRequest {
                client_id: "c1".into(),
                epandian_id: "a1".into(),
                scope: Some("host".into()),
                part_kind: None,
                serial: None,
            },
        )
        .unwrap();
        let released = release_link_sync(
            &db,
            &ReleaseLinkRequest {
                client_id: "c1".into(),
                epandian_id: "a1".into(),
                scope: Some("host".into()),
                part_kind: None,
                serial: None,
            },
        )
        .unwrap();
        assert_eq!(released["auto_reattach"], false);
        let entity = device_entity_value(&db, "c1").unwrap();
        assert_eq!(entity["device"]["asset_code"], "");
        assert_eq!(entity["device"]["user_name"], "");

        // 人工确认解除后再次对账不会重新自动建议，直到序列号变化或人工重新关联。
        reconcile(&db).unwrap();
        let entity = device_entity_value(&db, "c1").unwrap();
        assert!(entity["host_assets"].as_array().unwrap().is_empty());
    }

    #[test]
    fn 解除自动建议关联后对账仍按序列号重新建议() {
        let (_temp, db) = temp_db();
        let now = now_rfc3339();
        insert_client(&db, "c1", "DESKTOP-1", &now);
        insert_snapshot(&db, "c1", "SN-ABC-123456");
        insert_asset(&db, "a1", "IT-001", "台式机", "SN-ABC-123456", "张三");
        reconcile(&db).unwrap();
        let released = release_link_sync(
            &db,
            &ReleaseLinkRequest {
                client_id: "c1".into(),
                epandian_id: "a1".into(),
                scope: Some("host".into()),
                part_kind: None,
                serial: None,
            },
        )
        .unwrap();
        assert_eq!(released["auto_reattach"], true);
        reconcile(&db).unwrap();
        let state: String = db
            .query_row(
                "SELECT state FROM device_asset_links
                 WHERE client_id='c1' AND epandian_id='a1' AND scope='host'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(state, "suggested");
    }
}
