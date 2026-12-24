//! 内置资产系统（IT 资产台账）：从易盘点同步资产、分类统计、查询筛选与同步计划。
//!
//! 原独立 Python 资产系统的同步逻辑、SQLite 台账与看板接口以 Rust 原生模块并入 furnace，
//! 数据存放在同一数据库的 `it_asset*` 表中；管理端鉴权复用 Basic 会话，外部只读接口走
//! `/api/v1/it-assets/*`（Bearer 接口令牌）。

mod epandian;

use crate::api::{AppState, JsonQuery, audit};
use crate::error::ApiError;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Datelike, Duration as ChronoDuration, FixedOffset, SecondsFormat, Utc};
use epandian::{EpandianApi, lookup_person_open_id, string_value};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_PAGE_SIZE: i64 = 100;
const SYNC_ERROR_LIMIT: usize = 1000;
const DEFAULT_ROOT_CATEGORY: &str = "C0100";
const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const SHANGHAI_OFFSET_SECONDS: i32 = 8 * 3600;

static SYNC_RUNNING: AtomicBool = AtomicBool::new(false);

/// 易盘点接入配置（来自服务端配置 / 环境变量，不写入前端）。
#[derive(Clone)]
pub struct ItAssetsConfig {
    pub app_id: Option<String>,
    pub app_secret: Option<String>,
    pub root_category_code: String,
    pub person_lookup_url: Option<String>,
    /// 仅测试或私有部署覆盖使用；生产使用易盘点官方开放平台地址。
    pub api_base: Option<String>,
}

impl Default for ItAssetsConfig {
    fn default() -> Self {
        Self {
            app_id: None,
            app_secret: None,
            root_category_code: DEFAULT_ROOT_CATEGORY.into(),
            person_lookup_url: None,
            api_base: None,
        }
    }
}

impl ItAssetsConfig {
    pub fn from_config(config: &crate::config::Config) -> Self {
        Self {
            app_id: config.epandian_app_id.clone(),
            app_secret: config.epandian_app_secret.clone(),
            root_category_code: config.it_root_category_code.clone(),
            person_lookup_url: config.person_lookup_url.clone(),
            api_base: None,
        }
    }

    pub fn configured(&self) -> bool {
        self.app_id.as_deref().is_some_and(|v| !v.is_empty())
            && self.app_secret.as_deref().is_some_and(|v| !v.is_empty())
    }

    fn base_url(&self) -> &str {
        self.api_base.as_deref().unwrap_or(epandian::DEFAULT_BASE)
    }
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339()
}

fn unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

/// 创建资产系统表；随主数据库迁移一起执行，可重复调用。
pub fn migrate(connection: &Connection) -> Result<(), ApiError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS it_assets (
            epandian_id TEXT PRIMARY KEY,
            asset TEXT,
            asset_code TEXT,
            asset_name TEXT,
            category TEXT,
            brand TEXT,
            model TEXT,
            serial_no TEXT,
            user_open_id TEXT,
            user_name TEXT,
            user_email TEXT,
            user_code TEXT,
            user_department TEXT,
            asset_status TEXT,
            device_status TEXT,
            location TEXT,
            purchase_date TEXT,
            receive_date TEXT,
            tags TEXT,
            synced_at TEXT NOT NULL,
            raw_json TEXT NOT NULL,
            last_seen_run_id INTEGER,
            sync_presence TEXT NOT NULL DEFAULT 'unknown'
        );
        CREATE INDEX IF NOT EXISTS idx_it_assets_search ON it_assets(asset_name, asset_code, user_name);
        CREATE INDEX IF NOT EXISTS idx_it_assets_presence ON it_assets(sync_presence);
        CREATE TABLE IF NOT EXISTS it_asset_sync_runs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            started_at TEXT,
            finished_at TEXT,
            status TEXT,
            fetched INTEGER DEFAULT 0,
            kept INTEGER DEFAULT 0,
            error TEXT
        );
        CREATE TABLE IF NOT EXISTS it_asset_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS it_asset_person_cache (
            cache_key TEXT PRIMARY KEY,
            open_id TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )?;
    // 上次进程中断导致的 running 批次无法继续，启动时统一标记失败，避免看板永远显示进行中。
    connection.execute(
        "UPDATE it_asset_sync_runs SET status='failed', error='服务重启导致同步中断', finished_at=?1
         WHERE status='running' AND finished_at IS NULL",
        params![now_rfc3339()],
    )?;
    Ok(())
}

/* ---------------- 同步计划 ---------------- */

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SyncSettings {
    pub frequency: String,
    pub hour: String,
    pub minute: String,
    pub weekday: String,
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            frequency: "daily".into(),
            hour: "8".into(),
            minute: "0".into(),
            weekday: "mon".into(),
        }
    }
}

fn normalize_settings(
    frequency: &str,
    weekday: &str,
    hour: &Value,
    minute: &Value,
) -> Result<SyncSettings, String> {
    let frequency = frequency.trim();
    if !matches!(frequency, "daily" | "weekly") {
        return Err("同步频率无效".into());
    }
    let weekday = if weekday.trim().is_empty() {
        "mon"
    } else {
        weekday.trim()
    };
    if !WEEKDAYS.contains(&weekday) {
        return Err("同步日期无效".into());
    }
    let parse_time = |value: &Value, max: i64| -> Result<i64, String> {
        let parsed = match value {
            Value::Number(number) => number.as_i64(),
            Value::String(text) => text.trim().parse::<i64>().ok(),
            _ => None,
        };
        parsed
            .filter(|value| (0..=max).contains(value))
            .ok_or_else(|| "同步时间无效".to_string())
    };
    let hour = parse_time(hour, 23)?;
    let minute = parse_time(minute, 59)?;
    Ok(SyncSettings {
        frequency: frequency.into(),
        hour: hour.to_string(),
        minute: minute.to_string(),
        weekday: weekday.into(),
    })
}

fn load_settings(db: &Connection) -> Result<SyncSettings, ApiError> {
    let mut statement =
        db.prepare("SELECT key, value FROM it_asset_settings WHERE key IN ('frequency','hour','minute','weekday')")?;
    let values: HashMap<String, String> = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<HashMap<_, _>, _>>()?;
    let fallback = SyncSettings::default();
    let frequency = values
        .get("frequency")
        .map(String::as_str)
        .unwrap_or(&fallback.frequency);
    let weekday = values
        .get("weekday")
        .map(String::as_str)
        .unwrap_or(&fallback.weekday);
    let hour = Value::String(
        values
            .get("hour")
            .cloned()
            .unwrap_or_else(|| fallback.hour.clone()),
    );
    let minute = Value::String(
        values
            .get("minute")
            .cloned()
            .unwrap_or_else(|| fallback.minute.clone()),
    );
    Ok(normalize_settings(frequency, weekday, &hour, &minute).unwrap_or(fallback))
}

fn save_settings(
    db: &Connection,
    settings: &SyncSettings,
    next_run_at: i64,
) -> Result<(), ApiError> {
    let now = now_rfc3339();
    for (key, value) in [
        ("frequency", settings.frequency.clone()),
        ("hour", settings.hour.clone()),
        ("minute", settings.minute.clone()),
        ("weekday", settings.weekday.clone()),
        ("next_run_at", next_run_at.to_string()),
    ] {
        db.execute(
            "INSERT INTO it_asset_settings(key,value,updated_at) VALUES(?1,?2,?3)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
            params![key, value, now],
        )?;
    }
    Ok(())
}

fn stored_next_run(db: &Connection) -> Result<i64, ApiError> {
    let value: Option<String> = db
        .query_row(
            "SELECT value FROM it_asset_settings WHERE key='next_run_at'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(value.and_then(|text| text.parse::<i64>().ok()).unwrap_or(0))
}

fn schedule_label(settings: &SyncSettings) -> String {
    let time = format!(
        "{:02}:{:02}",
        settings.hour.parse::<u32>().unwrap_or(8),
        settings.minute.parse::<u32>().unwrap_or(0)
    );
    if settings.frequency == "weekly" {
        let name = match settings.weekday.as_str() {
            "mon" => "周一",
            "tue" => "周二",
            "wed" => "周三",
            "thu" => "周四",
            "fri" => "周五",
            "sat" => "周六",
            "sun" => "周日",
            _ => "周一",
        };
        format!("每{name} {time}（Asia/Shanghai）")
    } else {
        format!("每天 {time}（Asia/Shanghai）")
    }
}

fn shanghai_tz() -> FixedOffset {
    FixedOffset::east_opt(SHANGHAI_OFFSET_SECONDS).expect("valid offset")
}

/// 计算下一次触发时间（unix 秒，按 Asia/Shanghai 时区）。
fn compute_next(now_ts: i64, settings: &SyncSettings) -> i64 {
    let tz = shanghai_tz();
    let Some(now_utc) = DateTime::from_timestamp(now_ts, 0) else {
        return now_ts + 3600;
    };
    let local_now = now_utc.with_timezone(&tz);
    let hour: u32 = settings.hour.parse().unwrap_or(8);
    let minute: u32 = settings.minute.parse().unwrap_or(0);
    let target_weekday = WEEKDAYS
        .iter()
        .position(|day| *day == settings.weekday)
        .unwrap_or(0) as u32;
    for add_days in 0..=8 {
        let date = (local_now + ChronoDuration::days(add_days)).date_naive();
        if settings.frequency == "weekly" && date.weekday().num_days_from_monday() != target_weekday
        {
            continue;
        }
        let Some(naive) = date.and_hms_opt(hour, minute, 0) else {
            continue;
        };
        let Some(candidate) = naive.and_local_timezone(tz).single() else {
            continue;
        };
        if candidate.timestamp() > now_ts {
            return candidate.timestamp();
        }
    }
    now_ts + 86400
}

fn format_iso(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|value| {
            value
                .with_timezone(&shanghai_tz())
                .to_rfc3339_opts(SecondsFormat::Secs, false)
        })
        .unwrap_or_default()
}

/* ---------------- 同步执行 ---------------- */

struct SyncGuard;

impl Drop for SyncGuard {
    fn drop(&mut self) {
        SYNC_RUNNING.store(false, Ordering::SeqCst);
    }
}

fn try_acquire_sync() -> Option<SyncGuard> {
    SYNC_RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .ok()
        .map(|_| SyncGuard)
}

struct AssetRow {
    epandian_id: String,
    asset: String,
    asset_code: String,
    asset_name: String,
    category: Option<String>,
    brand: Option<String>,
    model: Option<String>,
    serial_no: Option<String>,
    user_open_id: Option<String>,
    user_name: Option<String>,
    user_email: Option<String>,
    user_code: Option<String>,
    user_department: Option<String>,
    asset_status: Option<String>,
    device_status: Option<String>,
    location: Option<String>,
    purchase_date: Option<String>,
    receive_date: Option<String>,
    tags: Option<String>,
    synced_at: String,
    raw_json: String,
}

fn field_text(item: &Value, key: &str) -> Option<String> {
    item.get(key)
        .filter(|value| !value.is_null())
        .map(string_value)
}

fn non_empty(item: &Value, key: &str) -> Option<String> {
    field_text(item, key).filter(|text| !text.is_empty())
}

fn or_field(item: &Value, first: &str, second: &str) -> Option<String> {
    non_empty(item, first).or_else(|| non_empty(item, second))
}

fn has_active_data_status(item: &Value) -> bool {
    match item.get("dataStatus") {
        Some(Value::Number(number)) => number.as_i64() == Some(0) || number.as_f64() == Some(0.0),
        Some(Value::Bool(value)) => !*value,
        _ => false,
    }
}

/// 仅保留配置的 IT 根分类及其后代分类。
fn is_it_category(
    item: &Value,
    categories: &HashMap<String, Value>,
    categories_by_code: &HashMap<String, Value>,
    root: &str,
) -> bool {
    let mut node = item
        .get("categoryId")
        .filter(|value| !value.is_null())
        .map(string_value)
        .and_then(|id| categories.get(&id));
    let mut seen = HashSet::new();
    while let Some(value) = node {
        let code = value
            .get("categoryCode")
            .filter(|item| !item.is_null())
            .map(string_value)
            .unwrap_or_default();
        if !seen.insert(code.clone()) {
            return false;
        }
        if code == root {
            return true;
        }
        let parent = value
            .get("parentCategoryCode")
            .filter(|item| !item.is_null())
            .map(string_value)
            .unwrap_or_default();
        node = categories_by_code.get(&parent);
    }
    false
}

async fn person_open_id(
    client: &reqwest::Client,
    lookup_url: Option<&str>,
    item: &Value,
    cache: &mut HashMap<String, String>,
    changes: &mut HashMap<String, String>,
) -> String {
    let existing = non_empty(item, "userOutId")
        .or_else(|| non_empty(item, "userId"))
        .unwrap_or_default();
    let Some(url) = lookup_url.filter(|url| !url.is_empty()) else {
        return existing;
    };
    for field in ["userEmail", "userCode", "userName"] {
        let Some(value) = non_empty(item, field) else {
            continue;
        };
        let key = format!("{field}:{value}");
        if let Some(found) = cache.get(&key) {
            return found.clone();
        }
        if let Some(found) = lookup_person_open_id(client, url, field, &value).await {
            cache.insert(key.clone(), found.clone());
            changes.insert(key, found.clone());
            return found;
        }
    }
    existing
}

async fn sync_locked(
    state: &AppState,
    config: &ItAssetsConfig,
    trigger: &'static str,
) -> Result<Value, ApiError> {
    let started = now_rfc3339();
    let run_id: i64 = state
        .with_database({
            let started = started.clone();
            move |db| {
                db.execute(
                    "INSERT INTO it_asset_sync_runs(started_at,status) VALUES(?1,'running')",
                    params![started],
                )?;
                Ok(db.last_insert_rowid())
            }
        })
        .await?;
    let result = run_sync(state, config, run_id, trigger).await;
    if let Err(error) = &result {
        let message: String = error.message.chars().take(SYNC_ERROR_LIMIT).collect();
        let finished = now_rfc3339();
        let _ = state
            .with_database(move |db| {
                db.execute(
                    "UPDATE it_asset_sync_runs SET finished_at=?1,status='failed',error=?2 WHERE id=?3",
                    params![finished, message, run_id],
                )?;
                Ok(())
            })
            .await;
    }
    result
}

async fn run_sync(
    state: &AppState,
    config: &ItAssetsConfig,
    run_id: i64,
    trigger: &'static str,
) -> Result<Value, ApiError> {
    let app_id = config
        .app_id
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::bad_request("尚未配置易盘点凭据（epandian_app_id）"))?;
    let app_secret = config
        .app_secret
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::bad_request("尚未配置易盘点凭据（epandian_app_secret）"))?;
    let mut api = EpandianApi::new(
        config.base_url(),
        app_id,
        app_secret,
        Duration::from_secs(30),
    )
    .map_err(|error| ApiError::new(StatusCode::BAD_GATEWAY, format!("同步失败：{error}")))?;
    let source = api
        .fetch_assets()
        .await
        .map_err(|error| ApiError::new(StatusCode::BAD_GATEWAY, format!("同步失败：{error}")))?;
    let (categories, categories_by_code) = api
        .fetch_categories()
        .await
        .map_err(|error| ApiError::new(StatusCode::BAD_GATEWAY, format!("同步失败：{error}")))?;
    if !categories_by_code.contains_key(&config.root_category_code) {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            "同步失败：资产分类根节点缺失，已保留现有数据",
        ));
    }

    let (mut cache, changes): (HashMap<String, String>, HashMap<String, String>) = state
        .with_database(|db| {
            let mut statement =
                db.prepare("SELECT cache_key, open_id FROM it_asset_person_cache")?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut cache = HashMap::new();
            for row in rows {
                let (key, value) = row?;
                cache.insert(key, value);
            }
            Ok((cache, HashMap::new()))
        })
        .await?;
    let mut cache_changes = changes;

    let lookup_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(ApiError::internal)?;
    let synced_at = now_rfc3339();
    let mut rows = Vec::new();
    for item in &source {
        if !has_active_data_status(item)
            || !is_it_category(
                item,
                &categories,
                &categories_by_code,
                &config.root_category_code,
            )
        {
            continue;
        }
        let Some(id_value) = item.get("id").filter(|value| !value.is_null()) else {
            continue;
        };
        let id = string_value(id_value);
        if id.is_empty() {
            continue;
        }
        let asset_name = non_empty(item, "assetName").unwrap_or_else(|| "未命名资产".into());
        let asset_code = non_empty(item, "assetCode").unwrap_or_else(|| format!("EPD-{id}"));
        let open_id = person_open_id(
            &lookup_client,
            config.person_lookup_url.as_deref(),
            item,
            &mut cache,
            &mut cache_changes,
        )
        .await;
        let raw_json = serde_json::to_string(item).map_err(ApiError::internal)?;
        rows.push(AssetRow {
            epandian_id: id,
            asset: format!("{asset_name}（{asset_code}）"),
            asset_code,
            asset_name,
            category: field_text(item, "categoryName"),
            brand: field_text(item, "deviceBrand"),
            model: field_text(item, "deviceModel"),
            serial_no: or_field(item, "deviceCode", "serialNo"),
            user_open_id: Some(open_id),
            user_name: field_text(item, "userName"),
            user_email: field_text(item, "userEmail"),
            user_code: field_text(item, "userCode"),
            user_department: or_field(item, "userUnionDepartmentName", "userDepartment"),
            asset_status: field_text(item, "assetStatusString"),
            device_status: field_text(item, "deviceStatusString"),
            location: or_field(item, "unionLocationName", "storeLocation"),
            purchase_date: field_text(item, "arrivalDate"),
            receive_date: field_text(item, "startDate"),
            tags: field_text(item, "remark"),
            synced_at: synced_at.clone(),
            raw_json,
        });
    }

    let fetched = source.len();
    let kept = rows.len();
    let finished = now_rfc3339();
    state
        .with_database(move |db| {
            let transaction = db.transaction()?;
            if rows.is_empty() {
                let existing: bool = transaction.query_row(
                    "SELECT EXISTS(SELECT 1 FROM it_assets LIMIT 1)",
                    [],
                    |row| row.get(0),
                )?;
                if existing {
                    return Err(ApiError::new(
                        StatusCode::BAD_GATEWAY,
                        "同步失败：未取得符合条件的资产，已保留现有数据并中止同步",
                    ));
                }
            }
            for (key, open_id) in &cache_changes {
                transaction.execute(
                    "INSERT INTO it_asset_person_cache(cache_key,open_id,updated_at) VALUES(?1,?2,?3)
                     ON CONFLICT(cache_key) DO UPDATE SET open_id=excluded.open_id, updated_at=excluded.updated_at",
                    params![key, open_id, synced_at],
                )?;
            }
            {
                let mut statement = transaction.prepare(
                    "INSERT INTO it_assets (
                        epandian_id,asset,asset_code,asset_name,category,brand,model,serial_no,
                        user_open_id,user_name,user_email,user_code,user_department,asset_status,
                        device_status,location,purchase_date,receive_date,tags,synced_at,raw_json,
                        last_seen_run_id,sync_presence
                     ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,'present')
                     ON CONFLICT(epandian_id) DO UPDATE SET
                        asset=excluded.asset, asset_code=excluded.asset_code, asset_name=excluded.asset_name,
                        category=excluded.category, brand=excluded.brand, model=excluded.model,
                        serial_no=excluded.serial_no, user_open_id=excluded.user_open_id,
                        user_name=excluded.user_name, user_email=excluded.user_email,
                        user_code=excluded.user_code, user_department=excluded.user_department,
                        asset_status=excluded.asset_status, device_status=excluded.device_status,
                        location=excluded.location, purchase_date=excluded.purchase_date,
                        receive_date=excluded.receive_date, tags=excluded.tags,
                        synced_at=excluded.synced_at, raw_json=excluded.raw_json,
                        last_seen_run_id=excluded.last_seen_run_id, sync_presence='present'",
                )?;
                for row in &rows {
                    statement.execute(params![
                        row.epandian_id,
                        row.asset,
                        row.asset_code,
                        row.asset_name,
                        row.category,
                        row.brand,
                        row.model,
                        row.serial_no,
                        row.user_open_id,
                        row.user_name,
                        row.user_email,
                        row.user_code,
                        row.user_department,
                        row.asset_status,
                        row.device_status,
                        row.location,
                        row.purchase_date,
                        row.receive_date,
                        row.tags,
                        row.synced_at,
                        row.raw_json,
                        run_id,
                    ])?;
                }
            }
            transaction.execute(
                "UPDATE it_assets SET sync_presence='missing' WHERE last_seen_run_id IS NULL OR last_seen_run_id<>?1",
                params![run_id],
            )?;
            transaction.execute(
                "UPDATE it_asset_sync_runs SET finished_at=?1,status='success',fetched=?2,kept=?3 WHERE id=?4",
                params![finished, fetched as i64, kept as i64, run_id],
            )?;
            audit(
                &transaction,
                "it_assets.sync",
                trigger,
                &format!("fetched={fetched}, kept={kept}"),
            )?;
            transaction.commit()?;
            if let Err(error) = crate::linkage::reconcile(db) {
                eprintln!("资产同步后联动对账失败：{}", error.message);
            }
            Ok(())
        })
        .await?;
    Ok(json!({"fetched": fetched, "kept": kept, "run_id": run_id}))
}

/// 供管理端与部件关联模块调用的手动同步入口。
pub async fn run_manual_sync(state: &AppState) -> Result<Value, ApiError> {
    let config = state.it_assets.clone();
    if !config.configured() {
        return Err(ApiError::bad_request(
            "尚未配置易盘点凭据，请在服务端配置 epandian_app_id 与 epandian_app_secret",
        ));
    }
    let Some(_guard) = try_acquire_sync() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "已有同步任务运行中"));
    };
    sync_locked(state, &config, "manual").await
}

/// 每 30 秒检查一次同步计划；到期且无任务运行时执行自动同步。
pub fn start_scheduler(state: AppState) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = scheduler_tick(&state).await {
                eprintln!("IT 资产定时同步出错：{}", error.message);
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}

async fn scheduler_tick(state: &AppState) -> Result<(), ApiError> {
    let now = unix_seconds();
    let (settings, stored_next) = state
        .with_database(|db| Ok((load_settings(db)?, stored_next_run(db)?)))
        .await?;
    if stored_next <= 0 {
        let next = compute_next(now, &settings);
        state
            .with_database(move |db| save_settings(db, &settings, next))
            .await?;
        return Ok(());
    }
    if now < stored_next {
        return Ok(());
    }
    let Some(_guard) = try_acquire_sync() else {
        return Ok(());
    };
    // 先推进下一次触发时间，即使本次同步失败也不会每 30 秒重试。
    let next = compute_next(now, &settings);
    state
        .with_database(move |db| save_settings(db, &settings, next))
        .await?;
    let config = state.it_assets.clone();
    if !config.configured() {
        return Ok(());
    }
    if let Err(error) = sync_locked(state, &config, "schedule").await {
        eprintln!("IT 资产定时同步失败：{}", error.message);
    }
    Ok(())
}

/* ---------------- 查询与统计 ---------------- */

#[derive(Deserialize)]
pub struct LimitQuery {
    limit: Option<i64>,
}

#[derive(Deserialize, Default)]
pub struct AssetQuery {
    q: Option<String>,
    category: Option<String>,
    brand: Option<String>,
    asset_status: Option<String>,
    device_status: Option<String>,
    department: Option<String>,
    location: Option<String>,
    presence: Option<String>,
    generation: Option<i64>,
    page: Option<i64>,
    page_size: Option<i64>,
}

#[derive(Serialize)]
struct AssetView {
    epandian_id: String,
    asset: Option<String>,
    asset_code: Option<String>,
    asset_name: Option<String>,
    category: Option<String>,
    brand: Option<String>,
    model: Option<String>,
    serial_no: Option<String>,
    user_open_id: Option<String>,
    user_name: Option<String>,
    user_email: Option<String>,
    user_code: Option<String>,
    user_department: Option<String>,
    asset_status: Option<String>,
    device_status: Option<String>,
    location: Option<String>,
    purchase_date: Option<String>,
    receive_date: Option<String>,
    tags: Option<String>,
    synced_at: String,
    last_seen_run_id: Option<i64>,
    sync_presence: String,
}

fn map_asset_view(row: &rusqlite::Row<'_>) -> rusqlite::Result<AssetView> {
    Ok(AssetView {
        epandian_id: row.get(0)?,
        asset: row.get(1)?,
        asset_code: row.get(2)?,
        asset_name: row.get(3)?,
        category: row.get(4)?,
        brand: row.get(5)?,
        model: row.get(6)?,
        serial_no: row.get(7)?,
        user_open_id: row.get(8)?,
        user_name: row.get(9)?,
        user_email: row.get(10)?,
        user_code: row.get(11)?,
        user_department: row.get(12)?,
        asset_status: row.get(13)?,
        device_status: row.get(14)?,
        location: row.get(15)?,
        purchase_date: row.get(16)?,
        receive_date: row.get(17)?,
        tags: row.get(18)?,
        synced_at: row.get(19)?,
        last_seen_run_id: row.get(20)?,
        sync_presence: row.get(21)?,
    })
}

const ASSET_COLUMNS: &str = "epandian_id,asset,asset_code,asset_name,category,brand,model,serial_no,user_open_id,user_name,user_email,user_code,user_department,asset_status,device_status,location,purchase_date,receive_date,tags,synced_at,last_seen_run_id,sync_presence";

fn split_filter_values(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

fn build_asset_filter(query: &AssetQuery) -> Result<(String, Vec<SqlValue>), ApiError> {
    let mut clauses: Vec<String> = Vec::new();
    let mut args: Vec<SqlValue> = Vec::new();
    if let Some(presence) = query.presence.as_deref().filter(|value| !value.is_empty()) {
        if !matches!(presence, "present" | "missing" | "unknown") {
            return Err(ApiError::bad_request("无效的同步状态"));
        }
        clauses.push("sync_presence=?".into());
        args.push(SqlValue::Text(presence.into()));
    }
    if let Some(q) = query.q.as_deref().filter(|value| !value.is_empty()) {
        clauses.push(
            "(asset_name LIKE ? OR asset_code LIKE ? OR user_name LIKE ? OR serial_no LIKE ? OR epandian_id LIKE ?)"
                .into(),
        );
        let like = format!("%{q}%");
        for _ in 0..5 {
            args.push(SqlValue::Text(like.clone()));
        }
    }
    for (column, value) in [
        ("category", query.category.as_deref()),
        ("brand", query.brand.as_deref()),
        ("asset_status", query.asset_status.as_deref()),
        ("device_status", query.device_status.as_deref()),
        ("user_department", query.department.as_deref()),
        ("location", query.location.as_deref()),
    ] {
        let values = split_filter_values(value);
        if values.is_empty() {
            continue;
        }
        if column == "location" {
            let mut parts = Vec::new();
            for item in values {
                if let Some(prefix) = item.strip_prefix("prefix:") {
                    parts.push("(location=? OR location LIKE ?)".to_string());
                    args.push(SqlValue::Text(prefix.to_string()));
                    args.push(SqlValue::Text(format!("{prefix}/%")));
                } else {
                    parts.push("location=?".to_string());
                    args.push(SqlValue::Text(item));
                }
            }
            clauses.push(format!("({})", parts.join(" OR ")));
        } else {
            clauses.push(format!(
                "{column} IN ({})",
                std::iter::repeat_n("?", values.len())
                    .collect::<Vec<_>>()
                    .join(",")
            ));
            args.extend(values.into_iter().map(SqlValue::Text));
        }
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    Ok((where_sql, args))
}

pub async fn list_assets(
    State(state): State<AppState>,
    JsonQuery(query): JsonQuery<AssetQuery>,
) -> Result<Json<Value>, ApiError> {
    let page = query.page.unwrap_or(1);
    let page_size = query.page_size.unwrap_or(20);
    if page < 1 || !(1..=MAX_PAGE_SIZE).contains(&page_size) {
        return Err(ApiError::bad_request("分页参数无效"));
    }
    let (where_sql, args) = build_asset_filter(&query)?;
    let generation = query.generation;
    let result = state
        .with_database(move |db| {
            let mut current: Option<i64> = db.query_row(
                "SELECT MAX(id) FROM it_asset_sync_runs WHERE status='success'",
                [],
                |row| row.get(0),
            )?;
            if let Some(value) = current {
                let present: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM it_assets WHERE last_seen_run_id=?1 AND sync_presence='present')",
                    params![value],
                    |row| row.get(0),
                )?;
                if !present {
                    current = None;
                }
            }
            if generation.is_some() && generation != current {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "资产数据已更新，请从第一页重新读取",
                ));
            }
            let total: i64 = db.query_row(
                &format!("SELECT count(*) FROM it_assets{where_sql}"),
                params_from_iter(args.iter()),
                |row| row.get(0),
            )?;
            let mut page_args = args.clone();
            page_args.push(SqlValue::Integer(page_size));
            page_args.push(SqlValue::Integer((page - 1) * page_size));
            let mut statement = db.prepare(&format!(
                "SELECT {ASSET_COLUMNS} FROM it_assets{where_sql} ORDER BY asset_name, epandian_id LIMIT ? OFFSET ?"
            ))?;
            let rows = statement
                .query_map(params_from_iter(page_args.iter()), map_asset_view)?
                .collect::<Result<Vec<_>, _>>()?;
            let ids: Vec<String> = rows.iter().map(|row| row.epandian_id.clone()).collect();
            let links = crate::linkage::asset_links_for(db, &ids)?;
            let items: Vec<Value> = rows
                .into_iter()
                .map(|row| {
                    let link = links.get(&row.epandian_id).cloned().unwrap_or(Value::Null);
                    let mut value = serde_json::to_value(row).unwrap_or(Value::Null);
                    if let Some(object) = value.as_object_mut() {
                        object.insert("linkage".into(), link);
                    }
                    value
                })
                .collect();
            Ok(json!({"total": total, "generation": current, "items": items}))
        })
        .await?;
    Ok(Json(result))
}

pub async fn asset_detail(
    State(state): State<AppState>,
    axum::extract::Path(epandian_id): axum::extract::Path<String>,
) -> Result<Json<Value>, ApiError> {
    let result = state
        .with_database(move |db| {
            let row: Option<(AssetView, String)> = db
                .query_row(
                    &format!(
                        "SELECT {ASSET_COLUMNS}, raw_json FROM it_assets WHERE epandian_id=?1"
                    ),
                    params![epandian_id],
                    |row| {
                        let raw: String = row.get(22)?;
                        Ok((map_asset_view(row)?, raw))
                    },
                )
                .optional()?;
            let Some((view, raw_json)) = row else {
                return Err(ApiError::not_found("资产"));
            };
            let mut value = serde_json::to_value(view).map_err(ApiError::internal)?;
            let raw = serde_json::from_str::<Value>(&raw_json).unwrap_or(Value::Null);
            let relation = crate::linkage::asset_relation(db, &epandian_id)?;
            if let Some(object) = value.as_object_mut() {
                object.insert("raw".into(), raw);
                object.insert("linkage".into(), relation);
            }
            Ok(value)
        })
        .await?;
    Ok(Json(result))
}

pub async fn filters(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let result = state
        .with_database(|db| {
            let mut output = serde_json::Map::new();
            for (key, column) in [
                ("categories", "category"),
                ("brands", "brand"),
                ("asset_statuses", "asset_status"),
                ("device_statuses", "device_status"),
                ("departments", "user_department"),
                ("locations", "location"),
            ] {
                let mut statement = db.prepare(&format!(
                    "SELECT DISTINCT {column} FROM it_assets WHERE {column} IS NOT NULL AND {column}<>'' ORDER BY {column}"
                ))?;
                let values = statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                output.insert(key.into(), json!(values));
            }
            Ok(Value::Object(output))
        })
        .await?;
    Ok(Json(result))
}

pub async fn dashboard(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let result = state
        .with_database(|db| {
            let group = |column: &str, limit: i64| -> Result<Vec<Value>, ApiError> {
                let mut statement = db.prepare(&format!(
                    "SELECT COALESCE({column},'未填写'), count(*) FROM it_assets GROUP BY {column} ORDER BY count(*) DESC LIMIT ?1"
                ))?;
                let rows = statement
                    .query_map(params![limit], |row| {
                        Ok(json!({"name": row.get::<_, String>(0)?, "value": row.get::<_, i64>(1)?}))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            };
            let total: i64 = db.query_row("SELECT count(*) FROM it_assets", [], |row| row.get(0))?;
            let used: i64 = db.query_row(
                "SELECT count(*) FROM it_assets WHERE asset_status LIKE '%领用%' OR (user_name IS NOT NULL AND user_name<>'')",
                [],
                |row| row.get(0),
            )?;
            let normal: i64 = db.query_row(
                "SELECT count(*) FROM it_assets WHERE device_status='正常'",
                [],
                |row| row.get(0),
            )?;
            let purchase_years = {
                let mut statement = db.prepare(
                    "SELECT CASE WHEN purchase_date GLOB '[0-9][0-9][0-9][0-9]*' THEN substr(purchase_date,1,4) ELSE '' END AS y, count(*)
                     FROM it_assets GROUP BY y ORDER BY y",
                )?;
                let rows = statement
                    .query_map([], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                let mut years: Vec<Value> = Vec::new();
                let mut unknown = 0_i64;
                for (year, count) in rows {
                    if year.is_empty() {
                        unknown += count;
                    } else {
                        years.push(json!({"name": format!("{year}年"), "value": count}));
                    }
                }
                if unknown > 0 {
                    years.push(json!({"name": "未填写", "value": unknown}));
                }
                years
            };
            Ok(json!({
                "total": total,
                "used": used,
                "normal": normal,
                "unassigned": total - used,
                "categories": group("category", 15)?,
                "brands": group("brand", 10)?,
                "asset_statuses": group("asset_status", 10)?,
                "device_statuses": group("device_status", 10)?,
                "departments": group("user_department", 12)?,
                "locations": group("location", 12)?,
                "purchase_years": purchase_years,
            }))
        })
        .await?;
    Ok(Json(result))
}

#[derive(Serialize)]
struct RunView {
    id: i64,
    started_at: Option<String>,
    finished_at: Option<String>,
    status: Option<String>,
    fetched: i64,
    kept: i64,
    error: Option<String>,
}

fn map_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<RunView> {
    Ok(RunView {
        id: row.get(0)?,
        started_at: row.get(1)?,
        finished_at: row.get(2)?,
        status: row.get(3)?,
        fetched: row.get(4)?,
        kept: row.get(5)?,
        error: row.get(6)?,
    })
}

const RUN_COLUMNS: &str =
    "id, started_at, finished_at, status, COALESCE(fetched,0), COALESCE(kept,0), error";

pub async fn list_sync_runs(
    State(state): State<AppState>,
    JsonQuery(query): JsonQuery<LimitQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let items: Vec<Value> = state
        .with_database(move |db| {
            let mut statement = db.prepare(&format!(
                "SELECT {RUN_COLUMNS} FROM it_asset_sync_runs ORDER BY id DESC LIMIT ?1"
            ))?;
            let rows = statement
                .query_map(params![limit], map_run)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows
                .into_iter()
                .map(|row| serde_json::to_value(row).unwrap_or(Value::Null))
                .collect())
        })
        .await?;
    Ok(Json(json!(items)))
}

fn last_sync(db: &Connection) -> Result<Option<RunView>, ApiError> {
    Ok(db
        .query_row(
            &format!("SELECT {RUN_COLUMNS} FROM it_asset_sync_runs ORDER BY id DESC LIMIT 1"),
            [],
            map_run,
        )
        .optional()?)
}

pub async fn stats_value(state: &AppState) -> Result<Value, ApiError> {
    let config = state.it_assets.clone();
    let result = state
        .with_database(move |db| {
            let asset_count: i64 =
                db.query_row("SELECT count(*) FROM it_assets", [], |row| row.get(0))?;
            let latest = last_sync(db)?;
            let last_success: Option<Value> = db
                .query_row(
                    "SELECT id, finished_at FROM it_asset_sync_runs WHERE status='success' ORDER BY id DESC LIMIT 1",
                    [],
                    |row| {
                        Ok(json!({
                            "id": row.get::<_, i64>(0)?,
                            "finished_at": row.get::<_, Option<String>>(1)?,
                        }))
                    },
                )
                .optional()?;
            let mut presence = serde_json::Map::new();
            let mut statement =
                db.prepare("SELECT sync_presence, count(*) FROM it_assets GROUP BY sync_presence")?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (key, value) = row?;
                presence.insert(key, json!(value));
            }
            let settings = load_settings(db)?;
            let next = {
                let stored = stored_next_run(db)?;
                if stored > 0 {
                    stored
                } else {
                    compute_next(unix_seconds(), &settings)
                }
            };
            Ok((
                asset_count,
                latest,
                last_success,
                presence,
                settings,
                next,
            ))
        })
        .await?;
    let (asset_count, latest, last_success, presence, settings, next) = result;
    Ok(json!({
        "asset_count": asset_count,
        "last_sync": latest.map(|run| serde_json::to_value(run).unwrap_or(Value::Null)).unwrap_or(Value::Null),
        "last_success": last_success.unwrap_or(Value::Null),
        "presence": presence,
        "schedule": schedule_label(&settings),
        "next_run_at": format_iso(next),
        "configured": config.configured(),
        "root_category_code": config.root_category_code,
        "person_lookup": config.person_lookup_url.as_deref().is_some_and(|url| !url.is_empty()),
        "api_base": config.base_url(),
    }))
}

pub async fn stats(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    Ok(Json(stats_value(&state).await?))
}

pub async fn get_sync_settings(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let config = state.it_assets.clone();
    let result = state
        .with_database(move |db| {
            let settings = load_settings(db)?;
            let stored = stored_next_run(db)?;
            let next = if stored > 0 {
                stored
            } else {
                compute_next(unix_seconds(), &settings)
            };
            let last = last_sync(db)?;
            Ok(json!({
                "settings": settings,
                "schedule": schedule_label(&settings),
                "next_run_at": format_iso(next),
                "last_sync": last.map(|run| serde_json::to_value(run).unwrap_or(Value::Null)).unwrap_or(Value::Null),
                "configured": config.configured(),
            }))
        })
        .await?;
    Ok(Json(result))
}

#[derive(Deserialize)]
pub struct SyncSettingsInput {
    frequency: Option<String>,
    weekday: Option<String>,
    hour: Option<Value>,
    minute: Option<Value>,
}

pub async fn put_sync_settings(
    State(state): State<AppState>,
    Json(input): Json<SyncSettingsInput>,
) -> Result<Json<Value>, ApiError> {
    let frequency = input.frequency.unwrap_or_default();
    let weekday = input.weekday.unwrap_or_default();
    let hour = input.hour.unwrap_or(Value::Null);
    let minute = input.minute.unwrap_or(Value::Null);
    let settings = normalize_settings(&frequency, &weekday, &hour, &minute)
        .map_err(|message| ApiError::bad_request(format!("同步频率、日期或时间无效：{message}")))?;
    let now = unix_seconds();
    let next = compute_next(now, &settings);
    let normalized = settings.clone();
    state
        .with_database(move |db| {
            save_settings(db, &normalized, next)?;
            audit(
                db,
                "it_assets.sync_settings",
                &normalized.frequency,
                &format!(
                    "{:02}:{:02} {}",
                    normalized.hour.parse::<u32>().unwrap_or(0),
                    normalized.minute.parse::<u32>().unwrap_or(0),
                    normalized.weekday
                ),
            )?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({
        "settings": settings,
        "schedule": schedule_label(&settings),
        "next_run_at": format_iso(next),
    })))
}

pub async fn trigger_sync(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    Ok(Json(run_manual_sync(&state).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::sync::Mutex;

    fn temp_db() -> (tempfile::TempDir, Connection) {
        let temp = tempfile::tempdir().unwrap();
        let db = crate::db::open(&temp.path().join("test.db")).unwrap();
        (temp, db)
    }

    fn settings(frequency: &str, hour: &str, minute: &str, weekday: &str) -> SyncSettings {
        normalize_settings(
            frequency,
            weekday,
            &Value::String(hour.into()),
            &Value::String(minute.into()),
        )
        .unwrap()
    }

    #[test]
    fn 同步设置校验与默认值() {
        assert_eq!(SyncSettings::default(), settings("daily", "8", "0", "mon"));
        assert!(normalize_settings("hourly", "mon", &json!("8"), &json!("0")).is_err());
        assert!(normalize_settings("daily", "mon", &json!(24), &json!("0")).is_err());
        assert!(normalize_settings("daily", "mon", &json!("8"), &json!("60")).is_err());
        assert!(normalize_settings("weekly", "xyz", &json!("8"), &json!("0")).is_err());
        assert_eq!(
            normalize_settings("weekly", "fri", &json!("9"), &json!(30)).unwrap(),
            settings("weekly", "9", "30", "fri")
        );
    }

    #[test]
    fn 计划标签与下一次执行时间按上海时区计算() {
        // 2026-12-22 20:00:00 +08:00
        let now = DateTime::parse_from_rfc3339("2026-12-22T20:00:00+08:00")
            .unwrap()
            .timestamp();
        let daily = settings("daily", "8", "0", "mon");
        assert_eq!(
            format_iso(compute_next(now, &daily)),
            "2026-12-23T08:00:00+08:00"
        );
        assert_eq!(schedule_label(&daily), "每天 08:00（Asia/Shanghai）");
        // 2026-12-22 是周二，下一个周五为 12-25。
        let weekly = settings("weekly", "9", "30", "fri");
        assert_eq!(
            format_iso(compute_next(now, &weekly)),
            "2026-12-25T09:30:00+08:00"
        );
        assert_eq!(schedule_label(&weekly), "每周五 09:30（Asia/Shanghai）");
        // 当天时间已过则顺延到下周同一天。
        let passed = DateTime::parse_from_rfc3339("2026-12-25T10:00:00+08:00")
            .unwrap()
            .timestamp();
        assert_eq!(
            format_iso(compute_next(passed, &weekly)),
            "2027-01-01T09:30:00+08:00"
        );
        // 最后一分钟仍可触发：精确等于当前时间的候选不重复触发。
        let exact = DateTime::parse_from_rfc3339("2026-12-23T08:00:00+08:00")
            .unwrap()
            .timestamp();
        assert_eq!(
            format_iso(compute_next(exact, &daily)),
            "2026-12-24T08:00:00+08:00"
        );
    }

    #[test]
    fn 分类归属只接受_it_根分类及后代() {
        let root = json!({"categoryId": "1", "categoryCode": "C0100", "parentCategoryCode": ""});
        let child =
            json!({"categoryId": "2", "categoryCode": "C0101", "parentCategoryCode": "C0100"});
        let other = json!({"categoryId": "3", "categoryCode": "C0900", "parentCategoryCode": ""});
        let mut by_id = HashMap::new();
        let mut by_code = HashMap::new();
        for item in [&root, &child, &other] {
            by_id.insert(string_value(&item["categoryId"]), item.clone());
            by_code.insert(string_value(&item["categoryCode"]), item.clone());
        }
        assert!(is_it_category(
            &json!({"categoryId": "1"}),
            &by_id,
            &by_code,
            "C0100"
        ));
        assert!(is_it_category(
            &json!({"categoryId": "2"}),
            &by_id,
            &by_code,
            "C0100"
        ));
        assert!(!is_it_category(
            &json!({"categoryId": "3"}),
            &by_id,
            &by_code,
            "C0100"
        ));
        assert!(!is_it_category(
            &json!({"categoryId": "999"}),
            &by_id,
            &by_code,
            "C0100"
        ));
        // 循环父级不会死循环。
        let cyclic = json!({"categoryId": "4", "categoryCode": "C4", "parentCategoryCode": "C4"});
        let mut cyclic_by_id = HashMap::new();
        let mut cyclic_by_code = HashMap::new();
        cyclic_by_id.insert("4".to_string(), cyclic.clone());
        cyclic_by_code.insert("C4".to_string(), cyclic);
        assert!(!is_it_category(
            &json!({"categoryId": "4"}),
            &cyclic_by_id,
            &cyclic_by_code,
            "C0100"
        ));
    }

    #[test]
    fn 资产状态判定只接受零值() {
        assert!(has_active_data_status(&json!({"dataStatus": 0})));
        assert!(has_active_data_status(&json!({"dataStatus": 0.0})));
        assert!(!has_active_data_status(&json!({"dataStatus": 1})));
        assert!(!has_active_data_status(&json!({})));
    }

    #[test]
    fn 查询筛选构造与转义() {
        let query = AssetQuery {
            q: Some("电脑".into()),
            category: Some("笔记本,台式机".into()),
            location: Some("prefix:总部/一楼,prefix:分部".into()),
            presence: Some("present".into()),
            ..Default::default()
        };
        let (sql, args) = build_asset_filter(&query).unwrap();
        assert!(sql.contains("sync_presence=?"));
        assert!(sql.contains("asset_name LIKE ? OR asset_code LIKE ?"));
        assert!(sql.contains("epandian_id LIKE ?"));
        assert!(sql.contains("category IN (?,?)"));
        assert!(sql.contains("(location=? OR location LIKE ?)"));
        assert_eq!(args.len(), 1 + 5 + 2 + 4);
        assert!(
            build_asset_filter(&AssetQuery {
                presence: Some("deleted".into()),
                ..Default::default()
            })
            .is_err()
        );
    }

    #[test]
    fn 建表可重复执行且保留历史批次() {
        let (_temp, db) = temp_db();
        crate::assets::migrate(&db).unwrap();
        crate::assets::migrate(&db).unwrap();
        let names: Vec<String> = {
            let mut statement = db
                .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name LIKE 'it_asset%' ORDER BY name")
                .unwrap();
            statement
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<Vec<String>, _>>()
                .unwrap()
        };
        assert_eq!(
            names,
            vec![
                "it_asset_person_cache",
                "it_asset_settings",
                "it_asset_sync_runs",
                "it_assets"
            ]
        );
        // 启动清理把遗留 running 批次标记失败。
        db.execute(
            "INSERT INTO it_asset_sync_runs(started_at,status) VALUES('now','running')",
            [],
        )
        .unwrap();
        crate::assets::migrate(&db).unwrap();
        let status: String = db
            .query_row(
                "SELECT status FROM it_asset_sync_runs ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(status, "failed");
    }

    #[derive(Clone)]
    struct MockState {
        pages: Arc<Mutex<Vec<Value>>>,
        categories: Arc<Vec<Value>>,
    }

    async fn mock_token() -> Json<Value> {
        Json(json!({"code": 0, "data": "mock-token"}))
    }

    async fn mock_assets(State(state): State<MockState>) -> Json<Value> {
        let mut guard = state.pages.lock().await;
        Json(
            guard
                .pop()
                .unwrap_or_else(|| json!({"code": 0, "data": {"totalSize": 4, "dataList": []}})),
        )
    }

    async fn mock_categories(State(state): State<MockState>) -> Json<Value> {
        Json(json!({
            "code": 0,
            "data": {"totalSize": state.categories.len(), "dataList": state.categories.as_ref()}
        }))
    }

    async fn mock_state() -> (tempfile::TempDir, AppState, Arc<Mutex<Vec<Value>>>) {
        let pages = Arc::new(Mutex::new(vec![
            json!({"code": 0, "data": {"totalSize": 4, "dataList": [
                {"id": 1, "dataStatus": 0, "categoryId": "10", "assetName": "笔记本", "assetCode": "PC-1", "serialNo": "SN001", "deviceBrand": "ThinkPad", "deviceModel": "X1", "arrivalDate": "2024-03-01", "userName": "张三", "userUnionDepartmentName": "信息部", "unionLocationName": "总部/三楼", "assetStatusString": "领用", "deviceStatusString": "正常"},
                {"id": 2, "dataStatus": 0, "categoryId": "10", "assetName": "台式机", "assetCode": "PC-2", "serialNo": "SN002", "assetStatusString": "库存", "deviceStatusString": "闲置"},
                {"id": 3, "dataStatus": 1, "categoryId": "10", "assetName": "已报废", "assetCode": "PC-3"},
                {"id": 4, "dataStatus": 0, "categoryId": "20", "assetName": "打印机", "assetCode": "PR-1"}
            ]}}),
        ]));
        let categories = Arc::new(vec![
            json!({"categoryId": "10", "categoryCode": "C0100"}),
            json!({"categoryId": "11", "categoryCode": "C0101", "parentCategoryCode": "C0100"}),
            json!({"categoryId": "20", "categoryCode": "C0900"}),
        ]);
        let app = axum::Router::new()
            .route("/auth/getAccessToken", axum::routing::post(mock_token))
            .route(
                "/v1/openAssetCard/pageOpenAllAssetCard",
                axum::routing::post(mock_assets),
            )
            .route(
                "/v1/category/queryCategoryList",
                axum::routing::post(mock_categories),
            )
            .with_state(MockState {
                pages: pages.clone(),
                categories: categories.clone(),
            });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let temp = tempfile::tempdir().unwrap();
        let db = crate::db::open(&temp.path().join("test.db")).unwrap();
        let config = ItAssetsConfig {
            app_id: Some("app".into()),
            app_secret: Some("secret".into()),
            root_category_code: "C0100".into(),
            person_lookup_url: None,
            api_base: Some(format!("http://{address}")),
        };
        (
            temp,
            AppState::new(
                db,
                [0; 32],
                [0; 32],
                config,
                crate::nms::NmsRuntime::ephemeral(),
            ),
            pages,
        )
    }

    #[tokio::test]
    async fn 同步写入资产并标记缺失与生成批次号() {
        let (_temp, state, _pages) = mock_state().await;
        let config = state.it_assets.clone();
        let guard = try_acquire_sync().unwrap();
        let result = sync_locked(&state, &config, "test").await.unwrap();
        drop(guard);
        assert_eq!(result["fetched"], 4);
        assert_eq!(result["kept"], 2);
        let rows: Vec<(String, String, String, Option<String>)> = state
            .with_database(|db| {
                let mut statement = db.prepare(
                    "SELECT epandian_id, sync_presence, asset_code, user_name FROM it_assets ORDER BY epandian_id",
                )?;
                let rows = statement
                    .query_map([], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .await
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (
                    "1".into(),
                    "present".into(),
                    "PC-1".into(),
                    Some("张三".into())
                ),
                ("2".into(), "present".into(), "PC-2".into(), None),
            ]
        );
        let dashboard = dashboard(State(state.clone())).await.unwrap().0;
        assert_eq!(dashboard["total"], 2);
        assert_eq!(dashboard["used"], 1);
        assert_eq!(dashboard["normal"], 1);
        let stored = stored_asset_view(&state).await;
        assert_eq!(stored.len(), 2);
    }

    async fn stored_asset_view(state: &AppState) -> Vec<Value> {
        state
            .with_database(|db| {
                let mut statement = db.prepare(&format!(
                    "SELECT {ASSET_COLUMNS} FROM it_assets ORDER BY epandian_id"
                ))?;
                let rows = statement
                    .query_map([], map_asset_view)?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows
                    .into_iter()
                    .map(|row| serde_json::to_value(row).unwrap_or(Value::Null))
                    .collect())
            })
            .await
            .unwrap()
    }
}
