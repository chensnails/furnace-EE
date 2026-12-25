//! 网络管理（NMS，LibreNMS 集成模式）：
//!
//! LibreNMS 负责 SNMP 轮询、RRD 指标、LLDP 发现与告警判定；Furnace 只同步只读快照，
//! 与资产台账、IPAM 和终端侧数据关联，提供统一门户、审计与深链跳转。
//!
//! - API 令牌使用 `nms.key`（数据库同目录，32 字节 0600）经 ring AES-256-GCM 加密保存，
//!   接口只返回 `token_configured` / `token_masked`，绝不回显明文。
//! - 所有写操作写入 `admin_audit_log`；LibreNMS 侧始终只读，不修改其设备/告警状态。
//! - v0 设备响应中的 SNMP `community` 字段不解析、不落库、不进入日志。

pub mod access;
pub mod discovery;
pub mod librenms;
pub mod operations;

use crate::api::{AppState, audit};
use crate::error::ApiError;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use librenms::{
    AlertRow, DeviceRow, FdbRow, LibreNmsClient, LinkRow, PortLive, PortRow, validate_base_url,
};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path as FsPath;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

const SETTINGS_META_KEY: &str = "nms.settings";
const SYNC_STATUS_META_KEY: &str = "nms.sync_status";
const SECRETS_ROW_ID: i64 = 1;
const SCHEDULER_STARTUP_DELAY_SEC: u64 = 15;
const LIVE_CACHE_TTL_SEC: u64 = 60;
const ACCESS_SUMMARY_TTL_SEC: u64 = 30;
const SUBNET_SOURCE_TTL_SEC: u64 = 120;

type LiveCache = Arc<std::sync::Mutex<HashMap<(i64, String), (Instant, PortLive)>>>;
type AccessSummaryCache = Arc<std::sync::Mutex<Option<(Instant, Value)>>>;
type SubnetSourceCache = Arc<std::sync::Mutex<Option<(Instant, discovery::SubnetSource)>>>;

// ---------------------------------------------------------------------------
// 运行时与令牌加密
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct NmsRuntime {
    key: Arc<[u8; 32]>,
    live_cache: LiveCache,
    access_summary_cache: AccessSummaryCache,
    subnet_source_cache: SubnetSourceCache,
    syncing: Arc<AtomicBool>,
}

impl NmsRuntime {
    #[cfg(test)]
    pub fn ephemeral() -> Self {
        let mut key = [0u8; 32];
        rand::RngCore::fill_bytes(&mut rand::rng(), &mut key);
        Self::from_key(key)
    }

    fn from_key(key: [u8; 32]) -> Self {
        Self {
            key: Arc::new(key),
            live_cache: Arc::new(std::sync::Mutex::new(HashMap::new())),
            access_summary_cache: Arc::new(std::sync::Mutex::new(None)),
            subnet_source_cache: Arc::new(std::sync::Mutex::new(None)),
            syncing: Arc::new(AtomicBool::new(false)),
        }
    }

    /// 接入定位汇总缓存：FDB 快照与终端绑定变化较慢，总览与接入定位按 TTL 共享结果。
    pub fn cached_access_summary(&self) -> Option<Value> {
        let guard = self.access_summary_cache.lock().ok()?;
        let (at, value) = guard.as_ref()?;
        (at.elapsed() < Duration::from_secs(ACCESS_SUMMARY_TTL_SEC)).then(|| value.clone())
    }

    pub fn access_summary(&self, db: &Connection) -> Result<Value, ApiError> {
        if let Some(value) = self.cached_access_summary() {
            return Ok(value);
        }
        let value = access::access_summary(db)?;
        if let Ok(mut guard) = self.access_summary_cache.lock() {
            *guard = Some((Instant::now(), value.clone()));
        }
        Ok(value)
    }

    pub fn invalidate_access_summary(&self) {
        if let Ok(mut guard) = self.access_summary_cache.lock() {
            *guard = None;
        }
    }

    /// NMS 网段发现快照缓存：网段/接口/ARP 只读拉取按 TTL 复用。
    pub fn cached_subnet_source(&self) -> Option<discovery::SubnetSource> {
        let guard = self.subnet_source_cache.lock().ok()?;
        let (at, value) = guard.as_ref()?;
        (at.elapsed() < Duration::from_secs(SUBNET_SOURCE_TTL_SEC)).then(|| value.clone())
    }

    pub fn set_subnet_source(&self, source: discovery::SubnetSource) {
        if let Ok(mut guard) = self.subnet_source_cache.lock() {
            *guard = Some((Instant::now(), source));
        }
    }

    pub fn invalidate_subnet_source(&self) {
        if let Ok(mut guard) = self.subnet_source_cache.lock() {
            *guard = None;
        }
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
            return Ok(Self::from_key(key));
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
        Ok(Self::from_key(key))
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
            .map_err(|_| ApiError::internal("无法加密 LibreNMS 令牌"))?;
        let mut result = nonce_bytes.to_vec();
        result.extend_from_slice(&buffer);
        Ok(result)
    }

    fn decrypt(&self, data: &[u8]) -> Result<String, ApiError> {
        let (nonce, ciphertext) = data
            .split_at_checked(NONCE_LEN)
            .ok_or_else(|| ApiError::internal("LibreNMS 令牌密文无效"))?;
        let nonce: [u8; NONCE_LEN] = nonce
            .try_into()
            .map_err(|_| ApiError::internal("LibreNMS 令牌密文无效"))?;
        let mut buffer = ciphertext.to_vec();
        let plaintext = self
            .cipher()?
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::empty(),
                &mut buffer,
            )
            .map_err(|_| ApiError::internal("无法解密 LibreNMS 令牌，请检查 nms.key 是否变化"))?;
        String::from_utf8(plaintext.to_vec()).map_err(|_| ApiError::internal("令牌内容无效"))
    }

    fn cache_get(&self, key: &(i64, String)) -> Option<PortLive> {
        self.live_cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(key).cloned())
            .filter(|(at, _)| at.elapsed() < Duration::from_secs(LIVE_CACHE_TTL_SEC))
            .map(|(_, live)| live)
    }

    fn cache_put(&self, key: (i64, String), live: PortLive) {
        if let Ok(mut cache) = self.live_cache.lock() {
            if cache.len() > 4096 {
                cache.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(LIVE_CACHE_TTL_SEC));
            }
            cache.insert(key, (Instant::now(), live));
        }
    }
}

pub fn key_path_for(database_path: &FsPath) -> std::path::PathBuf {
    database_path.with_extension("nms.key")
}

// ---------------------------------------------------------------------------
// 设置与同步状态
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct StoredSettings {
    base_url: String,
    sync_interval_sec: i64,
}

impl Default for StoredSettings {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            sync_interval_sec: 300,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct SyncStatus {
    last_sync_at: String,
    status: String,
    error: String,
    version: String,
    devices: i64,
    ports: i64,
    sensors: i64,
}

fn read_meta<T: for<'de> Deserialize<'de> + Default>(
    db: &Connection,
    key: &str,
) -> Result<T, ApiError> {
    let text: Option<String> = db
        .query_row("SELECT value FROM meta WHERE key=?1", params![key], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(text
        .and_then(|value| serde_json::from_str::<T>(&value).ok())
        .unwrap_or_default())
}

fn write_meta<T: Serialize>(db: &Connection, key: &str, value: &T) -> Result<(), ApiError> {
    db.execute(
        "INSERT INTO meta(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![
            key,
            serde_json::to_string(value).map_err(ApiError::internal)?
        ],
    )?;
    Ok(())
}

fn load_stored_settings(db: &Connection) -> Result<StoredSettings, ApiError> {
    let mut stored = read_meta::<StoredSettings>(db, SETTINGS_META_KEY)?;
    if !(60..=3600).contains(&stored.sync_interval_sec) {
        stored.sync_interval_sec = 300;
    }
    if !stored.base_url.is_empty() {
        stored.base_url = stored.base_url.trim_end_matches('/').to_owned();
    }
    Ok(stored)
}

fn has_token(db: &Connection) -> Result<bool, ApiError> {
    let count: i64 = db.query_row(
        "SELECT count(*) FROM nms_integration_secrets WHERE id=?1",
        params![SECRETS_ROW_ID],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

fn save_token(db: &Connection, runtime: &NmsRuntime, token: &str) -> Result<(), ApiError> {
    let encrypted = runtime.encrypt(token)?;
    db.execute(
        "INSERT INTO nms_integration_secrets(id, encrypted_token, updated_at)
         VALUES(?1, ?2, ?3)
         ON CONFLICT(id) DO UPDATE SET encrypted_token=excluded.encrypted_token, updated_at=excluded.updated_at",
        params![SECRETS_ROW_ID, encrypted, now_text()],
    )?;
    Ok(())
}

fn read_token(db: &Connection, runtime: &NmsRuntime) -> Result<Option<String>, ApiError> {
    let ciphertext: Option<Vec<u8>> = db
        .query_row(
            "SELECT encrypted_token FROM nms_integration_secrets WHERE id=?1",
            params![SECRETS_ROW_ID],
            |row| row.get(0),
        )
        .optional()?;
    ciphertext.map(|data| runtime.decrypt(&data)).transpose()
}

fn settings_json(db: &Connection) -> Result<Value, ApiError> {
    let stored = load_stored_settings(db)?;
    let status = read_meta::<SyncStatus>(db, SYNC_STATUS_META_KEY)?;
    let configured = has_token(db)?;
    Ok(json!({
        "base_url": stored.base_url,
        "sync_interval_sec": stored.sync_interval_sec,
        "token_configured": configured,
        "token_masked": if configured { "••••••" } else { "" },
        "last_sync_at": status.last_sync_at,
        "last_sync_status": status.status,
        "last_sync_error": status.error,
        "server_version": status.version,
        "server_devices": status.devices,
        "server_ports": status.ports,
        "server_sensors": status.sensors,
        "encryption": "ring AES-256-GCM (nms.key)",
        "api_mode": "librenms-readonly",
    }))
}

fn write_sync_status(db: &Connection, status: &SyncStatus) -> Result<(), ApiError> {
    write_meta(db, SYNC_STATUS_META_KEY, status)
}

pub(crate) fn now_text() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub(crate) fn client_from_db(
    db: &Connection,
    runtime: &NmsRuntime,
) -> Result<LibreNmsClient, ApiError> {
    let stored = load_stored_settings(db)?;
    if stored.base_url.is_empty() {
        return Err(ApiError::bad_request("尚未配置 LibreNMS 地址"));
    }
    let token = read_token(db, runtime)?
        .ok_or_else(|| ApiError::bad_request("尚未配置 LibreNMS API 令牌"))?;
    LibreNmsClient::new(&stored.base_url, &token)
}

// ---------------------------------------------------------------------------
// 数据库迁移
// ---------------------------------------------------------------------------

/// 建表与旧版独立 SNMP 模块清理（幂等）。由 `db::open` 在启动时调用。
pub fn migrate(connection: &Connection) -> Result<(), ApiError> {
    // 仅当检测到 v2.3.0 独立 SNMP 架构（含 credential_id / deleted_at）时才清理旧表，
    // 避免每次启动时误删 LibreNMS 同步缓存。
    let legacy = connection
        .prepare("PRAGMA table_info(nms_devices)")
        .ok()
        .and_then(|mut stmt| {
            stmt.query_map([], |row| row.get::<_, String>(1))
                .ok()?
                .collect::<rusqlite::Result<Vec<String>>>()
                .ok()
        })
        .is_some_and(|columns| {
            columns
                .iter()
                .any(|name| name == "credential_id" || name == "deleted_at")
        });
    if legacy {
        connection.execute_batch(
            "DROP TABLE IF EXISTS nms_credentials;
            DROP TABLE IF EXISTS nms_devices;
            DROP TABLE IF EXISTS nms_interfaces;
            DROP TABLE IF EXISTS nms_interface_samples;
            DROP TABLE IF EXISTS nms_device_samples;
            DROP TABLE IF EXISTS nms_alerts;",
        )?;
    }
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS nms_integration_secrets (
            id INTEGER PRIMARY KEY CHECK(id = 1),
            encrypted_token BLOB NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS nms_devices (
            id INTEGER PRIMARY KEY,
            hostname TEXT NOT NULL UNIQUE,
            mgmt_ip TEXT NOT NULL DEFAULT '',
            display_name TEXT NOT NULL,
            system_name TEXT NOT NULL DEFAULT '',
            vendor TEXT NOT NULL DEFAULT '',
            model TEXT NOT NULL DEFAULT '',
            serial TEXT NOT NULL DEFAULT '',
            sys_descr TEXT NOT NULL DEFAULT '',
            sys_contact TEXT NOT NULL DEFAULT '',
            sys_object_id TEXT NOT NULL DEFAULT '',
            os TEXT NOT NULL DEFAULT '',
            os_version TEXT NOT NULL DEFAULT '',
            device_type TEXT NOT NULL DEFAULT 'other',
            location TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'unknown',
            uptime_sec INTEGER NOT NULL DEFAULT 0,
            last_polled_at TEXT NOT NULL DEFAULT '',
            notes TEXT NOT NULL DEFAULT '',
            disabled INTEGER NOT NULL DEFAULT 0,
            ignored INTEGER NOT NULL DEFAULT 0,
            asset_id TEXT NOT NULL DEFAULT '',
            asset_code TEXT NOT NULL DEFAULT '',
            asset_name TEXT NOT NULL DEFAULT '',
            asset_match TEXT NOT NULL DEFAULT '',
            ipam_notes TEXT NOT NULL DEFAULT '',
            asset_override INTEGER NOT NULL DEFAULT 0,
            synced_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_nms_devices_status ON nms_devices(status);
        CREATE INDEX IF NOT EXISTS idx_nms_devices_serial ON nms_devices(serial);
        CREATE TABLE IF NOT EXISTS nms_interfaces (
            id INTEGER PRIMARY KEY,
            device_id INTEGER NOT NULL,
            if_index INTEGER NOT NULL DEFAULT 0,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            interface_type TEXT NOT NULL DEFAULT '',
            is_physical INTEGER NOT NULL DEFAULT 1,
            admin_status TEXT NOT NULL DEFAULT 'unknown',
            oper_status TEXT NOT NULL DEFAULT 'unknown',
            speed_bps INTEGER NOT NULL DEFAULT 0,
            mac TEXT NOT NULL DEFAULT '',
            vlan TEXT NOT NULL DEFAULT '',
            in_perc REAL,
            out_perc REAL,
            in_bps REAL,
            out_bps REAL,
            in_errors_delta INTEGER,
            out_errors_delta INTEGER,
            last_polled_at TEXT NOT NULL DEFAULT '',
            synced_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_nms_interfaces_device ON nms_interfaces(device_id);
        CREATE TABLE IF NOT EXISTS nms_links (
            id INTEGER PRIMARY KEY,
            local_device_id INTEGER NOT NULL,
            local_port_id INTEGER NOT NULL,
            remote_device_id INTEGER NOT NULL DEFAULT 0,
            remote_hostname TEXT NOT NULL DEFAULT '',
            remote_port TEXT NOT NULL DEFAULT '',
            protocol TEXT NOT NULL DEFAULT '',
            active INTEGER NOT NULL DEFAULT 1,
            synced_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_nms_links_local ON nms_links(local_device_id);
        CREATE TABLE IF NOT EXISTS nms_alerts (
            id INTEGER PRIMARY KEY,
            device_id INTEGER NOT NULL DEFAULT 0,
            rule_id INTEGER NOT NULL DEFAULT 0,
            rule_name TEXT NOT NULL DEFAULT '',
            severity TEXT NOT NULL DEFAULT '',
            state INTEGER NOT NULL DEFAULT 1,
            message TEXT NOT NULL DEFAULT '',
            timestamp TEXT NOT NULL DEFAULT '',
            notes TEXT NOT NULL DEFAULT '',
            info_json TEXT NOT NULL DEFAULT '{}',
            active INTEGER NOT NULL DEFAULT 1,
            ack_note TEXT NOT NULL DEFAULT '',
            ack_by TEXT NOT NULL DEFAULT '',
            ack_at TEXT NOT NULL DEFAULT '',
            synced_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_nms_alerts_active ON nms_alerts(active);
        CREATE TABLE IF NOT EXISTS nms_fdb (
            id INTEGER PRIMARY KEY,
            device_id INTEGER NOT NULL DEFAULT 0,
            port_id INTEGER NOT NULL,
            mac TEXT NOT NULL,
            vlan INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL DEFAULT '',
            synced_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_nms_fdb_mac ON nms_fdb(mac);
        CREATE INDEX IF NOT EXISTS idx_nms_fdb_port ON nms_fdb(port_id);
        -- 归一化 MAC 表达式索引：终端绑定、IPAM 台账与 nms_fdb.mac 做 MAC 关联时
        -- 可直接命中索引，避免对每条 FDB MAC 全表扫描业务表。
        CREATE INDEX IF NOT EXISTS idx_device_ip_bindings_norm_mac
            ON device_ip_bindings(lower(replace(replace(mac,':',''),'-','')));
        CREATE INDEX IF NOT EXISTS idx_ipam_addresses_norm_mac
            ON ipam_addresses(lower(replace(replace(mac,':',''),'-','')));",
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 同步与资产关联
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncReport {
    pub ok: bool,
    pub synced_at: String,
    pub devices: i64,
    pub ports: i64,
    pub links: i64,
    pub alerts: i64,
    pub fdb: i64,
    pub linked_assets: i64,
    pub server_version: String,
    pub error: String,
}

fn upsert_devices(db: &Connection, rows: &[DeviceRow], synced_at: &str) -> Result<(), ApiError> {
    let mut stmt = db.prepare(
        "INSERT INTO nms_devices (
            id, hostname, mgmt_ip, display_name, system_name, vendor, model, serial,
            sys_descr, sys_contact, sys_object_id, os, os_version, device_type, location,
            status, uptime_sec, last_polled_at, notes, disabled, ignored, synced_at
        ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
            ?9, ?10, ?11, ?12, ?13, ?14, ?15,
            ?16, ?17, ?18, ?19, ?20, ?21, ?22
        ) ON CONFLICT(id) DO UPDATE SET
            hostname=excluded.hostname, mgmt_ip=excluded.mgmt_ip,
            display_name=excluded.display_name, system_name=excluded.system_name,
            vendor=excluded.vendor, model=excluded.model, serial=excluded.serial,
            sys_descr=excluded.sys_descr, sys_contact=excluded.sys_contact,
            sys_object_id=excluded.sys_object_id, os=excluded.os,
            os_version=excluded.os_version, device_type=excluded.device_type,
            location=excluded.location, status=excluded.status,
            uptime_sec=excluded.uptime_sec, last_polled_at=excluded.last_polled_at,
            notes=excluded.notes, disabled=excluded.disabled, ignored=excluded.ignored,
            synced_at=excluded.synced_at",
    )?;
    for row in rows {
        stmt.execute(params![
            row.id,
            row.hostname,
            row.mgmt_ip,
            row.display_name,
            row.system_name,
            row.vendor,
            row.model,
            row.serial,
            row.sys_descr,
            row.sys_contact,
            row.sys_object_id,
            row.os,
            row.os_version,
            row.device_type,
            row.location,
            row.status,
            row.uptime_sec,
            row.last_polled_at,
            row.notes,
            i64::from(row.disabled),
            i64::from(row.ignored),
            synced_at,
        ])?;
    }
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    if ids.is_empty() {
        db.execute("DELETE FROM nms_devices", [])?;
    } else {
        let placeholders = vec!["?"; ids.len()].join(",");
        let sql = format!("DELETE FROM nms_devices WHERE id NOT IN ({placeholders})");
        let params = rusqlite::params_from_iter(ids.iter());
        db.execute(&sql, params)?;
    }
    Ok(())
}

fn upsert_ports(
    db: &Connection,
    device_id: i64,
    rows: &[PortRow],
    synced_at: &str,
) -> Result<(), ApiError> {
    let mut stmt = db.prepare(
        "INSERT INTO nms_interfaces (
            id, device_id, if_index, name, description, interface_type, is_physical,
            admin_status, oper_status, speed_bps, mac, vlan, synced_at
        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
        ON CONFLICT(id) DO UPDATE SET
            device_id=excluded.device_id, if_index=excluded.if_index,
            name=excluded.name, description=excluded.description,
            interface_type=excluded.interface_type, is_physical=excluded.is_physical,
            admin_status=excluded.admin_status, oper_status=excluded.oper_status,
            speed_bps=excluded.speed_bps, mac=excluded.mac, vlan=excluded.vlan,
            synced_at=excluded.synced_at",
    )?;
    for row in rows {
        stmt.execute(params![
            row.id,
            device_id,
            row.if_index,
            row.name,
            row.description,
            row.interface_type,
            i64::from(row.is_physical),
            row.admin_status,
            row.oper_status,
            row.speed_bps,
            row.mac,
            row.vlan,
            synced_at,
        ])?;
    }
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    if ids.is_empty() {
        db.execute(
            "DELETE FROM nms_interfaces WHERE device_id=?1",
            params![device_id],
        )?;
    } else {
        let placeholders = vec!["?"; ids.len()].join(",");
        let sql =
            format!("DELETE FROM nms_interfaces WHERE device_id=?1 AND id NOT IN ({placeholders})");
        let mut params_vec = vec![rusqlite::types::Value::Integer(device_id)];
        params_vec.extend(ids.into_iter().map(rusqlite::types::Value::Integer));
        db.execute(&sql, rusqlite::params_from_iter(params_vec))?;
    }
    Ok(())
}

fn upsert_links(db: &Connection, rows: &[LinkRow], synced_at: &str) -> Result<(), ApiError> {
    let mut stmt = db.prepare(
        "INSERT INTO nms_links (
            id, local_device_id, local_port_id, remote_device_id, remote_hostname,
            remote_port, protocol, active, synced_at
        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
        ON CONFLICT(id) DO UPDATE SET
            local_device_id=excluded.local_device_id, local_port_id=excluded.local_port_id,
            remote_device_id=excluded.remote_device_id, remote_hostname=excluded.remote_hostname,
            remote_port=excluded.remote_port, protocol=excluded.protocol,
            active=excluded.active, synced_at=excluded.synced_at",
    )?;
    for row in rows {
        stmt.execute(params![
            row.id,
            row.local_device_id,
            row.local_port_id,
            row.remote_device_id,
            row.remote_hostname,
            row.remote_port,
            row.protocol,
            i64::from(row.active),
            synced_at,
        ])?;
    }
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    if ids.is_empty() {
        db.execute("DELETE FROM nms_links", [])?;
    } else {
        let placeholders = vec!["?"; ids.len()].join(",");
        let sql = format!("DELETE FROM nms_links WHERE id NOT IN ({placeholders})");
        let params = rusqlite::params_from_iter(ids.iter());
        db.execute(&sql, params)?;
    }
    Ok(())
}

fn upsert_alerts(db: &Connection, rows: &[AlertRow], synced_at: &str) -> Result<(), ApiError> {
    let mut stmt = db.prepare(
        "INSERT INTO nms_alerts (
            id, device_id, rule_id, rule_name, severity, state, message, timestamp,
            notes, info_json, active, synced_at
        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,1,?11)
        ON CONFLICT(id) DO UPDATE SET
            device_id=excluded.device_id, rule_id=excluded.rule_id,
            rule_name=excluded.rule_name, severity=excluded.severity,
            state=excluded.state, message=excluded.message,
            timestamp=excluded.timestamp, notes=excluded.notes,
            info_json=excluded.info_json, active=1, synced_at=excluded.synced_at",
    )?;
    for row in rows {
        stmt.execute(params![
            row.id,
            row.device_id,
            row.rule_id,
            row.rule_name,
            row.severity,
            row.state,
            row.message,
            row.timestamp,
            row.notes,
            row.info_json,
            synced_at,
        ])?;
    }
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    if ids.is_empty() {
        db.execute("UPDATE nms_alerts SET active=0 WHERE active=1", [])?;
    } else {
        let placeholders = vec!["?"; ids.len()].join(",");
        let sql =
            format!("UPDATE nms_alerts SET active=0 WHERE active=1 AND id NOT IN ({placeholders})");
        let params = rusqlite::params_from_iter(ids.iter());
        db.execute(&sql, params)?;
    }
    Ok(())
}

/// FDB 是纯只读快照，在 apply_snapshot 事务内全量替换，避免数万条 id 触发 SQLite 参数上限。
fn upsert_fdb(db: &Connection, rows: &[FdbRow], synced_at: &str) -> Result<(), ApiError> {
    db.execute("DELETE FROM nms_fdb", [])?;
    let mut stmt = db.prepare(
        "INSERT INTO nms_fdb (id, device_id, port_id, mac, vlan, updated_at, synced_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
    )?;
    for row in rows {
        stmt.execute(params![
            row.id,
            row.device_id,
            row.port_id,
            row.mac,
            row.vlan,
            row.updated_at,
            synced_at,
        ])?;
    }
    Ok(())
}

/// 自动关联：优先序列号精确匹配，其次资产名称含管理 IP / 系统名，再补 IPAM 地址备注。
fn auto_link_assets(db: &Connection) -> Result<i64, ApiError> {
    let rows: Vec<(i64, String, String, String)> = {
        let mut stmt = db.prepare(
            "SELECT id, serial, mgmt_ip, system_name FROM nms_devices WHERE asset_override=0",
        )?;
        let iter = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        iter.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut linked = 0;
    for (id, serial, mgmt_ip, system_name) in rows {
        let mut found: Option<(String, String, String, &'static str)> = None;
        let serial_key = serial.trim().to_ascii_uppercase();
        if serial_key.len() >= 4 {
            found = db
                .query_row(
                    "SELECT epandian_id, coalesce(asset_code,''), coalesce(asset_name,'') FROM it_assets
                     WHERE serial_no<>'' AND upper(serial_no)=?1 LIMIT 1",
                    params![serial_key],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?
                .map(|(aid, code, name)| (aid, code, name, "serial"));
        }
        if found.is_none() && mgmt_ip.len() >= 7 {
            found = db
                .query_row(
                    "SELECT epandian_id, coalesce(asset_code,''), coalesce(asset_name,'') FROM it_assets
                     WHERE asset_name<>'' AND instr(upper(asset_name), upper(?1))>0 LIMIT 1",
                    params![mgmt_ip],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?
                .map(|(aid, code, name)| (aid, code, name, "ip"));
        }
        if found.is_none() && system_name.len() >= 4 {
            found = db
                .query_row(
                    "SELECT epandian_id, coalesce(asset_code,''), coalesce(asset_name,'') FROM it_assets
                     WHERE asset_name<>'' AND instr(upper(asset_name), upper(?1))>0 LIMIT 1",
                    params![system_name],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?
                .map(|(aid, code, name)| (aid, code, name, "system_name"));
        }
        let (asset_id, asset_code, asset_name, asset_match) = found.unwrap_or_default();
        let ipam_notes: String = if mgmt_ip.is_empty() {
            String::new()
        } else {
            db.query_row(
                "SELECT coalesce(notes,'') FROM ipam_addresses WHERE address=?1 LIMIT 1",
                params![mgmt_ip],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_default()
        };
        db.execute(
            "UPDATE nms_devices SET asset_id=?2, asset_code=?3, asset_name=?4,
             asset_match=?5, ipam_notes=?6 WHERE id=?1",
            params![
                id,
                asset_id,
                asset_code,
                asset_name,
                asset_match,
                ipam_notes
            ],
        )?;
        if !asset_id.is_empty() {
            linked += 1;
        }
    }
    Ok(linked)
}

fn apply_snapshot(
    db: &mut Connection,
    system: &librenms::SystemInfo,
    devices: Vec<DeviceRow>,
    ports: Vec<(i64, Vec<PortRow>)>,
    links: Vec<LinkRow>,
    alerts: Vec<AlertRow>,
    fdb: Vec<FdbRow>,
) -> Result<SyncReport, ApiError> {
    let synced_at = now_text();
    let tx = db.transaction()?;
    upsert_devices(&tx, &devices, &synced_at)?;
    for (device_id, rows) in &ports {
        upsert_ports(&tx, *device_id, rows, &synced_at)?;
    }
    upsert_links(&tx, &links, &synced_at)?;
    upsert_alerts(&tx, &alerts, &synced_at)?;
    upsert_fdb(&tx, &fdb, &synced_at)?;
    let linked_assets = auto_link_assets(&tx)?;
    let device_count = i64::try_from(devices.len()).unwrap_or(i64::MAX);
    let port_count =
        i64::try_from(ports.iter().map(|(_, rows)| rows.len()).sum::<usize>()).unwrap_or(i64::MAX);
    let link_count = i64::try_from(links.len()).unwrap_or(i64::MAX);
    let alert_count = i64::try_from(alerts.len()).unwrap_or(i64::MAX);
    let fdb_count = i64::try_from(fdb.len()).unwrap_or(i64::MAX);
    write_sync_status(
        &tx,
        &SyncStatus {
            last_sync_at: synced_at.clone(),
            status: "ok".into(),
            error: String::new(),
            version: system.version.clone(),
            devices: system.devices.max(device_count),
            ports: system.ports.max(port_count),
            sensors: system.sensors,
        },
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO admin_audit_log(action, subject, detail, created_at)
         VALUES('nms.sync', 'librenms', ?1, ?2)",
        params![
            format!(
                "同步 {} 台设备、{} 个端口、{} 条链路、{} 条告警、{} 条 FDB，关联资产 {} 台",
                device_count, port_count, link_count, alert_count, fdb_count, linked_assets
            ),
            synced_at
        ],
    )?;
    let report = SyncReport {
        ok: true,
        synced_at,
        devices: device_count,
        ports: port_count,
        links: link_count,
        alerts: alert_count,
        fdb: fdb_count,
        linked_assets,
        server_version: system.version.clone(),
        error: String::new(),
    };
    tx.commit()?;
    Ok(report)
}

async fn sync_once(state: &AppState) -> Result<SyncReport, ApiError> {
    if state
        .nms
        .syncing
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "已有同步任务正在执行，请稍后再试",
        ));
    }
    let result = sync_once_inner(state).await;
    state.nms.syncing.store(false, Ordering::Release);
    result
}

async fn sync_once_inner(state: &AppState) -> Result<SyncReport, ApiError> {
    let client = {
        let db = state
            .database
            .lock()
            .map_err(|_| ApiError::internal("数据库锁已失效"))?;
        client_from_db(&db, &state.nms)?
    };
    let system = client.system().await?;
    let devices = client.devices().await?;
    let mut ports = Vec::with_capacity(devices.len());
    for chunk in devices.chunks(8) {
        let mut tasks = JoinSet::new();
        for device in chunk {
            let client = client.clone();
            let id = device.id;
            tasks.spawn(async move { (id, client.ports(id).await) });
        }
        while let Some(joined) = tasks.join_next().await {
            if let Ok((id, Ok(rows))) = joined {
                ports.push((id, rows));
            }
        }
    }
    let links = client.links().await?;
    let alerts = client.alerts().await?;
    let fdb = client.fdb().await?;
    let report = state
        .with_database(move |db| apply_snapshot(db, &system, devices, ports, links, alerts, fdb))
        .await?;
    state.nms.invalidate_access_summary();
    Ok(report)
}

fn record_sync_error(db: &Connection, error: &str) {
    let mut status = read_meta::<SyncStatus>(db, SYNC_STATUS_META_KEY).unwrap_or_default();
    status.status = "error".into();
    status.last_sync_at = now_text();
    status.error = error.chars().take(500).collect();
    let _ = write_sync_status(db, &status);
}

fn is_configured(db: &Connection) -> bool {
    load_stored_settings(db)
        .ok()
        .is_some_and(|settings| !settings.base_url.is_empty())
        && has_token(db).unwrap_or(false)
}

pub fn start_scheduler(state: AppState) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(SCHEDULER_STARTUP_DELAY_SEC)).await;
        loop {
            let (interval_sec, configured) = {
                state
                    .database
                    .lock()
                    .ok()
                    .map(|db| {
                        let settings = load_stored_settings(&db).unwrap_or_default();
                        (settings.sync_interval_sec, is_configured(&db))
                    })
                    .unwrap_or((300, false))
            };
            if configured && let Err(error) = sync_once(&state).await {
                let message = error.message.clone();
                if let Ok(db) = state.database.lock() {
                    record_sync_error(&db, &message);
                }
            }
            tokio::time::sleep(Duration::from_secs(interval_sec.max(60) as u64)).await;
        }
    });
}

// ---------------------------------------------------------------------------
// JSON 序列化
// ---------------------------------------------------------------------------

fn device_json(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let id: i64 = row.get(0)?;
    let hostname: String = row.get(1)?;
    Ok(json!({
        "id": id,
        "hostname": hostname,
        "mgmt_ip": row.get::<_, String>(2)?,
        "name": row.get::<_, String>(3)?,
        "system_name": row.get::<_, String>(4)?,
        "vendor": row.get::<_, String>(5)?,
        "model": row.get::<_, String>(6)?,
        "serial": row.get::<_, String>(7)?,
        "sys_descr": row.get::<_, String>(8)?,
        "sys_contact": row.get::<_, String>(9)?,
        "sys_object_id": row.get::<_, String>(10)?,
        "os": row.get::<_, String>(11)?,
        "os_version": row.get::<_, String>(12)?,
        "device_type": row.get::<_, String>(13)?,
        "location": row.get::<_, String>(14)?,
        "status": row.get::<_, String>(15)?,
        "uptime_sec": row.get::<_, i64>(16)?,
        "last_polled_at": row.get::<_, String>(17)?,
        "notes": row.get::<_, String>(18)?,
        "disabled": row.get::<_, i64>(19)? != 0,
        "ignored": row.get::<_, i64>(20)? != 0,
        "asset_id": row.get::<_, String>(21)?,
        "asset_code": row.get::<_, String>(22)?,
        "asset_name": row.get::<_, String>(23)?,
        "asset_match": row.get::<_, String>(24)?,
        "ipam_notes": row.get::<_, String>(25)?,
        "asset_override": row.get::<_, i64>(26)? != 0,
        "synced_at": row.get::<_, String>(27)?,
        "ports_down": row.get::<_, i64>(28)?,
        "ports_total": row.get::<_, i64>(29)?,
        "active_alerts": row.get::<_, i64>(30)?,
    }))
}

const DEVICE_SELECT: &str = "SELECT
    d.id, d.hostname, d.mgmt_ip, d.display_name, d.system_name, d.vendor, d.model, d.serial,
    d.sys_descr, d.sys_contact, d.sys_object_id, d.os, d.os_version, d.device_type, d.location,
    d.status, d.uptime_sec, d.last_polled_at, d.notes, d.disabled, d.ignored,
    d.asset_id, d.asset_code, d.asset_name, d.asset_match, d.ipam_notes, d.asset_override, d.synced_at,
    (SELECT count(*) FROM nms_interfaces i WHERE i.device_id=d.id AND i.is_physical=1 AND i.oper_status!='up'),
    (SELECT count(*) FROM nms_interfaces i WHERE i.device_id=d.id AND i.is_physical=1),
    (SELECT count(*) FROM nms_alerts a WHERE a.device_id=d.id AND a.active=1)
    FROM nms_devices d";

const ALERT_SELECT: &str = "SELECT
    a.id, a.device_id, a.rule_id, a.rule_name, a.severity, a.state, a.message,
    a.timestamp, a.notes, a.info_json, a.active, a.ack_note, a.ack_by, a.ack_at,
    coalesce(d.display_name, ''), coalesce(d.mgmt_ip, '')
    FROM nms_alerts a LEFT JOIN nms_devices d ON d.id=a.device_id";

fn alert_json(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let info_raw: String = row.get(9)?;
    let info = serde_json::from_str::<Value>(&info_raw).unwrap_or(Value::Null);
    Ok(json!({
        "id": row.get::<_, i64>(0)?,
        "device_id": row.get::<_, i64>(1)?,
        "rule_id": row.get::<_, i64>(2)?,
        "rule_name": row.get::<_, String>(3)?,
        "severity": row.get::<_, String>(4)?,
        "state": row.get::<_, i64>(5)?,
        "message": row.get::<_, String>(6)?,
        "timestamp": row.get::<_, String>(7)?,
        "notes": row.get::<_, String>(8)?,
        "detail_json": info,
        "active": row.get::<_, i64>(10)? != 0,
        "ack_note": row.get::<_, String>(11)?,
        "ack_by": row.get::<_, String>(12)?,
        "ack_at": row.get::<_, String>(13)?,
        "device_name": row.get::<_, String>(14)?,
        "device_ip": row.get::<_, String>(15)?,
    }))
}

fn encode_segment(segment: &str) -> String {
    let mut result = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            result.push(byte as char);
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }
    result
}

fn device_urls(base_url: &str, hostname: &str) -> (String, String) {
    let encoded = encode_segment(hostname);
    (
        format!("{base_url}/device/{encoded}"),
        format!("{base_url}/device/{encoded}/ports"),
    )
}

// ---------------------------------------------------------------------------
// 接口处理
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct DeviceQuery {
    pub q: Option<String>,
    pub status: Option<String>,
    #[serde(rename = "type")]
    pub device_type: Option<String>,
    pub linked: Option<String>,
}

pub async fn list_devices(
    State(state): State<AppState>,
    Query(query): Query<DeviceQuery>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            let mut clauses = Vec::new();
            let mut params: Vec<rusqlite::types::Value> = Vec::new();
            if let Some(q) = query.q.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
                let pattern = format!("%{}%", q.to_ascii_lowercase());
                clauses.push("(lower(d.display_name) LIKE ?1 OR lower(d.hostname) LIKE ?1 OR lower(d.mgmt_ip) LIKE ?1 OR lower(d.system_name) LIKE ?1 OR lower(d.serial) LIKE ?1 OR lower(d.vendor) LIKE ?1 OR lower(coalesce(d.asset_code,'')) LIKE ?1)");
                params.push(rusqlite::types::Value::Text(pattern));
            }
            if matches!(query.status.as_deref(), Some("up") | Some("down")) {
                clauses.push("d.status=?");
                params.push(rusqlite::types::Value::Text(query.status.unwrap_or_default()));
            }
            if let Some(kind) = query.device_type.as_deref().filter(|v| *v != "all") {
                clauses.push("d.device_type=?");
                params.push(rusqlite::types::Value::Text(kind.to_owned()));
            }
            if matches!(query.linked.as_deref(), Some("yes") | Some("no")) {
                clauses.push(if query.linked.as_deref() == Some("yes") {
                    "d.asset_id<>''"
                } else {
                    "d.asset_id=''"
                });
            }
            let where_sql = if clauses.is_empty() {
                String::new()
            } else {
                format!(" WHERE {}", clauses.join(" AND "))
            };
            let sql = format!("{DEVICE_SELECT}{where_sql} ORDER BY d.status ASC, d.display_name COLLATE NOCASE");
            let mut stmt = db.prepare(&sql)?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(params), device_json)?
                .collect::<rusqlite::Result<Vec<Value>>>()?;
            Ok(Json(json!({ "items": rows, "total": rows.len() })))
        })
        .await
}

pub async fn get_device(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            let sql = format!("{DEVICE_SELECT} WHERE d.id=?1");
            let row = db
                .query_row(&sql, params![id], device_json)
                .optional()?
                .ok_or_else(|| ApiError::not_found("网络设备"))?;
            let settings = load_stored_settings(db)?;
            let hostname = row
                .get("hostname")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let (device_url, ports_url) = device_urls(&settings.base_url, hostname);
            Ok(Json(json!({
                "device": row,
                "device_url": device_url,
                "ports_url": ports_url,
            })))
        })
        .await
}

#[derive(Deserialize)]
pub struct AssetBindRequest {
    #[serde(default)]
    pub asset_code: String,
}

pub async fn update_device_asset(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(request): Json<AssetBindRequest>,
) -> Result<Json<Value>, ApiError> {
    let code = request.asset_code.trim().to_owned();
    state
        .with_database(move |db| {
            let exists: bool = db
                .query_row("SELECT 1 FROM nms_devices WHERE id=?1", params![id], |_| {
                    Ok(true)
                })
                .optional()?
                .unwrap_or(false);
            if !exists {
                return Err(ApiError::not_found("网络设备"));
            }
            let bound = if code.is_empty() {
                db.execute(
                    "UPDATE nms_devices SET asset_override=1, asset_id='', asset_code='',
                     asset_name='', asset_match='' WHERE id=?1",
                    params![id],
                )?;
                json!({ "unbound": true })
            } else {
                let asset = db
                    .query_row(
                        "SELECT epandian_id, coalesce(asset_code,''), coalesce(asset_name,'')
                         FROM it_assets WHERE asset_code=?1 OR epandian_id=?1 LIMIT 1",
                        params![code],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                            ))
                        },
                    )
                    .optional()?
                    .ok_or_else(|| ApiError::bad_request("未找到对应资产编码"))?;
                db.execute(
                    "UPDATE nms_devices SET asset_override=1, asset_id=?2, asset_code=?3,
                     asset_name=?4, asset_match='manual' WHERE id=?1",
                    params![id, asset.0, asset.1, asset.2],
                )?;
                json!({ "asset_id": asset.0, "asset_code": asset.1, "asset_name": asset.2 })
            };
            audit(
                db,
                "nms.device.asset",
                &format!("device:{id}"),
                if code.is_empty() {
                    "解除资产关联"
                } else {
                    "手动关联资产"
                },
            )?;
            Ok(Json(bound))
        })
        .await
}

#[derive(Deserialize)]
pub struct InterfaceQuery {
    pub include_virtual: Option<String>,
}

pub async fn list_interfaces(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<InterfaceQuery>,
) -> Result<Json<Value>, ApiError> {
    let (rows, hostname, base_url) = state
        .with_database(move |db| {
            let device = db
                .query_row(
                    "SELECT hostname FROM nms_devices WHERE id=?1",
                    params![id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .ok_or_else(|| ApiError::not_found("网络设备"))?;
            let settings = load_stored_settings(db)?;
            let mut stmt = db.prepare(
                "SELECT id, device_id, if_index, name, description, interface_type, is_physical,
                 admin_status, oper_status, speed_bps, mac, vlan, in_perc, out_perc, in_bps,
                 out_bps, in_errors_delta, out_errors_delta, last_polled_at
                 FROM nms_interfaces WHERE device_id=?1 ORDER BY if_index, name",
            )?;
            let rows = stmt
                .query_map(params![id], |row| {
                    Ok(json!({
                        "id": row.get::<_, i64>(0)?,
                        "device_id": row.get::<_, i64>(1)?,
                        "if_index": row.get::<_, i64>(2)?,
                        "name": row.get::<_, String>(3)?,
                        "description": row.get::<_, String>(4)?,
                        "interface_type": row.get::<_, String>(5)?,
                        "is_physical": row.get::<_, i64>(6)? != 0,
                        "admin_status": row.get::<_, String>(7)?,
                        "oper_status": row.get::<_, String>(8)?,
                        "speed_bps": row.get::<_, i64>(9)?,
                        "mac": row.get::<_, String>(10)?,
                        "vlan": row.get::<_, String>(11)?,
                        "in_perc": row.get::<_, Option<f64>>(12)?,
                        "out_perc": row.get::<_, Option<f64>>(13)?,
                        "in_bps": row.get::<_, Option<f64>>(14)?,
                        "out_bps": row.get::<_, Option<f64>>(15)?,
                        "in_errors_delta": row.get::<_, Option<i64>>(16)?,
                        "out_errors_delta": row.get::<_, Option<i64>>(17)?,
                        "last_polled_at": row.get::<_, String>(18)?,
                    }))
                })?
                .collect::<rusqlite::Result<Vec<Value>>>()?;
            Ok::<_, ApiError>((rows, device, settings.base_url))
        })
        .await?;
    let include_virtual = query
        .include_virtual
        .as_deref()
        .is_some_and(|v| v == "1" || v == "true");
    let client = {
        let db = state
            .database
            .lock()
            .map_err(|_| ApiError::internal("数据库锁已失效"))?;
        client_from_db(&db, &state.nms).ok()
    };
    let live_targets: Vec<(i64, String)> = rows
        .iter()
        .filter(|row| {
            row.get("is_physical")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .filter_map(|row| {
            Some((
                row.get("id")?.as_i64()?,
                row.get("name")?.as_str()?.to_owned(),
            ))
        })
        .take(120)
        .collect();
    if let Some(client) = client {
        for chunk in live_targets.chunks(8) {
            let mut tasks = JoinSet::new();
            for (_, name) in chunk {
                if state.nms.cache_get(&(id, name.clone())).is_some() {
                    continue;
                }
                let client = client.clone();
                let hostname = hostname.clone();
                let name = name.clone();
                tasks.spawn(async move {
                    let live = client.port_detail(&hostname, &name).await;
                    (name, live)
                });
            }
            while let Some(joined) = tasks.join_next().await {
                if let Ok((name, Ok(live))) = joined {
                    state.nms.cache_put((id, name), live);
                }
            }
        }
    }
    let result: Vec<Value> = rows
        .into_iter()
        .filter(|row| {
            include_virtual
                || row
                    .get("is_physical")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
        })
        .map(|mut row| {
            let name = row
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if let Some(live) = state.nms.cache_get(&(id, name))
                && let Some(obj) = row.as_object_mut()
            {
                obj.insert("in_bps".into(), json!(live.in_bps));
                obj.insert("out_bps".into(), json!(live.out_bps));
                obj.insert("in_perc".into(), json!(live.in_perc));
                obj.insert("out_perc".into(), json!(live.out_perc));
                obj.insert("in_errors_delta".into(), json!(live.in_errors_delta));
                obj.insert("out_errors_delta".into(), json!(live.out_errors_delta));
                obj.insert("oper_status".into(), json!(live.oper_status));
                obj.insert("admin_status".into(), json!(live.admin_status));
                if live.speed_bps > 0 {
                    obj.insert("speed_bps".into(), json!(live.speed_bps));
                }
                if !live.last_polled_at.is_empty() {
                    obj.insert("last_polled_at".into(), json!(live.last_polled_at));
                }
            }
            row
        })
        .collect();
    let counts = (
        result.len(),
        result
            .iter()
            .filter(|row| row.get("oper_status") == Some(&json!("down")))
            .count(),
        result
            .iter()
            .filter(|row| row.get("is_physical") == Some(&json!(true)))
            .count(),
    );
    let (_, ports_url) = device_urls(&base_url, &hostname);
    Ok(Json(json!({
        "items": result,
        "total": counts.0,
        "down": counts.1,
        "physical_total": counts.2,
        "ports_url": ports_url,
        "live_ttl_sec": LIVE_CACHE_TTL_SEC,
    })))
}

#[derive(Deserialize)]
pub struct AlertQuery {
    pub status: Option<String>,
    pub severity: Option<String>,
    pub device_id: Option<i64>,
}

pub async fn list_alerts(
    State(state): State<AppState>,
    Query(query): Query<AlertQuery>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            let mut clauses = Vec::new();
            let mut params: Vec<rusqlite::types::Value> = Vec::new();
            match query.status.as_deref() {
                Some("acknowledged") => clauses.push("a.active=1 AND a.ack_at<>''"),
                Some("resolved") => clauses.push("a.active=0"),
                Some("all") => {}
                _ => clauses.push("a.active=1"),
            }
            if let Some(severity) = query
                .severity
                .as_deref()
                .filter(|v| *v != "all" && !v.is_empty())
            {
                clauses.push("a.severity=?");
                params.push(rusqlite::types::Value::Text(severity.to_owned()));
            }
            if let Some(device_id) = query.device_id {
                clauses.push("a.device_id=?");
                params.push(rusqlite::types::Value::Integer(device_id));
            }
            let where_sql = if clauses.is_empty() {
                String::new()
            } else {
                format!(" WHERE {}", clauses.join(" AND "))
            };
            let sql = format!(
                "{ALERT_SELECT}{where_sql} ORDER BY a.active DESC, a.timestamp DESC LIMIT 500"
            );
            let mut stmt = db.prepare(&sql)?;
            let items = stmt
                .query_map(rusqlite::params_from_iter(params), alert_json)?
                .collect::<rusqlite::Result<Vec<Value>>>()?;
            let active: i64 = db.query_row(
                "SELECT count(*) FROM nms_alerts WHERE active=1",
                [],
                |row| row.get(0),
            )?;
            Ok(Json(
                json!({ "items": items, "total": items.len(), "active": active }),
            ))
        })
        .await
}

#[derive(Deserialize)]
pub struct AckAlertRequest {
    #[serde(default)]
    pub note: String,
}

pub async fn ack_alert(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(request): Json<AckAlertRequest>,
) -> Result<Json<Value>, ApiError> {
    let note = request.note.trim().chars().take(500).collect::<String>();
    state
        .with_database(move |db| {
            let changed = db.execute(
                "UPDATE nms_alerts SET ack_note=?2, ack_by='admin', ack_at=?3
                 WHERE id=?1 AND active=1",
                params![id, note, now_text()],
            )?;
            if changed == 0 {
                return Err(ApiError::not_found("活动网络告警"));
            }
            audit(db, "nms.alert.ack", &format!("alert:{id}"), &note)?;
            Ok(Json(json!({ "updated": true, "local_only": true })))
        })
        .await
}

#[derive(Deserialize)]
pub struct LinkQuery {
    pub device_id: Option<i64>,
}

pub async fn list_links(
    State(state): State<AppState>,
    Query(query): Query<LinkQuery>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            let (where_sql, params): (String, Vec<rusqlite::types::Value>) = match query.device_id {
                Some(device_id) => (
                    " WHERE l.local_device_id=?1 OR l.remote_device_id=?1".into(),
                    vec![rusqlite::types::Value::Integer(device_id)],
                ),
                None => (String::new(), Vec::new()),
            };
            let sql = format!(
                "SELECT l.id, l.local_device_id, l.local_port_id, l.remote_device_id,
                 l.remote_hostname, l.remote_port, l.protocol, l.active,
                 coalesce(ld.display_name,''), coalesce(rd.display_name,''),
                 coalesce(lp.name,''), coalesce(ld.status,'')
                 FROM nms_links l
                 LEFT JOIN nms_devices ld ON ld.id=l.local_device_id
                 LEFT JOIN nms_devices rd ON rd.id=l.remote_device_id
                 LEFT JOIN nms_interfaces lp ON lp.id=l.local_port_id{where_sql}
                 ORDER BY l.local_device_id, l.local_port_id"
            );
            let mut stmt = db.prepare(&sql)?;
            let items = stmt
                .query_map(rusqlite::params_from_iter(params), |row| {
                    Ok(json!({
                        "id": row.get::<_, i64>(0)?,
                        "local_device_id": row.get::<_, i64>(1)?,
                        "local_port_id": row.get::<_, i64>(2)?,
                        "remote_device_id": row.get::<_, i64>(3)?,
                        "remote_hostname": row.get::<_, String>(4)?,
                        "remote_port": row.get::<_, String>(5)?,
                        "protocol": row.get::<_, String>(6)?,
                        "active": row.get::<_, i64>(7)? != 0,
                        "local_device_name": row.get::<_, String>(8)?,
                        "remote_device_name": row.get::<_, String>(9)?,
                        "local_port_name": row.get::<_, String>(10)?,
                        "local_device_status": row.get::<_, String>(11)?,
                    }))
                })?
                .collect::<rusqlite::Result<Vec<Value>>>()?;
            Ok(Json(json!({ "items": items, "total": items.len() })))
        })
        .await
}

pub async fn overview(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let runtime = state.nms.clone();
    state
        .with_database(move |db| {
            let settings = settings_json(db)?;
            let scalar = |sql: &str| -> Result<i64, ApiError> {
                Ok(db.query_row(sql, [], |row| row.get(0)).unwrap_or(0))
            };
            let devices_total = scalar("SELECT count(*) FROM nms_devices")?;
            let devices_up = scalar("SELECT count(*) FROM nms_devices WHERE status='up'")?;
            let devices_down = scalar("SELECT count(*) FROM nms_devices WHERE status!='up'")?;
            let linked_assets = scalar("SELECT count(*) FROM nms_devices WHERE asset_id<>''")?;
            let ports_total = scalar("SELECT count(*) FROM nms_interfaces WHERE is_physical=1")?;
            let ports_down = scalar(
                "SELECT count(*) FROM nms_interfaces WHERE is_physical=1 AND oper_status='down'",
            )?;
            let links_total = scalar("SELECT count(*) FROM nms_links WHERE active=1")?;
            let alerts_active = scalar("SELECT count(*) FROM nms_alerts WHERE active=1")?;
            let alerts_ack =
                scalar("SELECT count(*) FROM nms_alerts WHERE active=1 AND ack_at<>''")?;
            let access = runtime.access_summary(db)?;
            let mut stmt = db.prepare(&format!(
                "{DEVICE_SELECT} ORDER BY (d.status!='up'), d.display_name COLLATE NOCASE LIMIT 8"
            ))?;
            let recent_devices = stmt
                .query_map([], device_json)?
                .collect::<rusqlite::Result<Vec<Value>>>()?;
            let mut stmt = db.prepare(&format!(
                "{ALERT_SELECT} WHERE a.active=1 ORDER BY a.timestamp DESC LIMIT 6"
            ))?;
            let recent_alerts = stmt
                .query_map([], alert_json)?
                .collect::<rusqlite::Result<Vec<Value>>>()?;
            let mut stmt = db.prepare(
                "SELECT i.id, i.device_id, i.name, i.oper_status, i.speed_bps,
                 coalesce(d.display_name,''), coalesce(d.mgmt_ip,''), i.last_polled_at
                 FROM nms_interfaces i JOIN nms_devices d ON d.id=i.device_id
                 WHERE i.is_physical=1 AND i.oper_status='down'
                 ORDER BY i.speed_bps DESC, i.name LIMIT 8",
            )?;
            let down_ports = stmt
                .query_map([], |row| {
                    Ok(json!({
                        "id": row.get::<_, i64>(0)?,
                        "device_id": row.get::<_, i64>(1)?,
                        "name": row.get::<_, String>(2)?,
                        "oper_status": row.get::<_, String>(3)?,
                        "speed_bps": row.get::<_, i64>(4)?,
                        "device_name": row.get::<_, String>(5)?,
                        "device_ip": row.get::<_, String>(6)?,
                        "last_polled_at": row.get::<_, String>(7)?,
                    }))
                })?
                .collect::<rusqlite::Result<Vec<Value>>>()?;
            Ok(Json(json!({
                "settings": settings,
                "devices": {
                    "total": devices_total,
                    "up": devices_up,
                    "down": devices_down,
                    "linked_assets": linked_assets,
                },
                "interfaces": {
                    "physical_total": ports_total,
                    "physical_down": ports_down,
                    "physical_up": ports_total - ports_down,
                },
                "links": { "active": links_total },
                "alerts": {
                    "active": alerts_active,
                    "acknowledged": alerts_ack,
                },
                "access": access,
                "recent_devices": recent_devices,
                "recent_alerts": recent_alerts,
                "down_ports": down_ports,
                "synced_at": settings.get("last_sync_at").cloned().unwrap_or(Value::Null),
            })))
        })
        .await
}

#[derive(Deserialize)]
pub struct AccessQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub limit: Option<String>,
}

/// 终端 → 接入交换机端口定位（按 IP / MAC / 主机名 / 资产线索查询）。
pub async fn lookup_access(
    State(state): State<AppState>,
    Query(query): Query<AccessQuery>,
) -> Result<Json<Value>, ApiError> {
    let q = query.q.clone();
    let limit = access::parse_limit(query.limit);
    let runtime = state.nms.clone();
    let cached = runtime.cached_access_summary();
    state
        .with_database(move |db| {
            let summary = match cached {
                Some(value) => value,
                None => runtime.access_summary(db)?,
            };
            Ok(Json(access::query_access(db, &q, limit, Some(summary))?))
        })
        .await
}

/// 单台交换机的端口 → 终端反查。
pub async fn lookup_device_access(
    State(state): State<AppState>,
    Path(device_id): Path<i64>,
    Query(query): Query<AccessQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = access::parse_limit(query.limit);
    state
        .with_database(move |db| Ok(Json(access::device_access(db, device_id, limit)?)))
        .await
}

#[derive(Deserialize)]
pub struct UpdateSettingsRequest {
    pub base_url: String,
    pub sync_interval_sec: i64,
    #[serde(default)]
    pub token: String,
}

pub async fn get_settings(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    state.with_database(|db| Ok(Json(settings_json(db)?))).await
}

pub async fn update_settings(
    State(state): State<AppState>,
    Json(request): Json<UpdateSettingsRequest>,
) -> Result<Json<Value>, ApiError> {
    let base_url = validate_base_url(&request.base_url)?;
    if !(60..=3600).contains(&request.sync_interval_sec) {
        return Err(ApiError::bad_request("同步周期必须在 60 到 3600 秒之间"));
    }
    let token = request.token.trim().to_owned();
    if token.len() > 512 {
        return Err(ApiError::bad_request("LibreNMS API 令牌不超过 512 个字符"));
    }
    let runtime = state.nms.clone();
    let settings = state
        .with_database(move |db| {
            write_meta(
                db,
                SETTINGS_META_KEY,
                &StoredSettings {
                    base_url: base_url.clone(),
                    sync_interval_sec: request.sync_interval_sec,
                },
            )?;
            if !token.is_empty() {
                save_token(db, &runtime, &token)?;
            }
            audit(
                db,
                "nms.settings.update",
                "librenms",
                &format!(
                    "base_url={} sync_interval_sec={} token_updated={}",
                    base_url,
                    request.sync_interval_sec,
                    !token.is_empty()
                ),
            )?;
            Ok(Json(settings_json(db)?))
        })
        .await?;
    state.nms.invalidate_subnet_source();
    Ok(settings)
}

#[derive(Deserialize)]
pub struct TestSettingsRequest {
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub token: String,
}

pub async fn test_settings(
    State(state): State<AppState>,
    Json(request): Json<TestSettingsRequest>,
) -> Result<Json<Value>, ApiError> {
    let (base_url, token) = {
        let db = state
            .database
            .lock()
            .map_err(|_| ApiError::internal("数据库锁已失效"))?;
        let stored = load_stored_settings(&db)?;
        let base = if request.base_url.trim().is_empty() {
            stored.base_url
        } else {
            validate_base_url(&request.base_url)?
        };
        let token = if request.token.trim().is_empty() {
            read_token(&db, &state.nms)?.unwrap_or_default()
        } else {
            request.token.trim().to_owned()
        };
        (base, token)
    };
    if base_url.is_empty() || token.is_empty() {
        return Err(ApiError::bad_request("请先填写 LibreNMS 地址与 API 令牌"));
    }
    let client = LibreNmsClient::new(&base_url, &token)?;
    let system = client.system().await?;
    let audit_version = system.version.clone();
    let _ = state
        .with_database(move |db| {
            audit(
                db,
                "nms.settings.test",
                "librenms",
                &format!("version={audit_version}"),
            )
        })
        .await;
    Ok(Json(json!({
        "ok": true,
        "version": system.version,
        "devices": system.devices,
        "ports": system.ports,
        "sensors": system.sensors,
    })))
}

pub async fn sync_now(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    match sync_once(&state).await {
        Ok(report) => Ok(Json(json!(report))),
        Err(error) => {
            let message = error.message.clone();
            if let Ok(db) = state.database.lock() {
                record_sync_error(&db, &message);
            }
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderMap;
    use axum::routing::get;

    const TEST_TOKEN: &str = "3|librenms-readonly-token";

    fn admin_authorization() -> String {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD;
        format!("Basic {}", STANDARD.encode("admin:password-123"))
    }

    fn check_bearer(headers: &HeaderMap) -> Result<(), StatusCode> {
        if headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            == Some(format!("Bearer {TEST_TOKEN}").as_str())
        {
            Ok(())
        } else {
            Err(StatusCode::UNAUTHORIZED)
        }
    }

    fn check_legacy(headers: &HeaderMap) -> Result<(), StatusCode> {
        if headers
            .get("x-auth-token")
            .and_then(|value| value.to_str().ok())
            == Some(TEST_TOKEN)
        {
            Ok(())
        } else {
            Err(StatusCode::UNAUTHORIZED)
        }
    }

    async fn mock_system(headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        check_bearer(&headers)?;
        Ok(Json(json!({
            "jsonapi": {"version": "1.1"},
            "meta": {
                "application": {"name": "LibreNMS", "version": "26.12.0"},
                "statistics": {"devices": 2, "ports": 4, "sensors": 12},
            },
        })))
    }

    async fn mock_devices(headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        check_legacy(&headers)?;
        Ok(Json(json!({
            "status": "ok",
            "devices": [
                {
                    "device_id": 1,
                    "hostname": "10.100.10.1",
                    "sysName": "gl-idc-core-10.1",
                    "ip": "10.100.10.1",
                    "status": 1,
                    "uptime": 864000,
                    "last_polled": "2026-12-24T01:00:00.000000Z",
                    "location": "GL-DC-3F",
                    "serial": "SN-CORE-0001",
                    "hardware": "S5735",
                    "os": "yunshan",
                    "version": "V600R025",
                    "type": "network",
                    "sysObjectID": ".1.3.6.1.4.1.2011.2.23.1354",
                    "sysDescr": "Huawei CloudEngine S5735R-L-V2 Switch",
                    "sysContact": "NOC",
                    "community": "secret-community-must-not-be-stored",
                    "notes": "",
                    "disabled": 0,
                    "ignore": 0
                },
                {
                    "device_id": 2,
                    "hostname": "10.100.10.2",
                    "sysName": "h3c-acc-10.2",
                    "ip": "10.100.10.2",
                    "status": 0,
                    "uptime": 0,
                    "last_polled": "2026-12-24T00:55:00.000000Z",
                    "location": "GL-DC-4F",
                    "serial": "SN-ACC-0002",
                    "hardware": "S5130V2-52P-LI",
                    "os": "comware",
                    "version": "7.3.28",
                    "type": "network",
                    "sysObjectID": ".1.3.6.1.4.1.25506.1.3540",
                    "sysDescr": "H3C Comware Platform Software",
                    "sysContact": "NOC",
                    "community": "another-community",
                    "notes": "",
                    "disabled": 0,
                    "ignore": 0
                }
            ]
        })))
    }

    fn mock_port(id: &str, name: &str, oper: &str, if_type: &str, speed: i64) -> Value {
        json!({
            "id": id,
            "type": "ports",
            "attributes": {
                "displayName": name,
                "name": name,
                "description": format!("{name} Interface"),
                "ifIndex": id.parse::<i64>().unwrap_or(0),
                "interfaceType": if_type,
                "administrativeStatus": "up",
                "operationalStatus": oper,
                "speed": speed,
                "macAddress": "00:11:22:33:44:55",
                "untaggedVlan": "100",
                "isDeleted": false
            }
        })
    }

    async fn mock_ports(
        headers: HeaderMap,
        Path(device_id): Path<i64>,
    ) -> Result<Json<Value>, StatusCode> {
        check_bearer(&headers)?;
        let base = if device_id == 1 { 100 } else { 200 };
        let (port_status, vlan_status) = if device_id == 1 {
            ("up", "down")
        } else {
            ("down", "up")
        };
        let vlan_name = if device_id == 1 {
            "Vlanif100"
        } else {
            "Vlanif200"
        };
        Ok(Json(json!({
            "data": [
                mock_port(&format!("{base}"), "GigabitEthernet1/0/1", port_status, "ethernetCsmacd", 1_000_000_000),
                mock_port(&format!("{}", base + 1), vlan_name, vlan_status, "l2vlan", 0),
            ],
            "meta": {"page": {"currentPage": 1, "lastPage": 1, "perPage": 200, "total": 2}},
        })))
    }

    async fn mock_links(headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        check_legacy(&headers)?;
        Ok(Json(json!({
            "status": "ok",
            "links": [{
                "id": 77,
                "local_device_id": 1,
                "local_port_id": 100,
                "remote_device_id": 2,
                "remote_hostname": "10.100.10.2",
                "remote_port": "GigabitEthernet1/0/48",
                "protocol": "lldp",
                "active": 1,
            }],
        })))
    }

    async fn mock_alerts(headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        check_legacy(&headers)?;
        Ok(Json(json!({
            "status": "ok",
            "alerts": [{
                "id": 9,
                "device_id": 2,
                "rule_id": 3,
                "state": 1,
                "timestamp": "2026-12-24T00:58:00.000000Z",
                "notes": "",
                "info": "{\"rule_name\":\"Device Down\",\"severity\":\"critical\",\"message\":\"10.100.10.2 is down\"}"
            }],
        })))
    }

    async fn mock_port_detail(
        headers: HeaderMap,
        Path((hostname, if_name)): Path<(String, String)>,
    ) -> Result<Json<Value>, StatusCode> {
        check_legacy(&headers)?;
        assert_eq!(hostname, "10.100.10.1");
        assert_eq!(if_name, "GigabitEthernet1/0/1");
        Ok(Json(json!({
            "status": "ok",
            "port": {
                "ifOperStatus": "up",
                "ifAdminStatus": "up",
                "ifSpeed": 1_000_000_000,
                "ifInOctets_rate": 12_500_000,
                "ifOutOctets_rate": 6_250_000,
                "in_perc": 1.0,
                "out_perc": 0.5,
                "ifInErrors_delta": 2,
                "ifOutErrors_delta": 0,
                "poll_time": "2026-12-24T01:02:00.000000Z"
            }
        })))
    }

    async fn mock_fdb(headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        check_legacy(&headers)?;
        Ok(Json(json!({
            "status": "ok",
            "ports_fdb": [
                {"ports_fdb_id": 501, "device_id": 1, "port_id": 100,
                 "mac_address": "aa:bb:cc:dd:ee:01", "vlan": 10,
                 "updated_at": "2026-12-24T01:00:00.000000Z"},
                {"ports_fdb_id": 502, "device_id": 2, "port_id": 200,
                 "mac_address": "aa:bb:cc:dd:ee:02", "vlan": 20,
                 "updated_at": "2026-12-24T01:00:00.000000Z"}
            ],
        })))
    }

    async fn mock_ip_networks(headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        check_legacy(&headers)?;
        Ok(Json(json!({
            "status": "ok",
            "ip_networks": [
                {"ipv4_network_id": 1, "ipv4_network": "10.100.10.0/24", "context_name": ""},
                {"ipv4_network_id": 2, "ipv4_network": "192.168.16.0/24", "context_name": ""},
                {"ipv4_network_id": 3, "ipv4_network": "127.0.0.0/8", "context_name": ""},
                {"ipv4_network_id": 4, "ipv4_network": "10.100.248.0/30", "context_name": ""},
                {"ipv4_network_id": 5, "ipv4_network": "192.168.99.0/24", "context_name": ""},
                {"ipv4_network_id": 6, "ipv4_network": "10.100.10.0/23", "context_name": ""}
            ],
        })))
    }

    async fn mock_ip_addresses(headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        check_legacy(&headers)?;
        Ok(Json(json!({
            "status": "ok",
            "ip_addresses": [
                {"ipv4_address_id": 1, "ipv4_address": "10.100.10.1", "ipv4_prefixlen": 24, "ipv4_network_id": 1, "port_id": 10},
                {"ipv4_address_id": 2, "ipv4_address": "192.168.16.1", "ipv4_prefixlen": 24, "ipv4_network_id": 2, "port_id": 11}
            ],
        })))
    }

    async fn mock_arp(headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        check_legacy(&headers)?;
        Ok(Json(json!({
            "status": "ok",
            "arp": [
                {"id": 1, "device_id": 1, "port_id": 10, "mac_address": "112233445566", "ipv4_address": "10.100.10.50"},
                {"id": 2, "device_id": 1, "port_id": 11, "mac_address": "aabbccddee01", "ipv4_address": "192.168.16.10"},
                {"id": 3, "device_id": 1, "port_id": 11, "mac_address": "aabbccddee02", "ipv4_address": "192.168.16.11"}
            ],
        })))
    }

    async fn spawn_mock() -> (String, tokio::task::JoinHandle<()>) {
        let app = axum::Router::new()
            .route("/api/v1/system", get(mock_system))
            .route("/api/v0/devices", get(mock_devices))
            .route("/api/v1/devices/{id}/ports", get(mock_ports))
            .route("/api/v0/resources/links", get(mock_links))
            .route("/api/v0/resources/fdb", get(mock_fdb))
            .route("/api/v0/resources/ip/networks/ipv4", get(mock_ip_networks))
            .route(
                "/api/v0/resources/ip/addresses/ipv4",
                get(mock_ip_addresses),
            )
            .route("/api/v0/resources/ip/arp/all", get(mock_arp))
            .route("/api/v0/alerts", get(mock_alerts))
            .route(
                "/api/v0/devices/{host}/ports/{*if_name}",
                get(mock_port_detail),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{addr}"), handle)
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

    #[test]
    fn 接入汇总缓存按有效期复用且同步后可失效() {
        let runtime = NmsRuntime::ephemeral();
        assert!(runtime.cached_access_summary().is_none());
        *runtime.access_summary_cache.lock().unwrap() =
            Some((Instant::now(), json!({ "known_macs": 7 })));
        assert_eq!(
            runtime.cached_access_summary(),
            Some(json!({ "known_macs": 7 }))
        );
        runtime.invalidate_access_summary();
        assert!(runtime.cached_access_summary().is_none());
    }

    #[test]
    fn 令牌加密往返且不泄漏明文() {
        let runtime = NmsRuntime::ephemeral();
        let encrypted = runtime.encrypt(TEST_TOKEN).unwrap();
        assert!(
            !encrypted
                .windows(TEST_TOKEN.len())
                .any(|window| window == TEST_TOKEN.as_bytes())
        );
        assert_eq!(runtime.decrypt(&encrypted).unwrap(), TEST_TOKEN);
        assert!(NmsRuntime::ephemeral().decrypt(&encrypted).is_err());
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("nms.key");
        let first = NmsRuntime::init(&path).unwrap();
        let saved = first.encrypt(TEST_TOKEN).unwrap();
        assert_eq!(
            NmsRuntime::init(&path).unwrap().decrypt(&saved).unwrap(),
            TEST_TOKEN
        );
    }

    #[test]
    fn 解析与地址校验覆盖厂商接口和链路() {
        use librenms::{infer_device_type, infer_vendor, is_physical_interface, parse_port_live};
        assert_eq!(infer_vendor("Huawei S5735", "", ""), "Huawei");
        assert_eq!(infer_vendor("", ".1.3.6.1.4.1.25506.1.3540", ""), "H3C");
        assert_eq!(
            infer_device_type("Huawei S5735 Switch", "yunshan", "network"),
            "switch"
        );
        assert_eq!(
            infer_device_type("FortiGate firewall", "", "network"),
            "firewall"
        );
        assert!(is_physical_interface(
            "ethernetCsmacd",
            "GigabitEthernet1/0/1"
        ));
        assert!(!is_physical_interface("l2vlan", "Vlanif100"));
        assert!(!is_physical_interface("", "Eth-Trunk1"));
        let live = parse_port_live(&json!({"port": {
            "ifOperStatus": "up", "ifInOctets_rate": 1_000_000, "ifOutOctets_rate": 500_000,
            "in_perc": 0.8, "out_perc": 0.4, "ifInErrors_delta": 3, "ifOutErrors_delta": 1
        }}));
        assert_eq!(live.in_bps, Some(8_000_000.0));
        assert_eq!(live.out_bps, Some(4_000_000.0));
        assert_eq!(live.in_errors_delta, Some(3));
        assert_eq!(
            validate_base_url("http://10.100.20.51:8000/").unwrap(),
            "http://10.100.20.51:8000"
        );
        assert!(validate_base_url("ftp://10.100.20.51:8000").is_err());
        assert!(validate_base_url("http://u:p@10.100.20.51:8000").is_err());
        let links = librenms::parse_links(&json!({"links": [{
            "id": 4, "local_device_id": 1, "local_port_id": 5, "remote_device_id": 2,
            "remote_hostname": "SW-02", "remote_port": "GE1/0/1", "protocol": "lldp", "active": 1
        }]}));
        assert_eq!(links.len(), 1);
        assert!(links[0].active);
    }

    #[tokio::test]
    async fn 接入测试与同步全链路覆盖资产关联和端口实时值() {
        let (base_url, mock) = spawn_mock().await;
        let (app, directory) = test_router();
        // 未配置时同步应明确报错
        let (status, _) = send_json(&app, "POST", "/api/admin/nms/sync", None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        // 非法地址与同步周期应拒绝
        let (status, _) = send_json(
            &app,
            "PUT",
            "/api/admin/nms/settings",
            Some(json!({"base_url": "ftp://x", "sync_interval_sec": 300, "token": TEST_TOKEN})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let (status, settings) = send_json(
            &app,
            "PUT",
            "/api/admin/nms/settings",
            Some(json!({"base_url": format!("{base_url}/"), "sync_interval_sec": 120, "token": TEST_TOKEN})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(settings["token_configured"], true);
        assert_eq!(settings["token_masked"], "••••••");
        assert_eq!(settings["sync_interval_sec"], 120);
        assert!(!settings.to_string().contains(TEST_TOKEN));

        // 令牌数据库中密文不泄漏明文
        let db = crate::db::open(&directory.path().join("nms-api.db")).unwrap();
        let ciphertext: Vec<u8> = db
            .query_row(
                "SELECT encrypted_token FROM nms_integration_secrets WHERE id=1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            !ciphertext
                .windows(TEST_TOKEN.len())
                .any(|w| w == TEST_TOKEN.as_bytes())
        );

        let (status, tested) = send_json(
            &app,
            "POST",
            "/api/admin/nms/settings/test",
            Some(json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(tested["version"], "26.12.0");
        assert_eq!(tested["devices"], 2);

        // 预置资产台账，验证序列号自动关联
        db.execute(
            "INSERT INTO it_assets(epandian_id, asset_code, asset_name, serial_no, user_name, user_department, user_email, sync_presence, synced_at, raw_json)
             VALUES('A-1', 'AST-0001', '核心交换机', 'SN-CORE-0001', '张芸', '信息部', 'zhangyun@example.com', 'present', '2026-12-24T00:00:00Z', '{}')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO ipam_networks(cidr, name, created_at) VALUES('10.100.10.0/24', '核心网段', '2026-12-24T00:00:00Z')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO ipam_addresses(address, network_id, notes, updated_at)
             VALUES('10.100.10.1', 1, '核心机房 A01', '2026-12-24T00:00:00Z')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO ipam_addresses(address, network_id, notes, mac, updated_at)
             VALUES('10.100.32.51', 1, '会议室笔记本', 'AA:BB:CC:DD:EE:01', '2026-12-24T00:30:00Z')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO clients(client_id, hostname, first_seen, last_seen)
             VALUES('CL-1', 'DESKTOP-FURNACE', '2026-12-24T00:00:00Z', '2026-12-24T01:00:00Z')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO device_ip_bindings(client_id, address, mac, source, state, confidence, first_seen, last_seen)
             VALUES('CL-1', '10.100.32.51', 'AA:BB:CC:DD:EE:01', 'agent', 'active', 100,
                    '2026-12-24T00:00:00Z', '2026-12-24T01:00:00Z')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO device_asset_links(client_id, scope, epandian_id, asset_code, source, confidence, state, updated_at)
             VALUES('CL-1', 'host', 'A-1', 'AST-0001', 'manual', 100, 'confirmed', '2026-12-24T01:00:00Z')",
            [],
        )
        .unwrap();
        drop(db);

        let (status, report) = send_json(&app, "POST", "/api/admin/nms/sync", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(report["ok"], true);
        assert_eq!(report["devices"], 2);
        assert_eq!(report["ports"], 4);
        assert_eq!(report["links"], 1);
        assert_eq!(report["alerts"], 1);
        assert_eq!(report["fdb"], 2);
        assert_eq!(report["linked_assets"], 1);
        assert_eq!(report["server_version"], "26.12.0");

        // v0 明文 community 不得落库
        let db = crate::db::open(&directory.path().join("nms-api.db")).unwrap();
        let dump: String = db
            .query_row(
                "SELECT group_concat(sql, ' ') FROM sqlite_master WHERE name LIKE 'nms_%'",
                [],
                |r| r.get(0),
            )
            .unwrap_or_default();
        assert!(!dump.to_ascii_lowercase().contains("community"));
        let sys_descr: String = db
            .query_row("SELECT sys_descr FROM nms_devices WHERE id=1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(!sys_descr.contains("secret-community"));
        drop(db);

        let (status, devices) = send_json(&app, "GET", "/api/admin/nms/devices", None).await;
        assert_eq!(status, StatusCode::OK);
        let items = devices["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["status"], "down");
        assert_eq!(items[0]["vendor"], "H3C");
        assert_eq!(items[1]["vendor"], "Huawei");
        assert_eq!(items[1]["asset_code"], "AST-0001");
        assert_eq!(items[1]["asset_match"], "serial");
        assert_eq!(items[1]["ipam_notes"], "核心机房 A01");
        assert_eq!(items[1]["ports_total"], 1);

        let (status, detail) = send_json(&app, "GET", "/api/admin/nms/devices/1", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(detail["device"]["system_name"], "gl-idc-core-10.1");
        assert_eq!(
            detail["device_url"],
            format!("{base_url}/device/10.100.10.1")
        );

        let (status, interfaces) = send_json(
            &app,
            "GET",
            "/api/admin/nms/devices/1/interfaces?include_virtual=1",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(interfaces["total"], 2);
        assert_eq!(interfaces["down"], 1);
        assert_eq!(interfaces["items"][0]["in_bps"], 100_000_000.0);
        assert_eq!(interfaces["items"][0]["out_bps"], 50_000_000.0);
        assert_eq!(interfaces["items"][0]["in_errors_delta"], 2);

        let (status, links) = send_json(&app, "GET", "/api/admin/nms/links", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(links["total"], 1);
        assert_eq!(links["items"][0]["protocol"], "lldp");
        assert_eq!(links["items"][0]["local_device_name"], "gl-idc-core-10.1");

        let (status, alerts) = send_json(&app, "GET", "/api/admin/nms/alerts", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(alerts["active"], 1);
        assert_eq!(alerts["items"][0]["rule_name"], "Device Down");
        assert_eq!(alerts["items"][0]["severity"], "critical");
        let alert_id = alerts["items"][0]["id"].as_i64().unwrap();
        let (status, _) = send_json(
            &app,
            "POST",
            &format!("/api/admin/nms/alerts/{alert_id}/ack"),
            Some(json!({"note": "已通知值班"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, acked) = send_json(
            &app,
            "GET",
            "/api/admin/nms/alerts?status=acknowledged",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(acked["items"][0]["ack_note"], "已通知值班");

        // 手工关联/解除资产覆盖自动匹配
        let (status, _) = send_json(
            &app,
            "PUT",
            "/api/admin/nms/devices/2/asset",
            Some(json!({"asset_code": "AST-0001"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, bound) = send_json(&app, "GET", "/api/admin/nms/devices/2", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(bound["device"]["asset_code"], "AST-0001");
        assert_eq!(bound["device"]["asset_override"], true);
        let (status, _) = send_json(
            &app,
            "PUT",
            "/api/admin/nms/devices/2/asset",
            Some(json!({"asset_code": ""})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, overview) = send_json(&app, "GET", "/api/admin/nms/overview", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(overview["devices"]["total"], 2);
        assert_eq!(overview["devices"]["up"], 1);
        assert_eq!(overview["interfaces"]["physical_down"], 1);
        assert_eq!(overview["links"]["active"], 1);
        assert_eq!(overview["alerts"]["active"], 1);
        assert_eq!(overview["alerts"]["acknowledged"], 1);
        assert_eq!(overview["down_ports"][0]["name"], "GigabitEthernet1/0/1");
        assert_eq!(overview["down_ports"][0]["device_id"], 2);
        assert_eq!(overview["access"]["fdb_entries"], 2);
        assert_eq!(overview["access"]["known_macs"], 1);
        assert_eq!(overview["access"]["total_client_macs"], 1);
        assert_eq!(overview["access"]["owner_matched_macs"], 1);
        assert_eq!(overview["access"]["coverage_percent"], 100.0);

        // 终端 → 接入端口定位：按 IP、MAC、主机名与设备反查
        let (status, located) =
            send_json(&app, "GET", "/api/admin/nms/access?q=10.100.32.51", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(located["total"], 1);
        assert_eq!(located["items"][0]["hostname"], "DESKTOP-FURNACE");
        assert_eq!(located["items"][0]["mac_formatted"], "aa:bb:cc:dd:ee:01");
        assert_eq!(located["items"][0]["confidence"], 95);
        assert_eq!(located["items"][0]["port"]["name"], "GigabitEthernet1/0/1");
        assert_eq!(located["items"][0]["port"]["device_id"], 1);
        assert_eq!(located["items"][0]["port"]["vlan"], 10);
        assert_eq!(located["items"][0]["port"]["mac_count"], 1);
        assert_eq!(located["items"][0]["primary"], true);
        assert_eq!(located["primary_total"], 1);
        assert_eq!(located["items"][0]["owner"], "张芸");
        assert_eq!(located["items"][0]["owner_department"], "信息部");
        assert_eq!(located["items"][0]["owner_email"], "zhangyun@example.com");
        assert_eq!(located["items"][0]["client_asset_code"], "AST-0001");
        assert_eq!(located["items"][0]["owner_match"], "人工确认");
        assert_eq!(located["items"][0]["owner_confidence"], 98);
        let evidence = located["items"][0]["evidence"].as_array().unwrap();
        assert!(evidence.contains(&json!("终端网卡绑定")));
        assert!(evidence.contains(&json!("IPAM 地址台账")));
        assert!(evidence.contains(&json!("LibreNMS FDB")));
        let owner_evidence = located["items"][0]["owner_evidence"].as_array().unwrap();
        assert!(owner_evidence.contains(&json!("资产使用人（人工确认）")));

        let (status, by_mac) = send_json(
            &app,
            "GET",
            "/api/admin/nms/access?q=aa-bb-cc-dd-ee-02",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(by_mac["total"], 1);
        // 无身份线索且落在 Down 端口，置信度由 70 降为 55
        assert_eq!(by_mac["items"][0]["confidence"], 55);
        assert_eq!(by_mac["items"][0]["evidence"], json!(["LibreNMS FDB"]));
        assert_eq!(by_mac["items"][0]["owner"], "");
        assert_eq!(by_mac["items"][0]["owner_match"], "未匹配");
        assert_eq!(by_mac["items"][0]["owner_confidence"], 0);

        let (status, by_host) =
            send_json(&app, "GET", "/api/admin/nms/access?q=DESKTOP-FURNACE", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(by_host["total"], 1);

        let (status, by_owner) = send_json(
            &app,
            "GET",
            "/api/admin/nms/access?q=%E5%BC%A0%E8%8A%B8",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(by_owner["query"], "张芸");
        assert_eq!(by_owner["total"], 1);
        assert_eq!(by_owner["items"][0]["owner"], "张芸");

        let (status, all_access) = send_json(&app, "GET", "/api/admin/nms/access", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(all_access["total"], 2);

        let (status, device_access) =
            send_json(&app, "GET", "/api/admin/nms/devices/1/access", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(device_access["total"], 1);
        assert_eq!(device_access["active_ports"], 1);
        assert_eq!(device_access["items"][0]["mac"], "aabbccddee01");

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

        let db = crate::db::open(&directory.path().join("nms-api.db")).unwrap();
        let audit_actions: Vec<String> = db
            .prepare("SELECT action FROM admin_audit_log ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(audit_actions.contains(&"nms.settings.update".to_string()));
        assert!(audit_actions.contains(&"nms.settings.test".to_string()));
        assert!(audit_actions.contains(&"nms.sync".to_string()));
        assert!(audit_actions.contains(&"nms.alert.ack".to_string()));
        assert!(audit_actions.contains(&"nms.device.asset".to_string()));
        drop(db);
        mock.abort();
    }

    #[test]
    fn 迁移识别旧版架构并重复调用不清空同步缓存() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("nms.db");
        let connection = crate::db::open(&path).unwrap();
        connection
            .execute(
                "INSERT INTO nms_devices(id, hostname, display_name, synced_at)
                 VALUES(7, '10.0.0.7', 'SW-07', '2026-12-24T00:00:00Z')",
                [],
            )
            .unwrap();
        drop(connection);
        let reopened = crate::db::open(&path).unwrap();
        let count: i64 = reopened
            .query_row("SELECT count(*) FROM nms_devices", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1, "重复迁移不应清空同步缓存");
    }

    #[test]
    fn 终端定位按端口扇出选出最佳接入端口() {
        let temp = tempfile::tempdir().unwrap();
        let db = crate::db::open(&temp.path().join("access.db")).unwrap();
        db.execute_batch(
            "INSERT INTO nms_devices(id, hostname, display_name, mgmt_ip, synced_at)
             VALUES(1, '10.0.0.1', '接入交换机', '10.0.0.1', '2026-12-24T00:00:00Z');
             INSERT INTO nms_interfaces(id, device_id, name, is_physical, oper_status, synced_at)
             VALUES(100, 1, 'GE1/0/1', 1, 'up', '2026-12-24T00:00:00Z'),
                   (200, 1, 'Eth-Trunk0', 0, 'up', '2026-12-24T00:00:00Z');
             INSERT INTO clients(client_id, hostname, first_seen, last_seen)
             VALUES('CL-1', 'DESKTOP-1', '2026-12-24T00:00:00Z', '2026-12-24T00:00:00Z');
             INSERT INTO device_ip_bindings(client_id, address, mac, source, state, confidence, first_seen, last_seen)
             VALUES('CL-1', '10.100.32.51', 'aa:bb:cc:dd:ee:01', 'agent', 'active', 100,
                    '2026-12-24T00:00:00Z', '2026-12-24T00:00:00Z');",
        )
        .unwrap();
        // 终端 MAC 同时出现在接入物理口与上联聚合口，且上联口学习大量其他 MAC
        let mut stmt = db
            .prepare(
                "INSERT INTO nms_fdb(id, device_id, port_id, mac, vlan, updated_at, synced_at)
                 VALUES(?1, 1, ?2, ?3, 10, '2026-12-24T00:00:00Z', '2026-12-24T00:00:00Z')",
            )
            .unwrap();
        stmt.execute(params![1, 100, "aabbccddee01"]).unwrap();
        stmt.execute(params![2, 200, "aabbccddee01"]).unwrap();
        for index in 0..100 {
            stmt.execute(params![10 + index, 200, format!("00112233{index:04x}")])
                .unwrap();
        }
        drop(stmt);
        let result = access::query_access(&db, "10.100.32.51", 50, None).unwrap();
        assert_eq!(result["total"], 2);
        assert_eq!(result["primary_total"], 1);
        let items = result["items"].as_array().unwrap();
        assert_eq!(items[0]["primary"], true);
        assert_eq!(items[0]["port"]["name"], "GE1/0/1");
        assert_eq!(items[0]["port"]["mac_count"], 1);
        assert_eq!(items[0]["confidence"], 90);
        assert_eq!(items[1]["primary"], false);
        assert_eq!(items[1]["port"]["name"], "Eth-Trunk0");
        assert_eq!(items[1]["port"]["mac_count"], 101);
        assert_eq!(items[1]["confidence"], 68);
    }

    #[test]
    fn 终端定位关联使用人_人工确认与_ipam补匹配及未匹配() {
        let temp = tempfile::tempdir().unwrap();
        let db = crate::db::open(&temp.path().join("owner.db")).unwrap();
        db.execute_batch(
            "INSERT INTO nms_devices(id, hostname, display_name, mgmt_ip, synced_at)
             VALUES(1, '10.0.0.1', '接入交换机', '10.0.0.1', '2026-12-24T00:00:00Z');
             INSERT INTO nms_interfaces(id, device_id, name, is_physical, oper_status, synced_at)
             VALUES(100, 1, 'GE1/0/1', 1, 'up', '2026-12-24T00:00:00Z'),
                   (200, 1, 'Eth-Trunk0', 0, 'up', '2026-12-24T00:00:00Z');
             INSERT INTO clients(client_id, hostname, first_seen, last_seen)
             VALUES('CL-1', 'DESKTOP-1', '2026-12-24T00:00:00Z', '2026-12-24T00:00:00Z'),
                   ('CL-2', 'DESKTOP-2', '2026-12-24T00:00:00Z', '2026-12-24T00:00:00Z'),
                   ('CL-3', 'DESKTOP-3', '2026-12-24T00:00:00Z', '2026-12-24T00:00:00Z');
             INSERT INTO device_ip_bindings(client_id, address, mac, source, state, confidence, first_seen, last_seen)
             VALUES('CL-1', '10.100.32.51', 'aa:bb:cc:dd:ee:01', 'agent', 'active', 100,
                    '2026-12-24T00:00:00Z', '2026-12-24T00:00:00Z'),
                   ('CL-2', '10.100.32.52', 'aa:bb:cc:dd:ee:02', 'agent', 'active', 100,
                    '2026-12-24T00:00:00Z', '2026-12-24T00:00:00Z'),
                   ('CL-3', '10.100.32.53', 'aa:bb:cc:dd:ee:03', 'agent', 'active', 100,
                    '2026-12-24T00:00:00Z', '2026-12-24T00:00:00Z');
             INSERT INTO it_assets(epandian_id, asset_code, user_name, user_department, synced_at, raw_json)
             VALUES('AUTO-1', 'AST-AUTO', '自动人', '一部', '2026-12-24T00:00:00Z', '{}'),
                   ('CONF-1', 'AST-CONF', '陈应强', '信息部', '2026-12-24T00:00:00Z', '{}');
             INSERT INTO device_asset_links(client_id, scope, serial_norm, epandian_id, source, confidence, state, updated_at)
             VALUES('CL-1', 'host', 'SN-AUTO', 'AUTO-1', 'auto', 90, 'suggested', '2026-12-24T00:00:00Z');
             INSERT INTO ipam_networks(cidr, name, created_at)
             VALUES('10.100.32.0/24', '办公网段', '2026-12-24T00:00:00Z');
             INSERT INTO ipam_addresses(address, network_id, owner, updated_at)
             VALUES('10.100.32.52', 1, '徐盼平', '2026-12-24T00:00:00Z');",
        )
        .unwrap();
        // 人工确认应覆盖自动建议；同一终端另一个 IP 有 IPAM 使用人时应按 IP 补匹配
        db.execute(
            "INSERT INTO device_asset_links(client_id, scope, serial_norm, epandian_id, source, confidence, state, updated_at)
             VALUES('CL-1', 'host', 'SN-CONF', 'CONF-1', 'manual', 100, 'confirmed', '2026-12-24T00:10:00Z')",
            [],
        )
        .unwrap();
        let mut stmt = db
            .prepare(
                "INSERT INTO nms_fdb(id, device_id, port_id, mac, vlan, updated_at, synced_at)
                 VALUES(?1, 1, ?2, ?3, 10, '2026-12-24T00:00:00Z', '2026-12-24T00:00:00Z')",
            )
            .unwrap();
        stmt.execute(params![1, 100, "aabbccddee01"]).unwrap();
        stmt.execute(params![2, 200, "aabbccddee01"]).unwrap();
        stmt.execute(params![3, 100, "aabbccddee02"]).unwrap();
        stmt.execute(params![4, 100, "aabbccddee03"]).unwrap();
        for index in 0..100 {
            stmt.execute(params![10 + index, 200, format!("00112233{index:04x}")])
                .unwrap();
        }
        drop(stmt);

        let result = access::query_access(&db, "10.100.32.51", 50, None).unwrap();
        assert_eq!(result["total"], 2);
        assert_eq!(result["primary_total"], 1);
        assert_eq!(result["items"][0]["owner"], "陈应强");
        assert_eq!(result["items"][0]["owner_department"], "信息部");
        assert_eq!(result["items"][0]["client_asset_code"], "AST-CONF");
        assert_eq!(result["items"][0]["owner_match"], "人工确认");
        assert_eq!(result["items"][0]["owner_confidence"], 98);
        assert_eq!(result["items"][0]["primary"], true);
        let evidence = result["items"][0]["owner_evidence"].as_array().unwrap();
        assert!(evidence.contains(&json!("资产使用人（人工确认）")));
        assert_eq!(result["items"][1]["primary"], false);
        assert_eq!(result["items"][1]["owner"], "陈应强");

        let by_owner = access::query_access(&db, "陈应强", 50, None).unwrap();
        assert_eq!(by_owner["total"], 2);
        assert_eq!(by_owner["primary_total"], 1);

        let by_ipam = access::query_access(&db, "10.100.32.52", 50, None).unwrap();
        assert_eq!(by_ipam["total"], 1);
        assert_eq!(by_ipam["items"][0]["owner"], "徐盼平");
        assert_eq!(by_ipam["items"][0]["owner_match"], "IPAM 登记");
        assert_eq!(by_ipam["items"][0]["owner_confidence"], 90);

        let unmatched = access::query_access(&db, "10.100.32.53", 50, None).unwrap();
        assert_eq!(unmatched["total"], 1);
        assert_eq!(unmatched["items"][0]["owner"], "");
        assert_eq!(unmatched["items"][0]["owner_match"], "未匹配");
        assert_eq!(unmatched["items"][0]["owner_confidence"], 0);
        assert_eq!(unmatched["items"][0]["owner_evidence"], json!([]));
    }

    #[tokio::test]
    async fn 统一告警与运维清单融合口径() {
        let (app, directory) = test_router();
        let db_path = directory.path().join("nms-api.db");
        {
            let db = crate::db::open(&db_path).unwrap();
            db.execute_batch(
                "INSERT INTO clients(client_id,hostname,first_seen,last_seen) VALUES
                  ('CL-1','PC-01','2026-12-24T00:00:00Z','2026-12-24T00:00:00Z'),
                  ('CL-2','PC-02','2026-12-24T00:00:00Z','2026-12-24T00:00:00Z');
                 INSERT INTO device_alerts(client_id,kind,active,updated_at) VALUES
                  ('CL-1','offline',1,'2026-12-24T00:00:00Z'),
                  ('CL-2','disk_low',1,'2026-12-24T00:01:00Z');
                 INSERT INTO alert_acknowledgements(client_id,kind,acknowledged_at,note) VALUES
                  ('CL-2','disk_low','2026-12-24T00:02:00Z','已通知');
                 INSERT INTO nms_alerts(id,device_id,rule_name,severity,message,timestamp,active,synced_at)
                 VALUES(7,1,'Device Down','critical','设备失联','2026-12-24T00:00:30Z',1,'2026-12-24T00:00:30Z');
                 INSERT INTO nms_devices(id,hostname,mgmt_ip,display_name,serial,vendor,model,asset_id,asset_override,synced_at)
                 VALUES(1,'sw-1','10.100.10.1','未关联交换机','','','','',0,'2026-12-24T00:00:00Z'),
                       (2,'sw-2','10.100.10.2','已关联交换机','SN-1','Huawei','S5735','AST-1',1,'2026-12-24T00:00:00Z'),
                       (3,'sw-3','10.100.10.3','候选交换机','SN-2','H3C','S5120','',0,'2026-12-24T00:00:00Z');
                 INSERT INTO it_assets(epandian_id,asset_code,asset_name,serial_no,synced_at,raw_json)
                 VALUES('AST-1','AST-1','已关联交换机','SN-DIFF','2026-12-24T00:00:00Z','{}'),
                       ('AST-2','AST-2','候选交换机 10.100.10.3','SN-2','2026-12-24T00:00:00Z','{}');
                 INSERT INTO nms_interfaces(id,device_id,name,is_physical,admin_status,oper_status,speed_bps,synced_at)
                 VALUES(10,1,'GE1/0/1',1,'up','down',1000000000,'2026-12-24T00:00:00Z'),
                       (11,1,'GE1/0/2',1,'up','down',1000000000,'2026-12-24T00:00:00Z'),
                       (12,1,'GE1/0/3',1,'down','down',1000000000,'2026-12-24T00:00:00Z');
                 INSERT INTO nms_links(id,local_device_id,local_port_id,active,synced_at)
                 VALUES(1,1,10,1,'2026-12-24T00:00:00Z');
                 INSERT INTO nms_fdb(id,device_id,port_id,mac,synced_at)
                 VALUES(1,1,11,'aabbccddee01','2026-12-24T00:00:00Z');",
            )
            .unwrap();
        }
        let (_, unified) = send_json(&app, "GET", "/api/admin/nms/unified-alerts", None).await;
        assert_eq!(unified["counts"]["network"], 1);
        assert_eq!(unified["counts"]["client"], 2);
        assert_eq!(unified["counts"]["pending"], 2);
        assert_eq!(unified["counts"]["acknowledged"], 1);
        let (_, filtered) = send_json(
            &app,
            "GET",
            "/api/admin/nms/unified-alerts?source=client&status=acknowledged",
            None,
        )
        .await;
        assert_eq!(filtered["total"], 1);
        assert_eq!(filtered["items"][0]["client_id"], "CL-2");
        assert_eq!(filtered["items"][0]["ack_note"], "已通知");
        let (_, searched) =
            send_json(&app, "GET", "/api/admin/nms/unified-alerts?q=PC-01", None).await;
        assert_eq!(searched["total"], 1);
        assert_eq!(searched["items"][0]["source"], "client");

        let (_, ops) = send_json(&app, "GET", "/api/admin/nms/operations", None).await;
        assert_eq!(ops["down_ports"]["attention"], 2);
        assert_eq!(ops["down_ports"]["idle_suppressed"], 1);
        assert_eq!(ops["down_ports"]["items"].as_array().unwrap().len(), 2);
        assert_eq!(ops["down_ports"]["items"][0]["category"], "link_down");
        assert_eq!(ops["down_ports"]["items"][1]["category"], "recently_active");
        assert_eq!(ops["unlinked_devices"].as_array().unwrap().len(), 2);
        assert_eq!(ops["reconciliation"]["serial_missing"], 1);
        assert_eq!(ops["reconciliation"]["suspect_non_network"], 1);
        assert_eq!(ops["reconciliation"]["overrides"], 1);
        assert_eq!(ops["reconciliation"]["serial_mismatch"], 1);
        assert_eq!(ops["unlinked_devices"][0]["asset_candidate"], "AST-2");
        let (_, ops_all) = send_json(
            &app,
            "GET",
            "/api/admin/nms/operations?include_idle=1",
            None,
        )
        .await;
        assert_eq!(ops_all["down_ports"]["items"].as_array().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn nms网段发现候选过滤导入与arp回填() {
        let (base_url, mock) = spawn_mock().await;
        let (app, directory) = test_router();
        {
            let db = crate::db::open(&directory.path().join("nms-api.db")).unwrap();
            db.execute_batch(
                "INSERT INTO ipam_networks(cidr,name,site,vlan,description,created_at)
                 VALUES('10.100.10.0/24','办公网','','','','2026-12-25T00:00:00Z');
                 INSERT INTO ipam_addresses(address,network_id,status,mac,probe_method,updated_at)
                 VALUES('10.100.10.50',1,'allocated','','','2026-12-25T00:00:00Z'),
                       ('10.100.10.51',1,'allocated','aa:aa:aa:aa:aa:aa','manual','2026-12-25T00:00:00Z');",
            )
            .unwrap();
        }
        let (status, _) = send_json(
            &app,
            "PUT",
            "/api/admin/nms/settings",
            Some(json!({"base_url": base_url, "sync_interval_sec": 300, "token": TEST_TOKEN})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, discovered) =
            send_json(&app, "GET", "/api/admin/nms/subnets?status=all", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(discovered["summary"]["nms_total"], 6);
        assert_eq!(discovered["summary"]["matched"], 1);
        assert_eq!(discovered["summary"]["new"], 1);
        assert_eq!(discovered["summary"]["filtered"], 4);
        assert_eq!(discovered["summary"]["arp_fillable"], 1);
        assert_eq!(discovered["summary"]["arp_mac_conflict"], 0);
        assert_eq!(discovered["items"][0]["cidr"], "192.168.16.0/24");
        assert_eq!(discovered["items"][0]["arp_hosts"], 2);

        let (_, only_new) = send_json(&app, "GET", "/api/admin/nms/subnets?status=new", None).await;
        assert_eq!(only_new["items"].as_array().unwrap().len(), 1);
        let (_, only_filtered) =
            send_json(&app, "GET", "/api/admin/nms/subnets?status=filtered", None).await;
        assert_eq!(only_filtered["items"].as_array().unwrap().len(), 4);
        let reasons: Vec<&str> = only_filtered["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["reason"].as_str())
            .collect();
        assert!(reasons.contains(&"loopback"));
        assert!(reasons.contains(&"interconnect"));
        assert!(reasons.contains(&"sparse_arp"));
        assert!(reasons.contains(&"ipam_overlap"));

        let (status, rejected) = send_json(
            &app,
            "POST",
            "/api/admin/nms/subnets/import",
            Some(json!({"cidrs": ["127.0.0.0/8"]})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(rejected["error"].to_string().contains("RFC1918"));

        let (status, imported) = send_json(
            &app,
            "POST",
            "/api/admin/nms/subnets/import",
            Some(json!({"cidrs": ["192.168.16.0/24"]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(imported["imported"].as_array().unwrap().len(), 1);
        assert_eq!(imported["hosts_created"], 254);
        assert_eq!(imported["backfill"]["status_allocated"], 2);

        let (status, backfill) =
            send_json(&app, "POST", "/api/admin/nms/arp/backfill", Some(json!({}))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(backfill["mac_filled"], 1);
        assert_eq!(backfill["status_allocated"], 0);

        let db = crate::db::open(&directory.path().join("nms-api.db")).unwrap();
        let (mac, method): (String, String) = db
            .query_row(
                "SELECT mac, probe_method FROM ipam_addresses WHERE address='10.100.10.50'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(mac, "11:22:33:44:55:66");
        assert_eq!(method, "nms_arp");
        let manual_mac: String = db
            .query_row(
                "SELECT mac FROM ipam_addresses WHERE address='10.100.10.51'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(manual_mac, "aa:aa:aa:aa:aa:aa");
        let (status, arp_mac): (String, String) = db
            .query_row(
                "SELECT status, mac FROM ipam_addresses WHERE address='192.168.16.10'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(status, "allocated");
        assert_eq!(arp_mac, "aa:bb:cc:dd:ee:01");

        let (_, repeated) = send_json(
            &app,
            "POST",
            "/api/admin/nms/subnets/import",
            Some(json!({"cidrs": ["192.168.16.0/24"]})),
        )
        .await;
        assert_eq!(repeated["imported"].as_array().unwrap().len(), 0);
        assert_eq!(repeated["skipped_existing"].as_array().unwrap().len(), 1);

        drop(db);
        mock.abort();
    }
}
