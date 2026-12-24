use crate::error::ApiError;
use chrono::{SecondsFormat, Utc};
use furnace_protocol::{
    Change, ChangeKind, SCHEMA_VERSION, TELEMETRY_SCHEMA_VERSION, TelemetryPayload,
    TelemetryResponse, UploadPayload, UploadResponse, diff_serials, serials_fingerprint,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::Path;

const TELEMETRY_HISTORY_LIMIT: i64 = 2000;

#[derive(Debug, Clone, Serialize)]
pub struct ClientSummary {
    pub client_id: String,
    pub hostname: Option<String>,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub os_name: Option<String>,
    pub app_version: Option<String>,
    pub client_kind: String,
    pub first_seen: String,
    pub last_seen: String,
    pub snapshot_count: i64,
    pub part_change_versions: i64,
    /// Web 端维护的备注名,与客户端上报的 hostname 完全独立
    pub note: String,
    /// 最新快照里的网卡地址，供 Dashboard 按 IP / MAC 检索
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ip_addresses: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mac_addresses: Vec<String>,
    pub telemetry_at: Option<String>,
    pub cpu_percent: Option<f32>,
    pub memory_percent: Option<f32>,
    /// Asset-system fields are server-side cached.  Local overrides take precedence.
    pub asset_code: Option<String>,
    pub user_name: Option<String>,
    pub asset_match_state: Option<String>,
    /// The exact Furnace serial that uniquely matched the external asset record.
    pub asset_matched_serial: Option<String>,
    pub asset_synced_at: Option<String>,
    /// Fuzzy serial results remain suggestions until an administrator confirms them.
    pub asset_suggestion_code: Option<String>,
    pub asset_suggestion_user: Option<String>,
    pub asset_suggestion_serial: Option<String>,
    pub asset_suggestion_score: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapshotSummary {
    pub id: i64,
    pub client_id: String,
    pub app_version: String,
    pub uploaded_at: String,
    pub change_count: usize,
    pub duplicate: bool,
}

#[derive(Debug, Serialize)]
pub struct ClientDetails {
    pub client: ClientSummary,
    pub snapshots: Vec<SnapshotSummary>,
}

#[derive(Debug, Serialize)]
pub struct SnapshotDetails {
    pub snapshot: SnapshotSummary,
    pub payload: UploadPayload,
    pub changes: Vec<Change>,
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    pub from: i64,
    pub to: i64,
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoredTelemetry {
    pub received_at: String,
    pub payload: TelemetryPayload,
}

#[derive(Debug, Serialize)]
pub struct TelemetryHistory {
    pub latest: Option<StoredTelemetry>,
    pub samples: Vec<StoredTelemetry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub backfill: Vec<furnace_protocol::TelemetrySummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChangeRecord {
    pub snapshot_id: i64,
    pub uploaded_at: String,
    pub path: String,
    pub kind: ChangeKind,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

struct StoredPayload {
    summary: SnapshotSummary,
    payload: UploadPayload,
    changes: Vec<Change>,
}

pub fn open(path: &Path) -> Result<Connection, ApiError> {
    let connection = Connection::open(path)?;
    configure(&connection)?;
    migrate(&connection)?;
    crate::ipam::migrate(&connection)?;
    crate::assets::migrate(&connection)?;
    crate::linkage::migrate(&connection)?;
    crate::nms::migrate(&connection)?;
    Ok(connection)
}

pub(crate) fn configure(connection: &Connection) -> Result<(), ApiError> {
    connection.busy_timeout(std::time::Duration::from_secs(5))?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    Ok(())
}

fn migrate(connection: &Connection) -> Result<(), ApiError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS clients (
            client_id TEXT PRIMARY KEY,
            hostname TEXT,
            manufacturer TEXT,
            model TEXT,
            os_name TEXT,
            first_seen TEXT NOT NULL,
            last_seen TEXT NOT NULL,
            snapshot_count INTEGER NOT NULL DEFAULT 0 CHECK (snapshot_count >= 0)
        );
        CREATE TABLE IF NOT EXISTS snapshots (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
            app_version TEXT NOT NULL,
            schema_version INTEGER NOT NULL,
            uploaded_at TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            payload_hash TEXT NOT NULL,
            changes_json TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_clients_last_seen ON clients(last_seen DESC);
        CREATE INDEX IF NOT EXISTS idx_snapshots_client_id ON snapshots(client_id, id DESC);
        CREATE INDEX IF NOT EXISTS idx_snapshots_payload_hash ON snapshots(client_id, payload_hash);
        CREATE TABLE IF NOT EXISTS telemetry (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
            agent_version TEXT NOT NULL,
            collected_at TEXT NOT NULL,
            received_at TEXT NOT NULL,
            payload_json TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_telemetry_client_id ON telemetry(client_id, id DESC);
        CREATE TABLE IF NOT EXISTS telemetry_latest (
            client_id TEXT PRIMARY KEY REFERENCES clients(client_id) ON DELETE CASCADE,
            received_at TEXT NOT NULL,
            payload_json TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS client_aliases (
            alias TEXT PRIMARY KEY,
            client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS api_tokens (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            token_hash BLOB NOT NULL UNIQUE,
            created_at TEXT NOT NULL,
            revoked_at TEXT
        );
        CREATE TABLE IF NOT EXISTS probe_keys (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            token_hash BLOB NOT NULL UNIQUE,
            scope TEXT NOT NULL CHECK(scope IN ('single', 'shared')),
            bound_client_id TEXT,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS probe_key_clients (
            key_id INTEGER NOT NULL REFERENCES probe_keys(id) ON DELETE CASCADE,
            client_id TEXT NOT NULL,
            PRIMARY KEY(key_id, client_id)
        );
        CREATE TABLE IF NOT EXISTS identity_associations (
            alias TEXT PRIMARY KEY,
            client_id TEXT NOT NULL,
            score INTEGER NOT NULL,
            created_at TEXT NOT NULL
        );",
    )?;
    let columns = connection
        .prepare("PRAGMA table_info(clients)")?
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    if !columns.iter().any(|column| column == "deleted_at") {
        connection.execute_batch("ALTER TABLE clients ADD COLUMN deleted_at TEXT")?;
    }
    if !columns.iter().any(|column| column == "ip_addresses") {
        connection.execute_batch(
            "ALTER TABLE clients ADD COLUMN ip_addresses TEXT NOT NULL DEFAULT '[]';
             ALTER TABLE clients ADD COLUMN mac_addresses TEXT NOT NULL DEFAULT '[]';",
        )?;
        backfill_addresses(connection)?;
    }
    if !columns.iter().any(|column| column == "note") {
        connection
            .execute_batch("ALTER TABLE clients ADD COLUMN note TEXT NOT NULL DEFAULT '';")?;
    }
    if !columns.iter().any(|column| column == "client_kind") {
        connection.execute_batch(
            "ALTER TABLE clients ADD COLUMN client_kind TEXT NOT NULL DEFAULT 'desktop'",
        )?;
    }
    if !columns.iter().any(|column| column == "asset_code_override") {
        connection.execute_batch(
            "ALTER TABLE clients ADD COLUMN asset_code_override TEXT NOT NULL DEFAULT '';\
             ALTER TABLE clients ADD COLUMN user_name_override TEXT NOT NULL DEFAULT '';",
        )?;
    }
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS client_assets (
            client_id TEXT PRIMARY KEY REFERENCES clients(client_id) ON DELETE CASCADE,
            asset_code TEXT, user_name TEXT, matched_serial TEXT,
            match_state TEXT NOT NULL, matched_count INTEGER NOT NULL DEFAULT 0,
            synced_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_client_assets_state ON client_assets(match_state);",
    )?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS component_asset_links (
        client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
        part_kind TEXT NOT NULL, serial TEXT NOT NULL, asset_id TEXT NOT NULL,
        asset_code TEXT, user_name TEXT, asset_serial TEXT, confirmed_at TEXT NOT NULL,
        PRIMARY KEY(client_id, part_kind, serial)
    );",
    )?;
    let asset_columns = connection
        .prepare("PRAGMA table_info(client_assets)")?
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    if !asset_columns
        .iter()
        .any(|column| column == "suggested_asset_code")
    {
        connection.execute_batch(
            "ALTER TABLE client_assets ADD COLUMN suggested_asset_code TEXT;
             ALTER TABLE client_assets ADD COLUMN suggested_user_name TEXT;
             ALTER TABLE client_assets ADD COLUMN suggested_serial TEXT;
             ALTER TABLE client_assets ADD COLUMN suggested_score INTEGER;",
        )?;
    }
    for table in ["snapshots", "telemetry"] {
        let columns = connection
            .prepare(&format!("PRAGMA table_info({table})"))?
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?;
        if !columns.iter().any(|column| column == "origin_client_id") {
            connection.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN origin_client_id TEXT;"
            ))?;
        }
        connection.execute(
            &format!(
                "UPDATE {table} SET origin_client_id=client_id WHERE origin_client_id IS NULL"
            ),
            [],
        )?;
        connection.execute_batch(&format!("CREATE INDEX IF NOT EXISTS idx_{table}_origin ON {table}(client_id,origin_client_id,id DESC);"))?;
    }
    connection.execute_batch("CREATE TABLE IF NOT EXISTS identity_manual_merges (
        id INTEGER PRIMARY KEY AUTOINCREMENT, source_id TEXT NOT NULL, target_id TEXT NOT NULL,
        created_at TEXT NOT NULL, undone_at TEXT
    ); CREATE INDEX IF NOT EXISTS idx_identity_manual_active ON identity_manual_merges(source_id,target_id,undone_at);
    CREATE TABLE IF NOT EXISTS identity_manual_members (merge_id INTEGER NOT NULL REFERENCES identity_manual_merges(id), alias TEXT NOT NULL, PRIMARY KEY(merge_id,alias));")?;
    let key_columns = connection
        .prepare("PRAGMA table_info(probe_keys)")?
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    if !key_columns.iter().any(|column| column == "auto_update") {
        connection.execute_batch(
            "ALTER TABLE probe_keys ADD COLUMN auto_update INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    if !key_columns.iter().any(|column| column == "encrypted_token") {
        connection.execute_batch("ALTER TABLE probe_keys ADD COLUMN encrypted_token BLOB")?;
    }
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS identity_distinct (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        left_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
        right_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
        created_at TEXT NOT NULL, UNIQUE(left_id,right_id), CHECK(left_id < right_id)
    );",
    )?;
    // Long-term observations are separate from the capped detailed telemetry history.
    // Each record identifies its source so a manual identity merge can be undone safely.
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS network_statistics_samples (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        origin_client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
        observed_at TEXT NOT NULL,
        received_bytes INTEGER,
        sent_bytes INTEGER
    );
    CREATE INDEX IF NOT EXISTS idx_network_statistics_origin_time
        ON network_statistics_samples(origin_client_id, observed_at);",
    )?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS wifi_statistics_samples (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            origin_client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
            observed_at TEXT NOT NULL, ssid TEXT, signal_percent INTEGER,
            channel INTEGER, frequency_mhz INTEGER, receive_mbps REAL, transmit_mbps REAL
        );
        CREATE INDEX IF NOT EXISTS idx_wifi_statistics_origin_time
            ON wifi_statistics_samples(origin_client_id, observed_at);",
    )?;
    connection.execute_batch("CREATE TABLE IF NOT EXISTS statistics_monitor_ticks (
        observed_at TEXT PRIMARY KEY
    );
    CREATE TABLE IF NOT EXISTS statistics_ping (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
        observed_at TEXT NOT NULL, address TEXT NOT NULL, success INTEGER NOT NULL,
        latency_ms REAL
    );
    CREATE INDEX IF NOT EXISTS idx_statistics_ping_client_time ON statistics_ping(client_id,observed_at);")?;
    connection.execute_batch("CREATE TABLE IF NOT EXISTS agnet_connectivity (
        origin_client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
        observed_at TEXT NOT NULL, target TEXT NOT NULL, address TEXT NOT NULL,
        success INTEGER NOT NULL, latency_ms REAL,
        PRIMARY KEY(origin_client_id, observed_at, target)
    );
    CREATE INDEX IF NOT EXISTS idx_agnet_connectivity_origin_time ON agnet_connectivity(origin_client_id, observed_at);")?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS telemetry_backfill (
        origin_client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
        collected_at TEXT NOT NULL, cpu_percent REAL NOT NULL, memory_percent REAL NOT NULL,
        PRIMARY KEY(origin_client_id, collected_at)
    );",
    )?;
    connection.execute_batch("CREATE TABLE IF NOT EXISTS device_events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
        kind TEXT NOT NULL, occurred_at TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_device_events_client_time ON device_events(client_id, occurred_at DESC);
    CREATE TABLE IF NOT EXISTS device_monitor_state (
        client_id TEXT PRIMARY KEY REFERENCES clients(client_id) ON DELETE CASCADE,
        online INTEGER NOT NULL CHECK(online IN (0,1))
    );")?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS device_alerts (
        client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
        kind TEXT NOT NULL, active INTEGER NOT NULL, updated_at TEXT NOT NULL,
        PRIMARY KEY(client_id,kind)
    );",
    )?;
    connection.execute_batch("CREATE TABLE IF NOT EXISTS alert_occurrences (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
        kind TEXT NOT NULL, started_at TEXT NOT NULL, recovered_at TEXT,
        acknowledged_at TEXT, acknowledged_by TEXT, acknowledgement_note TEXT NOT NULL DEFAULT ''
    );
    CREATE UNIQUE INDEX IF NOT EXISTS idx_alert_occurrences_open ON alert_occurrences(client_id,kind) WHERE recovered_at IS NULL;")?;
    // P2: groups, operational task queue, alert acknowledgement and auditable admin actions.
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS device_groups (
            id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE,
            color TEXT NOT NULL DEFAULT '#75c8ff', created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS device_group_members (
            group_id INTEGER NOT NULL REFERENCES device_groups(id) ON DELETE CASCADE,
            client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
            PRIMARY KEY(group_id,client_id)
        );
        CREATE INDEX IF NOT EXISTS idx_group_members_client ON device_group_members(client_id);
        CREATE TABLE IF NOT EXISTS device_tags (
            id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE,
            color TEXT NOT NULL DEFAULT '#b88a5b', created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS device_tag_members (
            tag_id INTEGER NOT NULL REFERENCES device_tags(id) ON DELETE CASCADE,
            client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
            PRIMARY KEY(tag_id,client_id)
        );
        CREATE INDEX IF NOT EXISTS idx_tag_members_client ON device_tag_members(client_id);
        CREATE TABLE IF NOT EXISTS admin_audit_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT, action TEXT NOT NULL, subject TEXT NOT NULL,
            detail TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_audit_created ON admin_audit_log(created_at DESC);
        CREATE TABLE IF NOT EXISTS probe_tasks (
            id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL,
            requested_at TEXT NOT NULL, requested_by TEXT NOT NULL DEFAULT 'admin',
            status TEXT NOT NULL DEFAULT 'queued', detail TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS probe_task_targets (
            task_id INTEGER NOT NULL REFERENCES probe_tasks(id) ON DELETE CASCADE,
            client_id TEXT NOT NULL REFERENCES clients(client_id) ON DELETE CASCADE,
            status TEXT NOT NULL DEFAULT 'queued', result TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL,
            PRIMARY KEY(task_id,client_id)
        );
        CREATE INDEX IF NOT EXISTS idx_task_targets_client ON probe_task_targets(client_id,status);
        CREATE TABLE IF NOT EXISTS probe_policy_checks (
            client_id TEXT PRIMARY KEY REFERENCES clients(client_id) ON DELETE CASCADE,
            agent_version TEXT,
            checked_at TEXT NOT NULL,
            update_checked_at TEXT,
            update_error TEXT
        );
        CREATE TABLE IF NOT EXISTS alert_acknowledgements (
            client_id TEXT NOT NULL, kind TEXT NOT NULL, acknowledged_at TEXT NOT NULL,
            note TEXT NOT NULL DEFAULT '', PRIMARY KEY(client_id,kind)
        );",
    )?;
    connection.execute_batch("INSERT INTO alert_occurrences(client_id,kind,started_at,acknowledged_at,acknowledgement_note)
        SELECT a.client_id,a.kind,a.updated_at,
          CASE WHEN julianday(ack.acknowledged_at) >= julianday(a.updated_at) THEN ack.acknowledged_at END,
          CASE WHEN julianday(ack.acknowledged_at) >= julianday(a.updated_at) THEN ack.note ELSE '' END
        FROM device_alerts a LEFT JOIN alert_acknowledgements ack ON ack.client_id=a.client_id AND ack.kind=a.kind
        WHERE a.active=1 AND NOT EXISTS (SELECT 1 FROM alert_occurrences o WHERE o.client_id=a.client_id AND o.kind=a.kind AND o.recovered_at IS NULL);")?;
    // P3: software baselines are intentionally declarative.  They are evaluated
    // against the latest inventory only; the server never installs or removes software.
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS software_baselines (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            program_name TEXT NOT NULL,
            required_version TEXT NOT NULL DEFAULT '',
            mode TEXT NOT NULL DEFAULT 'required' CHECK(mode IN ('required','blocked')),
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_software_baselines_program ON software_baselines(program_name);",
    )?;
    recompute_changes(connection)?;
    Ok(())
}

/// 旧库升级时用最新快照里的网卡地址填空，之后由遥测每 30 秒保持最新。
fn backfill_addresses(connection: &Connection) -> Result<(), ApiError> {
    let clients: Vec<String> = connection
        .prepare("SELECT client_id FROM clients WHERE deleted_at IS NULL")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for client_id in clients {
        let Some(text) = connection
            .query_row(
                "SELECT payload_json FROM snapshots WHERE client_id = ?1 ORDER BY id DESC LIMIT 1",
                params![client_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        else {
            continue;
        };
        let Ok(payload) = serde_json::from_str::<UploadPayload>(&text) else {
            continue;
        };
        let (ips, macs) = hardware_addresses(&payload);
        save_addresses(connection, &client_id, &ips, &macs)?;
    }
    Ok(())
}

/// 升级比较规则时重算历史指纹与差异，保留全部已有快照。
fn recompute_changes(connection: &Connection) -> Result<(), ApiError> {
    let current: Option<String> = connection
        .query_row(
            "SELECT value FROM meta WHERE key = 'changes_version'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if current.as_deref() == Some("serial-v3") {
        return Ok(());
    }
    let clients: Vec<String> = connection
        .prepare("SELECT DISTINCT client_id FROM snapshots")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let transaction = connection.unchecked_transaction()?;
    for client_id in clients {
        // 保留全部已有快照，只重算指纹和更换记录，历史快照仍可搜索。
        let rows = transaction
            .prepare("SELECT id, payload_json FROM snapshots WHERE client_id = ?1 ORDER BY id")?
            .query_map(params![client_id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut previous: Option<UploadPayload> = None;
        for (id, text) in rows {
            let Ok(payload) = serde_json::from_str::<UploadPayload>(&text) else {
                continue;
            };
            let changes = previous
                .as_ref()
                .map(|before| diff_serials(before, &payload))
                .unwrap_or_default();
            transaction.execute(
                "UPDATE snapshots SET changes_json = ?2, payload_hash = ?3 WHERE id = ?1",
                params![
                    id,
                    serde_json::to_string(&changes).map_err(ApiError::internal)?,
                    serials_hash(&payload)
                ],
            )?;
            previous = Some(payload);
        }
    }
    transaction.execute(
        "INSERT INTO meta (key, value) VALUES ('changes_version', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params!["serial-v3"],
    )?;
    transaction.commit()?;
    Ok(())
}

pub fn validate_payload(payload: &UploadPayload) -> Result<(), ApiError> {
    // 接受更早的 schema（滚动升级时老客户端还能上报），拒绝未来版本
    if payload.schema_version == 0 || payload.schema_version > SCHEMA_VERSION {
        return Err(ApiError::bad_request(format!(
            "不支持的 schema_version：{}（当前支持 1..={}）",
            payload.schema_version, SCHEMA_VERSION
        )));
    }
    let id_length = payload.client_id.chars().count();
    if !(1..=128).contains(&id_length) {
        return Err(ApiError::bad_request(
            "client_id 不能为空且长度不能超过 128 个字符",
        ));
    }
    if payload
        .client_id
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(ApiError::bad_request("client_id 不能包含空白或控制字符"));
    }
    let version_length = payload.app_version.chars().count();
    if !(1..=64).contains(&version_length) {
        return Err(ApiError::bad_request(
            "app_version 不能为空且长度不能超过 64 个字符",
        ));
    }
    if payload
        .app_version
        .chars()
        .any(|character| character.is_control())
    {
        return Err(ApiError::bad_request("app_version 不能包含控制字符"));
    }
    Ok(())
}

pub fn upload(
    connection: &mut Connection,
    payload: UploadPayload,
) -> Result<UploadResponse, ApiError> {
    validate_payload(&payload)?;
    let mut payload = payload;
    let raw_id = payload.client_id.clone();
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    associate_new_device(&transaction, &payload)?;
    payload.client_id = resolve_client_id(&transaction, &payload.client_id)?;
    crate::linkage::reject_deleted_client(&transaction, &payload.client_id)?;
    let origin = manual_origin(&transaction, &raw_id, &payload.client_id)?;
    let payload_json = serde_json::to_string(&payload).map_err(ApiError::internal)?;
    let fingerprint = serials_hash(&payload);
    let now = now();
    let previous = latest_payload(&transaction, &payload.client_id, &origin)?;
    let same_source = previous
        .as_ref()
        .is_some_and(|v| v.client_kind == payload.client_kind);
    let latest = if same_source {
        latest_hash(&transaction, &payload.client_id, &origin)?
    } else {
        None
    };

    // 序列号没变：只刷新当前版本的硬件内容，不产生新版本。
    if latest.as_deref() == Some(fingerprint.as_str()) {
        let snapshot_id = latest_snapshot_id(&transaction, &payload.client_id, &origin)?;
        let snapshot = find_summary(&transaction, snapshot_id)?
            .ok_or_else(|| ApiError::internal("最新快照数据不一致"))?;
        transaction.execute(
            "UPDATE snapshots SET payload_json = ?2, app_version = ?3, schema_version = ?4
             WHERE id = ?1",
            params![
                snapshot_id,
                payload_json,
                payload.app_version,
                payload.schema_version
            ],
        )?;
        update_client(&transaction, &payload, &now)?;
        transaction.commit()?;
        return Ok(UploadResponse {
            snapshot_id,
            uploaded_at: snapshot.uploaded_at,
            changes: Vec::new(),
            duplicate: true,
        });
    }

    let changes = match previous {
        Some(previous) if previous.client_kind == payload.client_kind => {
            diff_serials(&previous, &payload)
        }
        _ => Vec::new(),
    };
    let changes_json = serde_json::to_string(&changes).map_err(ApiError::internal)?;
    upsert_client(&transaction, &payload, &now)?;
    transaction.execute(
        "INSERT INTO snapshots
            (client_id, app_version, schema_version, uploaded_at, payload_json, payload_hash, changes_json, origin_client_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            payload.client_id,
            payload.app_version,
            payload.schema_version,
            now,
            payload_json,
            fingerprint,
            changes_json,
            origin
        ],
    )?;
    let snapshot_id = transaction.last_insert_rowid();
    transaction.execute(
        "UPDATE clients SET snapshot_count = snapshot_count + 1 WHERE client_id = ?1",
        params![payload.client_id],
    )?;
    transaction.commit()?;
    Ok(UploadResponse {
        snapshot_id,
        uploaded_at: now,
        changes,
        duplicate: false,
    })
}

fn upsert_client(
    transaction: &rusqlite::Transaction<'_>,
    payload: &UploadPayload,
    now: &str,
) -> Result<(), ApiError> {
    let hostname = payload
        .hardware
        .os
        .as_ref()
        .and_then(|os| os.hostname.as_deref());
    let manufacturer = payload
        .hardware
        .computer
        .as_ref()
        .and_then(|computer| computer.manufacturer.as_deref());
    let model = payload
        .hardware
        .computer
        .as_ref()
        .and_then(|computer| computer.model.as_deref());
    let os_name = payload
        .hardware
        .os
        .as_ref()
        .and_then(|os| os.name.as_deref());
    transaction.execute(
        "INSERT INTO clients
            (client_id, hostname, manufacturer, model, os_name, first_seen, last_seen, snapshot_count, client_kind)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, 0, ?7)
         ON CONFLICT(client_id) DO UPDATE SET
            hostname = excluded.hostname,
            manufacturer = excluded.manufacturer,
            model = excluded.model,
            os_name = excluded.os_name,
            last_seen = excluded.last_seen,
            client_kind = excluded.client_kind",
        params![
            payload.client_id,
            hostname,
            manufacturer,
            model,
            os_name,
            now,
            client_kind(payload)
        ],
    )?;
    let (ips, macs) = hardware_addresses(payload);
    save_addresses(transaction, &payload.client_id, &ips, &macs)?;
    crate::linkage::record_address_observation(transaction, &payload.client_id, &ips, &macs, now)?;
    Ok(())
}

fn update_client(
    transaction: &rusqlite::Transaction<'_>,
    payload: &UploadPayload,
    now: &str,
) -> Result<(), ApiError> {
    let hostname = payload
        .hardware
        .os
        .as_ref()
        .and_then(|os| os.hostname.as_deref());
    let manufacturer = payload
        .hardware
        .computer
        .as_ref()
        .and_then(|computer| computer.manufacturer.as_deref());
    let model = payload
        .hardware
        .computer
        .as_ref()
        .and_then(|computer| computer.model.as_deref());
    let os_name = payload
        .hardware
        .os
        .as_ref()
        .and_then(|os| os.name.as_deref());
    transaction.execute(
        "UPDATE clients SET hostname = ?2, manufacturer = ?3, model = ?4, os_name = ?5,
            last_seen = ?6, client_kind = ?7 WHERE client_id = ?1",
        params![
            payload.client_id,
            hostname,
            manufacturer,
            model,
            os_name,
            now,
            client_kind(payload)
        ],
    )?;
    let (ips, macs) = hardware_addresses(payload);
    save_addresses(transaction, &payload.client_id, &ips, &macs)?;
    crate::linkage::record_address_observation(transaction, &payload.client_id, &ips, &macs, now)?;
    Ok(())
}

fn client_kind(payload: &UploadPayload) -> &'static str {
    match payload.client_kind {
        furnace_protocol::ClientKind::Desktop => "desktop",
        furnace_protocol::ClientKind::Probe => "probe",
    }
}

/// 只更新非空列表：采集失败或旧客户端没带地址时保留上一份，避免把可用信息清空。
fn save_addresses(
    connection: &Connection,
    client_id: &str,
    ips: &[String],
    macs: &[String],
) -> Result<(), ApiError> {
    if !ips.is_empty() {
        connection.execute(
            "UPDATE clients SET ip_addresses = ?2 WHERE client_id = ?1",
            params![
                client_id,
                serde_json::to_string(ips).map_err(ApiError::internal)?
            ],
        )?;
    }
    if !macs.is_empty() {
        connection.execute(
            "UPDATE clients SET mac_addresses = ?2 WHERE client_id = ?1",
            params![
                client_id,
                serde_json::to_string(macs).map_err(ApiError::internal)?
            ],
        )?;
    }
    Ok(())
}

fn hardware_addresses(payload: &UploadPayload) -> (Vec<String>, Vec<String>) {
    let mut ips = Vec::new();
    let mut macs = Vec::new();
    for adapter in &payload.hardware.network {
        for ip in &adapter.ip_addresses {
            if !ip.is_empty() && !ips.contains(ip) {
                ips.push(ip.clone());
            }
        }
        if let Some(mac) = adapter.mac_address.as_deref().filter(|mac| !mac.is_empty())
            && !macs.iter().any(|known| known == mac)
        {
            macs.push(mac.to_string());
        }
    }
    (ips, macs)
}

pub fn clients(connection: &Connection) -> Result<Vec<ClientSummary>, ApiError> {
    let mut statement = connection.prepare(
        "SELECT c.client_id, c.hostname, c.manufacturer, c.model, c.os_name,
                c.first_seen, c.last_seen, c.snapshot_count,
                (SELECT COUNT(*) FROM snapshots s
                 WHERE s.client_id = c.client_id AND s.changes_json NOT IN ('[]', ''))
                    AS part_change_versions,
                t.received_at, t.payload_json,
                c.ip_addresses, c.mac_addresses, c.note,
                (SELECT app_version FROM snapshots s WHERE s.client_id = c.client_id ORDER BY id DESC LIMIT 1),
                c.client_kind,
                COALESCE(NULLIF(c.asset_code_override,''),a.asset_code),
                COALESCE(NULLIF(c.user_name_override,''),a.user_name),
                a.match_state, a.synced_at, a.matched_serial,
                a.suggested_asset_code, a.suggested_user_name, a.suggested_serial, a.suggested_score
         FROM clients c
         LEFT JOIN telemetry_latest t ON t.client_id = c.client_id
         LEFT JOIN client_assets a ON a.client_id = c.client_id
         WHERE c.deleted_at IS NULL
         ORDER BY c.last_seen DESC, c.client_id ASC",
    )?;
    let rows = statement.query_map([], client_from_row)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(ApiError::from)
}

/// 使用最新快照产生只读的设备身份核查线索。
#[derive(Serialize)]
pub struct IdentityCandidate {
    pub left_id: String,
    pub right_id: String,
    pub matched: Vec<&'static str>,
    pub conflicts: Vec<&'static str>,
}

pub fn identity_candidates(
    connection: &Connection,
) -> Result<(Vec<IdentityCandidate>, bool), ApiError> {
    const LIMIT: usize = 1000;
    const RESULTS: usize = 200;
    let rows = connection.prepare(
        "SELECT c.client_id,s.payload_json FROM clients c JOIN snapshots s ON s.id=(SELECT id FROM snapshots WHERE client_id=c.client_id ORDER BY id DESC LIMIT 1) WHERE c.deleted_at IS NULL ORDER BY c.last_seen DESC LIMIT 1001"
    )?.query_map([], |r| Ok((r.get::<_,String>(0)?, r.get::<_,String>(1)?)))?
        .collect::<Result<Vec<_>,_>>()?;
    let mut truncated = rows.len() > LIMIT;
    let rows: Vec<_> = rows
        .into_iter()
        .take(LIMIT)
        .filter_map(|(id, text)| {
            serde_json::from_str::<UploadPayload>(&text)
                .ok()
                .map(|payload| (id, payload))
        })
        .collect();
    let mut result = Vec::new();
    let excluded = distinct_roots(connection)?;
    'outer: for (i, (left_id, left)) in rows.iter().enumerate() {
        for (right_id, right) in rows.iter().skip(i + 1) {
            if excluded.contains(&ordered_pair(left_id, right_id)) {
                continue;
            }
            if let Some((matched, conflicts)) = crate::identity::review_evidence(left, right) {
                if result.len() == RESULTS {
                    truncated = true;
                    break 'outer;
                }
                result.push(IdentityCandidate {
                    left_id: left_id.clone(),
                    right_id: right_id.clone(),
                    matched,
                    conflicts,
                });
            }
        }
    }
    Ok((result, truncated))
}

fn ordered_pair(a: &str, b: &str) -> (String, String) {
    if a < b {
        (a.to_owned(), b.to_owned())
    } else {
        (b.to_owned(), a.to_owned())
    }
}

fn distinct_roots(connection: &Connection) -> Result<BTreeSet<(String, String)>, ApiError> {
    let mut stmt=connection.prepare("SELECT COALESCE(a.client_id,d.left_id), COALESCE(b.client_id,d.right_id) FROM identity_distinct d LEFT JOIN client_aliases a ON a.alias=d.left_id LEFT JOIN client_aliases b ON b.alias=d.right_id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    Ok(rows
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(|(a, b)| ordered_pair(&a, &b))
        .collect())
}

#[derive(Serialize)]
pub struct DistinctDecision {
    pub id: i64,
    pub left_id: String,
    pub right_id: String,
    pub left_name: Option<String>,
    pub right_name: Option<String>,
    pub created_at: String,
}

pub fn distinct_decisions(connection: &Connection) -> Result<Vec<DistinctDecision>, ApiError> {
    let mut stmt=connection.prepare("SELECT d.id,d.left_id,d.right_id,COALESCE(NULLIF(a.note,''),a.hostname),COALESCE(NULLIF(b.note,''),b.hostname),d.created_at FROM identity_distinct d JOIN clients a ON a.client_id=d.left_id JOIN clients b ON b.client_id=d.right_id ORDER BY d.id DESC")?;
    let rows = stmt.query_map([], |r| {
        Ok(DistinctDecision {
            id: r.get(0)?,
            left_id: r.get(1)?,
            right_id: r.get(2)?,
            left_name: r.get(3)?,
            right_name: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn mark_distinct(connection: &mut Connection, left: &str, right: &str) -> Result<(), ApiError> {
    if left == right {
        return Err(ApiError::bad_request("请选择两台不同的设备"));
    }
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for id in [left, right] {
        let active: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM clients WHERE client_id=?1 AND deleted_at IS NULL)",
            params![id],
            |r| r.get(0),
        )?;
        if !active {
            return Err(ApiError::not_found("设备"));
        }
    }
    let (a, b) = ordered_pair(left, right);
    tx.execute("INSERT INTO identity_distinct(left_id,right_id,created_at) VALUES(?1,?2,?3) ON CONFLICT(left_id,right_id) DO NOTHING",params![a,b,now()])?;
    tx.commit()?;
    Ok(())
}

pub fn undo_distinct(connection: &Connection, id: i64) -> Result<(), ApiError> {
    if connection.execute("DELETE FROM identity_distinct WHERE id=?1", params![id])? == 0 {
        return Err(ApiError::not_found("判定记录"));
    }
    Ok(())
}

#[derive(Debug, Default, Serialize)]
pub struct SnapshotSearch {
    pub latest_ids: BTreeSet<String>,
    pub historical_ids: BTreeSet<String>,
}

pub fn search_snapshot_clients(
    connection: &Connection,
    query: &str,
) -> Result<SnapshotSearch, ApiError> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Ok(SnapshotSearch::default());
    }
    let compact = compact_search(&query);
    let mut statement = connection.prepare(
        "SELECT c.client_id, s.payload_json, s.id =
         (SELECT id FROM snapshots WHERE client_id = c.client_id ORDER BY id DESC LIMIT 1)
         FROM clients c JOIN snapshots s ON s.client_id = c.client_id
         WHERE c.deleted_at IS NULL",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, bool>(2)?,
        ))
    })?;
    let mut result = SnapshotSearch::default();
    for row in rows {
        let (id, text, latest) = row?;
        let Ok(payload) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let matches = |value: &Value| {
            value.as_str().is_some_and(|text| {
                let text = text.to_lowercase();
                text.contains(&query)
                    || (!compact.is_empty() && compact_search(&text).contains(&compact))
            })
        };
        let programs = payload
            .pointer("/hardware/installed_programs")
            .and_then(Value::as_array);
        let program_match = programs.is_some_and(|items| {
            items
                .iter()
                .any(|item| item.get("name").is_some_and(matches))
        });
        let serials = payload.get("serials");
        let serial_match = serials.and_then(Value::as_object).is_some_and(|fields| {
            [
                "computer",
                "motherboard",
                "bios",
                "disks",
                "memory",
                "displays",
            ]
            .iter()
            .any(|key| {
                fields.get(*key).is_some_and(|part| {
                    let part_matches = |item: &Value| {
                        ["name", "serial"]
                            .iter()
                            .any(|field| item.get(*field).is_some_and(matches))
                    };
                    part.as_array().map_or_else(
                        || part_matches(part),
                        |items| items.iter().any(part_matches),
                    )
                })
            })
        });
        if program_match || serial_match {
            if latest {
                result.latest_ids.insert(id);
            } else {
                result.historical_ids.insert(id);
            }
        }
    }
    result
        .historical_ids
        .retain(|id| !result.latest_ids.contains(id));
    Ok(result)
}

fn compact_search(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != ':' && *c != '-')
        .collect()
}

/// 为新编号尝试建立可审计的设备关联，不改写或删除已有快照。
fn associate_new_device(connection: &Connection, incoming: &UploadPayload) -> Result<(), ApiError> {
    let id = &incoming.client_id;
    let alias_exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM client_aliases WHERE alias=?1)",
        params![id],
        |row| row.get(0),
    )?;
    if alias_exists {
        return Ok(());
    }
    let existing: Option<bool> = connection.query_row(
        "SELECT deleted_at IS NULL AND snapshot_count=0 AND NOT EXISTS(SELECT 1 FROM snapshots WHERE client_id=clients.client_id) AND hostname IS NULL AND manufacturer IS NULL AND model IS NULL AND note='' FROM clients WHERE client_id=?1",
        params![id], |row| row.get(0),
    ).optional()?;
    if let Some(is_placeholder) = existing {
        let referenced: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM client_aliases WHERE client_id=?1)",
            params![id],
            |row| row.get(0),
        )?;
        if !is_placeholder || referenced {
            return Ok(());
        }
    }
    let rows = connection.prepare(
        "SELECT c.client_id, s.payload_json FROM clients c JOIN snapshots s ON s.id=(SELECT id FROM snapshots WHERE client_id=c.client_id ORDER BY id DESC LIMIT 1) WHERE c.deleted_at IS NULL"
    )?.query_map([], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?)))?.collect::<Result<Vec<_>,_>>()?;
    let mut matches = Vec::new();
    let mut strong_matches = 0usize;
    for (candidate, text) in rows {
        if let Ok(previous) = serde_json::from_str::<UploadPayload>(&text) {
            if crate::identity::shares_strong(incoming, &previous) {
                strong_matches += 1;
            }
            let linked: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM identity_manual_merges WHERE undone_at IS NULL AND (source_id=?1 OR target_id=?1))",params![candidate],|r| r.get(0))?;
            if !linked
                && let Some(score) = crate::identity::score(incoming, &previous)
                && score >= 80
            {
                matches.push((candidate, score));
            }
        }
    }
    if matches.len() != 1 || strong_matches != 1 {
        return Ok(());
    }
    let (target, score) = &matches[0];
    if distinct_roots(connection)?.contains(&ordered_pair(id, target)) {
        return Ok(());
    }
    if existing.is_some() {
        let latest: Option<(String, String)> = connection
            .query_row(
                "SELECT received_at,payload_json FROM telemetry_latest WHERE client_id=?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((received, data)) = latest {
            connection.execute("INSERT INTO telemetry_latest(client_id,received_at,payload_json) VALUES(?1,?2,?3) ON CONFLICT(client_id) DO UPDATE SET received_at=excluded.received_at,payload_json=excluded.payload_json WHERE excluded.received_at > telemetry_latest.received_at",params![target,received,data])?;
        }
        connection.execute(
            "UPDATE telemetry SET client_id=?1 WHERE client_id=?2",
            params![target, id],
        )?;
        connection.execute("UPDATE clients SET first_seen=MIN(first_seen,(SELECT first_seen FROM clients WHERE client_id=?2)),last_seen=MAX(last_seen,(SELECT last_seen FROM clients WHERE client_id=?2)) WHERE client_id=?1",params![target,id])?;
        connection.execute("DELETE FROM clients WHERE client_id=?1", params![id])?;
    }
    connection.execute(
        "INSERT INTO client_aliases(alias,client_id) VALUES(?1,?2)",
        params![id, target],
    )?;
    connection.execute(
        "INSERT INTO identity_associations(alias,client_id,score,created_at) VALUES(?1,?2,?3,?4)",
        params![id, target, score, now()],
    )?;
    Ok(())
}

#[derive(Serialize)]
pub struct ManualMerge {
    pub id: i64,
    pub source_id: String,
    pub target_id: String,
    pub source_name: Option<String>,
    pub target_name: Option<String>,
    pub created_at: String,
}

pub fn manual_merges(connection: &Connection) -> Result<Vec<ManualMerge>, ApiError> {
    let mut statement = connection.prepare("SELECT m.id,m.source_id,m.target_id,COALESCE(NULLIF(s.note,''),s.hostname),COALESCE(NULLIF(t.note,''),t.hostname),m.created_at FROM identity_manual_merges m JOIN clients s ON s.client_id=m.source_id JOIN clients t ON t.client_id=m.target_id WHERE m.undone_at IS NULL ORDER BY m.id DESC")?;
    let rows = statement.query_map([], |r| {
        Ok(ManualMerge {
            id: r.get(0)?,
            source_id: r.get(1)?,
            target_id: r.get(2)?,
            source_name: r.get(3)?,
            target_name: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Reversible manual association: source rows are retained and observations carry their origin.
pub fn merge_identity(
    connection: &mut Connection,
    source: &str,
    target: &str,
) -> Result<i64, ApiError> {
    if source == target {
        return Err(ApiError::bad_request("请选择两台不同的设备"));
    }
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if distinct_roots(&tx)?.contains(&ordered_pair(source, target)) {
        return Err(ApiError::bad_request(
            "这两台设备已判定为不同设备，请先撤销该判定",
        ));
    }
    for id in [source, target] {
        let active: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM clients WHERE client_id=?1 AND deleted_at IS NULL)",
            params![id],
            |r| r.get(0),
        )?;
        if !active {
            return Err(ApiError::not_found("设备"));
        }
        let occupied: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM client_aliases WHERE alias=?1) OR EXISTS(SELECT 1 FROM identity_manual_merges WHERE undone_at IS NULL AND (source_id=?1 OR target_id=?1))", params![id], |r| r.get(0))?;
        if occupied {
            return Err(ApiError::bad_request(
                "该设备已有身份关联；为保证可撤销，请先处理现有身份关联",
            ));
        }
    }
    tx.execute(
        "UPDATE snapshots SET client_id=?2 WHERE client_id=?1",
        params![source, target],
    )?;
    tx.execute(
        "UPDATE telemetry SET client_id=?2 WHERE client_id=?1",
        params![source, target],
    )?;
    tx.execute(
        "DELETE FROM telemetry_latest WHERE client_id=?1",
        params![source],
    )?;
    tx.execute(
        "UPDATE clients SET deleted_at=?2 WHERE client_id=?1",
        params![source, now()],
    )?;
    tx.execute(
        "INSERT INTO client_aliases(alias,client_id) VALUES(?1,?2)",
        params![source, target],
    )?;
    tx.execute(
        "INSERT INTO identity_manual_merges(source_id,target_id,created_at) VALUES(?1,?2,?3)",
        params![source, target, now()],
    )?;
    let merge_id = tx.last_insert_rowid();
    tx.execute("INSERT INTO identity_manual_members(merge_id,alias) SELECT ?1,alias FROM client_aliases WHERE client_id=?2 AND alias<>?2",params![merge_id,source])?;
    tx.execute(
        "UPDATE client_aliases SET client_id=?2 WHERE client_id=?1 AND alias<>?1",
        params![source, target],
    )?;
    refresh_identity_summary(&tx, target)?;
    crate::linkage::on_identity_merge(&tx, source, target)?;
    crate::linkage::reconcile(&tx)?;
    tx.commit()?;
    Ok(merge_id)
}

pub fn undo_identity_merge(connection: &mut Connection, id: i64) -> Result<(), ApiError> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (source,target): (String,String) = tx.query_row("SELECT source_id,target_id FROM identity_manual_merges WHERE id=?1 AND undone_at IS NULL", params![id], |r| Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or_else(|| ApiError::not_found("合并记录"))?;
    tx.execute(
        "UPDATE snapshots SET client_id=?1 WHERE client_id=?2 AND origin_client_id=?1",
        params![source, target],
    )?;
    tx.execute(
        "UPDATE telemetry SET client_id=?1 WHERE client_id=?2 AND origin_client_id=?1",
        params![source, target],
    )?;
    tx.execute("UPDATE client_aliases SET client_id=?1 WHERE client_id=?2 AND alias IN (SELECT alias FROM identity_manual_members WHERE merge_id=?3)",params![source,target,id])?;
    tx.execute(
        "DELETE FROM client_aliases WHERE alias=?1 AND client_id=?2",
        params![source, target],
    )?;
    tx.execute(
        "UPDATE clients SET deleted_at=NULL WHERE client_id=?1",
        params![source],
    )?;
    tx.execute(
        "UPDATE identity_manual_merges SET undone_at=?2 WHERE id=?1",
        params![id, now()],
    )?;
    refresh_identity_summary(&tx, &source)?;
    refresh_identity_summary(&tx, &target)?;
    crate::linkage::on_identity_undo(&tx, &source, &target)?;
    crate::linkage::reconcile(&tx)?;
    tx.commit()?;
    Ok(())
}

fn refresh_identity_summary(tx: &rusqlite::Transaction<'_>, id: &str) -> Result<(), ApiError> {
    tx.execute("UPDATE clients SET snapshot_count=(SELECT COUNT(*) FROM snapshots WHERE client_id=?1), last_seen=MAX(last_seen, COALESCE((SELECT MAX(received_at) FROM telemetry WHERE client_id=?1),last_seen), COALESCE((SELECT MAX(uploaded_at) FROM snapshots WHERE client_id=?1),last_seen)) WHERE client_id=?1",params![id])?;
    tx.execute(
        "DELETE FROM telemetry_latest WHERE client_id=?1",
        params![id],
    )?;
    tx.execute("INSERT INTO telemetry_latest(client_id,received_at,payload_json) SELECT client_id,received_at,payload_json FROM telemetry WHERE client_id=?1 ORDER BY id DESC LIMIT 1",params![id])?;
    let latest: Option<(String,String)> = tx.query_row("SELECT s.payload_json,c.last_seen FROM snapshots s JOIN clients c ON c.client_id=s.client_id WHERE s.client_id=?1 ORDER BY s.id DESC LIMIT 1",params![id],|r| Ok((r.get(0)?,r.get(1)?))).optional()?;
    if let Some((text, last_seen)) = latest
        && let Ok(mut payload) = serde_json::from_str::<UploadPayload>(&text)
    {
        payload.client_id = id.to_owned();
        update_client(tx, &payload, &last_seen)?;
    }
    let latest_telemetry: Option<String> = tx
        .query_row(
            "SELECT payload_json FROM telemetry_latest WHERE client_id=?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(text) = latest_telemetry
        && let Ok(payload) = serde_json::from_str::<TelemetryPayload>(&text)
    {
        save_addresses(tx, id, &payload.ip_addresses, &payload.mac_addresses)?;
    }
    Ok(())
}

fn manual_origin(connection: &Connection, raw: &str, canonical: &str) -> Result<String, ApiError> {
    let is_source: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM identity_manual_merges m WHERE m.target_id=?2 AND m.undone_at IS NULL AND (m.source_id=?1 OR EXISTS(SELECT 1 FROM identity_manual_members x WHERE x.merge_id=m.id AND x.alias=?1)))", params![raw, canonical], |r| r.get(0))?;
    if is_source {
        return connection.query_row("SELECT source_id FROM identity_manual_merges m WHERE target_id=?2 AND undone_at IS NULL AND (source_id=?1 OR EXISTS(SELECT 1 FROM identity_manual_members x WHERE x.merge_id=m.id AND x.alias=?1))",params![raw,canonical],|r| r.get(0)).map_err(ApiError::from);
    }
    Ok(canonical.to_owned())
}

fn resolve_client_id(connection: &Connection, client_id: &str) -> Result<String, ApiError> {
    connection
        .query_row(
            "SELECT client_id FROM client_aliases WHERE alias = ?1",
            params![client_id],
            |row| row.get(0),
        )
        .optional()
        .map(|found| found.unwrap_or_else(|| client_id.to_string()))
        .map_err(ApiError::from)
}

fn client_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ClientSummary> {
    let (telemetry_at, cpu_percent, memory_percent) = telemetry_summary(row, 9, 10)?;
    let client_kind: String = row.get(15)?;
    let snapshot_version: Option<String> = row.get(14)?;
    let telemetry_version = if client_kind == "probe" {
        let text: Option<String> = row.get(10)?;
        text.and_then(|text| serde_json::from_str::<TelemetryPayload>(&text).ok())
            .map(|payload| payload.agent_version)
            .filter(|version| !version.is_empty())
    } else {
        None
    };
    Ok(ClientSummary {
        client_id: row.get(0)?,
        hostname: row.get(1)?,
        manufacturer: row.get(2)?,
        model: row.get(3)?,
        os_name: row.get(4)?,
        app_version: telemetry_version.or(snapshot_version),
        client_kind,
        first_seen: row.get(5)?,
        last_seen: row.get(6)?,
        snapshot_count: row.get(7)?,
        part_change_versions: row.get(8)?,
        ip_addresses: address_list(row, 11)?,
        mac_addresses: address_list(row, 12)?,
        note: row.get(13)?,
        telemetry_at,
        cpu_percent,
        memory_percent,
        asset_code: row.get(16)?,
        user_name: row.get(17)?,
        asset_match_state: row.get(18)?,
        asset_synced_at: row.get(19)?,
        asset_matched_serial: row.get(20)?,
        asset_suggestion_code: row.get(21)?,
        asset_suggestion_user: row.get(22)?,
        asset_suggestion_serial: row.get(23)?,
        asset_suggestion_score: row.get(24)?,
    })
}

fn address_list(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<Vec<String>> {
    let text: String = row.get(column)?;
    Ok(serde_json::from_str(&text).unwrap_or_default())
}

fn telemetry_summary(
    row: &rusqlite::Row<'_>,
    at_column: usize,
    payload_column: usize,
) -> rusqlite::Result<(Option<String>, Option<f32>, Option<f32>)> {
    let at: Option<String> = row.get(at_column)?;
    let payload: Option<String> = row.get(payload_column)?;
    let Some((at, text)) = at.zip(payload) else {
        return Ok((None, None, None));
    };
    let payload: TelemetryPayload = decode_json(&text, payload_column)?;
    Ok((
        Some(at),
        Some(payload.cpu.usage_percent),
        Some(payload.memory.usage_percent),
    ))
}

pub fn client_details(connection: &Connection, client_id: &str) -> Result<ClientDetails, ApiError> {
    let client = find_client(connection, client_id)?.ok_or_else(|| ApiError::not_found("设备"))?;
    let snapshots = snapshots_for_client(connection, client_id)?;
    Ok(ClientDetails { client, snapshots })
}

/// 汇总设备全部快照里的字段变更，供硬件配置按字段展示变更记录。
pub fn client_changes(
    connection: &Connection,
    client_id: &str,
) -> Result<Vec<ChangeRecord>, ApiError> {
    if find_client(connection, client_id)?.is_none() {
        return Err(ApiError::not_found("设备"));
    }
    let mut statement = connection.prepare(
        "SELECT id, uploaded_at, changes_json FROM (
            SELECT id, uploaded_at, changes_json FROM snapshots
            WHERE client_id = ?1 ORDER BY id DESC LIMIT 200
         ) ORDER BY id ASC",
    )?;
    let rows = statement.query_map(params![client_id], |row| {
        let snapshot_id: i64 = row.get(0)?;
        let uploaded_at: String = row.get(1)?;
        let changes: Vec<Change> = decode_json(&row.get::<_, String>(2)?, 2)?;
        Ok(changes
            .into_iter()
            .map(move |change| ChangeRecord {
                snapshot_id,
                uploaded_at: uploaded_at.clone(),
                path: change.path,
                kind: change.kind,
                before: change.before,
                after: change.after,
            })
            .collect::<Vec<_>>())
    })?;
    let mut records = Vec::new();
    for row in rows {
        records.extend(row?);
    }
    Ok(records)
}

pub fn snapshot_details(connection: &Connection, id: i64) -> Result<SnapshotDetails, ApiError> {
    let stored = find_payload(connection, id)?.ok_or_else(|| ApiError::not_found("快照"))?;
    Ok(SnapshotDetails {
        snapshot: stored.summary,
        payload: stored.payload,
        changes: stored.changes,
    })
}

pub fn compare(connection: &Connection, from: i64, to: i64) -> Result<Comparison, ApiError> {
    if from == to {
        return Err(ApiError::bad_request("比较的两个快照不能相同"));
    }
    let before = find_payload(connection, from)?.ok_or_else(|| ApiError::not_found("起始快照"))?;
    let after = find_payload(connection, to)?.ok_or_else(|| ApiError::not_found("目标快照"))?;
    if before.summary.client_id != after.summary.client_id {
        return Err(ApiError::bad_request("两个快照必须属于同一设备"));
    }
    Ok(Comparison {
        from,
        to,
        changes: diff_serials(&before.payload, &after.payload),
    })
}

pub fn ingest_telemetry(
    connection: &mut Connection,
    payload: TelemetryPayload,
) -> Result<TelemetryResponse, ApiError> {
    validate_telemetry(&payload)?;
    let mut payload = payload;
    let backfill = std::mem::take(&mut payload.backfill);
    let raw_id = payload.client_id.clone();
    payload.client_id = resolve_client_id(connection, &payload.client_id)?;
    crate::linkage::reject_deleted_client(connection, &payload.client_id)?;
    let origin = manual_origin(connection, &raw_id, &payload.client_id)?;
    let now = now();
    let payload_json = serde_json::to_string(&payload).map_err(ApiError::internal)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute(
        "INSERT INTO clients (client_id, first_seen, last_seen, snapshot_count)
         VALUES (?1, ?2, ?2, 0)
         ON CONFLICT(client_id) DO UPDATE SET last_seen = excluded.last_seen",
        params![payload.client_id, now],
    )?;
    transaction.execute(
        "INSERT INTO telemetry (client_id, agent_version, collected_at, received_at, payload_json, origin_client_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            payload.client_id,
            payload.agent_version,
            payload.collected_at,
            now,
            payload_json,
            origin
        ],
    )?;
    for sample in &backfill {
        let collected_at = chrono::DateTime::parse_from_rfc3339(&sample.collected_at)
            .map_err(|_| ApiError::bad_request("补传时间无效"))?
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        transaction.execute("INSERT OR IGNORE INTO telemetry_backfill(origin_client_id,collected_at,cpu_percent,memory_percent) VALUES(?1,?2,?3,?4)", params![origin,collected_at,sample.cpu_percent,sample.memory_percent])?;
    }
    transaction.execute("DELETE FROM telemetry_backfill WHERE origin_client_id=?1 AND collected_at NOT IN (SELECT collected_at FROM telemetry_backfill WHERE origin_client_id=?1 ORDER BY collected_at DESC LIMIT ?2)", params![origin,TELEMETRY_HISTORY_LIMIT])?;
    transaction.execute(
        "INSERT INTO telemetry_latest (client_id, received_at, payload_json)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(client_id) DO UPDATE SET
            received_at = excluded.received_at,
            payload_json = excluded.payload_json",
        params![payload.client_id, now, payload_json],
    )?;
    // Use the unmerged source identity; empty network data means unknown, not zero traffic.
    // A rate is integrated only over the actual interval between reports, capped at two
    // sampling intervals to avoid inventing traffic during a network outage.
    let previous_time: Option<String> = transaction.query_row(
        "SELECT observed_at FROM network_statistics_samples WHERE origin_client_id=?1 ORDER BY observed_at DESC,id DESC LIMIT 1",
        params![origin], |row| row.get(0),
    ).optional()?;
    let elapsed = previous_time
        .as_deref()
        .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
        .and_then(|then| {
            chrono::DateTime::parse_from_rfc3339(&now)
                .ok()
                .map(|current| (current - then).num_seconds())
        })
        .filter(|seconds| {
            *seconds > 0
                && *seconds
                    <= i64::from(payload.sampling_interval_seconds.unwrap_or(30)).saturating_mul(2)
        });
    let traffic = elapsed
        .filter(|_| !payload.network.is_empty())
        .map(|seconds| {
            let sum = |recv: bool| -> i64 {
                payload
                    .network
                    .iter()
                    .fold(0u64, |total, item| {
                        total.saturating_add(if recv {
                            item.receive_bytes_per_second
                        } else {
                            item.send_bytes_per_second
                        })
                    })
                    .saturating_mul(seconds as u64)
                    .min(i64::MAX as u64) as i64
            };
            (sum(true), sum(false))
        });
    transaction.execute("INSERT INTO network_statistics_samples(origin_client_id,observed_at,received_bytes,sent_bytes) VALUES(?1,?2,?3,?4)", params![origin,now,traffic.map(|v|v.0),traffic.map(|v|v.1)])?;
    if let Some(wifi) = &payload.wifi {
        transaction.execute(
            "INSERT INTO wifi_statistics_samples(origin_client_id,observed_at,ssid,signal_percent,channel,frequency_mhz,receive_mbps,transmit_mbps) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![origin,now,wifi.ssid,wifi.signal_percent,wifi.channel,wifi.frequency_mhz,wifi.receive_mbps,wifi.transmit_mbps],
        )?;
    }
    for observation in &payload.connectivity {
        let observed_at = chrono::DateTime::parse_from_rfc3339(&observation.observed_at)
            .map_err(|_| ApiError::bad_request("连通性检测时间无效"))?
            .with_timezone(&Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        transaction.execute("INSERT OR IGNORE INTO agnet_connectivity(origin_client_id,observed_at,target,address,success,latency_ms) VALUES(?1,?2,?3,?4,?5,?6)",
            params![origin, observed_at, observation.target, observation.address, observation.success, observation.latency_ms])?;
    }
    // IP 会被 DHCP 回收后分给别的机器，这里只保留每台设备最新一次采样里的地址
    save_addresses(
        &transaction,
        &payload.client_id,
        &payload.ip_addresses,
        &payload.mac_addresses,
    )?;
    crate::linkage::record_telemetry_observations(
        &transaction,
        &payload.client_id,
        &payload,
        &now,
    )?;
    transaction.execute(
        "DELETE FROM telemetry WHERE client_id = ?1 AND origin_client_id = ?3 AND id NOT IN (
            SELECT id FROM telemetry WHERE client_id = ?1 AND origin_client_id = ?3 ORDER BY id DESC LIMIT ?2
         )",
        params![payload.client_id, TELEMETRY_HISTORY_LIMIT, origin],
    )?;
    transaction.commit()?;
    Ok(TelemetryResponse {
        accepted: true,
        received_at: now,
        backfill_accepted: true,
    })
}

/// A bounded stream of long-term samples for the canonical device and its merged origins.
/// Missing traffic is retained as NULL so callers cannot mistake unknown data for zero.
#[derive(Debug, Serialize)]
pub struct NetworkStatisticSample {
    pub observed_at: String,
    pub origin_client_id: String,
    pub received_bytes: Option<i64>,
    pub sent_bytes: Option<i64>,
}

pub fn network_statistic_samples(
    connection: &Connection,
    client_id: &str,
    since: &str,
) -> Result<Vec<NetworkStatisticSample>, ApiError> {
    if find_client(connection, client_id)?.is_none() {
        return Err(ApiError::not_found("设备"));
    }
    chrono::DateTime::parse_from_rfc3339(since)
        .map_err(|_| ApiError::bad_request("起始时间无效"))?;
    let mut stmt = connection.prepare(
        "SELECT s.observed_at,s.origin_client_id,s.received_bytes,s.sent_bytes
         FROM network_statistics_samples s LEFT JOIN client_aliases a ON a.alias=s.origin_client_id
         WHERE COALESCE(a.client_id,s.origin_client_id)=?1 AND s.observed_at>=?2
         ORDER BY s.observed_at ASC,s.id ASC LIMIT 500001",
    )?;
    let result = stmt
        .query_map(params![client_id, since], |r| {
            Ok(NetworkStatisticSample {
                observed_at: r.get(0)?,
                origin_client_id: r.get(1)?,
                received_bytes: r.get(2)?,
                sent_bytes: r.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if result.len() > 500000 {
        return Err(ApiError::bad_request("统计数据过多，请缩短时间范围"));
    }
    Ok(result)
}

#[derive(Serialize)]
pub struct PingObservation {
    pub observed_at: String,
    pub target: String,
    pub address: String,
    pub success: bool,
    pub latency_ms: Option<f64>,
}
#[derive(Serialize)]
pub struct WifiStatisticSample {
    pub observed_at: String,
    pub ssid: Option<String>,
    pub signal_percent: Option<u32>,
    pub channel: Option<u32>,
    pub frequency_mhz: Option<u32>,
    pub receive_mbps: Option<f64>,
    pub transmit_mbps: Option<f64>,
}
#[derive(Serialize)]
pub struct NetworkStatistics {
    pub total_ticks: i64,
    pub online_ticks: i64,
    pub samples: Vec<NetworkStatisticSample>,
    pub ticks: Vec<String>,
    pub pings: Vec<PingObservation>,
    pub wifi: Vec<WifiStatisticSample>,
    pub started_at: Option<String>,
}
pub fn network_statistics(
    connection: &Connection,
    id: &str,
    since: &str,
) -> Result<NetworkStatistics, ApiError> {
    let samples = network_statistic_samples(connection, id, since)?;
    let started_at:Option<String>=connection.query_row("SELECT MIN(observed_at) FROM network_statistics_samples s LEFT JOIN client_aliases a ON a.alias=s.origin_client_id WHERE COALESCE(a.client_id,s.origin_client_id)=?1",params![id],|r|r.get(0))?;
    let ticks=connection.prepare("SELECT observed_at FROM statistics_monitor_ticks WHERE observed_at>=?1 ORDER BY observed_at")?.query_map(params![since],|r|r.get(0))?.collect::<Result<Vec<_>,_>>()?;
    let pings=connection.prepare("SELECT p.observed_at,p.target,p.address,p.success,p.latency_ms FROM agnet_connectivity p LEFT JOIN client_aliases a ON a.alias=p.origin_client_id WHERE COALESCE(a.client_id,p.origin_client_id)=?1 AND p.observed_at>=?2 ORDER BY p.observed_at")?.query_map(params![id,since],|r|Ok(PingObservation{observed_at:r.get(0)?,target:r.get(1)?,address:r.get(2)?,success:r.get(3)?,latency_ms:r.get(4)?}))?.collect::<Result<Vec<_>,_>>()?;
    let wifi=connection.prepare("SELECT w.observed_at,w.ssid,w.signal_percent,w.channel,w.frequency_mhz,w.receive_mbps,w.transmit_mbps FROM wifi_statistics_samples w LEFT JOIN client_aliases a ON a.alias=w.origin_client_id WHERE COALESCE(a.client_id,w.origin_client_id)=?1 AND w.observed_at>=?2 ORDER BY w.observed_at LIMIT 500001")?.query_map(params![id,since],|r|Ok(WifiStatisticSample{observed_at:r.get(0)?,ssid:r.get(1)?,signal_percent:r.get(2)?,channel:r.get(3)?,frequency_mhz:r.get(4)?,receive_mbps:r.get(5)?,transmit_mbps:r.get(6)?}))?.collect::<Result<Vec<_>,_>>()?;
    let (total_ticks,online_ticks):(i64,i64)=connection.query_row(
        "SELECT COUNT(*), COALESCE(SUM(CASE WHEN EXISTS (
            SELECT 1 FROM network_statistics_samples s
            WHERE s.origin_client_id IN (SELECT alias FROM client_aliases WHERE client_id=?1 UNION SELECT ?1)
              AND s.observed_at<=t.observed_at
              AND s.observed_at>=strftime('%Y-%m-%dT%H:%M:%fZ',julianday(t.observed_at)-120.0/86400.0)
         ) THEN 1 ELSE 0 END),0)
         FROM statistics_monitor_ticks t
         WHERE t.observed_at >= (SELECT MIN(s.observed_at) FROM network_statistics_samples s WHERE s.origin_client_id IN (SELECT alias FROM client_aliases WHERE client_id=?1 UNION SELECT ?1))",
         params![id],|r|Ok((r.get(0)?,r.get(1)?)))?;
    Ok(NetworkStatistics {
        total_ticks,
        online_ticks,
        samples,
        ticks,
        pings,
        wifi,
        started_at,
    })
}

pub fn telemetry_history(
    connection: &Connection,
    client_id: &str,
    limit: i64,
) -> Result<TelemetryHistory, ApiError> {
    // The agent retains up to 2,000 recent samples per source. Keep the API cap aligned so
    // the console's six-hour and retained-history ranges are not silently truncated to 500.
    let limit = limit.clamp(1, TELEMETRY_HISTORY_LIMIT);
    let mut statement = connection.prepare(
        "SELECT received_at, payload_json FROM telemetry
         WHERE client_id = ?1 ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = statement.query_map(params![client_id, limit], |row| {
        Ok(StoredTelemetry {
            received_at: row.get(0)?,
            payload: decode_json(&row.get::<_, String>(1)?, 1)?,
        })
    })?;
    let mut samples = rows
        .collect::<Result<Vec<_>, _>>()
        .map_err(ApiError::from)?;
    let latest = samples.first().cloned();
    samples.reverse();
    let mut stmt = connection.prepare("SELECT b.collected_at,b.cpu_percent,b.memory_percent FROM telemetry_backfill b LEFT JOIN client_aliases a ON a.alias=b.origin_client_id WHERE COALESCE(a.client_id,b.origin_client_id)=?1 ORDER BY b.collected_at DESC LIMIT ?2")?;
    let mut backfill = stmt
        .query_map(params![client_id, limit], |row| {
            Ok(furnace_protocol::TelemetrySummary {
                collected_at: row.get(0)?,
                cpu_percent: row.get(1)?,
                memory_percent: row.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    backfill.reverse();
    Ok(TelemetryHistory {
        latest,
        samples,
        backfill,
    })
}

pub fn validate_telemetry(payload: &TelemetryPayload) -> Result<(), ApiError> {
    if payload.schema_version != TELEMETRY_SCHEMA_VERSION {
        return Err(ApiError::bad_request(format!(
            "不支持的遥测 schema_version：{}（当前支持 {}）",
            payload.schema_version, TELEMETRY_SCHEMA_VERSION
        )));
    }
    validate_client_id(&payload.client_id)?;
    if payload.backfill.len() > 720
        || payload.backfill.iter().any(|sample| {
            !sample.cpu_percent.is_finite()
                || !(0.0..=100.0).contains(&sample.cpu_percent)
                || !sample.memory_percent.is_finite()
                || !(0.0..=100.0).contains(&sample.memory_percent)
                || !chrono::DateTime::parse_from_rfc3339(&sample.collected_at).is_ok_and(|time| {
                    time <= Utc::now() + chrono::Duration::minutes(5)
                        && time >= Utc::now() - chrono::Duration::hours(48)
                })
        })
    {
        return Err(ApiError::bad_request("遥测补传数据无效"));
    }
    if payload.connectivity.len() > 720
        || payload.connectivity.iter().any(|entry| {
            !matches!(entry.target.as_str(), "server" | "gateway" | "internet")
                || entry.address.is_empty()
                || entry.address.len() > 253
                || entry.address.chars().any(char::is_control)
                || entry.latency_ms.is_some_and(|value| {
                    !value.is_finite() || !(0.0..=60000.0).contains(&value) || !entry.success
                })
                || !chrono::DateTime::parse_from_rfc3339(&entry.observed_at)
                    .is_ok_and(|time| time <= Utc::now() + chrono::Duration::minutes(5))
        })
    {
        return Err(ApiError::bad_request("连通性检测数据无效"));
    }
    let version_length = payload.agent_version.chars().count();
    if !(1..=64).contains(&version_length) || payload.agent_version.chars().any(char::is_control) {
        return Err(ApiError::bad_request("agent_version 无效"));
    }
    let collected_at = chrono::DateTime::parse_from_rfc3339(&payload.collected_at)
        .map_err(|_| ApiError::bad_request("collected_at 必须是 RFC 3339 时间"))?;
    if collected_at > Utc::now() + chrono::Duration::minutes(5) {
        return Err(ApiError::bad_request("collected_at 超出允许的未来时间"));
    }
    let percentages = [payload.cpu.usage_percent, payload.memory.usage_percent]
        .into_iter()
        .chain(payload.disks.iter().map(|disk| disk.usage_percent));
    if percentages
        .into_iter()
        .any(|value| !value.is_finite() || !(0.0..=100.0).contains(&value))
    {
        return Err(ApiError::bad_request("使用率必须在 0–100 之间"));
    }
    if payload.wifi.as_ref().is_some_and(|wifi| {
        wifi.signal_percent.is_some_and(|value| value > 100)
            || wifi
                .receive_mbps
                .is_some_and(|value| !value.is_finite() || !(0.0..=100_000.0).contains(&value))
            || wifi
                .transmit_mbps
                .is_some_and(|value| !value.is_finite() || !(0.0..=100_000.0).contains(&value))
    }) {
        return Err(ApiError::bad_request("Wi-Fi 信号或链路速率超出有效范围"));
    }
    if payload.network.len() > 256 || payload.disks.len() > 64 {
        return Err(ApiError::bad_request("磁盘或网卡数量异常"));
    }
    if payload.gpus.len() > 16 {
        return Err(ApiError::bad_request("显卡数量异常"));
    }
    if payload
        .gpus
        .iter()
        .any(|gpu| gpu.name.chars().count() > 256)
    {
        return Err(ApiError::bad_request("显卡名称过长"));
    }
    let gpu_usage = payload.gpus.iter().filter_map(|gpu| gpu.usage_percent);
    if gpu_usage
        .into_iter()
        .any(|value| !value.is_finite() || !(0.0..=100.0).contains(&value))
    {
        return Err(ApiError::bad_request("显卡使用率必须在 0–100 之间"));
    }
    if let Some(interval) = payload.sampling_interval_seconds
        && !(1..=86_400).contains(&interval)
    {
        return Err(ApiError::bad_request("采样间隔超出允许范围"));
    }
    if let Some(battery) = &payload.battery {
        for power in [battery.charge_power_w, battery.discharge_power_w]
            .into_iter()
            .flatten()
        {
            if !power.is_finite() || !(0.0..=10_000.0).contains(&power) {
                return Err(ApiError::bad_request("电池功率超出允许范围"));
            }
        }
        if let Some(percent) = battery.charge_percent
            && (!percent.is_finite() || !(0.0..=100.0).contains(&percent))
        {
            return Err(ApiError::bad_request("电池电量必须在 0–100 之间"));
        }
    }
    if payload
        .network
        .iter()
        .any(|network| network.name.chars().count() > 256)
    {
        return Err(ApiError::bad_request("网卡名称过长"));
    }
    if payload.network.iter().any(|network| {
        network.ip_addresses.len() > 128
            || network
                .ip_addresses
                .iter()
                .any(|value| value.len() > 64 || value.chars().any(char::is_control))
            || network
                .mac_address
                .as_ref()
                .is_some_and(|value| value.len() > 32 || value.chars().any(char::is_control))
            || network.interface_index_value == Some(0)
            || network.link_speed_bps_value == Some(0)
    }) {
        return Err(ApiError::bad_request("网卡明细数据无效"));
    }
    Ok(())
}

fn validate_client_id(client_id: &str) -> Result<(), ApiError> {
    let length = client_id.chars().count();
    if !(1..=128).contains(&length) {
        return Err(ApiError::bad_request(
            "client_id 不能为空且长度不能超过 128 个字符",
        ));
    }
    if client_id
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(ApiError::bad_request("client_id 不能包含空白或控制字符"));
    }
    Ok(())
}

/// 设置 Web 端备注名：只写 clients.note，绝不改动客户端上报的 hostname。
/// 传空串表示清除备注。备注仅在服务端维护，上传/遥测路径不会覆盖它。
pub fn set_note(connection: &mut Connection, client_id: &str, note: &str) -> Result<(), ApiError> {
    let trimmed = note.trim();
    if trimmed.chars().count() > 64 {
        return Err(ApiError::bad_request("备注不能超过 64 个字符"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(ApiError::bad_request("备注不能包含控制字符"));
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let updated = transaction.execute(
        "UPDATE clients SET note = ?2 WHERE client_id = ?1 AND deleted_at IS NULL",
        params![client_id, trimmed],
    )?;
    if updated == 0 {
        return Err(ApiError::not_found("设备"));
    }
    transaction.commit()?;
    Ok(())
}

/// Manually maintained asset values win over the read-only asset-system cache.
/// Empty values clear the local override and reveal the next successful match.
pub fn set_asset_overrides(
    connection: &mut Connection,
    client_id: &str,
    asset_code: &str,
    user_name: &str,
) -> Result<(), ApiError> {
    let asset_code = asset_code.trim();
    let user_name = user_name.trim();
    if asset_code.chars().count() > 128 || user_name.chars().count() > 128 {
        return Err(ApiError::bad_request("资产编码和使用人不能超过 128 个字符"));
    }
    if asset_code.chars().any(char::is_control) || user_name.chars().any(char::is_control) {
        return Err(ApiError::bad_request("资产信息不能包含控制字符"));
    }
    let updated = connection.execute(
        "UPDATE clients SET asset_code_override=?2,user_name_override=?3 WHERE client_id=?1 AND deleted_at IS NULL",
        params![client_id, asset_code, user_name],
    )?;
    if updated == 0 {
        return Err(ApiError::not_found("设备"));
    }
    Ok(())
}

/// 删除设备：连同快照、遥测一起立即清除，客户端是绿色版，无需远程卸载。
pub fn delete_client(connection: &mut Connection, client_id: &str) -> Result<(), ApiError> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let linked: bool = transaction.query_row("SELECT EXISTS(SELECT 1 FROM identity_manual_merges WHERE undone_at IS NULL AND (source_id=?1 OR target_id=?1))",params![client_id],|r| r.get(0))?;
    if linked {
        return Err(ApiError::bad_request("请先撤销设备合并，再删除设备"));
    }
    crate::linkage::on_client_deleted(&transaction, client_id)?;
    let removed = transaction.execute(
        "DELETE FROM clients WHERE client_id = ?1",
        params![client_id],
    )?;
    if removed == 0 {
        return Err(ApiError::not_found("设备"));
    }
    transaction.commit()?;
    Ok(())
}

fn latest_hash(
    transaction: &rusqlite::Transaction<'_>,
    client_id: &str,
    origin: &str,
) -> Result<Option<String>, ApiError> {
    transaction
        .query_row(
            "SELECT payload_hash FROM snapshots WHERE client_id = ?1 AND origin_client_id = ?2 ORDER BY id DESC LIMIT 1",
            params![client_id, origin],
            |row| row.get(0),
        )
        .optional()
        .map_err(ApiError::from)
}

fn latest_snapshot_id(
    transaction: &rusqlite::Transaction<'_>,
    client_id: &str,
    origin: &str,
) -> Result<i64, ApiError> {
    transaction
        .query_row(
            "SELECT id FROM snapshots WHERE client_id = ?1 AND origin_client_id = ?2 ORDER BY id DESC LIMIT 1",
            params![client_id, origin],
            |row| row.get(0),
        )
        .map_err(ApiError::from)
}

fn latest_payload(
    transaction: &rusqlite::Transaction<'_>,
    client_id: &str,
    origin: &str,
) -> Result<Option<UploadPayload>, ApiError> {
    let text = transaction
        .query_row(
            "SELECT payload_json FROM snapshots WHERE client_id = ?1 AND origin_client_id = ?2 ORDER BY id DESC LIMIT 1",
            params![client_id, origin],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    text.map(|text| serde_json::from_str(&text).map_err(ApiError::internal))
        .transpose()
}

fn find_client(
    connection: &Connection,
    client_id: &str,
) -> Result<Option<ClientSummary>, ApiError> {
    connection
        .query_row(
            "SELECT c.client_id, c.hostname, c.manufacturer, c.model, c.os_name,
                    c.first_seen, c.last_seen, c.snapshot_count,
                    (SELECT COUNT(*) FROM snapshots s
                     WHERE s.client_id = c.client_id AND s.changes_json NOT IN ('[]', ''))
                        AS part_change_versions,
                    t.received_at, t.payload_json,
                    c.ip_addresses, c.mac_addresses, c.note,
                    (SELECT app_version FROM snapshots s WHERE s.client_id = c.client_id ORDER BY id DESC LIMIT 1),
                    c.client_kind,
                    COALESCE(NULLIF(c.asset_code_override,''),a.asset_code),
                    COALESCE(NULLIF(c.user_name_override,''),a.user_name),
                    a.match_state, a.synced_at, a.matched_serial,
                    a.suggested_asset_code, a.suggested_user_name, a.suggested_serial, a.suggested_score
             FROM clients c
             LEFT JOIN telemetry_latest t ON t.client_id = c.client_id
             LEFT JOIN client_assets a ON a.client_id = c.client_id
             WHERE c.client_id = ?1 AND c.deleted_at IS NULL",
            params![client_id],
            client_from_row,
        )
        .optional()
        .map_err(ApiError::from)
}

fn snapshots_for_client(
    connection: &Connection,
    client_id: &str,
) -> Result<Vec<SnapshotSummary>, ApiError> {
    let mut statement = connection.prepare(
        "SELECT id, client_id, app_version, uploaded_at, changes_json
         FROM snapshots WHERE client_id = ?1 ORDER BY id DESC",
    )?;
    let rows = statement.query_map(params![client_id], |row| {
        let changes_json: String = row.get(4)?;
        let changes: Vec<Change> = decode_json(&changes_json, 4)?;
        Ok(SnapshotSummary {
            id: row.get(0)?,
            client_id: row.get(1)?,
            app_version: row.get(2)?,
            uploaded_at: row.get(3)?,
            change_count: changes.len(),
            duplicate: false,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(ApiError::from)
}

fn find_summary(
    transaction: &rusqlite::Transaction<'_>,
    id: i64,
) -> Result<Option<SnapshotSummary>, ApiError> {
    transaction
        .query_row(
            "SELECT id, client_id, app_version, uploaded_at, changes_json
             FROM snapshots WHERE id = ?1",
            params![id],
            |row| {
                let changes: Vec<Change> = decode_json(&row.get::<_, String>(4)?, 4)?;
                Ok(SnapshotSummary {
                    id: row.get(0)?,
                    client_id: row.get(1)?,
                    app_version: row.get(2)?,
                    uploaded_at: row.get(3)?,
                    change_count: changes.len(),
                    duplicate: false,
                })
            },
        )
        .optional()
        .map_err(ApiError::from)
}

fn find_payload(connection: &Connection, id: i64) -> Result<Option<StoredPayload>, ApiError> {
    connection
        .query_row(
            "SELECT id, client_id, app_version, uploaded_at, payload_json, changes_json
             FROM snapshots WHERE id = ?1",
            params![id],
            |row| {
                let payload: UploadPayload = decode_json(&row.get::<_, String>(4)?, 4)?;
                let changes: Vec<Change> = decode_json(&row.get::<_, String>(5)?, 5)?;
                Ok(StoredPayload {
                    summary: SnapshotSummary {
                        id: row.get(0)?,
                        client_id: row.get(1)?,
                        app_version: row.get(2)?,
                        uploaded_at: row.get(3)?,
                        change_count: changes.len(),
                        duplicate: false,
                    },
                    payload,
                    changes,
                })
            },
        )
        .optional()
        .map_err(ApiError::from)
}

fn decode_json<T: DeserializeOwned>(text: &str, column: usize) -> rusqlite::Result<T> {
    serde_json::from_str(text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

/// 序列号指纹：只有零部件序列号变化才算新版本。
fn serials_hash(payload: &UploadPayload) -> String {
    let value = serials_fingerprint(payload);
    let canonical = serde_json::to_vec(&value).expect("JSON 值必须可序列化");
    let digest: [u8; 32] = Sha256::digest(canonical).into();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use furnace_protocol::ChangeKind;
    use hwinfo::{Computer, DeviceSerial, HardwareInfo, NetAdapter, Os, SerialInfo};

    fn payload(client_id: &str, hostname: &str, serial: &str) -> UploadPayload {
        UploadPayload {
            schema_version: SCHEMA_VERSION,
            client_id: client_id.into(),
            app_version: "0.1.1".into(),
            client_kind: furnace_protocol::ClientKind::Desktop,
            hardware: HardwareInfo {
                computer: Some(Computer {
                    manufacturer: Some("Test Manufacturer".into()),
                    model: Some("Test Model".into()),
                }),
                os: Some(Os {
                    name: Some("Windows 11 Pro".into()),
                    hostname: Some(hostname.into()),
                    ..Default::default()
                }),
                collected_at: "2026-11-30 10:00:00".into(),
                elapsed_ms: 100,
                ..Default::default()
            },
            serials: SerialInfo {
                motherboard: Some(DeviceSerial {
                    name: Some("Board".into()),
                    serial: Some(serial.into()),
                }),
                collected_at: "2026-11-30 10:00:00".into(),
                elapsed_ms: 50,
                ..Default::default()
            },
        }
    }

    fn test_database() -> (tempfile::TempDir, Connection) {
        let directory = tempfile::tempdir().unwrap();
        let connection = open(&directory.path().join("test.db")).unwrap();
        (directory, connection)
    }

    #[test]
    fn agnet_connectivity_is_stored_once_and_old_ping_is_not_mixed_in() {
        let (_directory, mut db) = test_database();
        let observed_at = chrono::Utc::now().to_rfc3339();
        let payload = TelemetryPayload {
            schema_version: TELEMETRY_SCHEMA_VERSION,
            client_id: "ping-device".into(),
            agent_version: "1.0.18".into(),
            collected_at: observed_at.clone(),
            connectivity: vec![furnace_protocol::ConnectivityObservation {
                target: "gateway".into(),
                address: "192.168.1.1".into(),
                observed_at,
                success: false,
                latency_ms: None,
                attempts: 1,
                successful_attempts: 0,
                method: "icmp".into(),
            }],
            ..Default::default()
        };
        ingest_telemetry(&mut db, payload.clone()).unwrap();
        ingest_telemetry(&mut db, payload).unwrap();
        db.execute("INSERT INTO statistics_ping(client_id,observed_at,address,success) VALUES('ping-device',?1,'192.168.1.10',1)", params![now()]).unwrap();
        let stats = network_statistics(&db, "ping-device", "2000-01-01T00:00:00.000Z").unwrap();
        assert_eq!(stats.pings.len(), 1);
        assert_eq!(stats.pings[0].target, "gateway");
        assert!(!stats.pings[0].success);
    }

    #[test]
    fn telemetry_backfill_is_idempotent_and_does_not_replace_live_reading() {
        let (_directory, mut db) = test_database();
        let now = Utc::now();
        let payload = TelemetryPayload {
            schema_version: TELEMETRY_SCHEMA_VERSION,
            client_id: "backfill-device".into(),
            agent_version: "2.0.5".into(),
            collected_at: now.to_rfc3339(),
            cpu: furnace_protocol::CpuTelemetry {
                usage_percent: 30.0,
                logical_cores: 4,
            },
            memory: furnace_protocol::MemoryTelemetry {
                usage_percent: 40.0,
                ..Default::default()
            },
            backfill: vec![furnace_protocol::TelemetrySummary {
                collected_at: (now - chrono::Duration::minutes(5)).to_rfc3339(),
                cpu_percent: 80.0,
                memory_percent: 70.0,
            }],
            ..Default::default()
        };
        assert!(
            ingest_telemetry(&mut db, payload.clone())
                .unwrap()
                .backfill_accepted
        );
        ingest_telemetry(&mut db, payload).unwrap();
        let history = telemetry_history(&db, "backfill-device", 10).unwrap();
        assert_eq!(history.backfill.len(), 1);
        assert_eq!(history.backfill[0].cpu_percent, 80.0);
        assert_eq!(history.latest.unwrap().payload.cpu.usage_percent, 30.0);
    }

    #[test]
    fn statistics_keep_unknown_traffic_separate_from_zero() {
        let (_directory, mut db) = test_database();
        let payload = TelemetryPayload {
            schema_version: TELEMETRY_SCHEMA_VERSION,
            client_id: "statistics-device".into(),
            agent_version: "1.0.12".into(),
            collected_at: chrono::Utc::now().to_rfc3339(),
            ..Default::default()
        };
        ingest_telemetry(&mut db, payload).unwrap();
        let (source, received, sent): (String, Option<i64>, Option<i64>) = db
            .query_row(
                "SELECT origin_client_id,received_bytes,sent_bytes FROM network_statistics_samples",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(source, "statistics-device");
        assert_eq!((received, sent), (None, None));
    }

    #[test]
    fn uptime_counts_only_observed_server_ticks_after_first_sample() {
        let (_directory, mut db) = test_database();
        upload(&mut db, payload("uptime-device", "host", "board-one")).unwrap();
        db.execute("INSERT INTO network_statistics_samples(origin_client_id,observed_at) VALUES('uptime-device','2026-01-01T00:01:00.000Z')",[]).unwrap();
        for tick in [
            "2026-01-01T00:00:00.000Z",
            "2026-01-01T00:01:30.000Z",
            "2026-01-01T00:04:00.000Z",
        ] {
            db.execute(
                "INSERT INTO statistics_monitor_ticks(observed_at) VALUES(?1)",
                params![tick],
            )
            .unwrap();
        }
        let stats = network_statistics(&db, "uptime-device", "2026-01-01T00:00:00.000Z").unwrap();
        assert_eq!((stats.total_ticks, stats.online_ticks), (2, 1));
        assert_eq!(
            stats.started_at.as_deref(),
            Some("2026-01-01T00:01:00.000Z")
        );
    }

    #[test]
    fn statistics_follow_identity_merge_and_undo() {
        let (_directory, mut db) = test_database();
        let first = payload("statistics-a", "first", "BOARD-FIRST-123");
        let second = payload("statistics-b", "second", "BOARD-SECOND-456");
        upload(&mut db, first).unwrap();
        upload(&mut db, second).unwrap();
        for id in ["statistics-a", "statistics-b"] {
            ingest_telemetry(
                &mut db,
                TelemetryPayload {
                    schema_version: TELEMETRY_SCHEMA_VERSION,
                    client_id: id.into(),
                    agent_version: "1.0.12".into(),
                    collected_at: chrono::Utc::now().to_rfc3339(),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        let since = "2020-01-01T00:00:00.000Z";
        assert_eq!(
            network_statistic_samples(&db, "statistics-a", since)
                .unwrap()
                .len(),
            1
        );
        let merge = merge_identity(&mut db, "statistics-b", "statistics-a").unwrap();
        assert_eq!(
            network_statistic_samples(&db, "statistics-a", since)
                .unwrap()
                .len(),
            2
        );
        undo_identity_merge(&mut db, merge).unwrap();
        assert_eq!(
            network_statistic_samples(&db, "statistics-a", since)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            network_statistic_samples(&db, "statistics-b", since)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn identity_requires_strong_evidence_and_preserves_history() {
        let (_directory, mut db) = test_database();
        let mut first = payload("old-id", "first-host", "BOARD-ABCD-9876");
        first.serials.computer = Some(DeviceSerial {
            name: None,
            serial: Some("SYSTEM-ABCD-1234".into()),
        });
        first.hardware.network.push(NetAdapter {
            name: Some("Ethernet".into()),
            mac_address: Some("00:1A:2B:3C:4D:5E".into()),
            ..Default::default()
        });
        upload(&mut db, first.clone()).unwrap();
        let mut second = first.clone();
        second.client_id = "new-id".into();
        second.client_kind = furnace_protocol::ClientKind::Probe;
        second.hardware.os.as_mut().unwrap().hostname = Some("new-host".into());
        let result = upload(&mut db, second.clone()).unwrap();
        assert!(!result.duplicate);
        assert!(result.changes.is_empty());
        let list = clients(&db).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].snapshot_count, 2);
        let alias: String = db
            .query_row(
                "SELECT client_id FROM client_aliases WHERE alias='new-id'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(alias, "old-id");
        let mut conflict = second;
        conflict.client_id = "conflict-id".into();
        conflict.serials.computer.as_mut().unwrap().serial = Some("SYSTEM-DIFFERENT-555".into());
        upload(&mut db, conflict).unwrap();
        assert_eq!(clients(&db).unwrap().len(), 2);
    }

    #[test]
    fn identity_links_telemetry_first_without_losing_samples() {
        let (_directory, mut db) = test_database();
        let mut first = payload("original-id", "original-host", "BOARD-ABCD-9876");
        first.serials.computer = Some(DeviceSerial {
            name: None,
            serial: Some("SYSTEM-ABCD-1234".into()),
        });
        first.hardware.network.push(NetAdapter {
            name: Some("Ethernet".into()),
            mac_address: Some("00:1A:2B:3C:4D:5E".into()),
            ..Default::default()
        });
        upload(&mut db, first.clone()).unwrap();
        let telemetry = TelemetryPayload {
            schema_version: TELEMETRY_SCHEMA_VERSION,
            client_id: "replacement-id".into(),
            agent_version: "1.0.4".into(),
            collected_at: chrono::Utc::now().to_rfc3339(),
            ..Default::default()
        };
        ingest_telemetry(&mut db, telemetry).unwrap();
        let mut replacement = first;
        replacement.client_id = "replacement-id".into();
        replacement.client_kind = furnace_protocol::ClientKind::Probe;
        upload(&mut db, replacement).unwrap();
        assert_eq!(clients(&db).unwrap().len(), 1);
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM telemetry WHERE client_id='original-id'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM snapshots WHERE client_id='original-id'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
        assert_eq!(
            resolve_client_id(&db, "replacement-id").unwrap(),
            "original-id"
        );
    }

    #[test]
    fn system_uuid_requires_mac_and_conflicts_block_association() {
        let (_directory, mut db) = test_database();
        let mut first = payload("uuid-first", "same-host", "not specified");
        first.serials.system_uuid = Some("ABCDEF12-3456-7890-ABCD-EF1234567890".into());
        first.hardware.network.push(NetAdapter {
            name: Some("Ethernet".into()),
            mac_address: Some("00:1A:2B:3C:4D:5E".into()),
            ..Default::default()
        });
        upload(&mut db, first.clone()).unwrap();
        let mut same = first.clone();
        same.client_id = "uuid-same".into();
        upload(&mut db, same).unwrap();
        assert_eq!(clients(&db).unwrap().len(), 1);
        let mut different = first;
        different.client_id = "uuid-conflict".into();
        different.serials.system_uuid = Some("12345678-1234-5678-ABCD-EF1234567890".into());
        upload(&mut db, different).unwrap();
        assert_eq!(clients(&db).unwrap().len(), 2);
    }

    #[test]
    fn candidate_review_reports_matches_and_conflicts_without_merging() {
        let (_directory, mut db) = test_database();
        let mut a = payload("candidate-a", "shared-host", "BOARD-FIRST-123");
        a.serials.computer = Some(DeviceSerial {
            name: None,
            serial: Some("SYSTEM-SHARED-123".into()),
        });
        upload(&mut db, a.clone()).unwrap();
        a.client_id = "candidate-b".into();
        a.serials.motherboard.as_mut().unwrap().serial = Some("BOARD-OTHER-456".into());
        upload(&mut db, a).unwrap();
        let (found, truncated) = identity_candidates(&db).unwrap();
        assert!(!truncated);
        assert_eq!(found.len(), 1);
        assert!(found[0].matched.contains(&"system_serial"));
        assert!(found[0].conflicts.contains(&"board_serial"));
        assert_eq!(clients(&db).unwrap().len(), 2);
    }

    #[test]
    fn distinct_decision_hides_candidate_blocks_merge_and_can_be_undone() {
        let (_directory, mut db) = test_database();
        let mut a = payload("distinct-a", "host", "BOARD-FIRST-123");
        a.serials.computer = Some(DeviceSerial {
            name: None,
            serial: Some("SYSTEM-SHARED-123".into()),
        });
        upload(&mut db, a.clone()).unwrap();
        a.client_id = "distinct-b".into();
        a.serials.motherboard.as_mut().unwrap().serial = Some("BOARD-SECOND-456".into());
        upload(&mut db, a).unwrap();
        assert_eq!(identity_candidates(&db).unwrap().0.len(), 1);
        mark_distinct(&mut db, "distinct-b", "distinct-a").unwrap();
        mark_distinct(&mut db, "distinct-a", "distinct-b").unwrap();
        assert_eq!(distinct_decisions(&db).unwrap().len(), 1);
        assert!(identity_candidates(&db).unwrap().0.is_empty());
        assert!(merge_identity(&mut db, "distinct-b", "distinct-a").is_err());
        let id = distinct_decisions(&db).unwrap()[0].id;
        undo_distinct(&db, id).unwrap();
        assert_eq!(identity_candidates(&db).unwrap().0.len(), 1);
        assert_eq!(clients(&db).unwrap().len(), 2);
    }

    #[test]
    fn manual_merge_and_undo_preserve_old_and_new_data_by_origin() {
        let (_directory, mut db) = test_database();
        let first = payload("manual-first", "first", "BOARD-FIRST-123");
        let second = payload("manual-second", "second", "BOARD-SECOND-456");
        upload(&mut db, first.clone()).unwrap();
        upload(&mut db, second.clone()).unwrap();
        let merge = merge_identity(&mut db, "manual-second", "manual-first").unwrap();
        assert_eq!(clients(&db).unwrap().len(), 1);
        assert_eq!(clients(&db).unwrap()[0].snapshot_count, 2);
        let mut next = second;
        next.serials.motherboard.as_mut().unwrap().serial = Some("BOARD-SECOND-NEW".into());
        upload(&mut db, next).unwrap();
        let telemetry = TelemetryPayload {
            schema_version: TELEMETRY_SCHEMA_VERSION,
            client_id: "manual-second".into(),
            agent_version: "1.0.4".into(),
            collected_at: chrono::Utc::now().to_rfc3339(),
            ..Default::default()
        };
        ingest_telemetry(&mut db, telemetry).unwrap();
        assert!(delete_client(&mut db, "manual-first").is_err());
        undo_identity_merge(&mut db, merge).unwrap();
        assert_eq!(clients(&db).unwrap().len(), 2);
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM snapshots WHERE client_id='manual-second'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM telemetry WHERE client_id='manual-second'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
        assert_eq!(
            resolve_client_id(&db, "manual-second").unwrap(),
            "manual-second"
        );
        assert!(undo_identity_merge(&mut db, merge).is_err());
    }

    #[test]
    fn manual_merge_restores_existing_automatic_aliases() {
        let (_directory, mut db) = test_database();
        let first = payload("root-a", "first", "BOARD-A-12345");
        let second = payload("root-b", "second", "BOARD-B-12345");
        upload(&mut db, first).unwrap();
        upload(&mut db, second.clone()).unwrap();
        db.execute(
            "INSERT INTO client_aliases(alias,client_id) VALUES('old-b','root-b')",
            [],
        )
        .unwrap();
        let merge = merge_identity(&mut db, "root-b", "root-a").unwrap();
        assert_eq!(resolve_client_id(&db, "old-b").unwrap(), "root-a");
        let mut followup = second;
        followup.client_id = "old-b".into();
        followup.serials.motherboard.as_mut().unwrap().serial = Some("BOARD-B-NEW-987".into());
        upload(&mut db, followup).unwrap();
        undo_identity_merge(&mut db, merge).unwrap();
        assert_eq!(resolve_client_id(&db, "old-b").unwrap(), "root-b");
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM snapshots WHERE client_id='root-b'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
        assert_eq!(
            clients(&db)
                .unwrap()
                .iter()
                .find(|c| c.client_id == "root-b")
                .unwrap()
                .hostname
                .as_deref(),
            Some("second")
        );
    }

    #[test]
    fn hostname_and_model_alone_never_merge_devices() {
        let (_directory, mut db) = test_database();
        upload(&mut db, payload("device-one", "same-host", "board-one")).unwrap();
        upload(&mut db, payload("device-two", "same-host", "board-two")).unwrap();
        assert_eq!(clients(&db).unwrap().len(), 2);
    }

    #[test]
    #[ignore = "手动只读评估已备份数据库，不修改设备记录"]
    fn audit_identity_candidates_from_backup() {
        let path =
            std::env::var_os("FURNACE_IDENTITY_AUDIT_DB").expect("FURNACE_IDENTITY_AUDIT_DB");
        let db =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let rows = db.prepare("SELECT c.client_id,c.hostname,s.payload_json FROM clients c JOIN snapshots s ON s.id=(SELECT id FROM snapshots WHERE client_id=c.client_id ORDER BY id DESC LIMIT 1) WHERE c.deleted_at IS NULL").unwrap()
            .query_map([], |row| Ok((row.get::<_,String>(0)?,row.get::<_,Option<String>>(1)?,row.get::<_,String>(2)?))).unwrap()
            .filter_map(Result::ok).filter_map(|(id,name,text)| serde_json::from_str::<UploadPayload>(&text).ok().map(|p|(id,name,p))).collect::<Vec<_>>();
        let mut candidates = 0;
        for (i, (id, name, a)) in rows.iter().enumerate() {
            for (id2, name2, b) in rows.iter().skip(i + 1) {
                if let Some(score) = crate::identity::score(a, b)
                    && score >= 80
                {
                    candidates += 1;
                    println!(
                        "CANDIDATE {} {} {} {} score={score}",
                        id,
                        name.as_deref().unwrap_or(""),
                        id2,
                        name2.as_deref().unwrap_or("")
                    );
                }
            }
        }
        println!(
            "IDENTITY_AUDIT_DEVICES={} CANDIDATES={candidates}",
            rows.len()
        );
    }

    #[test]
    fn identity_rejects_shared_serial_and_placeholder_identifiers() {
        let (_directory, mut db) = test_database();
        let mut first = payload("first", "machine-a", "BOARD-FIRST-123");
        first.serials.computer = Some(DeviceSerial {
            name: None,
            serial: Some("SN-SHARED-12345".into()),
        });
        first.hardware.network.push(NetAdapter {
            name: Some("Ethernet".into()),
            mac_address: Some("00:11:22:33:44:55".into()),
            ..Default::default()
        });
        upload(&mut db, first.clone()).unwrap();
        let mut other = first.clone();
        other.client_id = "other".into();
        other.serials.motherboard.as_mut().unwrap().serial = Some("BOARD-OTHER-555".into());
        upload(&mut db, other).unwrap();
        let mut incoming = first;
        incoming.client_id = "incoming".into();
        upload(&mut db, incoming).unwrap();
        assert_eq!(clients(&db).unwrap().len(), 3);
        let mut p = payload("placeholder-a", "same", "To Be Filled By O.E.M.");
        p.serials.computer = Some(DeviceSerial {
            name: None,
            serial: Some("Default string".into()),
        });
        p.hardware.network.push(NetAdapter {
            name: Some("vEthernet virtual".into()),
            mac_address: Some("00:11:22:33:44:55".into()),
            ..Default::default()
        });
        let mut q = p.clone();
        q.client_id = "placeholder-b".into();
        upload(&mut db, p).unwrap();
        upload(&mut db, q).unwrap();
        assert_eq!(clients(&db).unwrap().len(), 5);
    }

    #[test]
    fn search_distinguishes_latest_and_historical_matches() {
        use hwinfo::InstalledProgram;
        let (_directory, mut connection) = test_database();
        let mut first = payload("client-1", "host-1", "ABC-123");
        first.hardware.installed_programs.push(InstalledProgram {
            name: Some("Example 软件".into()),
            ..Default::default()
        });
        upload(&mut connection, first).unwrap();
        let mut other = payload("client-2", "host-2", "another");
        other.serials.motherboard.as_mut().unwrap().name = Some("Different".into());
        upload(&mut connection, other).unwrap();
        for query in ["example", "软件", "board", "abc123"] {
            assert_eq!(
                search_snapshot_clients(&connection, query)
                    .unwrap()
                    .latest_ids,
                BTreeSet::from(["client-1".to_string()])
            );
        }
        assert!(
            search_snapshot_clients(&connection, "nonexistent")
                .unwrap()
                .latest_ids
                .is_empty()
        );
        let mut second = payload("client-1", "host-1", "new-serial");
        second.hardware.installed_programs.push(InstalledProgram {
            name: Some("New App".into()),
            ..Default::default()
        });
        upload(&mut connection, second).unwrap();
        for query in ["example", "ABC-123"] {
            let result = search_snapshot_clients(&connection, query).unwrap();
            assert!(result.latest_ids.is_empty());
            assert_eq!(
                result.historical_ids,
                BTreeSet::from(["client-1".to_string()])
            );
        }
        assert_eq!(
            search_snapshot_clients(&connection, "new app")
                .unwrap()
                .latest_ids,
            BTreeSet::from(["client-1".to_string()])
        );
    }

    #[test]
    fn probe_and_desktop_on_same_host_are_not_merged() {
        let (_directory, mut connection) = test_database();
        let desktop = payload("desktop-1", "same-host", "board");
        let mut probe = payload("probe-1", "same-host", "board");
        probe.client_kind = furnace_protocol::ClientKind::Probe;
        upload(&mut connection, desktop).unwrap();
        upload(&mut connection, probe).unwrap();
        let clients = clients(&connection).unwrap();
        assert_eq!(clients.len(), 2);
        assert!(clients.iter().any(|client| client.client_kind == "probe"));
        assert!(clients.iter().any(|client| client.client_kind == "desktop"));
    }

    #[test]
    fn 首次快照建立设备且没有伪造差异() {
        let (_directory, mut connection) = test_database();
        let response = upload(&mut connection, payload("client-1", "host-1", "serial-1")).unwrap();
        assert!(!response.duplicate);
        assert!(response.changes.is_empty());
        let clients = clients(&connection).unwrap();
        assert_eq!(clients.len(), 1);
        assert_eq!(clients[0].client_id, "client-1");
        assert_eq!(clients[0].app_version.as_deref(), Some("0.1.1"));
        assert_eq!(clients[0].hostname.as_deref(), Some("host-1"));
        assert_eq!(clients[0].snapshot_count, 1);
        assert_eq!(clients[0].first_seen, clients[0].last_seen);
        let wal: String = connection
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        assert_eq!(wal.to_ascii_lowercase(), "wal");
    }

    #[test]
    fn 列表带上网卡地址供检索() {
        let (_directory, mut connection) = test_database();
        let mut sample = payload("client-1", "host-1", "serial-1");
        sample.hardware.network = vec![NetAdapter {
            mac_address: Some("AA:BB:CC:DD:EE:FF".into()),
            ip_addresses: vec!["192.168.1.20".into(), "fe80::1".into()],
            ..Default::default()
        }];
        upload(&mut connection, sample).unwrap();
        let list = clients(&connection).unwrap();
        assert_eq!(list[0].ip_addresses, vec!["192.168.1.20", "fe80::1"]);
        assert_eq!(list[0].mac_addresses, vec!["AA:BB:CC:DD:EE:FF"]);
    }

    #[test]
    fn 遥测刷新网卡地址且不产生新快照() {
        let (_directory, mut connection) = test_database();
        upload(&mut connection, payload("client-1", "host-1", "serial-1")).unwrap();
        let telemetry = TelemetryPayload {
            schema_version: TELEMETRY_SCHEMA_VERSION,
            client_id: "client-1".into(),
            agent_version: "0.1.1".into(),
            collected_at: chrono::Utc::now().to_rfc3339(),
            ip_addresses: vec!["192.168.8.136".into()],
            mac_addresses: vec!["58:47:CA:71:3A:E8".into()],
            ..Default::default()
        };
        ingest_telemetry(&mut connection, telemetry).unwrap();
        let list = clients(&connection).unwrap();
        assert_eq!(list[0].ip_addresses, vec!["192.168.8.136"]);
        assert_eq!(list[0].mac_addresses, vec!["58:47:CA:71:3A:E8"]);
        assert_eq!(list[0].snapshot_count, 1);
    }

    #[test]
    fn 重复上传不新增版本且忽略采集时间() {
        let (_directory, mut connection) = test_database();
        let first = upload(&mut connection, payload("client-1", "host-1", "serial-1")).unwrap();
        let mut repeated = payload("client-1", "host-1", "serial-1");
        repeated.hardware.collected_at = "2027-01-01 00:00:00".into();
        repeated.hardware.elapsed_ms = 999;
        repeated.serials.collected_at = "2027-01-01 00:00:00".into();
        repeated.serials.elapsed_ms = 999;
        let duplicate = upload(&mut connection, repeated).unwrap();
        assert!(duplicate.duplicate);
        assert_eq!(duplicate.snapshot_id, first.snapshot_id);
        assert_eq!(duplicate.uploaded_at, first.uploaded_at);
        assert!(duplicate.changes.is_empty());
        assert_eq!(clients(&connection).unwrap()[0].snapshot_count, 1);
        assert_eq!(
            client_details(&connection, "client-1")
                .unwrap()
                .snapshots
                .len(),
            1
        );
    }

    #[test]
    fn 序列号变化产生新版本并记录差异() {
        let (_directory, mut connection) = test_database();
        let first = upload(
            &mut connection,
            payload("client-1", "old-host", "old-serial"),
        )
        .unwrap();
        let mut changed = payload("client-1", "new-host", "new-serial");
        changed.app_version = "0.2.0".into();
        let second = upload(&mut connection, changed).unwrap();
        assert!(!second.duplicate);
        assert_ne!(first.snapshot_id, second.snapshot_id);
        assert_eq!(second.changes.len(), 1);
        assert_eq!(second.changes[0].path, "serials.motherboard.serial");
        assert_eq!(second.changes[0].kind, ChangeKind::Changed);
        assert!(
            second
                .changes
                .iter()
                .all(|change| change.path.starts_with("serials."))
        );
        let details = snapshot_details(&connection, second.snapshot_id).unwrap();
        assert_eq!(details.snapshot.change_count, 1);
        assert_eq!(
            details
                .payload
                .serials
                .motherboard
                .as_ref()
                .unwrap()
                .serial
                .as_deref(),
            Some("new-serial")
        );
        assert_eq!(clients(&connection).unwrap()[0].snapshot_count, 2);
    }

    #[test]
    fn 硬件变化只刷新当前版本() {
        let (_directory, mut connection) = test_database();
        let first = upload(&mut connection, payload("client-1", "host-1", "serial-1")).unwrap();
        let refreshed = upload(&mut connection, payload("client-1", "host-2", "serial-1")).unwrap();
        assert!(refreshed.duplicate);
        assert_eq!(refreshed.snapshot_id, first.snapshot_id);
        assert_eq!(refreshed.uploaded_at, first.uploaded_at);
        assert!(refreshed.changes.is_empty());
        let details = snapshot_details(&connection, first.snapshot_id).unwrap();
        assert_eq!(
            details
                .payload
                .hardware
                .os
                .as_ref()
                .unwrap()
                .hostname
                .as_deref(),
            Some("host-2")
        );
        assert_eq!(clients(&connection).unwrap()[0].snapshot_count, 1);
        assert_eq!(clients(&connection).unwrap()[0].part_change_versions, 0);
        assert_eq!(
            client_details(&connection, "client-1")
                .unwrap()
                .snapshots
                .len(),
            1
        );
    }

    #[test]
    fn 设备查询返回详情并按版本倒序() {
        let (_directory, mut connection) = test_database();
        let first = upload(&mut connection, payload("client-1", "host-1", "serial-1")).unwrap();
        let second = upload(&mut connection, payload("client-1", "host-2", "serial-2")).unwrap();
        upload(&mut connection, payload("client-2", "host-3", "serial-3")).unwrap();
        connection.execute("UPDATE clients SET last_seen = '2099-01-01T00:00:00Z' WHERE client_id = 'client-2'", []).unwrap();
        let list = clients(&connection).unwrap();
        assert_eq!(list[0].client_id, "client-2");
        let details = client_details(&connection, "client-1").unwrap();
        assert_eq!(details.client.hostname.as_deref(), Some("host-2"));
        assert_eq!(details.snapshots.len(), 2);
        assert_eq!(details.snapshots[0].id, second.snapshot_id);
        assert_eq!(details.snapshots[1].id, first.snapshot_id);
        assert!(client_details(&connection, "missing").is_err());
    }

    #[test]
    fn 比较同设备快照并拒绝跨设备比较() {
        let (_directory, mut connection) = test_database();
        let first = upload(&mut connection, payload("client-1", "host-1", "serial-1")).unwrap();
        let second = upload(&mut connection, payload("client-1", "host-2", "serial-2")).unwrap();
        let other = upload(&mut connection, payload("client-2", "host-3", "serial-3")).unwrap();
        let comparison = compare(&connection, first.snapshot_id, second.snapshot_id).unwrap();
        assert_eq!(comparison.from, first.snapshot_id);
        assert_eq!(comparison.to, second.snapshot_id);
        assert_eq!(comparison.changes.len(), 1);
        assert_eq!(comparison.changes[0].path, "serials.motherboard.serial");
        let error = compare(&connection, first.snapshot_id, other.snapshot_id).unwrap_err();
        assert_eq!(error.status, StatusCode::BAD_REQUEST);
        assert!(compare(&connection, first.snapshot_id, 99999).is_err());
        assert!(compare(&connection, first.snapshot_id, first.snapshot_id).is_err());
    }

    #[test]
    fn 拒绝无效协议版本和标识() {
        let (_directory, mut connection) = test_database();
        let mut invalid = payload("client-1", "host", "serial");
        invalid.schema_version = 99;
        assert!(upload(&mut connection, invalid).is_err());
        let invalid = payload("", "host", "serial");
        assert!(upload(&mut connection, invalid).is_err());
        let mut invalid = payload("client-1", "host", "serial");
        invalid.app_version = String::new();
        assert!(upload(&mut connection, invalid).is_err());
    }

    #[test]
    fn 备注独立于主机名且上传不会覆盖() {
        let (_directory, mut connection) = test_database();
        upload(&mut connection, payload("client-1", "host-1", "serial-1")).unwrap();

        set_note(&mut connection, "client-1", "  前台显示器  ").unwrap();
        let client = &clients(&connection).unwrap()[0];
        assert_eq!(client.note, "前台显示器");
        assert_eq!(client.hostname.as_deref(), Some("host-1"));
        // 客户端再次上报（含序列号变化）不应改动备注
        upload(
            &mut connection,
            payload("client-1", "renamed-host", "serial-2"),
        )
        .unwrap();
        let client = &clients(&connection).unwrap()[0];
        assert_eq!(client.note, "前台显示器");
        assert_eq!(client.hostname.as_deref(), Some("renamed-host"));
        assert_eq!(
            client_details(&connection, "client-1").unwrap().client.note,
            "前台显示器"
        );

        // 传空串清除备注
        set_note(&mut connection, "client-1", "").unwrap();
        assert_eq!(clients(&connection).unwrap()[0].note, "");
        assert!(set_note(&mut connection, "missing", "x").is_err());
        assert!(set_note(&mut connection, "client-1", &"长".repeat(65)).is_err());
        assert!(set_note(&mut connection, "client-1", "含\n换行").is_err());
    }

    #[test]
    fn 删除设备立即清除快照与遥测() {
        let (_directory, mut connection) = test_database();
        upload(&mut connection, payload("client-1", "host-1", "serial-1")).unwrap();
        upload(&mut connection, payload("client-2", "host-2", "serial-2")).unwrap();
        delete_client(&mut connection, "client-1").unwrap();

        let list = clients(&connection).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].client_id, "client-2");
        assert!(client_details(&connection, "client-1").is_err());
        assert!(delete_client(&mut connection, "client-1").is_err());
        let remaining: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM snapshots WHERE client_id = 'client-1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(remaining, 0);
    }

    #[test]
    fn 变更历史只汇总序列号差异() {
        let (_directory, mut connection) = test_database();
        let first = upload(&mut connection, payload("client-1", "host-1", "serial-1")).unwrap();
        let second = upload(&mut connection, payload("client-1", "host-2", "serial-2")).unwrap();
        assert!(first.snapshot_id < second.snapshot_id);
        let records = client_changes(&connection, "client-1").unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].snapshot_id, second.snapshot_id);
        assert_eq!(records[0].path, "serials.motherboard.serial");
        assert_eq!(records[0].kind, ChangeKind::Changed);
        assert_eq!(records[0].uploaded_at, second.uploaded_at);
        assert_eq!(clients(&connection).unwrap()[0].part_change_versions, 1);
        assert!(client_changes(&connection, "missing").is_err());
    }

    #[test]
    fn 迁移保留同序列号的旧快照() {
        let (_directory, mut connection) = test_database();
        upload(&mut connection, payload("client-1", "host-1", "serial-1")).unwrap();
        // 模拟旧版本留下的历史：同一序列号多次上报且硬件字段不同。
        let mut legacy = payload("client-1", "host-2", "serial-1");
        legacy.app_version = "0.2.0".into();
        insert_snapshot(&connection, &legacy);
        connection
            .execute("DELETE FROM meta WHERE key = 'changes_version'", [])
            .unwrap();

        recompute_changes(&connection).unwrap();

        let details = client_details(&connection, "client-1").unwrap();
        assert_eq!(details.snapshots.len(), 2);
        let stored = snapshot_details(&connection, details.snapshots[0].id).unwrap();
        assert_eq!(
            stored
                .payload
                .hardware
                .os
                .as_ref()
                .unwrap()
                .hostname
                .as_deref(),
            Some("host-2")
        );
        assert!(stored.changes.is_empty());
    }

    #[test]
    fn usb_exclusion_migration_preserves_history() {
        let (_directory, mut connection) = test_database();
        let first = payload("client-1", "host-1", "board");
        upload(&mut connection, first.clone()).unwrap();
        let mut second = first;
        second.hardware.disks.push(hwinfo::Disk {
            model: Some("USB drive".into()),
            bus: Some("USB".into()),
            size_bytes: Some(64 * 1024 * 1024 * 1024),
            ..Default::default()
        });
        second.serials.disks.push(DeviceSerial {
            name: Some("USB drive".into()),
            serial: Some("USB-123".into()),
        });
        insert_snapshot(&connection, &second);
        connection
            .execute(
                "UPDATE meta SET value = 'serial-v2' WHERE key = 'changes_version'",
                [],
            )
            .unwrap();
        recompute_changes(&connection).unwrap();
        let details = client_details(&connection, "client-1").unwrap();
        assert_eq!(details.snapshots.len(), 2);
        assert!(
            details
                .snapshots
                .iter()
                .all(|snapshot| snapshot.change_count == 0)
        );
        assert_eq!(
            snapshot_details(&connection, details.snapshots[0].id)
                .unwrap()
                .payload
                .serials
                .disks
                .len(),
            1
        );
    }

    fn insert_snapshot(connection: &Connection, payload: &UploadPayload) {
        connection
            .execute(
                "INSERT INTO snapshots
                    (client_id, app_version, schema_version, uploaded_at, payload_json, payload_hash, changes_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'legacy', '[]')",
                params![
                    payload.client_id,
                    payload.app_version,
                    payload.schema_version,
                    "2026-11-30T00:00:00.000Z",
                    serde_json::to_string(payload).unwrap()
                ],
            )
            .unwrap();
        connection
            .execute(
                "UPDATE clients SET snapshot_count = snapshot_count + 1 WHERE client_id = ?1",
                params![payload.client_id],
            )
            .unwrap();
    }
}
