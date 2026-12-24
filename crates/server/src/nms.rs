//! 网络管理系统（NMS）：
//! - P0：SNMP 凭证（AES-256-GCM 加密存储）、网络设备台账、SNMP v2c 探测与厂商识别、轮询调度、总览
//! - P1：IF-MIB / ifXTable 接口采集、速率与利用率换算、指标趋势、设备失联 / 端口 Down / 利用率 / 错包率告警与确认
//!
//! 凭证与任何密文都不会经接口返回；所有写操作写入 `admin_audit_log`。
//! 主密钥存放于数据库同目录的 `nms.key`（0600，首次启动生成），与管理员令牌独立，管理员令牌轮换不影响已保存凭证。

pub mod poll;
pub mod snmp;

use crate::api::AppState;
use crate::error::ApiError;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Duration as ChronoDuration, SecondsFormat, Utc};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::Path as FsPath;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

const SNMP_PORT: u16 = 161;
const MAX_POLL_CONCURRENCY: usize = 16;
const SCHEDULER_TICK_SECONDS: u64 = 15;
const SETTINGS_META_KEY: &str = "nms.settings";

// ---------------------------------------------------------------------------
// 凭证加密
// ---------------------------------------------------------------------------

/// NMS 凭证主密钥（与管理员令牌独立）。文件位于数据库同目录 `nms.key`（0600）。
#[derive(Clone)]
pub struct NmsRuntime {
    key: Arc<[u8; 32]>,
}

impl NmsRuntime {
    /// 测试或临时使用：仅驻留内存的随机主密钥。
    #[cfg(test)]
    pub fn ephemeral() -> Self {
        let mut key = [0u8; 32];
        rand::RngCore::fill_bytes(&mut rand::rng(), &mut key);
        Self { key: Arc::new(key) }
    }

    /// 从文件加载 32 字节主密钥；文件不存在时生成并写入（Unix 下权限 0600）。
    pub fn init(path: &FsPath) -> Result<Self, String> {
        if path.exists() {
            let bytes =
                std::fs::read(path).map_err(|error| format!("无法读取 NMS 主密钥：{error}"))?;
            if bytes.len() != 32 {
                return Err(format!(
                    "NMS 主密钥文件 {} 长度异常（应为 32 字节，实际 {} 字节）",
                    path.display(),
                    bytes.len()
                ));
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Ok(Self { key: Arc::new(key) });
        }
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("无法创建密钥目录 {}：{error}", parent.display()))?;
        }
        let mut key = [0u8; 32];
        rand::RngCore::fill_bytes(&mut rand::rng(), &mut key);
        std::fs::write(path, key).map_err(|error| format!("无法写入 NMS 主密钥：{error}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(Self { key: Arc::new(key) })
    }

    fn cipher(&self) -> Result<LessSafeKey, ApiError> {
        let unbound = UnboundKey::new(&AES_256_GCM, self.key.as_ref())
            .map_err(|_| ApiError::internal("NMS 主密钥无效"))?;
        Ok(LessSafeKey::new(unbound))
    }

    fn encrypt(&self, plaintext: &str) -> Result<Vec<u8>, ApiError> {
        let mut nonce_bytes = [0u8; NONCE_LEN];
        rand::RngCore::fill_bytes(&mut rand::rng(), &mut nonce_bytes);
        let mut buffer = plaintext.as_bytes().to_vec();
        self.cipher()?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce_bytes),
                Aad::empty(),
                &mut buffer,
            )
            .map_err(|_| ApiError::internal("无法加密凭证"))?;
        let mut result = nonce_bytes.to_vec();
        result.extend_from_slice(&buffer);
        Ok(result)
    }

    fn decrypt(&self, data: &[u8]) -> Result<String, ApiError> {
        let (nonce, ciphertext) = data
            .split_at_checked(NONCE_LEN)
            .ok_or_else(|| ApiError::internal("凭证密文无效"))?;
        let nonce: [u8; NONCE_LEN] = nonce
            .try_into()
            .map_err(|_| ApiError::internal("凭证密文无效"))?;
        let mut buffer = ciphertext.to_vec();
        let plaintext = self
            .cipher()?
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::empty(),
                &mut buffer,
            )
            .map_err(|_| ApiError::internal("无法解密凭证，请检查 nms.key 是否变化"))?;
        String::from_utf8(plaintext.to_vec()).map_err(|_| ApiError::internal("凭证内容无效"))
    }
}

// ---------------------------------------------------------------------------
// 设置
// ---------------------------------------------------------------------------

/// NMS 轮询与告警阈值配置，存放在 `meta` 表（键 `nms.settings`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NmsSettings {
    /// 设备未单独配置轮询间隔时使用的默认间隔（秒）。
    pub poll_interval_sec: i64,
    /// 连续失败多少次后判定设备离线并产生告警。
    pub offline_failures: i64,
    /// 端口带宽利用率告警阈值（百分比）。
    pub utilization_threshold: f64,
    /// 利用率超过阈值后需要持续的秒数才告警。
    pub utilization_sustain_sec: i64,
    /// 错包率告警阈值（百分比）。
    pub error_rate_threshold: f64,
}

impl Default for NmsSettings {
    fn default() -> Self {
        Self {
            poll_interval_sec: 300,
            offline_failures: 3,
            utilization_threshold: 80.0,
            utilization_sustain_sec: 300,
            error_rate_threshold: 1.0,
        }
    }
}

impl NmsSettings {
    fn validate(&self) -> Result<(), ApiError> {
        if !(30..=86_400).contains(&self.poll_interval_sec) {
            return Err(ApiError::bad_request("轮询间隔必须在 30 到 86400 秒之间"));
        }
        if !(1..=20).contains(&self.offline_failures) {
            return Err(ApiError::bad_request("离线判定失败次数必须在 1 到 20 之间"));
        }
        if !(1.0..=100.0).contains(&self.utilization_threshold) {
            return Err(ApiError::bad_request("利用率阈值必须在 1 到 100 之间"));
        }
        if !(0..=86_400).contains(&self.utilization_sustain_sec) {
            return Err(ApiError::bad_request(
                "利用率持续时长必须在 0 到 86400 秒之间",
            ));
        }
        if !(0.01..=100.0).contains(&self.error_rate_threshold) {
            return Err(ApiError::bad_request("错包率阈值必须在 0.01 到 100 之间"));
        }
        Ok(())
    }
}

pub fn load_settings(db: &Connection) -> Result<NmsSettings, ApiError> {
    let stored: Option<String> = db
        .query_row(
            "SELECT value FROM meta WHERE key=?1",
            params![SETTINGS_META_KEY],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored
        .and_then(|text| serde_json::from_str::<NmsSettings>(&text).ok())
        .map(|settings| NmsSettings {
            poll_interval_sec: settings.poll_interval_sec.clamp(30, 86_400),
            offline_failures: settings.offline_failures.clamp(1, 20),
            utilization_threshold: settings.utilization_threshold.clamp(1.0, 100.0),
            utilization_sustain_sec: settings.utilization_sustain_sec.clamp(0, 86_400),
            error_rate_threshold: settings.error_rate_threshold.clamp(0.01, 100.0),
        })
        .unwrap_or_default())
}

fn save_settings(db: &Connection, settings: &NmsSettings) -> Result<(), ApiError> {
    db.execute(
        "INSERT INTO meta(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![
            SETTINGS_META_KEY,
            serde_json::to_string(settings).map_err(ApiError::internal)?
        ],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 数据库迁移
// ---------------------------------------------------------------------------

/// 建表（幂等）。由 `db::open` 在启动时调用。
pub fn migrate(connection: &Connection) -> Result<(), ApiError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS nms_credentials (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            kind TEXT NOT NULL DEFAULT 'snmp_v2c',
            username TEXT NOT NULL DEFAULT '',
            auth_protocol TEXT NOT NULL DEFAULT '',
            priv_protocol TEXT NOT NULL DEFAULT '',
            encrypted_secret BLOB NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS nms_devices (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            mgmt_ip TEXT NOT NULL,
            device_type TEXT NOT NULL DEFAULT 'switch',
            vendor TEXT NOT NULL DEFAULT '',
            model TEXT NOT NULL DEFAULT '',
            serial TEXT NOT NULL DEFAULT '',
            os_version TEXT NOT NULL DEFAULT '',
            sys_object_id TEXT NOT NULL DEFAULT '',
            sys_descr TEXT NOT NULL DEFAULT '',
            sys_location TEXT NOT NULL DEFAULT '',
            sys_contact TEXT NOT NULL DEFAULT '',
            location TEXT NOT NULL DEFAULT '',
            rack TEXT NOT NULL DEFAULT '',
            credential_id INTEGER REFERENCES nms_credentials(id) ON DELETE SET NULL,
            poll_interval_sec INTEGER NOT NULL DEFAULT 0,
            enabled INTEGER NOT NULL DEFAULT 1,
            status TEXT NOT NULL DEFAULT 'unknown',
            last_poll_at TEXT,
            last_success_at TEXT,
            last_error TEXT NOT NULL DEFAULT '',
            uptime_seconds INTEGER,
            consecutive_failures INTEGER NOT NULL DEFAULT 0,
            notes TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            deleted_at TEXT
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_nms_devices_mgmt_ip ON nms_devices(mgmt_ip) WHERE deleted_at IS NULL;
        CREATE INDEX IF NOT EXISTS idx_nms_devices_status ON nms_devices(status) WHERE deleted_at IS NULL;
        CREATE TABLE IF NOT EXISTS nms_interfaces (
            device_id INTEGER NOT NULL REFERENCES nms_devices(id) ON DELETE CASCADE,
            if_index INTEGER NOT NULL,
            if_name TEXT NOT NULL DEFAULT '',
            if_descr TEXT NOT NULL DEFAULT '',
            if_alias TEXT NOT NULL DEFAULT '',
            if_type INTEGER NOT NULL DEFAULT 0,
            admin_status INTEGER NOT NULL DEFAULT 0,
            oper_status INTEGER NOT NULL DEFAULT 0,
            speed_bps INTEGER NOT NULL DEFAULT 0,
            mac_address TEXT NOT NULL DEFAULT '',
            mtu INTEGER NOT NULL DEFAULT 0,
            is_physical INTEGER NOT NULL DEFAULT 0,
            last_change_at TEXT,
            in_bps REAL NOT NULL DEFAULT 0,
            out_bps REAL NOT NULL DEFAULT 0,
            utilization_percent REAL NOT NULL DEFAULT 0,
            in_errors_delta INTEGER NOT NULL DEFAULT 0,
            out_errors_delta INTEGER NOT NULL DEFAULT 0,
            high_util_since TEXT,
            in_octets INTEGER,
            out_octets INTEGER,
            in_packets INTEGER,
            out_packets INTEGER,
            in_errors INTEGER,
            out_errors INTEGER,
            counter_at TEXT,
            last_poll_at TEXT,
            updated_at TEXT NOT NULL,
            PRIMARY KEY(device_id, if_index)
        );
        CREATE TABLE IF NOT EXISTS nms_interface_samples (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            device_id INTEGER NOT NULL REFERENCES nms_devices(id) ON DELETE CASCADE,
            if_index INTEGER NOT NULL,
            sampled_at TEXT NOT NULL,
            in_bps REAL NOT NULL DEFAULT 0,
            out_bps REAL NOT NULL DEFAULT 0,
            in_errors INTEGER,
            out_errors INTEGER,
            oper_status INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_nms_if_samples_lookup ON nms_interface_samples(device_id, if_index, sampled_at);
        CREATE INDEX IF NOT EXISTS idx_nms_if_samples_time ON nms_interface_samples(sampled_at);
        CREATE TABLE IF NOT EXISTS nms_device_samples (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            device_id INTEGER NOT NULL REFERENCES nms_devices(id) ON DELETE CASCADE,
            sampled_at TEXT NOT NULL,
            cpu_percent REAL,
            mem_percent REAL,
            temperature_c REAL,
            uptime_seconds INTEGER,
            extra_json TEXT NOT NULL DEFAULT '{}'
        );
        CREATE INDEX IF NOT EXISTS idx_nms_device_samples_lookup ON nms_device_samples(device_id, sampled_at);
        CREATE INDEX IF NOT EXISTS idx_nms_device_samples_time ON nms_device_samples(sampled_at);
        CREATE TABLE IF NOT EXISTS nms_alerts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            device_id INTEGER NOT NULL REFERENCES nms_devices(id) ON DELETE CASCADE,
            kind TEXT NOT NULL,
            subject TEXT NOT NULL DEFAULT '',
            severity TEXT NOT NULL DEFAULT 'warning',
            active INTEGER NOT NULL DEFAULT 1,
            detail_json TEXT NOT NULL DEFAULT '{}',
            first_seen_at TEXT NOT NULL,
            last_seen_at TEXT NOT NULL,
            resolved_at TEXT,
            ack_by TEXT,
            ack_at TEXT,
            ack_note TEXT NOT NULL DEFAULT ''
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_nms_alerts_active ON nms_alerts(device_id, kind, subject) WHERE active=1;
        CREATE INDEX IF NOT EXISTS idx_nms_alerts_status ON nms_alerts(active, last_seen_at DESC);",
    )?;
    Ok(())
}

fn now_text() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[cfg(test)]
fn parse_now(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .map(|value| value.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

// ---------------------------------------------------------------------------
// 校验与通用查询
// ---------------------------------------------------------------------------

const DEVICE_TYPES: [&str; 6] = ["switch", "router", "firewall", "ap", "server", "other"];

fn validate_device_type(value: &str) -> Result<(), ApiError> {
    if DEVICE_TYPES.contains(&value) {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            "设备类型无效，可选：switch / router / firewall / ap / server / other",
        ))
    }
}

fn normalize_address(value: &str) -> Result<String, ApiError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request("管理 IP 不能为空"));
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Ok(ip.to_string());
    }
    if let Ok(addr) = trimmed.parse::<SocketAddr>() {
        if addr.port() == SNMP_PORT {
            return Ok(addr.ip().to_string());
        }
        return Ok(addr.to_string());
    }
    Err(ApiError::bad_request(format!(
        "管理地址无效：{trimmed}（应为 IPv4/IPv6 地址，或 IP:端口）"
    )))
}

fn snmp_addr(target: &str) -> Result<SocketAddr, String> {
    if let Ok(addr) = target.parse::<SocketAddr>() {
        return Ok(addr);
    }
    if let Ok(ip) = target.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, SNMP_PORT));
    }
    Err(format!("管理地址无效：{target}"))
}

fn validate_poll_interval(value: i64) -> Result<i64, ApiError> {
    if value == 0 || (30..=86_400).contains(&value) {
        Ok(value)
    } else {
        Err(ApiError::bad_request(
            "轮询间隔必须为 0（使用默认）或 30 到 86400 秒",
        ))
    }
}

fn ensure_credential(db: &Connection, credential_id: Option<i64>) -> Result<Option<i64>, ApiError> {
    let Some(id) = credential_id else {
        return Ok(None);
    };
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM nms_credentials WHERE id=?1)",
        params![id],
        |row| row.get(0),
    )?;
    if !exists {
        return Err(ApiError::bad_request("所选凭证不存在"));
    }
    Ok(Some(id))
}

fn clean_optional(value: Option<String>, max_chars: usize) -> String {
    value
        .unwrap_or_default()
        .trim()
        .chars()
        .take(max_chars)
        .collect()
}

fn device_json(db: &Connection, id: i64) -> Result<Value, ApiError> {
    let settings = load_settings(db)?;
    let row = db
        .query_row(
            "SELECT d.id, d.name, d.mgmt_ip, d.device_type, d.vendor, d.model, d.serial, d.os_version,
                    d.sys_object_id, d.sys_descr, d.sys_location, d.sys_contact, d.location, d.rack,
                    d.credential_id, COALESCE(c.name,''), d.poll_interval_sec, d.enabled, d.status,
                    d.last_poll_at, d.last_success_at, d.last_error, d.uptime_seconds, d.consecutive_failures,
                    d.notes, d.created_at, d.updated_at,
                    (SELECT count(*) FROM nms_interfaces i WHERE i.device_id=d.id AND i.is_physical=1),
                    (SELECT count(*) FROM nms_interfaces i WHERE i.device_id=d.id AND i.is_physical=1 AND i.oper_status=1),
                    (SELECT count(*) FROM nms_interfaces i WHERE i.device_id=d.id AND i.is_physical=1 AND i.oper_status!=1),
                    (SELECT count(*) FROM nms_interfaces i WHERE i.device_id=d.id),
                    (SELECT count(*) FROM nms_alerts a WHERE a.device_id=d.id AND a.active=1)
             FROM nms_devices d LEFT JOIN nms_credentials c ON c.id=d.credential_id
             WHERE d.id=?1 AND d.deleted_at IS NULL",
            params![id],
            |row| {
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "name": row.get::<_, String>(1)?,
                    "mgmt_ip": row.get::<_, String>(2)?,
                    "device_type": row.get::<_, String>(3)?,
                    "vendor": row.get::<_, String>(4)?,
                    "model": row.get::<_, String>(5)?,
                    "serial": row.get::<_, String>(6)?,
                    "os_version": row.get::<_, String>(7)?,
                    "sys_object_id": row.get::<_, String>(8)?,
                    "sys_descr": row.get::<_, String>(9)?,
                    "sys_location": row.get::<_, String>(10)?,
                    "sys_contact": row.get::<_, String>(11)?,
                    "location": row.get::<_, String>(12)?,
                    "rack": row.get::<_, String>(13)?,
                    "credential_id": row.get::<_, Option<i64>>(14)?,
                    "credential_name": row.get::<_, String>(15)?,
                    "poll_interval_sec": row.get::<_, i64>(16)?,
                    "enabled": row.get::<_, i64>(17)? != 0,
                    "status": row.get::<_, String>(18)?,
                    "last_poll_at": row.get::<_, Option<String>>(19)?,
                    "last_success_at": row.get::<_, Option<String>>(20)?,
                    "last_error": row.get::<_, String>(21)?,
                    "uptime_seconds": row.get::<_, Option<i64>>(22)?,
                    "consecutive_failures": row.get::<_, i64>(23)?,
                    "notes": row.get::<_, String>(24)?,
                    "created_at": row.get::<_, String>(25)?,
                    "updated_at": row.get::<_, String>(26)?,
                    "physical_interfaces": row.get::<_, i64>(27)?,
                    "interfaces_up": row.get::<_, i64>(28)?,
                    "interfaces_down": row.get::<_, i64>(29)?,
                    "interfaces_total": row.get::<_, i64>(30)?,
                    "active_alerts": row.get::<_, i64>(31)?,
                }))
            },
        )
        .optional()?;
    let Some(mut value) = row else {
        return Err(ApiError::not_found("网络设备"));
    };
    let poll_interval = value
        .get("poll_interval_sec")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    value["effective_poll_interval_sec"] = json!(if poll_interval > 0 {
        poll_interval
    } else {
        settings.poll_interval_sec
    });
    Ok(value)
}

// ---------------------------------------------------------------------------
// 总览
// ---------------------------------------------------------------------------

pub async fn overview(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let payload = state
        .with_database(|db| {
            let count = |sql: &str| -> Result<i64, ApiError> { Ok(db.query_row(sql, [], |row| row.get(0))?) };
            let devices_total =
                count("SELECT count(*) FROM nms_devices WHERE deleted_at IS NULL")?;
            let devices_enabled =
                count("SELECT count(*) FROM nms_devices WHERE deleted_at IS NULL AND enabled=1")?;
            let devices_up =
                count("SELECT count(*) FROM nms_devices WHERE deleted_at IS NULL AND status='up'")?;
            let devices_down =
                count("SELECT count(*) FROM nms_devices WHERE deleted_at IS NULL AND status='down'")?;
            let devices_unknown = devices_total - devices_up - devices_down;
            let interfaces_total =
                count("SELECT count(*) FROM nms_interfaces WHERE is_physical=1")?;
            let interfaces_up = count(
                "SELECT count(*) FROM nms_interfaces WHERE is_physical=1 AND oper_status=1",
            )?;
            let alerts_active = count("SELECT count(*) FROM nms_alerts WHERE active=1")?;
            let alerts_critical =
                count("SELECT count(*) FROM nms_alerts WHERE active=1 AND severity='critical'")?;
            let alerts_warning =
                count("SELECT count(*) FROM nms_alerts WHERE active=1 AND severity='warning'")?;
            let alerts_acknowledged = count(
                "SELECT count(*) FROM nms_alerts WHERE active=1 AND ack_at IS NOT NULL",
            )?;
            let last_poll_at: Option<String> = db
                .query_row(
                    "SELECT max(last_poll_at) FROM nms_devices WHERE deleted_at IS NULL",
                    [],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();

            let mut top_statement = db.prepare(
                "SELECT i.device_id, d.name, i.if_index, i.if_name, i.speed_bps, i.in_bps, i.out_bps,
                        i.utilization_percent
                 FROM nms_interfaces i JOIN nms_devices d ON d.id=i.device_id
                 WHERE d.deleted_at IS NULL AND i.is_physical=1 AND i.oper_status=1 AND i.speed_bps > 0
                 ORDER BY i.utilization_percent DESC LIMIT 6",
            )?;
            let top_interfaces = top_statement
                .query_map([], |row| {
                    Ok(json!({
                        "device_id": row.get::<_, i64>(0)?,
                        "device_name": row.get::<_, String>(1)?,
                        "if_index": row.get::<_, i64>(2)?,
                        "if_name": row.get::<_, String>(3)?,
                        "speed_bps": row.get::<_, i64>(4)?,
                        "in_bps": row.get::<_, f64>(5)?,
                        "out_bps": row.get::<_, f64>(6)?,
                        "utilization_percent": row.get::<_, f64>(7)?,
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?;

            let mut recent_statement = db.prepare(
                "SELECT d.id, d.name, d.mgmt_ip, d.device_type, d.vendor, d.model, d.status, d.location,
                        d.last_poll_at, d.last_success_at, d.last_error,
                        (SELECT count(*) FROM nms_alerts a WHERE a.device_id=d.id AND a.active=1)
                 FROM nms_devices d WHERE d.deleted_at IS NULL
                 ORDER BY COALESCE(d.last_poll_at, '') DESC, d.id DESC LIMIT 6",
            )?;
            let recent_devices = recent_statement
                .query_map([], |row| {
                    Ok(json!({
                        "id": row.get::<_, i64>(0)?,
                        "name": row.get::<_, String>(1)?,
                        "mgmt_ip": row.get::<_, String>(2)?,
                        "device_type": row.get::<_, String>(3)?,
                        "vendor": row.get::<_, String>(4)?,
                        "model": row.get::<_, String>(5)?,
                        "status": row.get::<_, String>(6)?,
                        "location": row.get::<_, String>(7)?,
                        "last_poll_at": row.get::<_, Option<String>>(8)?,
                        "last_success_at": row.get::<_, Option<String>>(9)?,
                        "last_error": row.get::<_, String>(10)?,
                        "active_alerts": row.get::<_, i64>(11)?,
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?;

            let mut alert_statement = db.prepare(
                "SELECT a.id, a.device_id, d.name, d.mgmt_ip, a.kind, a.subject, a.severity, a.detail_json,
                        a.first_seen_at, a.last_seen_at, a.ack_at
                 FROM nms_alerts a JOIN nms_devices d ON d.id=a.device_id
                 WHERE a.active=1 AND d.deleted_at IS NULL
                 ORDER BY CASE a.severity WHEN 'critical' THEN 0 ELSE 1 END, a.last_seen_at DESC LIMIT 8",
            )?;
            let recent_alerts = alert_statement
                .query_map([], |row| {
                    let detail_text: String = row.get(7)?;
                    Ok(json!({
                        "id": row.get::<_, i64>(0)?,
                        "device_id": row.get::<_, i64>(1)?,
                        "device_name": row.get::<_, String>(2)?,
                        "device_ip": row.get::<_, String>(3)?,
                        "kind": row.get::<_, String>(4)?,
                        "subject": row.get::<_, String>(5)?,
                        "severity": row.get::<_, String>(6)?,
                        "detail": serde_json::from_str::<Value>(&detail_text).unwrap_or_else(|_| json!({})),
                        "first_seen_at": row.get::<_, String>(8)?,
                        "last_seen_at": row.get::<_, String>(9)?,
                        "ack_at": row.get::<_, Option<String>>(10)?,
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?;

            Ok(json!({
                "devices": {
                    "total": devices_total,
                    "enabled": devices_enabled,
                    "up": devices_up,
                    "down": devices_down,
                    "unknown": devices_unknown,
                },
                "interfaces": {
                    "physical_total": interfaces_total,
                    "physical_up": interfaces_up,
                    "physical_down": interfaces_total - interfaces_up,
                },
                "alerts": {
                    "active": alerts_active,
                    "critical": alerts_critical,
                    "warning": alerts_warning,
                    "acknowledged": alerts_acknowledged,
                },
                "last_poll_at": last_poll_at,
                "top_interfaces": top_interfaces,
                "recent_devices": recent_devices,
                "recent_alerts": recent_alerts,
                "settings": settings_json(load_settings(db)?),
            }))
        })
        .await?;
    Ok(Json(payload))
}

fn settings_json(settings: NmsSettings) -> Value {
    serde_json::to_value(settings).unwrap_or_else(|_| json!({}))
}

// ---------------------------------------------------------------------------
// 凭证
// ---------------------------------------------------------------------------

fn credential_json(db: &Connection, id: i64) -> Result<Value, ApiError> {
    let value = db
        .query_row(
            "SELECT c.id, c.name, c.kind, c.username, c.auth_protocol, c.priv_protocol, c.created_at, c.updated_at,
                    (SELECT count(*) FROM nms_devices d WHERE d.credential_id=c.id AND d.deleted_at IS NULL)
             FROM nms_credentials c WHERE c.id=?1",
            params![id],
            |row| {
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "name": row.get::<_, String>(1)?,
                    "kind": row.get::<_, String>(2)?,
                    "username": row.get::<_, String>(3)?,
                    "auth_protocol": row.get::<_, String>(4)?,
                    "priv_protocol": row.get::<_, String>(5)?,
                    "secret_configured": true,
                    "secret_masked": "••••••",
                    "device_count": row.get::<_, i64>(8)?,
                    "created_at": row.get::<_, String>(6)?,
                    "updated_at": row.get::<_, String>(7)?,
                }))
            },
        )
        .optional()?;
    value.ok_or_else(|| ApiError::not_found("凭证"))
}

pub async fn list_credentials(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let items = state
        .with_database(|db| {
            let mut statement = db.prepare(
                "SELECT c.id, c.name, c.kind, c.username, c.auth_protocol, c.priv_protocol, c.created_at, c.updated_at,
                        (SELECT count(*) FROM nms_devices d WHERE d.credential_id=c.id AND d.deleted_at IS NULL)
                 FROM nms_credentials c ORDER BY c.id",
            )?;
            let rows = statement
                .query_map([], |row| {
                    Ok(json!({
                        "id": row.get::<_, i64>(0)?,
                        "name": row.get::<_, String>(1)?,
                        "kind": row.get::<_, String>(2)?,
                        "username": row.get::<_, String>(3)?,
                        "auth_protocol": row.get::<_, String>(4)?,
                        "priv_protocol": row.get::<_, String>(5)?,
                        "secret_configured": true,
                        "secret_masked": "••••••",
                        "device_count": row.get::<_, i64>(8)?,
                        "created_at": row.get::<_, String>(6)?,
                        "updated_at": row.get::<_, String>(7)?,
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .await?;
    Ok(Json(json!({"items": items})))
}

#[derive(Deserialize)]
pub struct CredentialRequest {
    pub name: Option<String>,
    pub kind: Option<String>,
    pub username: Option<String>,
    pub auth_protocol: Option<String>,
    pub priv_protocol: Option<String>,
    pub secret: Option<String>,
}

pub async fn create_credential(
    State(state): State<AppState>,
    Json(request): Json<CredentialRequest>,
) -> Result<Json<Value>, ApiError> {
    let name = clean_optional(request.name, 80);
    if name.is_empty() {
        return Err(ApiError::bad_request("凭证名称不能为空"));
    }
    let kind = request
        .kind
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "snmp_v2c".into());
    if kind != "snmp_v2c" {
        return Err(ApiError::bad_request("当前版本仅支持 SNMP v2c 凭证"));
    }
    let secret = request.secret.unwrap_or_default().trim().to_owned();
    if secret.is_empty() || secret.chars().count() > 128 {
        return Err(ApiError::bad_request("团体字不能为空且不超过 128 个字符"));
    }
    let runtime = state.nms.clone();
    let username = clean_optional(request.username, 80);
    let auth_protocol = clean_optional(request.auth_protocol, 40);
    let priv_protocol = clean_optional(request.priv_protocol, 40);
    let id = state
        .with_database(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM nms_credentials WHERE name=?1)",
                params![name],
                |row| row.get(0),
            )?;
            if exists {
                return Err(ApiError::new(StatusCode::CONFLICT, "凭证名称已存在"));
            }
            let encrypted = runtime.encrypt(&secret)?;
            let now = now_text();
            db.execute(
                "INSERT INTO nms_credentials(name, kind, username, auth_protocol, priv_protocol, encrypted_secret, created_at, updated_at)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                params![name, kind, username, auth_protocol, priv_protocol, encrypted, now],
            )?;
            let id = db.last_insert_rowid();
            crate::api::audit(
                db,
                "nms.credential.create",
                &format!("credential:{id}"),
                &format!("创建凭证 {name}（{kind}）"),
            )?;
            Ok(id)
        })
        .await?;
    let item = state
        .with_database(move |db| credential_json(db, id))
        .await?;
    Ok(Json(item))
}

pub async fn update_credential(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(request): Json<CredentialRequest>,
) -> Result<Json<Value>, ApiError> {
    let runtime = state.nms.clone();
    state
        .with_database(move |db| {
            let existing: Option<(String, String, String, String)> = db
                .query_row(
                    "SELECT name, kind, username, auth_protocol FROM nms_credentials WHERE id=?1",
                    params![id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()?;
            let Some((old_name, old_kind, old_username, old_auth)) = existing else {
                return Err(ApiError::not_found("凭证"));
            };
            let name = match request.name {
                Some(value) => {
                    let cleaned = clean_optional(Some(value), 80);
                    if cleaned.is_empty() {
                        return Err(ApiError::bad_request("凭证名称不能为空"));
                    }
                    let duplicate: bool = db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM nms_credentials WHERE name=?1 AND id!=?2)",
                        params![cleaned, id],
                        |row| row.get(0),
                    )?;
                    if duplicate {
                        return Err(ApiError::new(StatusCode::CONFLICT, "凭证名称已存在"));
                    }
                    cleaned
                }
                None => old_name,
            };
            let kind = match request.kind {
                Some(value) if !value.trim().is_empty() && value.trim() != old_kind => {
                    return Err(ApiError::bad_request("当前版本仅支持 SNMP v2c 凭证"));
                }
                _ => old_kind,
            };
            let username = request
                .username
                .map(|value| clean_optional(Some(value), 80))
                .unwrap_or(old_username);
            let auth_protocol = request
                .auth_protocol
                .map(|value| clean_optional(Some(value), 40))
                .unwrap_or(old_auth);
            let priv_protocol = request
                .priv_protocol
                .map(|value| clean_optional(Some(value), 40))
                .unwrap_or_default();
            let now = now_text();
            db.execute(
                "UPDATE nms_credentials SET name=?2, kind=?3, username=?4, auth_protocol=?5, priv_protocol=?6, updated_at=?7 WHERE id=?1",
                params![id, name, kind, username, auth_protocol, priv_protocol, now],
            )?;
            if let Some(secret) = request.secret {
                let secret = secret.trim().to_owned();
                if secret.is_empty() || secret.chars().count() > 128 {
                    return Err(ApiError::bad_request("团体字不能为空且不超过 128 个字符"));
                }
                let encrypted = runtime.encrypt(&secret)?;
                db.execute(
                    "UPDATE nms_credentials SET encrypted_secret=?2, updated_at=?3 WHERE id=?1",
                    params![id, encrypted, now],
                )?;
            }
            crate::api::audit(
                db,
                "nms.credential.update",
                &format!("credential:{id}"),
                &format!("更新凭证 {name}"),
            )?;
            Ok(())
        })
        .await?;
    let item = state
        .with_database(move |db| credential_json(db, id))
        .await?;
    Ok(Json(item))
}

pub async fn delete_credential(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            let name: Option<String> = db
                .query_row(
                    "SELECT name FROM nms_credentials WHERE id=?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(name) = name else {
                return Err(ApiError::not_found("凭证"));
            };
            let used: i64 = db.query_row(
                "SELECT count(*) FROM nms_devices WHERE credential_id=?1 AND deleted_at IS NULL",
                params![id],
                |row| row.get(0),
            )?;
            if used > 0 {
                return Err(ApiError::bad_request(format!(
                    "仍有 {used} 台设备使用该凭证，请先调整这些设备的凭证"
                )));
            }
            db.execute("DELETE FROM nms_credentials WHERE id=?1", params![id])?;
            crate::api::audit(
                db,
                "nms.credential.delete",
                &format!("credential:{id}"),
                &format!("删除凭证 {name}"),
            )?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({"ok": true})))
}

async fn credential_secret(state: &AppState, credential_id: i64) -> Result<String, ApiError> {
    let runtime = state.nms.clone();
    let database = Arc::clone(&state.database);
    tokio::task::spawn_blocking(move || -> Result<String, ApiError> {
        let db = database
            .lock()
            .map_err(|_| ApiError::internal("数据库锁已失效"))?;
        let row: Option<(String, Vec<u8>)> = db
            .query_row(
                "SELECT kind, encrypted_secret FROM nms_credentials WHERE id=?1",
                params![credential_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((kind, encrypted)) = row else {
            return Err(ApiError::not_found("凭证"));
        };
        if kind != "snmp_v2c" {
            return Err(ApiError::bad_request("当前版本仅支持 SNMP v2c 凭证"));
        }
        runtime.decrypt(&encrypted)
    })
    .await
    .map_err(|error| ApiError::internal(format!("凭证读取失败：{error}")))?
}

async fn resolve_target(host: &str) -> Result<SocketAddr, String> {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return Err("请填写设备地址".into());
    }
    if let Ok(addr) = trimmed.parse::<SocketAddr>() {
        return Ok(addr);
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, SNMP_PORT));
    }
    let owned = trimmed.to_owned();
    tokio::task::spawn_blocking(move || {
        (owned.as_str(), SNMP_PORT)
            .to_socket_addrs()
            .ok()
            .and_then(|mut addresses| addresses.next())
            .ok_or_else(|| format!("无法解析主机名：{owned}"))
    })
    .await
    .map_err(|error| format!("地址解析失败：{error}"))?
}

async fn probe_with_community(addr: SocketAddr, community: String) -> Value {
    let started = Instant::now();
    let result = tokio::task::spawn_blocking(move || {
        snmp::probe_system_only(addr, &community, snmp::DEFAULT_TIMEOUT)
    })
    .await;
    let latency_ms = started.elapsed().as_millis() as i64;
    match result {
        Ok(Ok((system, identification))) => json!({
            "ok": true,
            "latency_ms": latency_ms,
            "system": {
                "descr": system.descr,
                "object_id": system.object_id,
                "name": system.name,
                "uptime_seconds": system.uptime_seconds,
                "contact": system.contact,
                "location": system.location,
            },
            "identification": {
                "vendor": identification.vendor,
                "model": identification.model,
                "device_type": identification.device_type,
            },
        }),
        Ok(Err(error)) => json!({"ok": false, "latency_ms": latency_ms, "error": error}),
        Err(error) => {
            json!({"ok": false, "latency_ms": latency_ms, "error": format!("探测任务异常：{error}")})
        }
    }
}

#[derive(Deserialize)]
pub struct TestCredentialRequest {
    pub host: Option<String>,
}

pub async fn test_credential(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(request): Json<TestCredentialRequest>,
) -> Result<Json<Value>, ApiError> {
    let host = request.host.unwrap_or_default();
    let addr = match resolve_target(&host).await {
        Ok(addr) => addr,
        Err(error) => return Ok(Json(json!({"ok": false, "error": error}))),
    };
    let community = credential_secret(&state, id).await?;
    Ok(Json(probe_with_community(addr, community).await))
}

#[derive(Deserialize)]
pub struct ProbeDeviceRequest {
    pub host: String,
    pub credential_id: i64,
}

pub async fn probe_new_device(
    State(state): State<AppState>,
    Json(request): Json<ProbeDeviceRequest>,
) -> Result<Json<Value>, ApiError> {
    let addr = match resolve_target(&request.host).await {
        Ok(addr) => addr,
        Err(error) => return Ok(Json(json!({"ok": false, "error": error}))),
    };
    let community = credential_secret(&state, request.credential_id).await?;
    Ok(Json(probe_with_community(addr, community).await))
}

pub async fn probe_existing_device(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let target = state
        .with_database(move |db| {
            let row: Option<(String, Option<i64>)> = db
                .query_row(
                    "SELECT mgmt_ip, credential_id FROM nms_devices WHERE id=?1 AND deleted_at IS NULL",
                    params![id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((mgmt_ip, credential_id)) = row else {
                return Err(ApiError::not_found("网络设备"));
            };
            let credential_id =
                credential_id.ok_or_else(|| ApiError::bad_request("设备尚未配置 SNMP 凭证"))?;
            Ok((mgmt_ip, credential_id))
        })
        .await?;
    let (mgmt_ip, credential_id) = target;
    let addr = match snmp_addr(&mgmt_ip) {
        Ok(addr) => addr,
        Err(error) => return Ok(Json(json!({"ok": false, "error": error}))),
    };
    let community = credential_secret(&state, credential_id).await?;
    Ok(Json(probe_with_community(addr, community).await))
}

// ---------------------------------------------------------------------------
// 设备
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct DeviceQuery {
    pub q: Option<String>,
    pub status: Option<String>,
    #[serde(rename = "type")]
    pub device_type: Option<String>,
}

pub async fn list_devices(
    State(state): State<AppState>,
    Query(query): Query<DeviceQuery>,
) -> Result<Json<Value>, ApiError> {
    let search = query.q.unwrap_or_default().trim().to_owned();
    let status = query
        .status
        .filter(|value| ["up", "down", "unknown"].contains(&value.as_str()))
        .unwrap_or_else(|| "all".into());
    let device_type = query.device_type.unwrap_or_else(|| "all".into());
    let items = state
        .with_database(move |db| {
            let pattern = format!("%{search}%");
            let mut statement = db.prepare(
                "SELECT d.id, d.name, d.mgmt_ip, d.device_type, d.vendor, d.model, d.location, d.rack,
                        d.enabled, d.status, d.credential_id, COALESCE(c.name,''), d.poll_interval_sec,
                        d.last_poll_at, d.last_success_at, d.last_error, d.uptime_seconds, d.notes,
                        d.created_at, d.updated_at, d.consecutive_failures,
                        (SELECT count(*) FROM nms_interfaces i WHERE i.device_id=d.id AND i.is_physical=1),
                        (SELECT count(*) FROM nms_interfaces i WHERE i.device_id=d.id AND i.is_physical=1 AND i.oper_status=1),
                        (SELECT count(*) FROM nms_alerts a WHERE a.device_id=d.id AND a.active=1)
                 FROM nms_devices d LEFT JOIN nms_credentials c ON c.id=d.credential_id
                 WHERE d.deleted_at IS NULL
                   AND (?1='' OR d.name LIKE ?2 OR d.mgmt_ip LIKE ?2 OR d.vendor LIKE ?2 OR d.model LIKE ?2 OR d.location LIKE ?2 OR d.notes LIKE ?2)
                   AND (?3='all' OR d.status=?3)
                   AND (?4='all' OR d.device_type=?4)
                 ORDER BY d.id DESC",
            )?;
            let rows = statement
                .query_map(params![search, pattern, status, device_type], |row| {
                    let poll_interval = row.get::<_, i64>(12)?;
                    Ok(json!({
                        "id": row.get::<_, i64>(0)?,
                        "name": row.get::<_, String>(1)?,
                        "mgmt_ip": row.get::<_, String>(2)?,
                        "device_type": row.get::<_, String>(3)?,
                        "vendor": row.get::<_, String>(4)?,
                        "model": row.get::<_, String>(5)?,
                        "location": row.get::<_, String>(6)?,
                        "rack": row.get::<_, String>(7)?,
                        "enabled": row.get::<_, i64>(8)? != 0,
                        "status": row.get::<_, String>(9)?,
                        "credential_id": row.get::<_, Option<i64>>(10)?,
                        "credential_name": row.get::<_, String>(11)?,
                        "poll_interval_sec": poll_interval,
                        "last_poll_at": row.get::<_, Option<String>>(13)?,
                        "last_success_at": row.get::<_, Option<String>>(14)?,
                        "last_error": row.get::<_, String>(15)?,
                        "uptime_seconds": row.get::<_, Option<i64>>(16)?,
                        "notes": row.get::<_, String>(17)?,
                        "created_at": row.get::<_, String>(18)?,
                        "updated_at": row.get::<_, String>(19)?,
                        "consecutive_failures": row.get::<_, i64>(20)?,
                        "physical_interfaces": row.get::<_, i64>(21)?,
                        "interfaces_up": row.get::<_, i64>(22)?,
                        "active_alerts": row.get::<_, i64>(23)?,
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .await?;
    Ok(Json(json!({"items": items})))
}

#[derive(Deserialize)]
pub struct CreateDeviceRequest {
    pub name: Option<String>,
    pub mgmt_ip: String,
    pub device_type: Option<String>,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub location: Option<String>,
    pub rack: Option<String>,
    pub credential_id: Option<i64>,
    pub poll_interval_sec: Option<i64>,
    pub notes: Option<String>,
    pub enabled: Option<bool>,
}

fn insert_device(
    db: &Connection,
    request: &CreateDeviceRequest,
    mgmt_ip: &str,
    name: &str,
) -> Result<i64, ApiError> {
    let device_type = request
        .device_type
        .clone()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "switch".into());
    validate_device_type(&device_type)?;
    let credential_id = ensure_credential(db, request.credential_id)?;
    let poll_interval = validate_poll_interval(request.poll_interval_sec.unwrap_or(0))?;
    let now = now_text();
    db.execute(
        "INSERT INTO nms_devices(name, mgmt_ip, device_type, vendor, model, location, rack, credential_id,
                                 poll_interval_sec, enabled, notes, created_at, updated_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)",
        params![
            name,
            mgmt_ip,
            device_type,
            clean_optional(request.vendor.clone(), 80),
            clean_optional(request.model.clone(), 80),
            clean_optional(request.location.clone(), 120),
            clean_optional(request.rack.clone(), 60),
            credential_id,
            poll_interval,
            request.enabled.unwrap_or(true),
            clean_optional(request.notes.clone(), 500),
            now,
        ],
    )?;
    Ok(db.last_insert_rowid())
}

fn ensure_unique_ip(db: &Connection, mgmt_ip: &str, exclude_id: i64) -> Result<(), ApiError> {
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM nms_devices WHERE mgmt_ip=?1 AND deleted_at IS NULL AND id!=?2)",
        params![mgmt_ip, exclude_id],
        |row| row.get(0),
    )?;
    if exists {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("管理地址 {mgmt_ip} 已存在纳管设备"),
        ));
    }
    Ok(())
}

pub async fn create_device(
    State(state): State<AppState>,
    Json(request): Json<CreateDeviceRequest>,
) -> Result<Json<Value>, ApiError> {
    let mgmt_ip = normalize_address(&request.mgmt_ip)?;
    let name_input = clean_optional(request.name.clone(), 80);
    let name = if name_input.is_empty() {
        mgmt_ip.clone()
    } else {
        name_input
    };
    let id = state
        .with_database(move |db| {
            ensure_unique_ip(db, &mgmt_ip, 0)?;
            let id = insert_device(db, &request, &mgmt_ip, &name)?;
            crate::api::audit(
                db,
                "nms.device.create",
                &format!("device:{id}"),
                &format!("纳管设备 {name}（{mgmt_ip}）"),
            )?;
            Ok(id)
        })
        .await?;
    let item = state.with_database(move |db| device_json(db, id)).await?;
    Ok(Json(item))
}

#[derive(Deserialize)]
pub struct UpdateDeviceRequest {
    pub name: Option<String>,
    pub mgmt_ip: Option<String>,
    pub device_type: Option<String>,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub os_version: Option<String>,
    pub location: Option<String>,
    pub rack: Option<String>,
    pub credential_id: Option<i64>,
    pub poll_interval_sec: Option<i64>,
    pub notes: Option<String>,
    pub enabled: Option<bool>,
}

pub async fn get_device(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let item = state.with_database(move |db| device_json(db, id)).await?;
    Ok(Json(item))
}

pub async fn update_device(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(request): Json<UpdateDeviceRequest>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM nms_devices WHERE id=?1 AND deleted_at IS NULL)",
                params![id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(ApiError::not_found("网络设备"));
            }
            let mut sets: Vec<&str> = Vec::new();
            let mut values: Vec<rusqlite::types::Value> = Vec::new();
            let mut changes: Vec<String> = Vec::new();
            let push_string = |sets: &mut Vec<&'static str>,
                               values: &mut Vec<rusqlite::types::Value>,
                               column: &'static str,
                               value: Option<String>| {
                if let Some(value) = value {
                    sets.push(column);
                    values.push(rusqlite::types::Value::Text(value));
                }
            };
            if let Some(name) = request.name {
                let name = clean_optional(Some(name), 80);
                if name.is_empty() {
                    return Err(ApiError::bad_request("设备名称不能为空"));
                }
                changes.push(format!("name={name}"));
                push_string(&mut sets, &mut values, "name", Some(name));
            }
            if let Some(mgmt_ip) = request.mgmt_ip {
                let mgmt_ip = normalize_address(&mgmt_ip)?;
                ensure_unique_ip(db, &mgmt_ip, id)?;
                changes.push(format!("mgmt_ip={mgmt_ip}"));
                push_string(&mut sets, &mut values, "mgmt_ip", Some(mgmt_ip));
            }
            if let Some(device_type) = request.device_type {
                let device_type = device_type.trim().to_owned();
                validate_device_type(&device_type)?;
                push_string(&mut sets, &mut values, "device_type", Some(device_type));
            }
            if let Some(poll_interval) = request.poll_interval_sec {
                let poll_interval = validate_poll_interval(poll_interval)?;
                sets.push("poll_interval_sec");
                values.push(rusqlite::types::Value::Integer(poll_interval));
            }
            if let Some(credential_id) = request.credential_id {
                // credential_id=0 表示解除凭证绑定，其余取值必须是已有凭证。
                if credential_id == 0 {
                    sets.push("credential_id");
                    values.push(rusqlite::types::Value::Null);
                } else {
                    let credential_id = ensure_credential(db, Some(credential_id))?;
                    sets.push("credential_id");
                    values.push(match credential_id {
                        Some(value) => rusqlite::types::Value::Integer(value),
                        None => rusqlite::types::Value::Null,
                    });
                }
            }
            if let Some(enabled) = request.enabled {
                sets.push("enabled");
                values.push(rusqlite::types::Value::Integer(i64::from(enabled)));
            }
            push_string(
                &mut sets,
                &mut values,
                "vendor",
                request.vendor.map(|v| clean_optional(Some(v), 80)),
            );
            push_string(
                &mut sets,
                &mut values,
                "model",
                request.model.map(|v| clean_optional(Some(v), 80)),
            );
            push_string(
                &mut sets,
                &mut values,
                "serial",
                request.serial.map(|v| clean_optional(Some(v), 80)),
            );
            push_string(
                &mut sets,
                &mut values,
                "os_version",
                request.os_version.map(|v| clean_optional(Some(v), 120)),
            );
            push_string(
                &mut sets,
                &mut values,
                "location",
                request.location.map(|v| clean_optional(Some(v), 120)),
            );
            push_string(
                &mut sets,
                &mut values,
                "rack",
                request.rack.map(|v| clean_optional(Some(v), 60)),
            );
            push_string(
                &mut sets,
                &mut values,
                "notes",
                request.notes.map(|v| clean_optional(Some(v), 500)),
            );
            sets.push("updated_at");
            values.push(rusqlite::types::Value::Text(now_text()));
            let assignments: Vec<String> = sets
                .iter()
                .enumerate()
                .map(|(index, column)| format!("{column}=?{}", index + 2))
                .collect();
            let sql = format!(
                "UPDATE nms_devices SET {} WHERE id=?1",
                assignments.join(", ")
            );
            let mut dynamics = Vec::with_capacity(values.len() + 1);
            dynamics.push(rusqlite::types::Value::Integer(id));
            dynamics.extend(values);
            db.execute(&sql, rusqlite::params_from_iter(dynamics))?;
            let detail = if changes.is_empty() {
                "更新设备属性".to_string()
            } else {
                format!("更新设备属性：{}", changes.join("，"))
            };
            crate::api::audit(db, "nms.device.update", &format!("device:{id}"), &detail)?;
            Ok(())
        })
        .await?;
    let item = state.with_database(move |db| device_json(db, id)).await?;
    Ok(Json(item))
}

pub async fn delete_device(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            let name: Option<String> = db
                .query_row(
                    "SELECT name FROM nms_devices WHERE id=?1 AND deleted_at IS NULL",
                    params![id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(name) = name else {
                return Err(ApiError::not_found("网络设备"));
            };
            let now = now_text();
            db.execute(
                "UPDATE nms_devices SET deleted_at=?2, enabled=0, updated_at=?2 WHERE id=?1",
                params![id, now],
            )?;
            db.execute(
                "UPDATE nms_alerts SET active=0, resolved_at=?2, last_seen_at=?2 WHERE device_id=?1 AND active=1",
                params![id, now],
            )?;
            crate::api::audit(
                db,
                "nms.device.delete",
                &format!("device:{id}"),
                &format!("删除（软删除）网络设备 {name}"),
            )?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct ImportDevicesRequest {
    pub lines: String,
    pub credential_id: Option<i64>,
    #[serde(default)]
    pub default_type: Option<String>,
}

/// 批量导入：每行 `名称,管理IP[,设备类型[,位置]]`；若第一列本身是管理 IP，则按 `管理IP[,设备类型[,位置]]` 解析。
pub async fn import_devices(
    State(state): State<AppState>,
    Json(request): Json<ImportDevicesRequest>,
) -> Result<Json<Value>, ApiError> {
    let default_type = request
        .default_type
        .clone()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "switch".into());
    validate_device_type(&default_type)?;
    let lines: Vec<String> = request
        .lines
        .lines()
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    if lines.is_empty() {
        return Err(ApiError::bad_request("请粘贴至少一行设备信息"));
    }
    if lines.len() > 200 {
        return Err(ApiError::bad_request("单次最多导入 200 台设备"));
    }
    let result = state
        .with_database(move |db| {
            let credential_id = ensure_credential(db, request.credential_id)?;
            let mut created = 0usize;
            let mut skipped: Vec<Value> = Vec::new();
            for line in lines {
                let parts: Vec<&str> = line
                    .split([',', '，', '\t', ';'])
                    .map(str::trim)
                    .collect();
                let (name, ip_text, type_text, location) = if parts[0].parse::<IpAddr>().is_ok()
                    || parts[0].parse::<SocketAddr>().is_ok()
                {
                    let location = if parts.len() > 2 { parts[2] } else { "" };
                    (
                        parts[0].to_string(),
                        parts[0].to_string(),
                        parts.get(1).copied().unwrap_or(""),
                        location,
                    )
                } else if parts.len() >= 2 {
                    (
                        parts[0].to_string(),
                        parts[1].to_string(),
                        parts.get(2).copied().unwrap_or(""),
                        parts.get(3).copied().unwrap_or(""),
                    )
                } else {
                    skipped.push(json!({"line": line, "reason": "缺少管理 IP（格式：名称,管理IP[,类型[,位置]]）"}));
                    continue;
                };
                let mgmt_ip = match normalize_address(&ip_text) {
                    Ok(value) => value,
                    Err(error) => {
                        skipped.push(json!({"line": line, "reason": error.message}));
                        continue;
                    }
                };
                if let Err(error) = ensure_unique_ip(db, &mgmt_ip, 0) {
                    skipped.push(json!({"line": line, "reason": error.message}));
                    continue;
                }
                let device_type = if type_text.is_empty() {
                    default_type.clone()
                } else {
                    type_text.to_string()
                };
                if validate_device_type(&device_type).is_err() {
                    skipped.push(json!({"line": line, "reason": format!("设备类型无效：{device_type}")}));
                    continue;
                }
                let request = CreateDeviceRequest {
                    name: Some(name.clone()),
                    mgmt_ip: mgmt_ip.clone(),
                    device_type: Some(device_type),
                    vendor: None,
                    model: None,
                    location: if location.is_empty() {
                        None
                    } else {
                        Some(location.to_string())
                    },
                    rack: None,
                    credential_id,
                    poll_interval_sec: None,
                    notes: None,
                    enabled: Some(true),
                };
                match insert_device(db, &request, &mgmt_ip, &name) {
                    Ok(_) => created += 1,
                    Err(error) => skipped.push(json!({"line": line, "reason": error.message})),
                }
            }
            crate::api::audit(
                db,
                "nms.device.import",
                "device:batch",
                &format!("批量导入设备：成功 {created} 台，跳过 {} 台", skipped.len()),
            )?;
            Ok(json!({"created": created, "skipped": skipped}))
        })
        .await?;
    Ok(Json(result))
}

// ---------------------------------------------------------------------------
// 轮询
// ---------------------------------------------------------------------------

struct PollTarget {
    addr: SocketAddr,
    community: String,
    settings: NmsSettings,
}

async fn load_poll_target(state: &AppState, device_id: i64) -> Result<PollTarget, ApiError> {
    let runtime = state.nms.clone();
    let (addr, community, settings) = state
        .with_database(move |db| {
            let row: Option<(String, Option<i64>)> = db
                .query_row(
                    "SELECT mgmt_ip, credential_id FROM nms_devices WHERE id=?1 AND deleted_at IS NULL",
                    params![device_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((mgmt_ip, credential_id)) = row else {
                return Err(ApiError::not_found("网络设备"));
            };
            let credential_id =
                credential_id.ok_or_else(|| ApiError::bad_request("设备尚未配置 SNMP 凭证"))?;
            let credential: Option<(String, Vec<u8>)> = db
                .query_row(
                    "SELECT kind, encrypted_secret FROM nms_credentials WHERE id=?1",
                    params![credential_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((kind, encrypted)) = credential else {
                return Err(ApiError::bad_request("设备关联的凭证已不存在"));
            };
            if kind != "snmp_v2c" {
                return Err(ApiError::bad_request("当前版本仅支持 SNMP v2c 凭证"));
            }
            let community = runtime.decrypt(&encrypted)?;
            let settings = load_settings(db)?;
            let addr = snmp_addr(&mgmt_ip).map_err(ApiError::bad_request)?;
            Ok((addr, community, settings))
        })
        .await?;
    Ok(PollTarget {
        addr,
        community,
        settings,
    })
}

/// 对一个设备执行一次轮询并把结果写入数据库（成功/失败都会更新设备状态与告警）。
pub async fn poll_device_internal(
    state: &AppState,
    device_id: i64,
) -> Result<poll::PollReport, ApiError> {
    let target = load_poll_target(state, device_id).await?;
    let PollTarget {
        addr,
        community,
        settings,
    } = target;
    let started = Instant::now();
    let probe_result = tokio::task::spawn_blocking(move || {
        let output = snmp::probe(addr, &community, Utc::now(), snmp::DEFAULT_TIMEOUT);
        (output, started.elapsed().as_millis() as i64)
    })
    .await
    .map_err(|error| ApiError::internal(format!("轮询任务异常：{error}")))?;
    let (output, latency_ms) = probe_result;
    state
        .with_database(move |db| {
            let now = Utc::now();
            match output {
                Ok(probe_output) => {
                    poll::apply_success(db, device_id, &probe_output, latency_ms, &settings, now)
                }
                Err(error) => poll::apply_failure(db, device_id, &error, &settings, now),
            }
        })
        .await
}

pub async fn poll_device_now(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let report = poll_device_internal(&state, id).await?;
    let ok = report.ok;
    let status = report.status.clone();
    state
        .with_database(move |db| {
            crate::api::audit(
                db,
                "nms.device.poll",
                &format!("device:{id}"),
                &format!("立即轮询：{}（{status}）", if ok { "成功" } else { "失败" }),
            )?;
            Ok(())
        })
        .await?;
    Ok(Json(
        serde_json::to_value(&report).unwrap_or_else(|_| json!({})),
    ))
}

async fn poll_due_devices(state: AppState) -> Result<(), ApiError> {
    let ids: Vec<i64> = state
        .with_database(|db| {
            let settings = load_settings(db)?;
            let mut statement = db.prepare(
                "SELECT d.id FROM nms_devices d
                 WHERE d.deleted_at IS NULL AND d.enabled=1 AND d.credential_id IS NOT NULL
                   AND (d.last_poll_at IS NULL
                        OR julianday(d.last_poll_at)
                           + (CASE WHEN d.poll_interval_sec > 0 THEN d.poll_interval_sec ELSE ?1 END) / 86400.0
                           <= julianday('now'))
                 ORDER BY COALESCE(d.last_poll_at, '') ASC LIMIT 64",
            )?;
            let rows = statement
                .query_map(params![settings.poll_interval_sec], |row| row.get::<_, i64>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .await?;
    if ids.is_empty() {
        return Ok(());
    }
    let mut tasks = JoinSet::new();
    for id in ids {
        while tasks.len() >= MAX_POLL_CONCURRENCY {
            tasks.join_next().await;
        }
        let state = state.clone();
        tasks.spawn(async move {
            if let Err(error) = poll_device_internal(&state, id).await {
                eprintln!("轮询网络设备 {id} 失败：{}", error.message);
            }
        });
    }
    while tasks.join_next().await.is_some() {}
    Ok(())
}

/// 启动轮询调度：启动 10 秒后首次扫描，此后每 15 秒检查一次到期设备（并发上限 16）。
pub fn start_scheduler(state: AppState) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        loop {
            if let Err(error) = poll_due_devices(state.clone()).await {
                eprintln!("网络设备轮询调度失败：{}", error.message);
            }
            tokio::time::sleep(Duration::from_secs(SCHEDULER_TICK_SECONDS)).await;
        }
    });
}

// ---------------------------------------------------------------------------
// 端口与指标
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct InterfaceQuery {
    pub include_virtual: Option<String>,
}

pub async fn list_interfaces(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<InterfaceQuery>,
) -> Result<Json<Value>, ApiError> {
    let include_virtual = matches!(query.include_virtual.as_deref(), Some("1" | "true" | "yes"));
    let payload = state
        .with_database(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM nms_devices WHERE id=?1 AND deleted_at IS NULL)",
                params![id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(ApiError::not_found("网络设备"));
            }
            let mut statement = db.prepare(
                "SELECT if_index, if_name, if_descr, if_alias, if_type, admin_status, oper_status, speed_bps,
                        mac_address, mtu, is_physical, last_change_at, in_bps, out_bps, utilization_percent,
                        in_errors_delta, out_errors_delta, high_util_since, updated_at, last_poll_at
                 FROM nms_interfaces WHERE device_id=?1 AND (?2=1 OR is_physical=1)
                 ORDER BY is_physical DESC, if_index",
            )?;
            let items = statement
                .query_map(params![id, i64::from(include_virtual)], |row| {
                    Ok(json!({
                        "if_index": row.get::<_, i64>(0)?,
                        "if_name": row.get::<_, String>(1)?,
                        "if_descr": row.get::<_, String>(2)?,
                        "if_alias": row.get::<_, String>(3)?,
                        "if_type": row.get::<_, i64>(4)?,
                        "admin_status": row.get::<_, i64>(5)?,
                        "oper_status": row.get::<_, i64>(6)?,
                        "speed_bps": row.get::<_, i64>(7)?,
                        "mac_address": row.get::<_, String>(8)?,
                        "mtu": row.get::<_, i64>(9)?,
                        "is_physical": row.get::<_, i64>(10)? != 0,
                        "last_change_at": row.get::<_, Option<String>>(11)?,
                        "in_bps": row.get::<_, f64>(12)?,
                        "out_bps": row.get::<_, f64>(13)?,
                        "utilization_percent": row.get::<_, f64>(14)?,
                        "in_errors_delta": row.get::<_, i64>(15)?,
                        "out_errors_delta": row.get::<_, i64>(16)?,
                        "high_util_since": row.get::<_, Option<String>>(17)?,
                        "updated_at": row.get::<_, String>(18)?,
                        "last_poll_at": row.get::<_, Option<String>>(19)?,
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let stats: (i64, i64, i64) = db.query_row(
                "SELECT count(*),
                        COALESCE(sum(CASE WHEN is_physical=1 THEN 1 ELSE 0 END), 0),
                        COALESCE(sum(CASE WHEN is_physical=1 AND oper_status=1 THEN 1 ELSE 0 END), 0)
                 FROM nms_interfaces WHERE device_id=?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            Ok(json!({
                "device_id": id,
                "include_virtual": include_virtual,
                "items": items,
                "counts": {
                    "total": stats.0,
                    "physical": stats.1,
                    "physical_up": stats.2,
                    "physical_down": stats.1 - stats.2,
                },
            }))
        })
        .await?;
    Ok(Json(payload))
}

#[derive(Deserialize)]
pub struct MetricsQuery {
    pub range: Option<String>,
    pub if_index: Option<i64>,
}

fn range_window(range: &str) -> (&'static str, i64) {
    match range {
        "1h" => ("1h", 3600),
        "7d" => ("7d", 7 * 86_400),
        _ => ("24h", 86_400),
    }
}

fn bucket_seconds(range: &str) -> i64 {
    match range {
        "1h" => 60,
        "7d" => 1800,
        _ => 300,
    }
}

fn bucket_start(epoch: i64, seconds: i64) -> i64 {
    if seconds <= 0 {
        return epoch;
    }
    epoch - epoch.rem_euclid(seconds)
}

type InterfaceBuckets = BTreeMap<i64, BTreeMap<String, (f64, f64, f64, f64)>>;

#[derive(Default)]
struct DeviceBucketAcc {
    cpu_sum: f64,
    cpu_n: u32,
    mem_sum: f64,
    mem_n: u32,
    temp_sum: f64,
    temp_n: u32,
    last_uptime: Option<i64>,
}

fn epoch_to_rfc3339(epoch: i64) -> String {
    DateTime::from_timestamp(epoch, 0)
        .unwrap_or_else(Utc::now)
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub async fn device_metrics(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<MetricsQuery>,
) -> Result<Json<Value>, ApiError> {
    let (range_key, window_secs) = range_window(query.range.as_deref().unwrap_or("24h"));
    let range = range_key.to_string();
    let if_index = query.if_index.filter(|value| *value > 0);
    let bucket = bucket_seconds(&range);
    let since = (Utc::now() - ChronoDuration::seconds(window_secs))
        .to_rfc3339_opts(SecondsFormat::Secs, true);
    let payload = state
        .with_database(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM nms_devices WHERE id=?1 AND deleted_at IS NULL)",
                params![id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(ApiError::not_found("网络设备"));
            }
            // 每个时间桶内先按采样时刻把多端口求平均，再对桶内采样求平均，避免端口数放大取值。
            let mut per_bucket: InterfaceBuckets = BTreeMap::new();
            {
                let mut statement = db.prepare(
                    "SELECT sampled_at, in_bps, out_bps, COALESCE(in_errors,0), COALESCE(out_errors,0)
                     FROM nms_interface_samples
                     WHERE device_id=?1 AND sampled_at >= ?2 AND (?3 IS NULL OR if_index=?3)
                     ORDER BY sampled_at",
                )?;
                let rows = statement
                    .query_map(params![id, since, if_index], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, f64>(1)?,
                            row.get::<_, f64>(2)?,
                            row.get::<_, i64>(3)? as f64,
                            row.get::<_, i64>(4)? as f64,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                for (sampled_at, in_bps, out_bps, in_errors, out_errors) in rows {
                    let Ok(parsed) = DateTime::parse_from_rfc3339(&sampled_at) else {
                        continue;
                    };
                    let key = bucket_start(parsed.timestamp(), bucket);
                    let slot = per_bucket.entry(key).or_default();
                    let entry = slot.entry(sampled_at).or_insert((0.0, 0.0, 0.0, 0.0));
                    entry.0 += in_bps;
                    entry.1 += out_bps;
                    entry.2 += in_errors;
                    entry.3 += out_errors;
                }
            }
            let mut interface_series = Vec::with_capacity(per_bucket.len());
            for (bucket_epoch, samples) in per_bucket {
                let count = samples.len() as f64;
                if count == 0.0 {
                    continue;
                }
                let (mut in_sum, mut out_sum, mut in_err_max, mut out_err_max): (f64, f64, f64, f64) = (0.0, 0.0, 0.0, 0.0);
                for (in_bps, out_bps, in_errors, out_errors) in samples.values() {
                    in_sum += in_bps;
                    out_sum += out_bps;
                    in_err_max = in_err_max.max(*in_errors);
                    out_err_max = out_err_max.max(*out_errors);
                }
                interface_series.push(json!({
                    "at": epoch_to_rfc3339(bucket_epoch),
                    "in_bps": (in_sum / count * 10.0).round() / 10.0,
                    "out_bps": (out_sum / count * 10.0).round() / 10.0,
                    "in_errors": in_err_max as i64,
                    "out_errors": out_err_max as i64,
                    "samples": count as i64,
                }));
            }

            let mut device_buckets: BTreeMap<i64, DeviceBucketAcc> = BTreeMap::new();
            {
                let mut statement = db.prepare(
                    "SELECT sampled_at, cpu_percent, mem_percent, temperature_c, uptime_seconds
                     FROM nms_device_samples WHERE device_id=?1 AND sampled_at >= ?2 ORDER BY sampled_at",
                )?;
                let rows = statement
                    .query_map(params![id, since], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Option<f64>>(1)?,
                            row.get::<_, Option<f64>>(2)?,
                            row.get::<_, Option<f64>>(3)?,
                            row.get::<_, Option<i64>>(4)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                for (sampled_at, cpu, mem, temp, uptime) in rows {
                    let Ok(parsed) = DateTime::parse_from_rfc3339(&sampled_at) else {
                        continue;
                    };
                    let key = bucket_start(parsed.timestamp(), bucket);
                    let entry = device_buckets.entry(key).or_default();
                    if let Some(value) = cpu {
                        entry.cpu_sum += value;
                        entry.cpu_n += 1;
                    }
                    if let Some(value) = mem {
                        entry.mem_sum += value;
                        entry.mem_n += 1;
                    }
                    if let Some(value) = temp {
                        entry.temp_sum += value;
                        entry.temp_n += 1;
                    }
                    if uptime.is_some() {
                        entry.last_uptime = uptime;
                    }
                }
            }
            let device_series: Vec<Value> = device_buckets
                .into_iter()
                .map(|(bucket_epoch, acc)| {
                    json!({
                        "at": epoch_to_rfc3339(bucket_epoch),
                        "cpu_percent": (acc.cpu_n > 0).then(|| (acc.cpu_sum / f64::from(acc.cpu_n) * 10.0).round() / 10.0),
                        "mem_percent": (acc.mem_n > 0).then(|| (acc.mem_sum / f64::from(acc.mem_n) * 10.0).round() / 10.0),
                        "temperature_c": (acc.temp_n > 0).then(|| (acc.temp_sum / f64::from(acc.temp_n) * 10.0).round() / 10.0),
                        "uptime_seconds": acc.last_uptime,
                    })
                })
                .collect();

            Ok(json!({
                "range": range,
                "if_index": if_index,
                "bucket_seconds": bucket,
                "since": since,
                "interface_series": interface_series,
                "device_series": device_series,
            }))
        })
        .await?;
    Ok(Json(payload))
}

// ---------------------------------------------------------------------------
// 告警
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct AlertQuery {
    pub status: Option<String>,
    pub severity: Option<String>,
    pub device_id: Option<i64>,
}

fn alert_json(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let detail_text: String = row.get(8)?;
    Ok(json!({
        "id": row.get::<_, i64>(0)?,
        "device_id": row.get::<_, i64>(1)?,
        "device_name": row.get::<_, String>(2)?,
        "device_ip": row.get::<_, String>(3)?,
        "kind": row.get::<_, String>(4)?,
        "subject": row.get::<_, String>(5)?,
        "severity": row.get::<_, String>(6)?,
        "active": row.get::<_, i64>(7)? != 0,
        "detail": serde_json::from_str::<Value>(&detail_text).unwrap_or_else(|_| json!({})),
        "first_seen_at": row.get::<_, String>(9)?,
        "last_seen_at": row.get::<_, String>(10)?,
        "resolved_at": row.get::<_, Option<String>>(11)?,
        "ack_by": row.get::<_, Option<String>>(12)?,
        "ack_at": row.get::<_, Option<String>>(13)?,
        "ack_note": row.get::<_, String>(14)?,
    }))
}

pub async fn list_alerts(
    State(state): State<AppState>,
    Query(query): Query<AlertQuery>,
) -> Result<Json<Value>, ApiError> {
    let status = query
        .status
        .filter(|value| ["active", "resolved", "all"].contains(&value.as_str()))
        .unwrap_or_else(|| "active".into());
    let severity = query.severity.unwrap_or_default();
    let device_id = query.device_id.unwrap_or(0);
    let payload = state
        .with_database(move |db| {
            let mut statement = db.prepare(
                "SELECT a.id, a.device_id, d.name, d.mgmt_ip, a.kind, a.subject, a.severity, a.active,
                        a.detail_json, a.first_seen_at, a.last_seen_at, a.resolved_at, a.ack_by, a.ack_at, a.ack_note
                 FROM nms_alerts a JOIN nms_devices d ON d.id=a.device_id
                 WHERE d.deleted_at IS NULL
                   AND (?1='all' OR (a.active=1 AND ?1='active') OR (a.active=0 AND ?1='resolved'))
                   AND (?2='' OR a.severity=?2)
                   AND (?3=0 OR a.device_id=?3)
                 ORDER BY a.active DESC, CASE a.severity WHEN 'critical' THEN 0 ELSE 1 END, a.last_seen_at DESC, a.id DESC
                 LIMIT 300",
            )?;
            let items = statement
                .query_map(params![status, severity, device_id], alert_json)?
                .collect::<Result<Vec<_>, _>>()?;
            let active: i64 = db.query_row(
                "SELECT count(*) FROM nms_alerts a JOIN nms_devices d ON d.id=a.device_id
                 WHERE a.active=1 AND d.deleted_at IS NULL",
                [],
                |row| row.get(0),
            )?;
            let total = items.len();
            Ok(json!({"items": items, "total": total, "active": active}))
        })
        .await?;
    Ok(Json(payload))
}

#[derive(Deserialize)]
pub struct AckAlertRequest {
    pub note: Option<String>,
}

pub async fn ack_alert(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(request): Json<AckAlertRequest>,
) -> Result<Json<Value>, ApiError> {
    let note = clean_optional(request.note, 200);
    let alert = state
        .with_database(move |db| {
            let now = now_text();
            let updated = db.execute(
                "UPDATE nms_alerts SET ack_by='admin', ack_at=?2, ack_note=?3 WHERE id=?1",
                params![id, now, note],
            )?;
            if updated == 0 {
                return Err(ApiError::not_found("网络告警"));
            }
            crate::api::audit(
                db,
                "nms.alert.ack",
                &format!("alert:{id}"),
                &format!("确认网络告警{}{}", id, if note.is_empty() { String::new() } else { format!("：{note}") }),
            )?;
            db.query_row(
                "SELECT a.id, a.device_id, d.name, d.mgmt_ip, a.kind, a.subject, a.severity, a.active,
                        a.detail_json, a.first_seen_at, a.last_seen_at, a.resolved_at, a.ack_by, a.ack_at, a.ack_note
                 FROM nms_alerts a JOIN nms_devices d ON d.id=a.device_id WHERE a.id=?1",
                params![id],
                alert_json,
            )
            .optional()?
            .ok_or_else(|| ApiError::not_found("网络告警"))
        })
        .await?;
    Ok(Json(alert))
}

// ---------------------------------------------------------------------------
// 设置接口
// ---------------------------------------------------------------------------

pub async fn get_settings(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let settings = state.with_database(|db| load_settings(db)).await?;
    Ok(Json(settings_json(settings)))
}

pub async fn update_settings(
    State(state): State<AppState>,
    Json(settings): Json<NmsSettings>,
) -> Result<Json<Value>, ApiError> {
    settings.validate()?;
    let saved = settings.clone();
    state
        .with_database(move |db| {
            save_settings(db, &settings)?;
            crate::api::audit(
                db,
                "nms.settings.update",
                "nms:settings",
                &format!(
                    "更新 NMS 设置：轮询间隔 {}s，离线阈值 {} 次，利用率阈值 {}%（持续 {}s），错包率阈值 {}%",
                    settings.poll_interval_sec,
                    settings.offline_failures,
                    settings.utilization_threshold,
                    settings.utilization_sustain_sec,
                    settings.error_rate_threshold
                ),
            )?;
            Ok(())
        })
        .await?;
    Ok(Json(settings_json(saved)))
}

/// 启动前创建 NMS 主密钥文件所在目录（数据库目录由 main 提前创建）。
pub fn key_path_for(database_path: &FsPath) -> std::path::PathBuf {
    let parent = database_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| FsPath::new("."));
    parent.join("nms.key")
}

/// 供测试与本地调试使用：启动一个接收 SNMP 请求的最小 UDP 应答器线程（见测试模块）。
#[cfg(test)]
pub(crate) mod test_support {
    use super::snmp::{Oid, SnmpValue};
    use std::collections::BTreeMap;
    use std::net::UdpSocket;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread::JoinHandle;
    use std::time::Duration;

    pub struct MockAgent {
        pub addr: std::net::SocketAddr,
        stop: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
    }

    impl MockAgent {
        pub fn start(tree: BTreeMap<Oid, SnmpValue>, community: &str) -> Self {
            let socket = UdpSocket::bind("127.0.0.1:0").expect("绑定本地 UDP 端口");
            socket
                .set_read_timeout(Some(Duration::from_millis(120)))
                .unwrap();
            let addr = socket.local_addr().unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&stop);
            let community = community.to_string();
            let handle = std::thread::spawn(move || {
                let mut buffer = vec![0u8; 65_535];
                while !flag.load(Ordering::Relaxed) {
                    let Ok((length, peer)) = socket.recv_from(&mut buffer) else {
                        continue;
                    };
                    if let Some(response) = respond(&buffer[..length], &tree, &community) {
                        let _ = socket.send_to(&response, peer);
                    }
                }
            });
            Self {
                addr,
                stop,
                handle: Some(handle),
            }
        }
    }

    impl Drop for MockAgent {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn respond(packet: &[u8], tree: &BTreeMap<Oid, SnmpValue>, community: &str) -> Option<Vec<u8>> {
        let (request_id, req_community, pdu_tag, _field1, field2, oids) = parse_request(packet)?;
        if req_community != community {
            return None;
        }
        let mut results: Vec<(Oid, SnmpValue)> = Vec::new();
        match pdu_tag {
            0xa0 => {
                for oid in &oids {
                    let value = tree.get(oid).cloned().unwrap_or(SnmpValue::Exception);
                    results.push((oid.clone(), value));
                }
            }
            0xa1 => {
                for oid in &oids {
                    if let Some((next_oid, next_value)) = next_oid(tree, oid) {
                        results.push((next_oid, next_value));
                    } else {
                        results.push((oid.clone(), SnmpValue::Exception));
                    }
                }
            }
            0xa5 => {
                let repetitions = field2.max(0) as usize;
                let mut cursor = oids.first().cloned();
                for _ in 0..repetitions {
                    let Some(current) = cursor.clone() else { break };
                    match next_oid(tree, &current) {
                        Some((next, value)) => {
                            results.push((next.clone(), value));
                            cursor = Some(next);
                        }
                        None => {
                            results.push((current, SnmpValue::Exception));
                            break;
                        }
                    }
                }
            }
            _ => return None,
        }
        Some(build_response(1, community, pdu_tag, request_id, &results))
    }

    fn next_oid(tree: &BTreeMap<Oid, SnmpValue>, oid: &Oid) -> Option<(Oid, SnmpValue)> {
        tree.iter()
            .find(|(key, _)| *key > oid)
            .map(|(key, value)| (key.clone(), value.clone()))
    }

    fn parse_request(packet: &[u8]) -> Option<(i64, String, u8, i64, i64, Vec<Oid>)> {
        let (tag, message) = read_tlv(packet)?;
        if tag != 0x30 {
            return None;
        }
        let mut pos = 0;
        let (version_tag, version_bytes) = read_tlv_at(message, &mut pos)?;
        if version_tag != 0x02 {
            return None;
        }
        let _version = decode_int(version_bytes)?;
        let (community_tag, community_bytes) = read_tlv_at(message, &mut pos)?;
        if community_tag != 0x04 {
            return None;
        }
        let community = String::from_utf8(community_bytes.to_vec()).ok()?;
        let (pdu_tag, pdu) = read_tlv_at(message, &mut pos)?;
        let mut ppos = 0;
        let (_, request_id) = read_tlv_at(pdu, &mut ppos)?;
        let request_id = decode_int(request_id)?;
        let (_, field1) = read_tlv_at(pdu, &mut ppos)?;
        let field1 = decode_int(field1)?;
        let (_, field2) = read_tlv_at(pdu, &mut ppos)?;
        let field2 = decode_int(field2)?;
        let (varbind_tag, varbinds) = read_tlv_at(pdu, &mut ppos)?;
        if varbind_tag != 0x30 {
            return None;
        }
        let mut vpos = 0;
        let mut oids = Vec::new();
        while vpos < varbinds.len() {
            let (_, varbind) = read_tlv_at(varbinds, &mut vpos)?;
            let mut vbpos = 0;
            let (oid_tag, oid_bytes) = read_tlv_at(varbind, &mut vbpos)?;
            if oid_tag != 0x06 {
                return None;
            }
            oids.push(decode_oid(oid_bytes)?);
        }
        Some((request_id, community, pdu_tag, field1, field2, oids))
    }

    fn read_tlv_at<'a>(data: &'a [u8], pos: &mut usize) -> Option<(u8, &'a [u8])> {
        if *pos + 2 > data.len() {
            return None;
        }
        let tag = data[*pos];
        *pos += 1;
        let first = data[*pos];
        *pos += 1;
        let length = if first & 0x80 == 0 {
            first as usize
        } else {
            let count = (first & 0x7f) as usize;
            if count == 0 || count > 4 || *pos + count > data.len() {
                return None;
            }
            let mut value = 0usize;
            for _ in 0..count {
                value = (value << 8) | data[*pos] as usize;
                *pos += 1;
            }
            value
        };
        if *pos + length > data.len() {
            return None;
        }
        let content = &data[*pos..*pos + length];
        *pos += length;
        Some((tag, content))
    }

    fn read_tlv(data: &[u8]) -> Option<(u8, &[u8])> {
        let mut pos = 0;
        read_tlv_at(data, &mut pos)
    }

    fn decode_int(bytes: &[u8]) -> Option<i64> {
        if bytes.is_empty() || bytes.len() > 8 {
            return None;
        }
        let mut value: i64 = if bytes[0] & 0x80 != 0 { -1 } else { 0 };
        for byte in bytes {
            value = (value << 8) | i64::from(*byte);
        }
        Some(value)
    }

    fn decode_oid(bytes: &[u8]) -> Option<Oid> {
        if bytes.is_empty() {
            return None;
        }
        let mut values = Vec::new();
        let mut current: u64 = 0;
        for byte in bytes {
            current = (current << 7) | u64::from(byte & 0x7f);
            if byte & 0x80 == 0 {
                values.push(current);
                current = 0;
            }
        }
        if values.is_empty() {
            return None;
        }
        let first = values.remove(0);
        let (a, b) = if first < 40 {
            (0, first)
        } else if first < 80 {
            (1, first - 40)
        } else {
            (2, first - 80)
        };
        let mut oid = vec![a, b];
        oid.extend(values);
        Some(oid)
    }

    fn encode_len(length: usize) -> Vec<u8> {
        if length < 0x80 {
            return vec![length as u8];
        }
        let mut bytes = Vec::new();
        let mut value = length;
        while value > 0 {
            bytes.push((value & 0xff) as u8);
            value >>= 8;
        }
        bytes.reverse();
        let mut out = vec![0x80 | bytes.len() as u8];
        out.extend(bytes);
        out
    }

    fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        out.extend(encode_len(content.len()));
        out.extend(content);
        out
    }

    fn int_content(value: i64) -> Vec<u8> {
        let bytes = value.to_be_bytes();
        let mut start = 0;
        while start < bytes.len() - 1 {
            let current = bytes[start];
            let next = bytes[start + 1];
            if (current == 0 && next & 0x80 == 0) || (current == 0xff && next & 0x80 != 0) {
                start += 1;
            } else {
                break;
            }
        }
        bytes[start..].to_vec()
    }

    fn encode_oid(oid: &[u64]) -> Vec<u8> {
        let mut out = Vec::new();
        let push = |mut value: u64, out: &mut Vec<u8>| {
            let mut chunks = vec![(value & 0x7f) as u8];
            value >>= 7;
            while value > 0 {
                chunks.push(((value & 0x7f) as u8) | 0x80);
                value >>= 7;
            }
            chunks.reverse();
            out.extend(chunks);
        };
        push(oid[0] * 40 + oid[1], &mut out);
        for arc in &oid[2..] {
            push(*arc, &mut out);
        }
        out
    }

    fn encode_value(value: &SnmpValue) -> Vec<u8> {
        match value {
            SnmpValue::Integer(number) => tlv(0x02, &int_content(*number)),
            SnmpValue::Counter(number) => {
                let mut bytes = number.to_be_bytes().to_vec();
                while bytes.len() > 1 && bytes[0] == 0 && bytes[1] & 0x80 == 0 {
                    bytes.remove(0);
                }
                if bytes[0] & 0x80 != 0 {
                    bytes.insert(0, 0);
                }
                tlv(0x46, &bytes)
            }
            SnmpValue::String(bytes) => tlv(0x04, bytes),
            SnmpValue::Oid(oid) => tlv(0x06, &encode_oid(oid)),
            SnmpValue::Ip(text) => {
                let parts: Vec<u8> = text
                    .split('.')
                    .filter_map(|part| part.parse().ok())
                    .collect();
                if parts.len() == 4 {
                    tlv(0x40, &parts)
                } else {
                    tlv(0x05, &[])
                }
            }
            SnmpValue::Null => tlv(0x05, &[]),
            SnmpValue::Exception => tlv(0x82, &[]),
            SnmpValue::Other => tlv(0x05, &[]),
        }
    }

    fn build_response(
        version: i64,
        community: &str,
        request_pdu_tag: u8,
        request_id: i64,
        results: &[(Oid, SnmpValue)],
    ) -> Vec<u8> {
        let _ = request_pdu_tag;
        let mut varbind_list = Vec::new();
        for (oid, value) in results {
            let mut varbind = Vec::new();
            varbind.extend(tlv(0x06, &encode_oid(oid)));
            varbind.extend(encode_value(value));
            varbind_list.extend(tlv(0x30, &varbind));
        }
        let mut pdu = Vec::new();
        pdu.extend(tlv(0x02, &int_content(request_id)));
        pdu.extend(tlv(0x02, &int_content(0)));
        pdu.extend(tlv(0x02, &int_content(0)));
        pdu.extend(tlv(0x30, &varbind_list));
        let mut message = Vec::new();
        message.extend(tlv(0x02, &int_content(version)));
        message.extend(tlv(0x04, community.as_bytes()));
        message.extend(tlv(0xa2, &pdu));
        tlv(0x30, &message)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::MockAgent;
    use super::*;
    use crate::db;
    use std::collections::BTreeMap;

    fn oid(text: &str) -> Vec<u64> {
        snmp::parse_oid(text).unwrap()
    }

    fn sample_tree(descr: &str, oper_status_1: u64) -> BTreeMap<Vec<u64>, snmp::SnmpValue> {
        use snmp::SnmpValue;
        let mut tree = BTreeMap::new();
        tree.insert(
            oid("1.3.6.1.2.1.1.1.0"),
            SnmpValue::String(descr.as_bytes().to_vec()),
        );
        tree.insert(
            oid("1.3.6.1.2.1.1.2.0"),
            SnmpValue::Oid(oid("1.3.6.1.4.1.2011.2.23.473")),
        );
        tree.insert(oid("1.3.6.1.2.1.1.3.0"), SnmpValue::Counter(123_456));
        tree.insert(
            oid("1.3.6.1.2.1.1.4.0"),
            SnmpValue::String(b"noc@example.com".to_vec()),
        );
        tree.insert(
            oid("1.3.6.1.2.1.1.5.0"),
            SnmpValue::String(b"SW-CORE-01".to_vec()),
        );
        tree.insert(
            oid("1.3.6.1.2.1.1.6.0"),
            SnmpValue::String(b"3F-A01".to_vec()),
        );
        // ifTable：端口 1 为物理百兆口，端口 2 为 Vlanif（虚拟）。
        let table = "1.3.6.1.2.1.2.2.1";
        let ifs = [
            (1u64, "GigabitEthernet0/0/1", 6u64, 1u64, oper_status_1),
            (2, "Vlanif10", 135, 1, 1),
        ];
        for (index, name, if_type, admin, oper) in ifs {
            tree.insert(
                oid(&format!("{table}.2.{index}")),
                SnmpValue::String(name.as_bytes().to_vec()),
            );
            tree.insert(
                oid(&format!("{table}.3.{index}")),
                SnmpValue::Integer(if_type as i64),
            );
            tree.insert(oid(&format!("{table}.4.{index}")), SnmpValue::Integer(1500));
            tree.insert(
                oid(&format!("{table}.5.{index}")),
                SnmpValue::Counter(100_000_000),
            );
            tree.insert(
                oid(&format!("{table}.6.{index}")),
                SnmpValue::String(vec![0x00, 0x11, 0x22, 0x33, 0x44, 0x55]),
            );
            tree.insert(
                oid(&format!("{table}.7.{index}")),
                SnmpValue::Integer(admin as i64),
            );
            tree.insert(
                oid(&format!("{table}.8.{index}")),
                SnmpValue::Integer(oper as i64),
            );
            tree.insert(oid(&format!("{table}.9.{index}")), SnmpValue::Counter(100));
            tree.insert(
                oid(&format!("{table}.10.{index}")),
                SnmpValue::Counter(1_000),
            );
            tree.insert(
                oid(&format!("{table}.16.{index}")),
                SnmpValue::Counter(2_000),
            );
            tree.insert(oid(&format!("{table}.14.{index}")), SnmpValue::Counter(0));
            tree.insert(oid(&format!("{table}.20.{index}")), SnmpValue::Counter(0));
        }
        let ifx = "1.3.6.1.2.1.31.1.1.1";
        for (index, alias, hc_in, hc_out, pkts_in, pkts_out) in [
            (1u64, "上联", 1_000u64, 2_000u64, 100u64, 200u64),
            (2, "管理", 10, 20, 1, 2),
        ] {
            let name = if index == 1 { "GE0/0/1" } else { "Vlanif10" };
            tree.insert(
                oid(&format!("{ifx}.1.{index}")),
                SnmpValue::String(name.as_bytes().to_vec()),
            );
            tree.insert(
                oid(&format!("{ifx}.18.{index}")),
                SnmpValue::String(alias.as_bytes().to_vec()),
            );
            tree.insert(oid(&format!("{ifx}.15.{index}")), SnmpValue::Counter(1000));
            tree.insert(oid(&format!("{ifx}.6.{index}")), SnmpValue::Counter(hc_in));
            tree.insert(
                oid(&format!("{ifx}.10.{index}")),
                SnmpValue::Counter(hc_out),
            );
            tree.insert(
                oid(&format!("{ifx}.7.{index}")),
                SnmpValue::Counter(pkts_in),
            );
            tree.insert(
                oid(&format!("{ifx}.11.{index}")),
                SnmpValue::Counter(pkts_out),
            );
        }
        // 华为私有指标：CPU 12% / 内存 34% / 温度 45℃。
        tree.insert(
            oid("1.3.6.1.4.1.2011.5.25.31.1.1.1.1.5.1"),
            SnmpValue::Integer(12),
        );
        tree.insert(
            oid("1.3.6.1.4.1.2011.5.25.31.1.1.1.1.7.1"),
            SnmpValue::Integer(34),
        );
        tree.insert(
            oid("1.3.6.1.4.1.2011.5.25.31.1.1.1.1.11.1"),
            SnmpValue::Integer(45),
        );
        tree
    }

    fn insert_device_fixture(db: &Connection, addr: &str) -> i64 {
        let runtime = NmsRuntime::ephemeral();
        let encrypted = runtime.encrypt("public").unwrap();
        let now = now_text();
        db.execute(
            "INSERT INTO nms_credentials(name, kind, encrypted_secret, created_at, updated_at)
             VALUES('测试凭证', 'snmp_v2c', ?1, ?2, ?2)",
            params![encrypted, now],
        )
        .unwrap();
        let credential_id = db.last_insert_rowid();
        db.execute(
            "INSERT INTO nms_devices(name, mgmt_ip, device_type, credential_id, created_at, updated_at)
             VALUES('核心交换机', ?1, 'switch', ?2, ?3, ?3)",
            params![addr, credential_id, now],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    #[test]
    fn 凭证加密往返且密文不含明文() {
        let runtime = NmsRuntime::ephemeral();
        let encrypted = runtime.encrypt("s3cret-community").unwrap();
        assert!(
            !encrypted
                .windows(b"s3cret".len())
                .any(|window| window == b"s3cret")
        );
        assert_eq!(runtime.decrypt(&encrypted).unwrap(), "s3cret-community");
        let other = NmsRuntime::ephemeral();
        assert!(other.decrypt(&encrypted).is_err());
    }

    #[test]
    fn 主密钥文件首次生成并可重新加载() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("nms.key");
        let first = NmsRuntime::init(&path).unwrap();
        let encrypted = first.encrypt("community").unwrap();
        assert!(path.exists());
        let second = NmsRuntime::init(&path).unwrap();
        assert_eq!(second.decrypt(&encrypted).unwrap(), "community");
    }

    #[test]
    fn 模拟代理采集接口与私有指标并计算速率() {
        let agent = MockAgent::start(
            sample_tree(
                "Huawei Versatile Routing Platform Software VRP (R) software, Version 5.170 (S5735-L24T4S-A1 V200R022C00SPC500)",
                1,
            ),
            "public",
        );
        let temp = tempfile::tempdir().unwrap();
        let mut connection = db::open(&temp.path().join("nms.db")).unwrap();
        let device_id = insert_device_fixture(&connection, &agent.addr.to_string());
        let settings = NmsSettings::default();
        let first_now = parse_now("2026-12-24T01:00:00Z");
        let output = snmp::probe(agent.addr, "public", first_now, snmp::DEFAULT_TIMEOUT).unwrap();
        assert_eq!(output.system.name, "SW-CORE-01");
        let interfaces = output.interfaces.as_ref().expect("应读取接口表");
        assert_eq!(interfaces.len(), 2);
        assert_eq!(interfaces[0].if_name, "GE0/0/1");
        assert_eq!(interfaces[0].speed_bps, 1_000_000_000);
        assert_eq!(interfaces[0].mac_address, "00:11:22:33:44:55");
        let report = poll::apply_success(
            &mut connection,
            device_id,
            &output,
            12,
            &settings,
            first_now,
        )
        .unwrap();
        assert!(report.ok);
        assert_eq!(report.interfaces, Some(1));
        assert_eq!(report.interfaces_up, Some(1));
        let (status, vendor, model, cpu, mem, temp): (
            String,
            String,
            String,
            Option<f64>,
            Option<f64>,
            Option<f64>,
        ) = connection
            .query_row(
                "SELECT d.status, d.vendor, d.model, s.cpu_percent, s.mem_percent, s.temperature_c
                 FROM nms_devices d JOIN nms_device_samples s ON s.device_id=d.id WHERE d.id=?1",
                params![device_id],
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
            .unwrap();
        assert_eq!(status, "up");
        assert_eq!(vendor, "华为");
        assert_eq!(model, "S5735-L24T4S-A1");
        assert_eq!((cpu, mem, temp), (Some(12.0), Some(34.0), Some(45.0)));
        // 首次采集没有差分：速率为 0。
        let (in_bps, physical): (f64, i64) = connection
            .query_row(
                "SELECT in_bps, is_physical FROM nms_interfaces WHERE device_id=?1 AND if_index=1",
                params![device_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((in_bps, physical), (0.0, 1));

        // 60 秒后再次采集：HC 计数器增加 75MB（上下行各 75MB / 30MB），应得到对应的 bps 与利用率。
        let mut tree = sample_tree(
            "Huawei Versatile Routing Platform Software VRP (R) software, Version 5.170 (S5735-L24T4S-A1 V200R022C00SPC500)",
            1,
        );
        tree.insert(
            oid("1.3.6.1.2.1.31.1.1.1.6.1"),
            snmp::SnmpValue::Counter(1_000 + 75_000_000),
        );
        tree.insert(
            oid("1.3.6.1.2.1.31.1.1.1.10.1"),
            snmp::SnmpValue::Counter(2_000 + 30_000_000),
        );
        let second_now = parse_now("2026-12-24T01:01:00Z");
        let agent2 = MockAgent::start(tree, "public");
        let output2 =
            snmp::probe(agent2.addr, "public", second_now, snmp::DEFAULT_TIMEOUT).unwrap();
        poll::apply_success(
            &mut connection,
            device_id,
            &output2,
            8,
            &settings,
            second_now,
        )
        .unwrap();
        let (in_bps, out_bps, utilization): (f64, f64, f64) = connection
            .query_row(
                "SELECT in_bps, out_bps, utilization_percent FROM nms_interfaces WHERE device_id=?1 AND if_index=1",
                params![device_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(in_bps, 10_000_000.0);
        assert_eq!(out_bps, 4_000_000.0);
        assert_eq!(utilization, 1.0);
    }

    #[test]
    fn 端口翻转与恢复产生并关闭告警() {
        let agent = MockAgent::start(
            sample_tree(
                "Huawei Versatile Routing Platform Software VRP (R) software, Version 5.170 (S5735-L24T4S-A1 V200R022C00SPC500)",
                1,
            ),
            "public",
        );
        let temp = tempfile::tempdir().unwrap();
        let mut connection = db::open(&temp.path().join("nms.db")).unwrap();
        let device_id = insert_device_fixture(&connection, &agent.addr.to_string());
        let settings = NmsSettings::default();
        let t0 = parse_now("2026-12-24T02:00:00Z");
        let output = snmp::probe(agent.addr, "public", t0, snmp::DEFAULT_TIMEOUT).unwrap();
        poll::apply_success(&mut connection, device_id, &output, 5, &settings, t0).unwrap();
        let active: i64 = connection
            .query_row("SELECT count(*) FROM nms_alerts WHERE active=1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(active, 0, "首次采集不应产生端口告警");

        // 端口 1 变为 down。
        let down_agent = MockAgent::start(
            sample_tree(
                "Huawei Versatile Routing Platform Software VRP (R) software, Version 5.170 (S5735-L24T4S-A1 V200R022C00SPC500)",
                2,
            ),
            "public",
        );
        let t1 = parse_now("2026-12-24T02:01:00Z");
        let down_output =
            snmp::probe(down_agent.addr, "public", t1, snmp::DEFAULT_TIMEOUT).unwrap();
        let report =
            poll::apply_success(&mut connection, device_id, &down_output, 5, &settings, t1)
                .unwrap();
        assert_eq!(report.active_alerts, 1);
        let (kind, subject, severity, detail): (String, String, String, String) = connection
            .query_row(
                "SELECT kind, subject, severity, detail_json FROM nms_alerts WHERE device_id=?1 AND active=1",
                params![device_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(
            (kind.as_str(), subject.as_str(), severity.as_str()),
            ("port_down", "1", "warning")
        );
        let detail: Value = serde_json::from_str(&detail).unwrap();
        assert_eq!(detail["if_name"], "GE0/0/1");

        // 端口恢复。
        let t2 = parse_now("2026-12-24T02:02:00Z");
        let up_output = snmp::probe(agent.addr, "public", t2, snmp::DEFAULT_TIMEOUT).unwrap();
        poll::apply_success(&mut connection, device_id, &up_output, 5, &settings, t2).unwrap();
        let open_alerts: i64 = connection
            .query_row("SELECT count(*) FROM nms_alerts WHERE active=1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(open_alerts, 0);
        let resolved: Option<String> = connection
            .query_row(
                "SELECT resolved_at FROM nms_alerts WHERE device_id=?1 AND kind='port_down'",
                params![device_id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(resolved.is_some());
    }

    #[test]
    fn 连续失败达到阈值判定离线并在恢复后关闭告警() {
        let temp = tempfile::tempdir().unwrap();
        let mut connection = db::open(&temp.path().join("nms.db")).unwrap();
        let device_id = insert_device_fixture(&connection, "192.0.2.10");
        let settings = NmsSettings {
            offline_failures: 3,
            ..Default::default()
        };
        let t0 = parse_now("2026-12-24T03:00:00Z");
        let report =
            poll::apply_failure(&mut connection, device_id, "超时", &settings, t0).unwrap();
        assert_eq!(report.status, "unknown");
        let report =
            poll::apply_failure(&mut connection, device_id, "超时", &settings, t0).unwrap();
        assert_eq!(report.status, "unknown");
        let report =
            poll::apply_failure(&mut connection, device_id, "超时", &settings, t0).unwrap();
        assert_eq!(report.status, "down");
        let alert: Option<(String, String)> = connection
            .query_row(
                "SELECT kind, severity FROM nms_alerts WHERE device_id=?1 AND active=1",
                params![device_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .unwrap();
        assert_eq!(alert, Some(("device_offline".into(), "critical".into())));

        // 一次成功即恢复。
        let agent = MockAgent::start(
            sample_tree(
                "Huawei Versatile Routing Platform Software VRP (R) software, Version 5.170 (S5735-L24T4S-A1 V200R022C00SPC500)",
                1,
            ),
            "public",
        );
        let t1 = parse_now("2026-12-24T03:01:00Z");
        let output = snmp::probe(agent.addr, "public", t1, snmp::DEFAULT_TIMEOUT).unwrap();
        poll::apply_success(&mut connection, device_id, &output, 5, &settings, t1).unwrap();
        let (status, failures): (String, i64) = connection
            .query_row(
                "SELECT status, consecutive_failures FROM nms_devices WHERE id=?1",
                params![device_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((status.as_str(), failures), ("up", 0));
        let active: i64 = connection
            .query_row("SELECT count(*) FROM nms_alerts WHERE active=1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(active, 0);
    }

    #[test]
    fn 利用率持续窗口与错包率阈值触发告警() {
        let temp = tempfile::tempdir().unwrap();
        let mut connection = db::open(&temp.path().join("nms.db")).unwrap();
        let device_id = insert_device_fixture(&connection, "192.0.2.20");
        let settings = NmsSettings {
            utilization_threshold: 80.0,
            utilization_sustain_sec: 300,
            error_rate_threshold: 1.0,
            ..Default::default()
        };
        let make_output = |in_octets: u64, in_errors: u64, in_packets: u64| snmp::ProbeOutput {
            system: snmp::SystemInfo {
                descr: "Huawei S5735".into(),
                object_id: "1.3.6.1.4.1.2011.2.23.473".into(),
                name: "SW".into(),
                uptime_seconds: Some(1000),
                contact: String::new(),
                location: String::new(),
            },
            interfaces: Some(vec![snmp::InterfaceRaw {
                if_index: 1,
                if_name: "GE0/0/1".into(),
                if_descr: "GigabitEthernet0/0/1".into(),
                if_alias: String::new(),
                if_type: 6,
                admin_status: 1,
                oper_status: 1,
                speed_bps: 100_000_000,
                mac_address: String::new(),
                mtu: 1500,
                last_change_at: None,
                in_octets: Some(in_octets),
                out_octets: Some(0),
                in_packets: Some(in_packets),
                out_packets: Some(0),
                in_errors: Some(in_errors),
                out_errors: Some(0),
            }]),
            interface_error: None,
            metrics: None,
        };
        // 基线：t0，计数器清零。
        let t0 = parse_now("2026-12-24T04:00:00Z");
        poll::apply_success(
            &mut connection,
            device_id,
            &make_output(0, 0, 0),
            1,
            &settings,
            t0,
        )
        .unwrap();
        // t0+60s：60 秒内 90MB 流量 → 90% 利用率，开始计时。
        let t1 = t0 + ChronoDuration::seconds(60);
        poll::apply_success(
            &mut connection,
            device_id,
            &make_output(675_000_000, 0, 1000),
            1,
            &settings,
            t1,
        )
        .unwrap();
        let active_after_first: i64 = connection
            .query_row("SELECT count(*) FROM nms_alerts WHERE active=1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(active_after_first, 0, "未达到持续窗口不应告警");
        // t0+360s：持续 300 秒且仍高利用率 → 触发告警；同时错包 100 个（占比约 3.3%）→ 触发错包率告警。
        let t2 = t0 + ChronoDuration::seconds(360);
        poll::apply_success(
            &mut connection,
            device_id,
            &make_output(675_000_000 * 6, 100, 4000),
            1,
            &settings,
            t2,
        )
        .unwrap();
        let kinds: Vec<String> = {
            let mut statement = connection
                .prepare(
                    "SELECT kind FROM nms_alerts WHERE device_id=?1 AND active=1 ORDER BY kind",
                )
                .unwrap();
            statement
                .query_map(params![device_id], |row| row.get(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(
            kinds,
            vec!["errors_high".to_string(), "utilization_high".to_string()]
        );
        // 流量回落后利用率告警自动恢复。
        let t3 = t0 + ChronoDuration::seconds(420);
        poll::apply_success(
            &mut connection,
            device_id,
            &make_output(675_000_000 * 6 + 1_000, 100, 4000),
            1,
            &settings,
            t3,
        )
        .unwrap();
        let still_open: i64 = connection
            .query_row(
                "SELECT count(*) FROM nms_alerts WHERE device_id=?1 AND kind='utilization_high' AND active=1",
                params![device_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(still_open, 0);
    }

    #[test]
    fn 设置校验与默认值合并() {
        let temp = tempfile::tempdir().unwrap();
        let connection = db::open(&temp.path().join("nms.db")).unwrap();
        assert_eq!(load_settings(&connection).unwrap(), NmsSettings::default());
        assert!(
            NmsSettings {
                poll_interval_sec: 10,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            NmsSettings {
                offline_failures: 0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            NmsSettings {
                utilization_threshold: 150.0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        let settings = NmsSettings {
            utilization_threshold: 85.5,
            ..Default::default()
        };
        save_settings(&connection, &settings).unwrap();
        assert_eq!(load_settings(&connection).unwrap(), settings);
    }

    fn admin_authorization() -> String {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD;
        format!("Basic {}", STANDARD.encode("admin:password-123"))
    }

    fn test_router() -> (axum::Router, tempfile::TempDir) {
        let directory = tempfile::tempdir().unwrap();
        let connection = crate::db::open(&directory.path().join("nms-api.db")).unwrap();
        let state = AppState::new(
            connection,
            crate::config::sha256(b"token"),
            crate::config::admin_hash_for("admin", "password-123"),
            crate::assets::ItAssetsConfig::default(),
            NmsRuntime::ephemeral(),
        );
        (crate::api::router(state), directory)
    }

    async fn send_json(
        app: &axum::Router,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        use axum::body::Body;
        use axum::http::{Request, header};
        use tower::ServiceExt;
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, admin_authorization());
        let request = match body {
            Some(value) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(value.to_string()))
                .unwrap(),
            None => {
                builder = builder.header(header::ACCEPT, "application/json");
                builder.body(Body::empty()).unwrap()
            }
        };
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
        (status, value)
    }

    #[tokio::test]
    async fn 凭证接口不回传明文且设备与审计接口可用() {
        let (app, directory) = test_router();
        let (status, credential) = send_json(
            &app,
            "POST",
            "/api/admin/nms/credentials",
            Some(
                json!({"name": "核心交换机只读", "kind": "snmp_v2c", "secret": "community-secret"}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let credential_id = credential["id"].as_i64().expect("返回凭证 id");
        assert_eq!(credential["secret_configured"], true);
        assert!(!credential.to_string().contains("community-secret"));
        // 数据库中密文不应包含明文字节。
        let database = crate::db::open(&directory.path().join("nms-api.db")).unwrap();
        let encrypted: Vec<u8> = database
            .query_row(
                "SELECT encrypted_secret FROM nms_credentials WHERE id=?1",
                params![credential_id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            !encrypted
                .windows("community-secret".len())
                .any(|window| window == b"community-secret")
        );

        // 新增设备并校验重复管理地址被拒绝。
        let (status, device) = send_json(
            &app,
            "POST",
            "/api/admin/nms/devices",
            Some(json!({
                "name": "核心交换机 SW-01",
                "mgmt_ip": "10.100.20.2",
                "device_type": "switch",
                "credential_id": credential_id,
                "location": "机房 A",
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let device_id = device["id"].as_i64().unwrap();
        assert_eq!(device["status"], "unknown");
        assert_eq!(device["credential_name"], "核心交换机只读");
        let (status, _) = send_json(
            &app,
            "POST",
            "/api/admin/nms/devices",
            Some(json!({"name": "重复", "mgmt_ip": "10.100.20.2"})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // 有设备占用的凭证不可删除。
        let (status, _) = send_json(
            &app,
            "DELETE",
            &format!("/api/admin/nms/credentials/{credential_id}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // 列表、详情、总览与设置接口。
        let (status, list) = send_json(&app, "GET", "/api/admin/nms/devices", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list["items"].as_array().unwrap().len(), 1);
        let (status, detail) = send_json(
            &app,
            "GET",
            &format!("/api/admin/nms/devices/{device_id}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(detail["mgmt_ip"], "10.100.20.2");
        let (status, overview) = send_json(&app, "GET", "/api/admin/nms/overview", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(overview["devices"]["total"], 1);
        let (status, settings) = send_json(
            &app,
            "PUT",
            "/api/admin/nms/settings",
            Some(json!({
                "poll_interval_sec": 120,
                "offline_failures": 4,
                "utilization_threshold": 85.0,
                "utilization_sustain_sec": 180,
                "error_rate_threshold": 2.0,
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(settings["poll_interval_sec"], 120);
        let (status, _) = send_json(
            &app,
            "PUT",
            "/api/admin/nms/settings",
            Some(json!({
                "poll_interval_sec": 5,
                "offline_failures": 4,
                "utilization_threshold": 85.0,
                "utilization_sustain_sec": 180,
                "error_rate_threshold": 2.0,
            })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // 写操作进入审计日志；子系统总览将 NMS 标为运行中。
        let audit_actions: Vec<String> = database
            .prepare("SELECT action FROM admin_audit_log ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(audit_actions.contains(&"nms.credential.create".to_string()));
        assert!(audit_actions.contains(&"nms.device.create".to_string()));
        assert!(audit_actions.contains(&"nms.settings.update".to_string()));
        let (status, subsystems) = send_json(&app, "GET", "/api/admin/subsystems", None).await;
        assert_eq!(status, StatusCode::OK);
        let nms = subsystems["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["key"] == "nms")
            .unwrap();
        assert_eq!(nms["status"], "active");
        assert_eq!(nms["pending"], false);
        assert_eq!(nms["entry"], "#/nms");
    }

    #[tokio::test]
    async fn 立即轮询接口通过模拟代理刷新设备与端口() {
        let agent = MockAgent::start(
            sample_tree(
                "Huawei Versatile Routing Platform Software VRP (R) software, Version 5.170 (S5735-L24T4S-A1 V200R022C00SPC500)",
                1,
            ),
            "public",
        );
        let (app, _directory) = test_router();
        let (status, credential) = send_json(
            &app,
            "POST",
            "/api/admin/nms/credentials",
            Some(json!({"name": "模拟代理", "kind": "snmp_v2c", "secret": "public"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let credential_id = credential["id"].as_i64().unwrap();
        let (status, device) = send_json(
            &app,
            "POST",
            "/api/admin/nms/devices",
            Some(json!({
                "name": "模拟交换机",
                "mgmt_ip": agent.addr.to_string(),
                "device_type": "switch",
                "credential_id": credential_id,
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let device_id = device["id"].as_i64().unwrap();

        let (status, report) = send_json(
            &app,
            "POST",
            &format!("/api/admin/nms/devices/{device_id}/poll"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(report["ok"], true);
        assert_eq!(report["status"], "up");
        assert_eq!(report["interfaces"], 1);
        assert_eq!(report["interfaces_up"], 1);

        let (status, detail) = send_json(
            &app,
            "GET",
            &format!("/api/admin/nms/devices/{device_id}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(detail["vendor"], "华为");
        assert_eq!(detail["model"], "S5735-L24T4S-A1");
        assert_eq!(detail["sys_location"], "3F-A01");
        assert_eq!(detail["status"], "up");

        let (status, interfaces) = send_json(
            &app,
            "GET",
            &format!("/api/admin/nms/devices/{device_id}/interfaces"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let items = interfaces["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["if_name"], "GE0/0/1");
        assert_eq!(items[0]["is_physical"], true);
        assert_eq!(items[0]["speed_bps"], 1_000_000_000);
        assert_eq!(items[0]["oper_status"], 1);

        let (status, metrics) = send_json(
            &app,
            "GET",
            &format!("/api/admin/nms/devices/{device_id}/metrics?range=1h"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(metrics["device_series"].as_array().unwrap().len(), 1);
        assert_eq!(metrics["device_series"][0]["cpu_percent"], 12.0);

        let (status, alerts) = send_json(&app, "GET", "/api/admin/nms/alerts", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(alerts["items"].as_array().unwrap().len(), 0);

        // 删除设备后详情不可见，且接口从列表消失。
        let (status, _) = send_json(
            &app,
            "DELETE",
            &format!("/api/admin/nms/devices/{device_id}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = send_json(
            &app,
            "GET",
            &format!("/api/admin/nms/devices/{device_id}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
