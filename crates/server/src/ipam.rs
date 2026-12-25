//! 内置 IP 地址管理（IPAM）：网段、地址清单、冲突巡检、子网计算与探测任务。
//!
//! 所有数据存放在 furnace 同一个 SQLite 数据库的 `ipam_*` 表中，鉴权复用管理端 Basic 会话；
//! 不再依赖独立的 Python 服务或反向代理。

pub mod cidr;
mod scan;

use crate::api::{AppState, JsonPath, JsonQuery, audit};
use crate::error::ApiError;
use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
pub use cidr::Cidr;
use cidr::sort_key;
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MAX_HOSTS_PER_NETWORK: usize = 4094;
pub const MAX_SCAN_HOSTS: i64 = 1024;
const MAX_PAGE_SIZE: i64 = 5000;
const MAX_IMPORT_ROWS: usize = 5000;
const MAX_SUBNETS: usize = 256;
const STATUSES: [&str; 4] = ["available", "allocated", "reserved", "quarantine"];
const SCAN_DEADLINE_SECONDS: u64 = 150;

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

/// 创建 IPAM 表；随主数据库迁移一起执行，可重复调用。
pub fn migrate(connection: &Connection) -> Result<(), ApiError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS ipam_networks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            cidr TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL DEFAULT '',
            site TEXT NOT NULL DEFAULT '',
            vlan TEXT NOT NULL DEFAULT '',
            description TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS ipam_addresses (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            address TEXT NOT NULL,
            network_id INTEGER NOT NULL REFERENCES ipam_networks(id) ON DELETE CASCADE,
            status TEXT NOT NULL DEFAULT 'available',
            hostname TEXT NOT NULL DEFAULT '',
            owner TEXT NOT NULL DEFAULT '',
            notes TEXT NOT NULL DEFAULT '',
            mac TEXT NOT NULL DEFAULT '',
            probe_method TEXT NOT NULL DEFAULT '',
            updated_at TEXT NOT NULL,
            UNIQUE(network_id, address)
        );
        CREATE INDEX IF NOT EXISTS idx_ipam_addresses_network ON ipam_addresses(network_id);
        CREATE INDEX IF NOT EXISTS idx_ipam_addresses_status ON ipam_addresses(status);
        CREATE INDEX IF NOT EXISTS idx_ipam_addresses_address ON ipam_addresses(address);
        CREATE TABLE IF NOT EXISTS ipam_scan_tasks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            network_id INTEGER NOT NULL,
            cidr TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'queued',
            total INTEGER NOT NULL DEFAULT 0,
            scanned INTEGER NOT NULL DEFAULT 0,
            online INTEGER NOT NULL DEFAULT 0,
            idle INTEGER NOT NULL DEFAULT 0,
            skipped INTEGER NOT NULL DEFAULT 0,
            truncated INTEGER NOT NULL DEFAULT 0,
            results_json TEXT NOT NULL DEFAULT '[]',
            error TEXT,
            created_at TEXT NOT NULL,
            finished_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_ipam_scan_tasks_network ON ipam_scan_tasks(network_id);
        CREATE TABLE IF NOT EXISTS ipam_scan_schedules (
            network_id INTEGER PRIMARY KEY REFERENCES ipam_networks(id) ON DELETE CASCADE,
            enabled INTEGER NOT NULL DEFAULT 1,
            interval_minutes INTEGER NOT NULL DEFAULT 60,
            max_hosts INTEGER NOT NULL DEFAULT 1024,
            last_run_at TEXT,
            next_run_ts INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS ipam_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )?;
    // 服务重启时，上次进程遗留的排队/执行中任务不会再有人推进，标记为失败。
    connection.execute(
        "UPDATE ipam_scan_tasks SET status='failed', error='服务重启导致任务中断', finished_at=?1
         WHERE status IN ('queued','running')",
        params![now_rfc3339()],
    )?;
    Ok(())
}

fn validate_status(value: &str) -> Result<String, ApiError> {
    if STATUSES.contains(&value) {
        Ok(value.to_string())
    } else {
        Err(ApiError::bad_request(
            "状态无效，须为 available / allocated / reserved / quarantine",
        ))
    }
}

fn clean_text(value: &str, field: &str, max: usize) -> Result<String, ApiError> {
    let trimmed = value.trim();
    if trimmed.chars().count() > max {
        return Err(ApiError::bad_request(format!(
            "{field}不能超过 {max} 个字符"
        )));
    }
    if trimmed
        .chars()
        .any(|character| character.is_control() && character != '\n')
    {
        return Err(ApiError::bad_request(format!("{field}包含非法字符")));
    }
    Ok(trimmed.to_string())
}

fn normalize_ip(value: &str) -> Result<String, ApiError> {
    let text = value.trim();
    text.parse::<std::net::IpAddr>()
        .map(|address| address.to_string())
        .map_err(|_| ApiError::bad_request("IP 地址无效"))
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn get_setting(db: &Connection, key: &str, default: &str) -> Result<String, ApiError> {
    let value: Option<String> = db
        .query_row(
            "SELECT value FROM ipam_settings WHERE key=?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?;
    Ok(value.unwrap_or_else(|| default.to_string()))
}

fn set_setting(db: &Connection, key: &str, value: &str) -> Result<(), ApiError> {
    db.execute(
        "INSERT INTO ipam_settings(key,value,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
        params![key, value, now_rfc3339()],
    )?;
    Ok(())
}

// ----------------------------- 请求体 -----------------------------

#[derive(Deserialize)]
pub struct NetworkBody {
    cidr: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    site: String,
    #[serde(default)]
    vlan: String,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
pub struct AddressQuery {
    network_id: Option<i64>,
    status: Option<String>,
    search: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

fn default_status() -> String {
    "available".into()
}

#[derive(Deserialize)]
pub struct AddressBody {
    status: String,
    #[serde(default)]
    hostname: String,
    #[serde(default)]
    owner: String,
    #[serde(default)]
    notes: String,
    mac: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateAddressBody {
    address: String,
    network_id: i64,
    #[serde(default = "default_status")]
    status: String,
    #[serde(default)]
    hostname: String,
    #[serde(default)]
    owner: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    mac: String,
}

#[derive(Deserialize)]
pub struct BulkBody {
    ids: Vec<i64>,
    status: String,
}

#[derive(Deserialize)]
pub struct ImportBody {
    network_id: i64,
    content: String,
    #[serde(default = "default_status")]
    status: String,
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize)]
pub struct SubnetBody {
    cidr: String,
    new_prefix: Option<u8>,
    count: Option<i64>,
}

#[derive(Deserialize)]
pub struct ScanQuery {
    max_hosts: Option<i64>,
}

#[derive(Deserialize)]
pub struct TaskListQuery {
    limit: Option<i64>,
}

fn default_true() -> bool {
    true
}
fn default_interval() -> i64 {
    60
}
fn default_scan_hosts() -> i64 {
    MAX_SCAN_HOSTS
}

#[derive(Deserialize)]
pub struct ScheduleBody {
    network_id: i64,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default = "default_interval")]
    interval_minutes: i64,
    #[serde(default = "default_scan_hosts")]
    max_hosts: i64,
}

#[derive(Deserialize)]
pub struct ThresholdBody {
    network_id: i64,
    threshold: i64,
}

// ----------------------------- 响应结构 -----------------------------

#[derive(Serialize)]
struct NetworkOut {
    id: i64,
    cidr: String,
    name: String,
    site: String,
    vlan: String,
    description: String,
    created_at: String,
    total: i64,
    used: i64,
    quarantine: i64,
}

#[derive(Serialize)]
struct AddressOut {
    id: i64,
    address: String,
    network_id: i64,
    network: String,
    status: String,
    hostname: String,
    owner: String,
    notes: String,
    mac: String,
    probe_method: String,
    updated_at: String,
}

// ----------------------------- 总览 -----------------------------

pub async fn dashboard(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let result = state
        .with_database(|db| {
            let networks: i64 =
                db.query_row("SELECT COUNT(*) FROM ipam_networks", [], |row| row.get(0))?;
            let total: i64 =
                db.query_row("SELECT COUNT(*) FROM ipam_addresses", [], |row| row.get(0))?;
            let mut statement =
                db.prepare("SELECT status, COUNT(*) FROM ipam_addresses GROUP BY status")?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut by_status = serde_json::Map::new();
            for (status, count) in rows {
                by_status.insert(status, json!(count));
            }
            let count_of = |key: &str| {
                by_status
                    .get(key)
                    .and_then(Value::as_i64)
                    .unwrap_or_default()
            };
            let used = count_of("allocated") + count_of("reserved");
            let utilization = if total > 0 {
                ((used as f64 / total as f64) * 1000.0).round() / 10.0
            } else {
                0.0
            };
            Ok::<_, ApiError>(json!({
                "networks": networks,
                "addresses": total,
                "used": used,
                "available": count_of("available"),
                "reserved": count_of("reserved"),
                "quarantine": count_of("quarantine"),
                "utilization": utilization,
                "by_status": Value::Object(by_status),
                "statuses": STATUSES,
            }))
        })
        .await?;
    Ok(Json(result))
}

// ----------------------------- 网段 -----------------------------

pub async fn list_networks(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let rows = state
        .with_database(|db| {
            let mut statement = db.prepare(
                "SELECT n.id, n.cidr, n.name, n.site, n.vlan, n.description, n.created_at,
                        (SELECT COUNT(*) FROM ipam_addresses a WHERE a.network_id = n.id) AS total,
                        (SELECT COUNT(*) FROM ipam_addresses a WHERE a.network_id = n.id AND a.status IN ('allocated','reserved')) AS used,
                        (SELECT COUNT(*) FROM ipam_addresses a WHERE a.network_id = n.id AND a.status = 'quarantine') AS quarantine
                 FROM ipam_networks n ORDER BY n.id DESC",
            )?;
            let items = statement
                .query_map([], |row| {
                    Ok(NetworkOut {
                        id: row.get(0)?,
                        cidr: row.get(1)?,
                        name: row.get(2)?,
                        site: row.get(3)?,
                        vlan: row.get(4)?,
                        description: row.get(5)?,
                        created_at: row.get(6)?,
                        total: row.get(7)?,
                        used: row.get(8)?,
                        quarantine: row.get(9)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok::<_, ApiError>(json!({ "items": items }))
        })
        .await?;
    Ok(Json(rows))
}

pub async fn create_network(
    State(state): State<AppState>,
    Json(body): Json<NetworkBody>,
) -> Result<Json<Value>, ApiError> {
    let cidr = Cidr::parse(&body.cidr).map_err(ApiError::bad_request)?;
    let name = clean_text(&body.name, "名称", 128)?;
    let site = clean_text(&body.site, "站点", 128)?;
    let vlan = clean_text(&body.vlan, "VLAN", 64)?;
    let description = clean_text(&body.description, "描述", 500)?;
    let (hosts, truncated) = cidr.hosts(MAX_HOSTS_PER_NETWORK);
    let created_at = now_rfc3339();
    let result = state
        .with_database(move |db| {
            let existing: Vec<String> = db
                .prepare("SELECT cidr FROM ipam_networks")?
                .query_map([], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let overlaps: Vec<String> = existing
                .into_iter()
                .filter(|text| {
                    Cidr::parse(text)
                        .map(|other| other.overlaps(&cidr))
                        .unwrap_or(false)
                })
                .collect();
            let cidr_text = cidr.to_string();
            let transaction = db.unchecked_transaction()?;
            let exists: bool = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM ipam_networks WHERE cidr=?1)",
                params![cidr_text],
                |row| row.get(0),
            )?;
            if exists {
                return Err(ApiError::new(StatusCode::CONFLICT, "网段已存在"));
            }
            transaction.execute(
                "INSERT INTO ipam_networks(cidr,name,site,vlan,description,created_at)
                 VALUES(?1,?2,?3,?4,?5,?6)",
                params![cidr_text, name, site, vlan, description, created_at],
            )?;
            let network_id = transaction.last_insert_rowid();
            {
                let mut insert = transaction.prepare(
                    "INSERT OR IGNORE INTO ipam_addresses(address,network_id,status,updated_at)
                     VALUES(?1,?2,'available',?3)",
                )?;
                for host in &hosts {
                    insert.execute(params![host.to_string(), network_id, created_at])?;
                }
            }
            transaction.commit()?;
            audit(
                db,
                "ipam.network.create",
                &cidr_text,
                &format!(
                    "{} 台主机{}",
                    hosts.len(),
                    if truncated { "（已截断）" } else { "" }
                ),
            )?;
            Ok(json!({
                "id": network_id,
                "cidr": cidr_text,
                "hosts_created": hosts.len(),
                "truncated": truncated,
                "overlaps": overlaps,
            }))
        })
        .await?;
    Ok(Json(result))
}

pub async fn update_network(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
    Json(body): Json<NetworkBody>,
) -> Result<Json<Value>, ApiError> {
    let cidr = Cidr::parse(&body.cidr).map_err(ApiError::bad_request)?;
    let name = clean_text(&body.name, "名称", 128)?;
    let site = clean_text(&body.site, "站点", 128)?;
    let vlan = clean_text(&body.vlan, "VLAN", 64)?;
    let description = clean_text(&body.description, "描述", 500)?;
    let result = state
        .with_database(move |db| {
            let cidr_text = cidr.to_string();
            let duplicated: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM ipam_networks WHERE cidr=?1 AND id<>?2)",
                params![cidr_text, id],
                |row| row.get(0),
            )?;
            if duplicated {
                return Err(ApiError::new(StatusCode::CONFLICT, "网段已存在"));
            }
            let updated = db.execute(
                "UPDATE ipam_networks SET cidr=?1, name=?2, site=?3, vlan=?4, description=?5 WHERE id=?6",
                params![cidr_text, name, site, vlan, description, id],
            )?;
            if updated == 0 {
                return Err(ApiError::not_found("网段"));
            }
            audit(db, "ipam.network.update", &cidr_text, &format!("id={id}"))?;
            Ok(json!({ "updated": id }))
        })
        .await?;
    Ok(Json(result))
}

pub async fn delete_network(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    let result = state
        .with_database(move |db| {
            let cidr: Option<String> = db
                .query_row(
                    "SELECT cidr FROM ipam_networks WHERE id=?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(cidr) = cidr else {
                return Err(ApiError::not_found("网段"));
            };
            let transaction = db.unchecked_transaction()?;
            transaction.execute(
                "DELETE FROM ipam_addresses WHERE network_id=?1",
                params![id],
            )?;
            transaction.execute(
                "DELETE FROM ipam_scan_schedules WHERE network_id=?1",
                params![id],
            )?;
            transaction.execute("DELETE FROM ipam_networks WHERE id=?1", params![id])?;
            transaction.commit()?;
            audit(db, "ipam.network.delete", &cidr, &format!("id={id}"))?;
            Ok(json!({ "deleted": id }))
        })
        .await?;
    Ok(Json(result))
}

pub async fn network_overlaps(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let items = state
        .with_database(|db| {
            let mut statement = db.prepare("SELECT id, cidr FROM ipam_networks ORDER BY id")?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let parsed: Vec<(i64, String, Option<Cidr>)> = rows
                .into_iter()
                .map(|(id, cidr)| {
                    let parsed = Cidr::parse(&cidr).ok();
                    (id, cidr, parsed)
                })
                .collect();
            let mut overlaps = Vec::new();
            for left in 0..parsed.len() {
                for right in (left + 1)..parsed.len() {
                    let (Some(a), Some(b)) = (&parsed[left].2, &parsed[right].2) else {
                        continue;
                    };
                    if a.overlaps(b) {
                        overlaps.push(json!({
                            "a": parsed[left].1,
                            "b": parsed[right].1,
                            "a_id": parsed[left].0,
                            "b_id": parsed[right].0,
                            "relationship": a.relationship(b),
                        }));
                    }
                }
            }
            Ok::<_, ApiError>(overlaps)
        })
        .await?;
    Ok(Json(Value::Array(items)))
}

// ----------------------------- IP 地址 -----------------------------

struct AddressFilter {
    conditions: Vec<&'static str>,
    values: Vec<SqlValue>,
}

fn address_filter(query: &AddressQuery) -> AddressFilter {
    let mut conditions: Vec<&'static str> = Vec::new();
    let mut values: Vec<SqlValue> = Vec::new();
    if let Some(network_id) = query.network_id {
        conditions.push("a.network_id = ?");
        values.push(SqlValue::Integer(network_id));
    }
    if let Some(status) = query.status.as_deref()
        && !status.is_empty()
    {
        conditions.push("a.status = ?");
        values.push(SqlValue::Text(status.to_string()));
    }
    if let Some(search) = query.search.as_deref()
        && !search.trim().is_empty()
    {
        let pattern = format!("%{}%", escape_like(search.trim()));
        conditions.push(
            "(a.address LIKE ? ESCAPE '\\' OR a.hostname LIKE ? ESCAPE '\\' OR a.owner LIKE ? ESCAPE '\\' OR a.mac LIKE ? ESCAPE '\\')",
        );
        for _ in 0..4 {
            values.push(SqlValue::Text(pattern.clone()));
        }
    }
    AddressFilter { conditions, values }
}

pub async fn list_addresses(
    State(state): State<AppState>,
    JsonQuery(query): JsonQuery<AddressQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = query.limit.unwrap_or(500).clamp(1, MAX_PAGE_SIZE) as usize;
    let offset = query.offset.unwrap_or(0).max(0) as usize;
    let result = state
        .with_database(move |db| {
            let filter = address_filter(&query);
            let where_clause = if filter.conditions.is_empty() {
                String::new()
            } else {
                format!(" WHERE {}", filter.conditions.join(" AND "))
            };
            let sql = format!(
                "SELECT a.id, a.address, a.network_id, COALESCE(n.cidr,''), a.status, a.hostname,
                        a.owner, a.notes, a.mac, a.probe_method, a.updated_at
                 FROM ipam_addresses a LEFT JOIN ipam_networks n ON n.id = a.network_id{where_clause}"
            );
            let mut statement = db.prepare(&sql)?;
            let mut rows = statement
                .query_map(params_from_iter(filter.values.iter()), |row| {
                    Ok(AddressOut {
                        id: row.get(0)?,
                        address: row.get(1)?,
                        network_id: row.get(2)?,
                        network: row.get(3)?,
                        status: row.get(4)?,
                        hostname: row.get(5)?,
                        owner: row.get(6)?,
                        notes: row.get(7)?,
                        mac: row.get(8)?,
                        probe_method: row.get(9)?,
                        updated_at: row.get(10)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows.sort_by_key(|row| sort_key(&row.address));
            let total = rows.len();
            let page_rows: Vec<AddressOut> = rows.into_iter().skip(offset).take(limit).collect();
            let addresses: Vec<String> = page_rows.iter().map(|row| row.address.clone()).collect();
            let links = crate::linkage::address_links(db, &addresses)?;
            let items: Vec<Value> = page_rows
                .into_iter()
                .map(|row| {
                    let address = row.address.clone();
                    let mut value = serde_json::to_value(&row).map_err(ApiError::internal)?;
                    if let Some(link) = links.get(&address)
                        && let Some(object) = value.as_object_mut()
                    {
                        object.insert("link".into(), link.clone());
                    }
                    Ok::<_, ApiError>(value)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok::<_, ApiError>(json!({ "items": items, "total": total }))
        })
        .await?;
    Ok(Json(result))
}

pub async fn create_address(
    State(state): State<AppState>,
    Json(body): Json<CreateAddressBody>,
) -> Result<Json<Value>, ApiError> {
    let address = normalize_ip(&body.address)?;
    let status = validate_status(&body.status)?;
    let hostname = clean_text(&body.hostname, "主机名", 256)?;
    let owner = clean_text(&body.owner, "使用人", 128)?;
    let notes = clean_text(&body.notes, "备注", 1000)?;
    let mac = clean_text(&body.mac, "MAC 地址", 32)?;
    let parsed: std::net::IpAddr = address
        .parse()
        .map_err(|_| ApiError::bad_request("IP 地址无效"))?;
    let result = state
        .with_database(move |db| {
            let cidr_text: Option<String> = db
                .query_row(
                    "SELECT cidr FROM ipam_networks WHERE id=?1",
                    params![body.network_id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(cidr_text) = cidr_text else {
                return Err(ApiError::not_found("网段"));
            };
            let cidr = Cidr::parse(&cidr_text).map_err(ApiError::bad_request)?;
            if !cidr.contains(parsed) {
                return Err(ApiError::bad_request("IP 地址不在所选网段内"));
            }
            let conflict: Option<String> = db
                .query_row(
                    "SELECT n.cidr FROM ipam_addresses a JOIN ipam_networks n ON n.id=a.network_id
                     WHERE a.address=?1 AND a.network_id<>?2 LIMIT 1",
                    params![address, body.network_id],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(other) = conflict {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    format!("该 IP 已存在于网段 {other}"),
                ));
            }
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM ipam_addresses WHERE network_id=?1 AND address=?2)",
                params![body.network_id, address],
                |row| row.get(0),
            )?;
            if exists {
                return Err(ApiError::new(StatusCode::CONFLICT, "该网段已存在此 IP"));
            }
            let now = now_rfc3339();
            db.execute(
                "INSERT INTO ipam_addresses(address,network_id,status,hostname,owner,notes,mac,updated_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                params![address, body.network_id, status, hostname, owner, notes, mac, now],
            )?;
            let id = db.last_insert_rowid();
            audit(
                db,
                "ipam.address.create",
                &address,
                &format!("network={}", body.network_id),
            )?;
            Ok(json!({ "id": id, "address": address }))
        })
        .await?;
    Ok(Json(result))
}

pub async fn update_address(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
    Json(body): Json<AddressBody>,
) -> Result<Json<Value>, ApiError> {
    let status = validate_status(&body.status)?;
    let hostname = clean_text(&body.hostname, "主机名", 256)?;
    let owner = clean_text(&body.owner, "使用人", 128)?;
    let notes = clean_text(&body.notes, "备注", 1000)?;
    let mac = match body.mac {
        Some(value) => Some(clean_text(&value, "MAC 地址", 32)?),
        None => None,
    };
    let result = state
        .with_database(move |db| {
            let updated = db.execute(
                "UPDATE ipam_addresses SET status=?1, hostname=?2, owner=?3, notes=?4,
                    mac=CASE WHEN ?5 IS NULL THEN mac ELSE ?5 END, updated_at=?6
                 WHERE id=?7",
                params![status, hostname, owner, notes, mac, now_rfc3339(), id],
            )?;
            if updated == 0 {
                return Err(ApiError::not_found("IP 地址"));
            }
            audit(db, "ipam.address.update", &format!("id={id}"), &status)?;
            Ok(json!({ "updated": id }))
        })
        .await?;
    Ok(Json(result))
}

pub async fn bulk_update(
    State(state): State<AppState>,
    Json(body): Json<BulkBody>,
) -> Result<Json<Value>, ApiError> {
    if body.ids.is_empty() {
        return Err(ApiError::bad_request("未选择任何地址"));
    }
    if body.ids.len() > MAX_PAGE_SIZE as usize {
        return Err(ApiError::bad_request("一次批量修改的地址数量过多"));
    }
    let status = validate_status(&body.status)?;
    let result = state
        .with_database(move |db| {
            let transaction = db.unchecked_transaction()?;
            let now = now_rfc3339();
            let mut updated = 0_usize;
            for id in body.ids {
                updated += transaction.execute(
                    "UPDATE ipam_addresses SET status=?1, updated_at=?2 WHERE id=?3",
                    params![status, now, id],
                )?;
            }
            transaction.commit()?;
            audit(
                db,
                "ipam.address.bulk",
                &status,
                &format!("updated={updated}"),
            )?;
            Ok(json!({ "updated": updated }))
        })
        .await?;
    Ok(Json(result))
}

pub async fn address_conflicts(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let items = state
        .with_database(|db| {
            let mut statement = db.prepare(
                "SELECT a.address, GROUP_CONCAT(n.cidr), GROUP_CONCAT(a.id), COUNT(*)
                 FROM ipam_addresses a JOIN ipam_networks n ON n.id = a.network_id
                 GROUP BY a.address HAVING COUNT(*) > 1 ORDER BY a.address",
            )?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let items: Vec<Value> = rows
                .into_iter()
                .map(|(address, networks, ids, count)| {
                    let networks: Vec<String> = networks
                        .unwrap_or_default()
                        .split(',')
                        .filter(|item| !item.is_empty())
                        .map(ToString::to_string)
                        .collect();
                    let ids: Vec<i64> = ids
                        .unwrap_or_default()
                        .split(',')
                        .filter_map(|item| item.parse::<i64>().ok())
                        .collect();
                    json!({ "address": address, "count": count, "networks": networks, "ids": ids })
                })
                .collect();
            Ok::<_, ApiError>(items)
        })
        .await?;
    Ok(Json(Value::Array(items)))
}

pub async fn subnet_calculate(
    State(_state): State<AppState>,
    Json(body): Json<SubnetBody>,
) -> Result<Json<Value>, ApiError> {
    let network = Cidr::parse(&body.cidr).map_err(ApiError::bad_request)?;
    let prefix = if let Some(new_prefix) = body.new_prefix {
        if new_prefix < network.prefix() || new_prefix > network.max_prefix() {
            return Err(ApiError::bad_request("新前缀长度无效"));
        }
        let bits = new_prefix - network.prefix();
        if bits >= 16 || (1_u32 << bits) > MAX_SUBNETS as u32 {
            return Err(ApiError::bad_request(format!(
                "子网数量超过上限 {MAX_SUBNETS}"
            )));
        }
        new_prefix
    } else if let Some(count) = body.count {
        let count = count.clamp(1, MAX_SUBNETS as i64) as u32;
        let bits = if count <= 1 {
            0
        } else {
            (count - 1).ilog2() + 1
        };
        network
            .prefix()
            .checked_add(bits as u8)
            .filter(|prefix| *prefix <= network.max_prefix())
            .ok_or_else(|| ApiError::bad_request("子网划分数量超出地址空间"))?
    } else {
        return Err(ApiError::bad_request("请提供 new_prefix 或 count"));
    };
    let (subnets, _) = network
        .subnets(prefix, MAX_SUBNETS)
        .map_err(ApiError::bad_request)?;
    let subnets: Vec<String> = subnets.iter().map(ToString::to_string).collect();
    Ok(Json(json!({
        "parent": network.to_string(),
        "new_prefix": prefix,
        "count": subnets.len(),
        "subnets": subnets,
    })))
}

pub async fn import_addresses(
    State(state): State<AppState>,
    Json(body): Json<ImportBody>,
) -> Result<Json<Value>, ApiError> {
    if body.content.len() > 2 * 1024 * 1024 {
        return Err(ApiError::bad_request("导入内容过大"));
    }
    let default_status = validate_status(&body.status)?;
    let result = state
        .with_database(move |db| {
            let cidr_text: Option<String> = db
                .query_row(
                    "SELECT cidr FROM ipam_networks WHERE id=?1",
                    params![body.network_id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(cidr_text) = cidr_text else {
                return Err(ApiError::not_found("网段"));
            };
            let network = Cidr::parse(&cidr_text).map_err(ApiError::bad_request)?;
            let mut lines: Vec<String> = body
                .content
                .replace('\r', "")
                .split('\n')
                .map(|line| line.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect();
            if let Some(first) = lines.first() {
                let lowered = first.to_ascii_lowercase();
                if lowered.starts_with("ip address")
                    || lowered.starts_with("ip,")
                    || lowered.starts_with("ip;")
                {
                    lines.remove(0);
                }
            }
            if lines.is_empty() || lines.len() > MAX_IMPORT_ROWS {
                return Err(ApiError::bad_request(format!(
                    "内容为空或行数超过上限 {MAX_IMPORT_ROWS}"
                )));
            }
            let now = now_rfc3339();
            let transaction = db.unchecked_transaction()?;
            let mut added = 0_i64;
            let mut skipped = 0_i64;
            let mut invalid = 0_i64;
            let mut samples: Vec<Value> = Vec::new();
            for line in lines {
                let parts: Vec<&str> = line
                    .split([',', ';', '\t'])
                    .collect();
                let raw = parts.first().copied().unwrap_or("").trim();
                let Ok(parsed) = raw.parse::<std::net::IpAddr>() else {
                    invalid += 1;
                    if samples.len() < 10 {
                        samples.push(json!({ "value": raw, "reason": "invalid IP" }));
                    }
                    continue;
                };
                let address = parsed.to_string();
                if !network.contains(parsed) {
                    invalid += 1;
                    if samples.len() < 10 {
                        samples.push(json!({ "value": address, "reason": "outside network" }));
                    }
                    continue;
                }
                let status = parts
                    .get(1)
                    .map(|value| value.trim())
                    .filter(|value| STATUSES.contains(value))
                    .map(ToString::to_string)
                    .unwrap_or_else(|| default_status.clone());
                let field = |index: usize| -> String {
                    parts
                        .get(index)
                        .map(|value| value.trim().to_string())
                        .unwrap_or_default()
                        .chars()
                        .take(256)
                        .collect()
                };
                let hostname = field(2);
                let owner = field(3);
                let notes = field(4);
                let conflict: Option<String> = transaction
                    .query_row(
                        "SELECT n.cidr FROM ipam_addresses a JOIN ipam_networks n ON n.id=a.network_id
                         WHERE a.address=?1 AND a.network_id<>?2 LIMIT 1",
                        params![address, body.network_id],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(other) = conflict {
                    skipped += 1;
                    if samples.len() < 10 {
                        samples.push(
                            json!({ "value": address, "reason": format!("conflict with {other}") }),
                        );
                    }
                    continue;
                }
                let existing: Option<i64> = transaction
                    .query_row(
                        "SELECT id FROM ipam_addresses WHERE network_id=?1 AND address=?2",
                        params![body.network_id, address],
                        |row| row.get(0),
                    )
                    .optional()?;
                if existing.is_some() && !body.overwrite {
                    skipped += 1;
                    if samples.len() < 10 {
                        samples.push(json!({ "value": address, "reason": "exists" }));
                    }
                    continue;
                }
                if let Some(id) = existing {
                    transaction.execute(
                        "UPDATE ipam_addresses SET status=?1, hostname=?2, owner=?3, notes=?4, updated_at=?5 WHERE id=?6",
                        params![status, hostname, owner, notes, now, id],
                    )?;
                } else {
                    transaction.execute(
                        "INSERT INTO ipam_addresses(address,network_id,status,hostname,owner,notes,updated_at)
                         VALUES(?1,?2,?3,?4,?5,?6,?7)",
                        params![address, body.network_id, status, hostname, owner, notes, now],
                    )?;
                }
                added += 1;
            }
            transaction.commit()?;
            audit(
                db,
                "ipam.addresses.import",
                &cidr_text,
                &format!("added={added} skipped={skipped} invalid={invalid}"),
            )?;
            Ok(json!({
                "added": added,
                "skipped": skipped,
                "invalid": invalid,
                "samples": samples,
            }))
        })
        .await?;
    Ok(Json(result))
}

fn csv_cell(value: &str) -> String {
    let guarded = if matches!(
        value.chars().next(),
        Some('=' | '+' | '-' | '@' | '\t' | '\r')
    ) {
        format!("'{value}")
    } else {
        value.to_string()
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

pub async fn export_addresses(
    State(state): State<AppState>,
    JsonQuery(query): JsonQuery<AddressQuery>,
) -> Result<Response, ApiError> {
    let csv = state
        .with_database(move |db| {
            let filter = address_filter(&query);
            let where_clause = if filter.conditions.is_empty() {
                String::new()
            } else {
                format!(" WHERE {}", filter.conditions.join(" AND "))
            };
            let sql = format!(
                "SELECT a.address, a.network_id, COALESCE(n.cidr,''), a.status, a.hostname, a.owner,
                        a.mac, a.probe_method, a.notes, a.updated_at
                 FROM ipam_addresses a LEFT JOIN ipam_networks n ON n.id = a.network_id{where_clause}"
            );
            let mut statement = db.prepare(&sql)?;
            let mut rows = statement
                .query_map(params_from_iter(filter.values.iter()), |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                        row.get::<_, String>(8)?,
                        row.get::<_, String>(9)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows.sort_by_key(|row| sort_key(&row.0));
            let mut output = String::from("\u{feff}");
            output.push_str("IP Address,Network ID,Network,Status,Hostname,Owner,MAC Address,Probe Method,Notes,Updated At\r\n");
            for (
                address,
                network_id,
                network,
                status,
                hostname,
                owner,
                mac,
                method,
                notes,
                updated,
            ) in rows
            {
                let cells = [
                    address,
                    network_id.to_string(),
                    network,
                    status,
                    hostname,
                    owner,
                    mac,
                    method,
                    notes,
                    updated,
                ];
                let line: Vec<String> = cells.iter().map(|cell| csv_cell(cell)).collect();
                output.push_str(&line.join(","));
                output.push_str("\r\n");
            }
            Ok::<_, ApiError>(output)
        })
        .await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"ip-addresses.csv\"",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        csv,
    )
        .into_response())
}

// ----------------------------- 容量阈值 -----------------------------

pub async fn list_thresholds(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let items = state
        .with_database(|db| {
            let mut statement =
                db.prepare("SELECT id, cidr, name FROM ipam_networks ORDER BY id")?;
            let networks = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut items = Vec::new();
            for (id, cidr, name) in networks {
                let threshold: i64 = get_setting(db, &format!("threshold:{id}"), "80")?
                    .parse()
                    .unwrap_or(80);
                items.push(json!({
                    "network_id": id,
                    "cidr": cidr,
                    "name": name,
                    "threshold": threshold,
                }));
            }
            Ok::<_, ApiError>(items)
        })
        .await?;
    Ok(Json(Value::Array(items)))
}

pub async fn save_threshold(
    State(state): State<AppState>,
    Json(body): Json<ThresholdBody>,
) -> Result<Json<Value>, ApiError> {
    if !(1..=100).contains(&body.threshold) {
        return Err(ApiError::bad_request("阈值必须在 1 到 100 之间"));
    }
    let result = state
        .with_database(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM ipam_networks WHERE id=?1)",
                params![body.network_id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(ApiError::not_found("网段"));
            }
            set_setting(
                db,
                &format!("threshold:{}", body.network_id),
                &body.threshold.to_string(),
            )?;
            audit(
                db,
                "ipam.threshold.save",
                &format!("network={}", body.network_id),
                &body.threshold.to_string(),
            )?;
            Ok(json!({ "network_id": body.network_id, "threshold": body.threshold }))
        })
        .await?;
    Ok(Json(result))
}

pub async fn capacity_alerts(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let alerts = state
        .with_database(|db| {
            let mut statement = db.prepare(
                "SELECT n.id, n.cidr, n.name,
                        (SELECT COUNT(*) FROM ipam_addresses a WHERE a.network_id = n.id) AS total,
                        (SELECT COUNT(*) FROM ipam_addresses a WHERE a.network_id = n.id AND a.status IN ('allocated','reserved')) AS used
                 FROM ipam_networks n ORDER BY n.id",
            )?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut alerts = Vec::new();
            for (network_id, cidr, name, total, used) in rows {
                let threshold: i64 = get_setting(db, &format!("threshold:{network_id}"), "80")?
                    .parse()
                    .unwrap_or(80);
                let percent = if total > 0 {
                    ((used as f64 / total as f64) * 1000.0).round() / 10.0
                } else {
                    0.0
                };
                if percent >= threshold as f64 {
                    alerts.push(json!({
                        "network_id": network_id,
                        "cidr": cidr,
                        "name": name,
                        "used": used,
                        "total": total,
                        "percent": percent,
                        "threshold": threshold,
                    }));
                }
            }
            Ok::<_, ApiError>(alerts)
        })
        .await?;
    Ok(Json(Value::Array(alerts)))
}

// ----------------------------- 探测任务 -----------------------------

fn read_task(db: &Connection, id: i64) -> Result<Option<Value>, ApiError> {
    let row = db
        .query_row(
            "SELECT id, network_id, cidr, status, total, scanned, online, idle, skipped, truncated,
                    results_json, error, created_at, finished_at
             FROM ipam_scan_tasks WHERE id=?1",
            params![id],
            |row| {
                let total: i64 = row.get(4)?;
                let scanned: i64 = row.get(5)?;
                let results_json: String = row.get(10)?;
                let results: Value =
                    serde_json::from_str(&results_json).unwrap_or_else(|_| json!([]));
                let progress = if total > 0 {
                    ((scanned as f64 / total as f64) * 1000.0).round() / 10.0
                } else {
                    0.0
                };
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "network_id": row.get::<_, i64>(1)?,
                    "cidr": row.get::<_, String>(2)?,
                    "status": row.get::<_, String>(3)?,
                    "total": total,
                    "scanned": scanned,
                    "online": row.get::<_, i64>(6)?,
                    "idle": row.get::<_, i64>(7)?,
                    "skipped": row.get::<_, i64>(8)?,
                    "truncated": row.get::<_, i64>(9)? != 0,
                    "results": results,
                    "error": row.get::<_, Option<String>>(11)?,
                    "created_at": row.get::<_, String>(12)?,
                    "finished_at": row.get::<_, Option<String>>(13)?,
                    "progress": progress,
                }))
            },
        )
        .optional()?;
    Ok(row)
}

pub async fn scan_sync(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
    JsonQuery(query): JsonQuery<ScanQuery>,
) -> Result<Json<Value>, ApiError> {
    let cidr: Option<String> = state
        .with_database(move |db| {
            Ok::<Option<String>, ApiError>(
                db.query_row(
                    "SELECT cidr FROM ipam_networks WHERE id=?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()?,
            )
        })
        .await?;
    let Some(cidr) = cidr else {
        return Err(ApiError::not_found("网段"));
    };
    let max_hosts = query
        .max_hosts
        .unwrap_or(MAX_SCAN_HOSTS)
        .clamp(1, MAX_SCAN_HOSTS) as usize;
    let task_id = scan::start_scan_task(&state, id, max_hosts).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(SCAN_DEADLINE_SECONDS + 30);
    loop {
        let task = state
            .with_database(move |db| read_task(db, task_id))
            .await?;
        let Some(task) = task else {
            return Err(ApiError::internal("扫描任务丢失"));
        };
        let status = task["status"].as_str().unwrap_or_default().to_string();
        if status == "done" || status == "failed" {
            if status == "failed" {
                let message = task["error"].as_str().unwrap_or("未知错误");
                return Err(ApiError::internal(format!("扫描失败：{message}")));
            }
            let mut results = task["results"].as_array().cloned().unwrap_or_default();
            results.sort_by_key(|item| sort_key(item["address"].as_str().unwrap_or_default()));
            let result = json!({
                "network_id": id,
                "cidr": cidr,
                "scanned": task["scanned"],
                "online": task["online"],
                "idle": task["idle"],
                "skipped": task["skipped"],
                "truncated": task["truncated"],
                "task_id": task_id,
                "results": results,
            });
            let detail = format!("task {task_id}");
            state
                .with_database(move |db| {
                    audit(db, "ipam.scan.sync", &cidr, &detail)?;
                    Ok::<(), ApiError>(())
                })
                .await?;
            return Ok(Json(result));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(ApiError::internal("扫描超时"));
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

pub async fn scan_async(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
    JsonQuery(query): JsonQuery<ScanQuery>,
) -> Result<Json<Value>, ApiError> {
    let cidr: Option<String> = state
        .with_database(move |db| {
            Ok::<Option<String>, ApiError>(
                db.query_row(
                    "SELECT cidr FROM ipam_networks WHERE id=?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()?,
            )
        })
        .await?;
    let Some(cidr) = cidr else {
        return Err(ApiError::not_found("网段"));
    };
    let max_hosts = query
        .max_hosts
        .unwrap_or(MAX_SCAN_HOSTS)
        .clamp(1, MAX_SCAN_HOSTS) as usize;
    let task_id = scan::start_scan_task(&state, id, max_hosts).await?;
    let detail = format!("task {task_id}");
    state
        .with_database(move |db| {
            audit(db, "ipam.scan.async", &cidr, &detail)?;
            Ok::<(), ApiError>(())
        })
        .await?;
    Ok(Json(json!({ "task_id": task_id, "status": "queued" })))
}

pub async fn list_scan_tasks(
    State(state): State<AppState>,
    JsonQuery(query): JsonQuery<TaskListQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let items = state
        .with_database(move |db| {
            let mut statement = db.prepare(
                "SELECT id, network_id, cidr, status, total, scanned, online, idle, skipped, truncated,
                        error, created_at, finished_at
                 FROM ipam_scan_tasks ORDER BY id DESC LIMIT ?1",
            )?;
            let rows = statement
                .query_map(params![limit], |row| {
                    Ok(json!({
                        "id": row.get::<_, i64>(0)?,
                        "network_id": row.get::<_, i64>(1)?,
                        "cidr": row.get::<_, String>(2)?,
                        "status": row.get::<_, String>(3)?,
                        "total": row.get::<_, i64>(4)?,
                        "scanned": row.get::<_, i64>(5)?,
                        "online": row.get::<_, i64>(6)?,
                        "idle": row.get::<_, i64>(7)?,
                        "skipped": row.get::<_, i64>(8)?,
                        "truncated": row.get::<_, i64>(9)? != 0,
                        "error": row.get::<_, Option<String>>(10)?,
                        "created_at": row.get::<_, String>(11)?,
                        "finished_at": row.get::<_, Option<String>>(12)?,
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok::<_, ApiError>(rows)
        })
        .await?;
    Ok(Json(Value::Array(items)))
}

pub async fn get_scan_task(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    let task = state.with_database(move |db| read_task(db, id)).await?;
    task.map(Json).ok_or_else(|| ApiError::not_found("任务"))
}

// ----------------------------- 定时探测 -----------------------------

pub async fn list_schedules(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let items = state
        .with_database(|db| {
            let mut statement = db.prepare(
                "SELECT s.network_id, s.enabled, s.interval_minutes, s.max_hosts, s.last_run_at,
                        s.next_run_ts, s.created_at, COALESCE(n.cidr,'')
                 FROM ipam_scan_schedules s LEFT JOIN ipam_networks n ON n.id = s.network_id
                 ORDER BY s.network_id",
            )?;
            let rows = statement
                .query_map([], |row| {
                    Ok(json!({
                        "network_id": row.get::<_, i64>(0)?,
                        "enabled": row.get::<_, i64>(1)? != 0,
                        "interval_minutes": row.get::<_, i64>(2)?,
                        "max_hosts": row.get::<_, i64>(3)?,
                        "last_run_at": row.get::<_, Option<String>>(4)?,
                        "next_run_at": row.get::<_, i64>(5)?,
                        "created_at": row.get::<_, String>(6)?,
                        "cidr": row.get::<_, String>(7)?,
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok::<_, ApiError>(rows)
        })
        .await?;
    Ok(Json(Value::Array(items)))
}

pub async fn save_schedule(
    State(state): State<AppState>,
    Json(body): Json<ScheduleBody>,
) -> Result<Json<Value>, ApiError> {
    let interval = body.interval_minutes.clamp(5, 10080);
    let max_hosts = body.max_hosts.clamp(1, MAX_SCAN_HOSTS);
    let next_run_ts = unix_seconds() + interval * 60;
    let result = state
        .with_database(move |db| {
            let cidr: Option<String> = db
                .query_row(
                    "SELECT cidr FROM ipam_networks WHERE id=?1",
                    params![body.network_id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(cidr) = cidr else {
                return Err(ApiError::not_found("网段"));
            };
            db.execute(
                "INSERT INTO ipam_scan_schedules(network_id,enabled,interval_minutes,max_hosts,next_run_ts,created_at)
                 VALUES(?1,?2,?3,?4,?5,?6)
                 ON CONFLICT(network_id) DO UPDATE SET
                    enabled=excluded.enabled,
                    interval_minutes=excluded.interval_minutes,
                    max_hosts=excluded.max_hosts,
                    next_run_ts=excluded.next_run_ts",
                params![
                    body.network_id,
                    if body.enabled { 1 } else { 0 },
                    interval,
                    max_hosts,
                    next_run_ts,
                    now_rfc3339()
                ],
            )?;
            audit(
                db,
                "ipam.schedule.save",
                &cidr,
                &format!("{}min enabled={}", interval, body.enabled),
            )?;
            Ok(json!({
                "network_id": body.network_id,
                "interval_minutes": interval,
                "max_hosts": max_hosts,
                "enabled": body.enabled,
            }))
        })
        .await?;
    Ok(Json(result))
}

pub async fn delete_schedule(
    State(state): State<AppState>,
    JsonPath(network_id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    let result = state
        .with_database(move |db| {
            let removed = db.execute(
                "DELETE FROM ipam_scan_schedules WHERE network_id=?1",
                params![network_id],
            )?;
            if removed == 0 {
                return Err(ApiError::not_found("定时探测计划"));
            }
            audit(
                db,
                "ipam.schedule.delete",
                &format!("network={network_id}"),
                "",
            )?;
            Ok(json!({ "deleted": network_id }))
        })
        .await?;
    Ok(Json(result))
}

/// 启动定时探测调度循环（每 30 秒检查一次到期计划）。
pub fn start_scheduler(state: AppState) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = scheduler_tick(&state).await {
                eprintln!("IPAM 定时任务出错：{}", error.message);
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}

async fn scheduler_tick(state: &AppState) -> Result<(), ApiError> {
    let now = unix_seconds();
    let due: Vec<(i64, i64, i64)> = state
        .with_database(move |db| {
            let mut statement = db.prepare(
                "SELECT network_id, interval_minutes, max_hosts
                 FROM ipam_scan_schedules WHERE enabled = 1 AND next_run_ts <= ?1",
            )?;
            let rows = statement
                .query_map(params![now], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok::<_, ApiError>(rows)
        })
        .await?;
    for (network_id, interval, max_hosts) in due {
        let busy: bool = state
            .with_database(move |db| {
                Ok::<bool, ApiError>(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM ipam_scan_tasks
                     WHERE network_id=?1 AND status IN ('queued','running'))",
                    params![network_id],
                    |row| row.get(0),
                )?)
            })
            .await?;
        let next_run_ts = unix_seconds() + interval.max(5) * 60;
        if !busy {
            let _ = scan::start_scan_task(
                state,
                network_id,
                max_hosts.clamp(1, MAX_SCAN_HOSTS) as usize,
            )
            .await;
        }
        state
            .with_database(move |db| {
                db.execute(
                    "UPDATE ipam_scan_schedules SET last_run_at=?1, next_run_ts=?2 WHERE network_id=?3",
                    params![now_rfc3339(), next_run_ts, network_id],
                )?;
                Ok::<(), ApiError>(())
            })
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 状态与文本校验() {
        assert!(validate_status("allocated").is_ok());
        assert!(validate_status("bogus").is_err());
        assert_eq!(clean_text("  a  ", "名称", 10).unwrap(), "a");
        assert!(clean_text("a\nb", "名称", 10).is_ok());
        assert!(clean_text("a\u{0}b", "名称", 10).is_err());
        assert_eq!(normalize_ip("10.0.0.1 ").unwrap(), "10.0.0.1");
        assert!(normalize_ip("10.0.0.999").is_err());
    }

    #[test]
    fn csv_单元格防注入与转义() {
        assert_eq!(csv_cell("=cmd"), "'=cmd");
        assert_eq!(csv_cell("plain"), "plain");
        assert_eq!(csv_cell("a,b"), "\"a,b\"");
        assert_eq!(csv_cell("a\"b"), "\"a\"\"b\"");
    }

    #[test]
    fn 过滤条件构造() {
        let query = AddressQuery {
            network_id: Some(2),
            status: Some("allocated".into()),
            search: Some("10.100%".into()),
            limit: None,
            offset: None,
        };
        let filter = address_filter(&query);
        assert_eq!(filter.conditions.len(), 3);
        assert_eq!(filter.values.len(), 6);
        assert!(filter.conditions[2].contains("ESCAPE '\\'"));
    }

    #[test]
    fn 建表可重复执行且包含核心表() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .unwrap();
        migrate(&connection).unwrap();
        migrate(&connection).unwrap();
        for table in [
            "ipam_networks",
            "ipam_addresses",
            "ipam_scan_tasks",
            "ipam_scan_schedules",
            "ipam_settings",
        ] {
            let exists: bool = connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                    params![table],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(exists, "缺少表 {table}");
        }
    }
}
