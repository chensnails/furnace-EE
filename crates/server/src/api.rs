use crate::assets::ItAssetsConfig;
use crate::config::{admin_hash_for, sha256};
use crate::db::{self, ClientDetails, Comparison, SnapshotDetails, TelemetryHistory};
use crate::db_pool::DbPool;
use crate::error::{ApiError, error_body};
use crate::ipam;
use crate::linkage;
use crate::subsystems;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Router, extract::rejection::BytesRejection};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use furnace_protocol::{TelemetryPayload, TelemetryResponse, UploadPayload, UploadResponse};
use rand::RngCore;
use rusqlite::Connection;
use rusqlite::{OptionalExtension, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower_http::compression::CompressionLayer;

mod ant_assets {
    include!(concat!(env!("OUT_DIR"), "/ant_assets.rs"));
}
mod asset_links;

pub const MAX_UPLOAD_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub database: DbPool,
    token_hash: [u8; 32],
    admin_hash: [u8; 32],
    pub(crate) it_assets: ItAssetsConfig,
    pub(crate) nms: crate::nms::NmsRuntime,
}

impl AppState {
    pub fn new(
        connection: Connection,
        token_hash: [u8; 32],
        admin_hash: [u8; 32],
        it_assets: ItAssetsConfig,
        nms: crate::nms::NmsRuntime,
    ) -> Self {
        Self {
            database: DbPool::new(connection, None)
                .map_err(|error| format!("初始化数据库连接池失败：{}", error.message))
                .expect("数据库连接池必须可初始化"),
            token_hash,
            admin_hash,
            it_assets,
            nms,
        }
    }

    pub(crate) async fn with_database<T>(
        &self,
        operation: impl FnOnce(&mut Connection) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError>
    where
        T: Send + 'static,
    {
        let database = self.database.clone();
        tokio::task::spawn_blocking(move || {
            let mut connection = database
                .lock()
                .map_err(|error| ApiError::internal(error.0))?;
            operation(&mut connection)
        })
        .await
        .map_err(|error| ApiError::internal(format!("数据库任务失败：{error}")))?
    }
}

#[derive(Deserialize)]
struct CompareQuery {
    from: i64,
    to: i64,
}

#[derive(Deserialize)]
struct HistoryQuery {
    limit: Option<i64>,
}

#[derive(Deserialize)]
struct StatisticsQuery {
    period: String,
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
}

#[derive(Deserialize)]
struct NoteRequest {
    note: String,
}
#[derive(Deserialize)]
struct AssetOverrideRequest {
    asset_code: String,
    user_name: String,
}
pub(crate) fn canonical_asset_serial(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_uppercase)
        .collect()
}

pub(crate) fn serial_similarity(left: &str, right: &str) -> i64 {
    let left = canonical_asset_serial(left);
    let right = canonical_asset_serial(right);
    if left.is_empty() || right.is_empty() {
        return 0;
    }
    if left == right {
        return 100;
    }
    let short = left.len().min(right.len());
    if short < 8 {
        return 0;
    }
    let common_prefix = left
        .bytes()
        .zip(right.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let common_suffix = left
        .bytes()
        .rev()
        .zip(right.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let distance = levenshtein(&left, &right);
    let base =
        ((1.0 - distance as f64 / left.len().max(right.len()) as f64) * 100.0).round() as i64;
    if common_prefix >= 6 || common_suffix >= 6 {
        base.max(80)
    } else {
        base
    }
}

fn levenshtein(left: &str, right: &str) -> usize {
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (i, a) in left.bytes().enumerate() {
        let mut current = vec![i + 1];
        for (j, b) in right.bytes().enumerate() {
            current.push(
                (previous[j + 1] + 1)
                    .min(current[j] + 1)
                    .min(previous[j] + usize::from(a != b)),
            );
        }
        previous = current;
    }
    previous[right.len()]
}

#[derive(Deserialize)]
struct IdentityMergeRequest {
    source_id: String,
    target_id: String,
}

#[derive(Deserialize)]
struct IdentityDistinctRequest {
    left_id: String,
    right_id: String,
}

#[derive(Deserialize)]
struct CreateProbeKey {
    name: String,
    scope: String,
    server_url: String,
    #[serde(default)]
    auto_update: bool,
}

#[derive(Deserialize)]
struct InstallQuery {
    server_url: String,
}

#[derive(Clone)]
struct ProbeCredential([u8; 32]);

#[derive(Deserialize)]
struct ProbePolicyRequest {
    client_id: String,
    #[serde(default)]
    agent_version: Option<String>,
    /// agnet 上一次更新检查是否成功；旧版本不携带该字段。
    #[serde(default)]
    last_update_ok: Option<bool>,
    #[serde(default)]
    last_update_error: Option<String>,
}
#[derive(Deserialize)]
struct ProbeTasksRequest {
    client_id: String,
}
#[derive(Deserialize)]
struct ProbeTaskResult {
    client_id: String,
    status: String,
    #[serde(default)]
    result: String,
}

#[derive(Deserialize)]
struct ProbeKeySettings {
    auto_update: bool,
}
#[derive(Deserialize)]
struct GithubProxySettings {
    enabled: bool,
    url: String,
}
#[derive(Deserialize)]
struct RecoverProbeKey {
    token: String,
}
#[derive(Deserialize)]
struct GroupRequest {
    name: String,
    #[serde(default)]
    color: String,
}
#[derive(Deserialize)]
struct GroupMemberRequest {
    client_id: String,
}
#[derive(Deserialize)]
struct TagRequest {
    name: String,
    #[serde(default)]
    color: String,
}
#[derive(Deserialize)]
struct TaskRequest {
    kind: String,
    client_ids: Vec<String>,
}
#[derive(Deserialize)]
struct SoftwareBaselineRequest {
    name: String,
    program_name: String,
    #[serde(default)]
    required_version: String,
    mode: String,
}
#[derive(Deserialize)]
struct AlertAckRequest {
    note: String,
}
#[derive(Deserialize, Serialize)]
struct RetentionRequest {
    telemetry_days: u64,
    events_days: u64,
    snapshots_per_device: u64,
}
struct StoredProbeKey {
    name: String,
    scope: String,
    auto_update: bool,
    bound: Option<String>,
    hash: Vec<u8>,
    encrypted: Option<Vec<u8>>,
}
pub(crate) struct JsonPath<T>(pub T);

impl<T, S> FromRequestParts<S> for JsonPath<T>
where
    T: DeserializeOwned + Send,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        Path::<T>::from_request_parts(parts, state)
            .await
            .map(|Path(value)| Self(value))
            .map_err(|_| ApiError::bad_request("路径参数无效"))
    }
}

pub(crate) struct JsonQuery<T>(pub T);

impl<T, S> FromRequestParts<S> for JsonQuery<T>
where
    T: DeserializeOwned + Send,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        Query::<T>::from_request_parts(parts, state)
            .await
            .map(|Query(value)| Self(value))
            .map_err(|_| ApiError::bad_request("查询参数无效"))
    }
}

struct UploadJson(UploadPayload);

impl<S> FromRequest<S> for UploadJson
where
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let content_type = request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        if !content_type
            .split(';')
            .next()
            .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"))
        {
            return Err(ApiError::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "请求 Content-Type 必须为 application/json",
            ));
        }
        let bytes =
            Bytes::from_request(request, state)
                .await
                .map_err(|rejection: BytesRejection| {
                    let status = rejection.status();
                    let message = if status == StatusCode::PAYLOAD_TOO_LARGE {
                        "上传请求体不能超过 8 MiB"
                    } else {
                        "无法读取上传请求体"
                    };
                    ApiError::new(status, message)
                })?;
        let payload = serde_json::from_slice(&bytes)
            .map_err(|error| ApiError::bad_request(format!("上传 JSON 无效：{error}")))?;
        Ok(Self(payload))
    }
}

/// 为 GET JSON 响应生成 ETag，并在 If-None-Match 命中时返回 304，减少轮询重复传输。
fn json_with_etag(headers: &HeaderMap, value: &Value) -> Response {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    let digest = crate::config::sha256(&body);
    let etag = format!(
        "\"{}\"",
        digest
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let matched = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.split(',').any(|item| {
                let item = item.trim();
                item == etag || item == "*" || item.strip_prefix("W/") == Some(etag.as_str())
            })
        });
    if matched {
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response();
    }
    (
        [
            (header::ETAG, etag),
            (header::CONTENT_TYPE, "application/json".to_string()),
        ],
        body,
    )
        .into_response()
}

pub fn router(state: AppState) -> Router {
    let protected = Router::new()
        .route("/upload", post(upload))
        .route("/clients", get(clients))
        .route("/search", get(search))
        .route("/clients/{id}", get(client))
        .route("/clients/{id}/telemetry", get(telemetry_history))
        .route(
            "/clients/{id}/network-statistics/samples",
            get(network_statistics_samples),
        )
        .route("/clients/{id}/changes", get(client_changes))
        .route("/clients/{id}/events", get(client_events))
        .route("/clients/{id}/agent-errors", get(agent_errors))
        .route("/events", get(all_events))
        .route("/alerts", get(active_alerts))
        .route("/software", get(software_inventory))
        .route("/clients/{id}/agnet-status", get(agnet_status))
        .route("/snapshots/{id}", get(snapshot))
        .route("/compare", get(compare))
        .route("/telemetry", post(ingest_telemetry))
        .route("/probe/policy", post(probe_policy))
        .route("/probe/tasks", post(probe_tasks))
        .route("/probe/tasks/{id}/result", post(probe_task_result))
        .route("/probe/asset", get(probe_asset))
        .route("/probe/asset/metadata", get(probe_asset_metadata))
        .route("/update/check", get(crate::update::check))
        .fallback(not_found)
        .method_not_allowed_fallback(not_found)
        .route_layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
        .route_layer(middleware::from_fn_with_state(state.clone(), authenticate));

    // Stable integration surface.  `/api/*` remains compatible with existing
    // agnets; new third-party integrations should target the versioned API.
    let v1 = Router::new()
        .route("/operations/summary", get(operations_summary))
        .route("/clients", get(clients))
        .route("/clients/{id}", get(client))
        .route(
            "/clients/{id}/snapshots/{snapshot_id}",
            get(client_snapshot),
        )
        .route("/clients/{id}/telemetry", get(telemetry_history))
        .route("/clients/{id}/events", get(client_events))
        .route(
            "/clients/{id}/network-statistics/samples",
            get(network_statistics_samples),
        )
        .route("/search", get(search))
        .route("/events", get(all_events))
        .route("/alerts", get(active_alerts))
        .route("/it-assets/assets", get(crate::assets::list_assets))
        .route("/it-assets/assets/{id}", get(crate::assets::asset_detail))
        .route("/it-assets/filters", get(crate::assets::filters))
        .route("/it-assets/dashboard", get(crate::assets::dashboard))
        .route("/it-assets/stats", get(crate::assets::stats))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            authenticate_v1,
        ));

    let admin = Router::new()
        .route("/operations/summary", get(operations_summary))
        .route("/collection-quality", get(collection_quality))
        .route("/identity/candidates", get(identity_candidates))
        .route(
            "/identity/distinct",
            get(identity_distinct).post(create_identity_distinct),
        )
        .route("/identity/distinct/{id}", delete(delete_identity_distinct))
        .route(
            "/identity/merges",
            get(identity_merges).post(create_identity_merge),
        )
        .route("/identity/merges/{id}/undo", post(undo_identity_merge))
        .route("/agnet-proxy", get(get_agnet_proxy).put(set_agnet_proxy))
        .route("/probe-keys", get(list_probe_keys).post(create_probe_key))
        .route("/api-tokens", get(list_api_tokens).post(create_api_token))
        .route("/api-tokens/{id}", delete(revoke_api_token))
        .route("/alert-rules", get(alert_rules).put(save_alert_rules))
        .route("/groups", get(list_groups).post(create_group))
        .route("/groups/{id}", delete(delete_group))
        .route(
            "/groups/{id}/members",
            post(add_group_member).delete(remove_group_member),
        )
        .route("/tags", get(list_tags).post(create_tag))
        .route("/tags/{id}", delete(delete_tag))
        .route(
            "/tags/{id}/members",
            post(add_tag_member).delete(remove_tag_member),
        )
        .route("/tasks", get(list_tasks).post(create_task))
        .route("/tasks/{id}/targets", get(task_targets))
        .route("/tasks/{id}/retry-failed", post(retry_failed_task_targets))
        .route(
            "/software-baselines",
            get(list_software_baselines).post(create_software_baseline),
        )
        .route(
            "/software-baselines/results",
            get(software_baseline_results),
        )
        .route("/software-baselines/{id}", delete(delete_software_baseline))
        .route("/alerts/{client_id}/{kind}/ack", post(acknowledge_alert))
        .route("/alert-history", get(alert_history))
        .route("/audit", get(audit_log))
        .route("/retention", get(retention).put(save_retention))
        .route(
            "/probe-keys/{id}",
            get(probe_key_detail)
                .delete(delete_probe_key)
                .put(update_probe_key),
        )
        .route("/probe-keys/{id}/recover", post(recover_probe_key))
        .route("/clients/{id}", delete(admin_delete_client))
        .route("/clients/{id}/note", put(admin_set_note))
        .route(
            "/clients/{id}/asset-overrides",
            put(admin_set_asset_overrides),
        )
        .route("/assets/components", get(asset_links::list))
        .route("/assets/components/confirm", post(asset_links::confirm))
        .route("/assets/components/unlink", post(asset_links::unlink))
        .route("/assets/source-status", get(asset_links::source_status))
        .route("/assets/source-sync", post(asset_links::source_sync))
        .route("/subsystems", get(subsystems::overview))
        .route("/it-assets/dashboard", get(crate::assets::dashboard))
        .route("/it-assets/stats", get(crate::assets::stats))
        .route("/it-assets/filters", get(crate::assets::filters))
        .route("/it-assets/assets", get(crate::assets::list_assets))
        .route("/it-assets/assets/{id}", get(crate::assets::asset_detail))
        .route("/it-assets/sync-runs", get(crate::assets::list_sync_runs))
        .route(
            "/it-assets/sync-settings",
            get(crate::assets::get_sync_settings).put(crate::assets::put_sync_settings),
        )
        .route("/it-assets/sync", post(crate::assets::trigger_sync))
        .route("/entities/device/{client_id}", get(linkage::device_entity))
        .route("/entities/asset/{epandian_id}", get(linkage::asset_entity))
        .route("/search", get(linkage::search))
        .route("/linkage/reconcile", post(linkage::reconcile_now))
        .route("/linkage/anomalies", get(linkage::anomalies))
        .route(
            "/linkage/anomalies/{id}/ignore",
            post(linkage::ignore_anomaly),
        )
        .route(
            "/linkage/anomalies/{id}/reopen",
            post(linkage::reopen_anomaly),
        )
        .route(
            "/linkage/device-asset",
            post(linkage::confirm_link).delete(linkage::release_link),
        )
        .route(
            "/linkage/device-address",
            post(linkage::bind_address).delete(linkage::release_address),
        )
        .route("/update/install", post(crate::update::install))
        .route("/ipam/dashboard", get(ipam::dashboard))
        .route(
            "/ipam/networks",
            get(ipam::list_networks).post(ipam::create_network),
        )
        .route("/ipam/networks/overlaps", get(ipam::network_overlaps))
        .route(
            "/ipam/networks/{id}",
            put(ipam::update_network).delete(ipam::delete_network),
        )
        .route("/ipam/networks/{id}/scan", post(ipam::scan_sync))
        .route("/ipam/networks/{id}/scan/async", post(ipam::scan_async))
        .route(
            "/ipam/addresses",
            get(ipam::list_addresses).post(ipam::create_address),
        )
        .route("/ipam/addresses/bulk", post(ipam::bulk_update))
        .route(
            "/ipam/addresses/import",
            post(ipam::import_addresses).layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
        )
        .route("/ipam/addresses/export.csv", get(ipam::export_addresses))
        .route("/ipam/addresses/conflicts", get(ipam::address_conflicts))
        .route("/ipam/addresses/{id}", put(ipam::update_address))
        .route("/ipam/tools/subnet", post(ipam::subnet_calculate))
        .route("/ipam/scan/tasks", get(ipam::list_scan_tasks))
        .route("/ipam/scan/tasks/{id}", get(ipam::get_scan_task))
        .route(
            "/ipam/scan/schedules",
            get(ipam::list_schedules).post(ipam::save_schedule),
        )
        .route("/ipam/scan/schedules/{id}", delete(ipam::delete_schedule))
        .route(
            "/ipam/thresholds",
            get(ipam::list_thresholds).post(ipam::save_threshold),
        )
        .route("/ipam/alerts/capacity", get(ipam::capacity_alerts))
        .route("/nms/overview", get(crate::nms::overview))
        .route("/nms/devices", get(crate::nms::list_devices))
        .route("/nms/devices/{id}", get(crate::nms::get_device))
        .route(
            "/nms/devices/{id}/asset",
            put(crate::nms::update_device_asset),
        )
        .route(
            "/nms/devices/{id}/interfaces",
            get(crate::nms::list_interfaces),
        )
        .route("/nms/alerts", get(crate::nms::list_alerts))
        .route("/nms/alerts/{id}/ack", post(crate::nms::ack_alert))
        .route(
            "/nms/unified-alerts",
            get(crate::nms::operations::unified_alerts),
        )
        .route("/nms/operations", get(crate::nms::operations::operations))
        .route(
            "/nms/high-utilization",
            get(crate::nms::operations::high_utilization),
        )
        .route("/nms/links", get(crate::nms::list_links))
        .route("/nms/access", get(crate::nms::lookup_access))
        .route(
            "/nms/devices/{id}/access",
            get(crate::nms::lookup_device_access),
        )
        .route(
            "/nms/settings",
            get(crate::nms::get_settings).put(crate::nms::update_settings),
        )
        .route("/nms/settings/test", post(crate::nms::test_settings))
        .route("/nms/sync", post(crate::nms::sync_now))
        .route("/nms/subnets", get(crate::nms::discovery::discover))
        .route("/nms/subnets/import", post(crate::nms::discovery::import))
        .route("/nms/arp/backfill", post(crate::nms::discovery::backfill))
        .fallback(not_found)
        .method_not_allowed_fallback(not_found)
        // 管理端接口只接收很小的 JSON（备注、更新触发），限制请求体
        .route_layer(DefaultBodyLimit::max(64 * 1024))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            authenticate_admin,
        ));

    Router::new()
        .route("/api/health", get(health))
        .route("/api/openapi.json", get(openapi))
        .route("/api-docs", get(api_docs))
        .route(
            "/api/probe/install/{platform}/{token}",
            get(probe_install_script),
        )
        .nest("/api", protected)
        .nest("/api/v1", v1)
        .nest("/api/admin", admin)
        .route("/", get(index))
        .route("/ant/{*path}", get(ant_asset))
        .fallback(not_found)
        .method_not_allowed_fallback(not_found)
        .with_state(state)
        .layer(CompressionLayer::new())
}

async fn collection_quality(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let result = state.with_database(|db| {
        let mut stmt = db.prepare("SELECT c.client_id,COALESCE(NULLIF(c.note,''),c.hostname,c.client_id),c.last_seen,s.app_version,s.payload_json,p.checked_at,p.update_checked_at,p.update_error FROM clients c LEFT JOIN snapshots s ON s.id=(SELECT id FROM snapshots WHERE client_id=c.client_id ORDER BY id DESC LIMIT 1) LEFT JOIN probe_policy_checks p ON p.client_id=c.client_id WHERE c.deleted_at IS NULL AND c.client_kind='probe'")?;
        let mut groups = std::collections::BTreeMap::<String,(u64,u64,u64,u64,u64,u64)>::new();
        let mut failures = std::collections::BTreeMap::<String,u64>::new();
        let mut devices = Vec::new();
        let records = stmt.query_map([], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,Option<String>>(3)?,row.get::<_,Option<String>>(4)?,row.get::<_,Option<String>>(5)?,row.get::<_,Option<String>>(6)?,row.get::<_,Option<String>>(7)?)))?.collect::<Result<Vec<_>,_>>()?;
        for (id,name,last_seen,version,text,policy_checked_at,update_checked_at,update_error) in records {
            let version = version.unwrap_or_else(|| "未采集".into());
            let group = groups.entry(version.clone()).or_default(); group.0 += 1;
            if update_error.is_some() { group.5 += 1; }
            let has_snapshot = text.is_some();
            let parse_failed = has_snapshot && text.as_deref().is_some_and(|v| serde_json::from_str::<UploadPayload>(v).is_err());
            let payload = text.and_then(|v| serde_json::from_str::<UploadPayload>(&v).ok());
            let mut device = json!({"client_id":id,"name":name,"version":version,"last_seen":last_seen,"snapshot_state":if !has_snapshot {"missing"} else if parse_failed {"invalid"} else {"available"},"policy_checked_at":policy_checked_at,"update_checked_at":update_checked_at,"update_error":update_error});
            if parse_failed { group.2 += 1; }
            if let Some(payload) = payload {
                group.4 += 1;
                let statuses = &payload.hardware.collection_status;
                if !statuses.is_empty() { group.1 += 1; }
                let mut issue_details = std::collections::BTreeMap::<String, String>::new();
                for error in payload.hardware.errors.iter().chain(payload.serials.errors.iter()) {
                    issue_details.insert(error.section.clone(), error.message.clone());
                }
                for status in statuses.iter().filter(|status| matches!(status.state.as_str(), "timeout" | "permission_denied" | "failed" | "partial")) {
                    issue_details.entry(status.section.clone()).or_insert_with(|| status.detail.clone().unwrap_or_else(|| status.state.clone()));
                }
                if !issue_details.is_empty() { group.2 += 1; }
                group.3 = group.3.saturating_add(payload.hardware.elapsed_ms);
                for section in issue_details.keys() { *failures.entry(section.clone()).or_default() += 1; }
                let issues: Vec<Value> = issue_details.into_iter().map(|(section,detail)| json!({"section":section,"detail":detail})).collect();
                device["status_available"] = json!(!statuses.is_empty());
                device["hardware_errors"] = json!(payload.hardware.errors.len());
                device["serial_errors"] = json!(payload.serials.errors.len());
                device["elapsed_ms"] = json!(payload.hardware.elapsed_ms);
                device["collected_at"] = json!(payload.hardware.collected_at);
                device["collection_statuses"] = json!(statuses.iter().map(|status| json!({"section":status.section,"state":status.state,"detail":status.detail})).collect::<Vec<_>>());
                device["collection_issues"] = json!(issues);
            } else {
                device["status_available"] = json!(false);
                device["hardware_errors"] = json!(0);
                device["serial_errors"] = json!(0);
                device["collection_statuses"] = json!([]);
                device["collection_issues"] = json!([]);
            }
            if parse_failed { device["collection_issues"] = json!([{"section":"快照","detail":"数据格式无法解析"}]); }
            devices.push(device);
        }
        let versions: Vec<Value> = groups
            .into_iter()
            .map(|(version, (total, with_status, errors, elapsed, snapshots, update_errors))| {
                json!({
                    "version": version,
                    "devices": total,
                    "with_status": with_status,
                    "with_errors": errors,
                    "update_errors": update_errors,
                    "average_elapsed_ms": elapsed.checked_div(snapshots),
                })
            })
            .collect();
        let errors: Vec<Value> = failures.into_iter().map(|(section,count)| json!({"section":section,"count":count})).collect();
        Ok(json!({"versions":versions,"errors":errors,"devices":devices}))
    }).await?;
    Ok(Json(result))
}

async fn openapi() -> Json<Value> {
    Json(json!({
        "openapi":"3.1.0",
        "info":{"title":"Furnace EE API","version":"v1","description":"使用 Web 中创建的只读 API 令牌访问。管理操作需要管理员凭据。"},
        "servers":[{"url":"/api/v1"}],
        "paths":{
          "/clients":{"get":{"summary":"设备列表","security":[{"bearerAuth":[]}]}},
          "/clients/{id}":{"get":{"summary":"设备详情","security":[{"bearerAuth":[]}]}},
          "/clients/{id}/snapshots/{snapshot_id}":{"get":{"summary":"完整快照（硬件、序列号、网络及所有采集字段）","security":[{"bearerAuth":[]}]}},
          "/clients/{id}/telemetry":{"get":{"summary":"遥测历史","security":[{"bearerAuth":[]}]}},
          "/clients/{id}/events":{"get":{"summary":"设备事件","security":[{"bearerAuth":[]}]}},
          "/clients/{id}/network-statistics/samples":{"get":{"summary":"网络统计","security":[{"bearerAuth":[]}]}},
          "/search":{"get":{"summary":"历史与最新快照搜索","security":[{"bearerAuth":[]}]}},
          "/events":{"get":{"summary":"全局事件","security":[{"bearerAuth":[]}]}},
          "/alerts":{"get":{"summary":"当前告警","security":[{"bearerAuth":[]}]}},
          "/operations/summary":{"get":{"summary":"终端运维健康汇总","security":[{"bearerAuth":[]}]}}
        },
        "components":{"securitySchemes":{"bearerAuth":{"type":"http","scheme":"bearer","bearerFormat":"Furnace server token"}}}
    }))
}

async fn authenticate_v1(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let credential = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
        .map(|(_, token)| token.to_owned());
    if let Some(token) = credential {
        let hash = sha256(token.as_bytes());
        let valid = state
            .with_database(move |db| {
                Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM api_tokens WHERE token_hash=?1 AND revoked_at IS NULL)",
            params![hash.as_slice()], |row| row.get::<_, bool>(0))?)
            })
            .await
            .unwrap_or(false);
        if valid {
            return next.run(request).await;
        }
    }
    // Preserve existing server-token and administrator compatibility.
    authenticate(State(state), request, next).await
}

#[derive(Deserialize)]
struct CreateApiToken {
    name: String,
}

async fn list_api_tokens(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let items = state.with_database(|db| {
        let mut stmt = db.prepare("SELECT id,name,created_at,revoked_at FROM api_tokens ORDER BY id DESC")?;
        let rows = stmt.query_map([], |row| Ok(json!({"id":row.get::<_, i64>(0)?,"name":row.get::<_, String>(1)?,"created_at":row.get::<_, String>(2)?,"revoked_at":row.get::<_, Option<String>>(3)?})))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }).await?;
    Ok(Json(json!({"items":items})))
}

async fn create_api_token(
    State(state): State<AppState>,
    Json(request): Json<CreateApiToken>,
) -> Result<impl IntoResponse, ApiError> {
    let name = request.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(ApiError::bad_request("令牌名称须为 1–80 个字符"));
    }
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    let token = format!(
        "furnace_{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    );
    let hash = sha256(token.as_bytes());
    let id = state
        .with_database(move |db| {
            db.execute(
                "INSERT INTO api_tokens(name,token_hash,created_at) VALUES(?1,?2,?3)",
                params![name, hash.as_slice(), chrono::Utc::now().to_rfc3339()],
            )?;
            Ok(db.last_insert_rowid())
        })
        .await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"id":id,"token":token})),
    ))
}

async fn revoke_api_token(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    let updated = state
        .with_database(move |db| {
            Ok(db.execute(
                "UPDATE api_tokens SET revoked_at=?1 WHERE id=?2 AND revoked_at IS NULL",
                params![chrono::Utc::now().to_rfc3339(), id],
            )?)
        })
        .await?;
    if updated == 0 {
        return Err(ApiError::bad_request("令牌不存在或已撤销"));
    }
    Ok(Json(json!({"ok":true})))
}

async fn api_docs() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        include_str!("../static/api-docs.html"),
    )
}

/// 探针任务接口（`/api/probe/tasks` 与 `/api/probe/tasks/{id}/result`）使用探针密钥鉴权，
/// 与上传、遥测、策略、资产下载等探针入口保持一致，不要求管理员会话或主令牌。
fn matches_probe_tasks_path(path: &str) -> bool {
    let rest = path.strip_prefix("/api").unwrap_or(path);
    rest == "/probe/tasks"
        || rest.strip_prefix("/probe/tasks/").is_some_and(|tail| {
            tail.strip_suffix("/result")
                .is_some_and(|id| !id.is_empty() && !id.contains('/'))
        })
}

async fn authenticate(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    let authorized = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .is_some_and(|(scheme, credential)| {
            (scheme.eq_ignore_ascii_case("Bearer")
                && constant_time_hash(credential, &state.token_hash))
                || (scheme.eq_ignore_ascii_case("Basic")
                    && constant_time(&admin_credential_hash(credential), &state.admin_hash))
        });
    let path = request.uri().path();
    let probe_post = request.method() == axum::http::Method::POST
        && (matches!(
            path,
            "/api/upload"
                | "/api/telemetry"
                | "/api/probe/policy"
                | "/upload"
                | "/telemetry"
                | "/probe/policy"
        ) || matches_probe_tasks_path(path));
    let probe_get = request.method() == axum::http::Method::GET
        && matches!(
            path,
            "/api/probe/asset"
                | "/api/probe/asset/metadata"
                | "/probe/asset"
                | "/probe/asset/metadata"
        );
    if !authorized && (probe_post || probe_get) {
        let credential = request
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split_once(' '))
            .filter(|(s, _)| s.eq_ignore_ascii_case("Bearer"))
            .map(|(_, v)| v.to_owned());
        if let Some(credential) = credential {
            let hash = sha256(credential.as_bytes());
            let encryption_key = state.token_hash;
            let exists = state
                .with_database(move |db| {
                    let stored = db
                        .query_row(
                            "SELECT encrypted_token FROM probe_keys WHERE token_hash=?1",
                            params![hash.as_slice()],
                            |row| row.get::<_, Option<Vec<u8>>>(0),
                        )
                        .optional()?;
                    if let Some(stored) = stored {
                        if stored.as_deref().is_none_or(|value| {
                            decrypt_probe_token(&encryption_key, &hash, value).is_err()
                        }) && let Ok(encrypted) =
                            encrypt_probe_token(&encryption_key, &credential)
                        {
                            db.execute(
                                "UPDATE probe_keys SET encrypted_token=?1 WHERE token_hash=?2",
                                params![encrypted, hash.as_slice()],
                            )?;
                        }
                        return Ok(true);
                    }
                    Ok(false)
                })
                .await
                .unwrap_or(false);
            if exists {
                request.extensions_mut().insert(ProbeCredential(hash));
                return next.run(request).await;
            }
        }
    }
    if authorized {
        next.run(request).await
    } else {
        let mut response = ApiError::unauthorized().into_response();
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            axum::http::HeaderValue::from_static("Bearer"),
        );
        response
    }
}

async fn authenticate_admin(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let authorized = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Basic"))
        .is_some_and(|(_, credential)| {
            constant_time(&admin_credential_hash(credential), &state.admin_hash)
        });
    if authorized {
        next.run(request).await
    } else {
        ApiError::new(StatusCode::UNAUTHORIZED, "用户名或密码错误").into_response()
    }
}

/// 解码 `Basic base64(user:password)` 并计算与配置一致的凭据摘要。
fn admin_credential_hash(credential: &str) -> [u8; 32] {
    let decoded = STANDARD.decode(credential.trim()).ok();
    let text = decoded.and_then(|raw| String::from_utf8(raw).ok());
    match text.as_deref().and_then(|value| value.split_once(':')) {
        Some((user, password)) => admin_hash_for(user, password),
        None => [0_u8; 32],
    }
}

fn constant_time(actual: &[u8; 32], expected: &[u8; 32]) -> bool {
    actual
        .iter()
        .zip(expected)
        .fold(0_u8, |difference, (left, right)| {
            difference | (left ^ right)
        })
        == 0
}

fn constant_time_hash(token: &str, expected: &[u8; 32]) -> bool {
    let actual = sha256(token.as_bytes());
    actual
        .iter()
        .zip(expected)
        .fold(0_u8, |difference, (left, right)| {
            difference | (left ^ right)
        })
        == 0
}

fn probe_secret_key(server_token_hash: &[u8; 32]) -> Result<ring::aead::LessSafeKey, ApiError> {
    let mut material = b"furnace-ee probe key encryption v1\0".to_vec();
    material.extend_from_slice(server_token_hash);
    let key = sha256(&material);
    let unbound = ring::aead::UnboundKey::new(&ring::aead::AES_256_GCM, &key)
        .map_err(|_| ApiError::internal("无法初始化密钥加密"))?;
    Ok(ring::aead::LessSafeKey::new(unbound))
}

fn encrypt_probe_token(server_token_hash: &[u8; 32], token: &str) -> Result<Vec<u8>, ApiError> {
    let key = probe_secret_key(server_token_hash)?;
    let mut nonce = [0u8; 12];
    rand::rng().fill_bytes(&mut nonce);
    let mut ciphertext = token.as_bytes().to_vec();
    key.seal_in_place_append_tag(
        ring::aead::Nonce::assume_unique_for_key(nonce),
        ring::aead::Aad::from(sha256(token.as_bytes())),
        &mut ciphertext,
    )
    .map_err(|_| ApiError::internal("无法加密密钥"))?;
    let mut result = nonce.to_vec();
    result.extend_from_slice(&ciphertext);
    Ok(result)
}

fn decrypt_probe_token(
    server_token_hash: &[u8; 32],
    hash: &[u8],
    encrypted: &[u8],
) -> Result<String, ApiError> {
    let (nonce, ciphertext) = encrypted
        .split_at_checked(12)
        .ok_or_else(|| ApiError::internal("密钥数据无效"))?;
    let nonce: [u8; 12] = nonce
        .try_into()
        .map_err(|_| ApiError::internal("密钥数据无效"))?;
    let mut buffer = ciphertext.to_vec();
    let plaintext = probe_secret_key(server_token_hash)?
        .open_in_place(
            ring::aead::Nonce::assume_unique_for_key(nonce),
            ring::aead::Aad::from(hash),
            &mut buffer,
        )
        .map_err(|_| ApiError::internal("无法解密密钥，请检查服务端令牌是否变化"))?;
    let token = std::str::from_utf8(plaintext)
        .map_err(|_| ApiError::internal("密钥数据无效"))?
        .to_owned();
    if sha256(token.as_bytes()).as_slice() != hash {
        return Err(ApiError::internal("密钥校验失败"));
    }
    Ok(token)
}

fn authorize_probe(db: &mut Connection, hash: &[u8; 32], client_id: &str) -> Result<(), ApiError> {
    let key: Option<(i64, String, Option<String>)> = db
        .query_row(
            "SELECT id, scope, bound_client_id FROM probe_keys WHERE token_hash=?1",
            params![hash.as_slice()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((id, scope, bound)) = key else {
        return Err(ApiError::unauthorized());
    };
    if scope == "single" && bound.as_deref().is_some_and(|value| value != client_id) {
        return Err(ApiError::unauthorized());
    }
    let desktop: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM clients WHERE client_id=?1 AND client_kind != 'probe') AND NOT EXISTS(SELECT 1 FROM probe_key_clients WHERE client_id=?1 AND key_id=?2)",
        params![client_id, id],
        |row| row.get(0),
    )?;
    if desktop {
        return Err(ApiError::unauthorized());
    }
    let belongs_to_another_key: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM probe_key_clients WHERE client_id=?1 AND key_id != ?2)",
        params![client_id, id],
        |row| row.get(0),
    )?;
    if belongs_to_another_key {
        return Err(ApiError::unauthorized());
    }
    if scope == "single" {
        db.execute(
            "UPDATE probe_keys SET bound_client_id=?1 WHERE id=?2 AND bound_client_id IS NULL",
            params![client_id, id],
        )?;
    }
    db.execute(
        "INSERT OR IGNORE INTO probe_key_clients(key_id, client_id) VALUES(?1, ?2)",
        params![id, client_id],
    )?;
    Ok(())
}

async fn list_probe_keys(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let keys = state.with_database(|db| {
        let mut stmt = db.prepare("SELECT k.id,k.name,k.scope,k.bound_client_id,k.created_at,COUNT(c.client_id),k.auto_update,k.encrypted_token IS NOT NULL FROM probe_keys k LEFT JOIN probe_key_clients c ON c.key_id=k.id GROUP BY k.id ORDER BY k.id DESC")?;
        let rows = stmt.query_map([], |r| Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"scope":r.get::<_,String>(2)?,"bound_client_id":r.get::<_,Option<String>>(3)?,"created_at":r.get::<_,String>(4)?,"device_count":r.get::<_,i64>(5)?,"auto_update":r.get::<_,bool>(6)?,"recoverable":r.get::<_,bool>(7)?})))?.collect::<Result<Vec<_>,_>>()?;
        Ok(rows)
    }).await?;
    Ok(Json(json!({"keys": keys})))
}

fn proxy_from_db(db: &Connection) -> Result<(bool, String), ApiError> {
    let value: Option<String> = db
        .query_row(
            "SELECT value FROM meta WHERE key='agnet_github_proxy'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    match value {
        Some(value) => {
            let settings: GithubProxySettings =
                serde_json::from_str(&value).map_err(ApiError::internal)?;
            Ok((settings.enabled, settings.url))
        }
        None => Ok((false, "https://proxy.9610000.xyz".into())),
    }
}

async fn get_agnet_proxy(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let (enabled, url) = state.with_database(|db| proxy_from_db(db)).await?;
    Ok(Json(json!({"enabled":enabled,"url":url})))
}

async fn set_agnet_proxy(
    State(state): State<AppState>,
    Json(settings): Json<GithubProxySettings>,
) -> Result<Json<Value>, ApiError> {
    let url = reqwest::Url::parse(settings.url.trim())
        .map_err(|_| ApiError::bad_request("加速站地址无效"))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err(ApiError::bad_request("加速站必须是 HTTPS 根地址"));
    }
    let normalized = url.origin().ascii_serialization();
    let value = json!({"enabled":settings.enabled,"url":normalized}).to_string();
    state.with_database(move |db| {
        db.execute("INSERT INTO meta(key,value) VALUES('agnet_github_proxy',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![value])?;
        Ok(())
    }).await?;
    Ok(Json(json!({"enabled":settings.enabled,"url":normalized})))
}

async fn probe_key_detail(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Response, ApiError> {
    let encryption_key = state.token_hash;
    let data = state.with_database(move |db| {
        let row = db.query_row(
            "SELECT name,scope,auto_update,bound_client_id,token_hash,encrypted_token FROM probe_keys WHERE id=?1",
            params![id], |row| Ok(StoredProbeKey { name:row.get(0)?, scope:row.get(1)?, auto_update:row.get(2)?, bound:row.get(3)?, hash:row.get(4)?, encrypted:row.get(5)? }),
        ).optional()?;
        let StoredProbeKey { name, scope, auto_update, bound, hash, encrypted } = row.ok_or_else(|| ApiError::not_found("密钥"))?;
        // 服务器令牌更换后旧密文无法解开；可由探针下次上报或管理员提供原密钥恢复。
        let token = encrypted.as_deref().and_then(|value| decrypt_probe_token(&encryption_key, &hash, value).ok());
        Ok(json!({"id":id,"name":name,"scope":scope,"auto_update":auto_update,"bound_client_id":bound,"token":token}))
    }).await?;
    let mut response = Json(data).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

async fn recover_probe_key(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
    Json(request): Json<RecoverProbeKey>,
) -> Result<Json<Value>, ApiError> {
    let token = request.token.trim().to_owned();
    if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ApiError::bad_request("密钥格式无效"));
    }
    let hash = sha256(token.as_bytes());
    let encrypted = encrypt_probe_token(&state.token_hash, &token)?;
    state
        .with_database(move |db| {
            if db.execute(
                "UPDATE probe_keys SET encrypted_token=?1 WHERE id=?2 AND token_hash=?3",
                params![encrypted, id, hash.as_slice()],
            )? == 0
            {
                return Err(ApiError::bad_request("密钥与该记录不匹配"));
            }
            Ok(())
        })
        .await?;
    Ok(Json(json!({"ok":true})))
}

async fn update_probe_key(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
    Json(settings): Json<ProbeKeySettings>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            if db.execute(
                "UPDATE probe_keys SET auto_update=?1 WHERE id=?2",
                params![settings.auto_update, id],
            )? == 0
            {
                return Err(ApiError::not_found("密钥"));
            }
            Ok(())
        })
        .await?;
    Ok(Json(json!({"ok":true})))
}

async fn probe_policy(
    State(state): State<AppState>,
    probe: Option<Extension<ProbeCredential>>,
    Json(request): Json<ProbePolicyRequest>,
) -> Result<Json<Value>, ApiError> {
    let Some(Extension(key)) = probe else {
        return Err(ApiError::unauthorized());
    };
    if request.client_id.is_empty()
        || request.client_id.len() > 128
        || request.client_id.chars().any(char::is_whitespace)
    {
        return Err(ApiError::bad_request("设备编号无效"));
    }
    let update_reported = request.last_update_ok.is_some();
    let update_error = if request.last_update_ok == Some(false) {
        Some(
            request
                .last_update_error
                .as_deref()
                .map(|text| text.trim().chars().take(300).collect::<String>())
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| "更新检查失败".into()),
        )
    } else {
        None
    };
    let agent_version = request.agent_version.clone();
    let client_for_check = request.client_id.clone();
    let enabled = state.with_database(move |db| {
        // 只能查询已经完成上报注册的探针，避免策略请求提前占用单台密钥。
        let enabled = db.query_row("SELECT k.auto_update FROM probe_keys k JOIN probe_key_clients c ON c.key_id=k.id WHERE k.token_hash=?1 AND c.client_id=?2", params![key.0.as_slice(),request.client_id], |row| row.get::<_,bool>(0)).optional()?;
        let Some(enabled) = enabled else {
            return Err(ApiError::unauthorized());
        };
        // 记录最近一次策略检查与 agnet 上报的上次更新检查结果；旧版不覆盖已有结果。
        let checked_at = chrono::Utc::now().to_rfc3339();
        db.execute(
            "INSERT INTO probe_policy_checks(client_id, agent_version, checked_at, update_checked_at, update_error)
             VALUES(?1, ?2, ?3, CASE WHEN ?4 THEN ?3 ELSE NULL END, ?5)
             ON CONFLICT(client_id) DO UPDATE SET
                agent_version=excluded.agent_version,
                checked_at=excluded.checked_at,
                update_checked_at=CASE WHEN ?4 THEN excluded.update_checked_at ELSE probe_policy_checks.update_checked_at END,
                update_error=CASE WHEN ?4 THEN excluded.update_error ELSE probe_policy_checks.update_error END",
            params![client_for_check, agent_version, checked_at, update_reported, update_error],
        )?;
        Ok(enabled)
    }).await?;
    // Versions before 1.0.6 can stop the Windows service during self-update.
    // Require the agent to advertise a fixed updater; old agents need one manual upgrade.
    let safe_updater = request.agent_version.as_deref().is_some_and(|version| {
        let parts: Vec<_> = version.split('.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
            && !furnace_protocol::version_newer("1.0.6", version)
    });
    let enabled = enabled && safe_updater;
    let (proxy_enabled, proxy_url) = state.with_database(|db| proxy_from_db(db)).await?;
    if enabled {
        schedule_agnet_cache(if proxy_enabled {
            Some(proxy_url.clone())
        } else {
            None
        });
    }
    let local = crate::update::cached_agnet().await;
    let release = if enabled && proxy_enabled {
        if local.is_some() {
            local.clone()
        } else {
            crate::update::agnet_release_metadata().await.ok()
        }
    } else {
        None
    };
    Ok(Json(
        json!({"auto_update":enabled,"github_proxy":if proxy_enabled { Some(proxy_url) } else { None },"latest_version":release.as_ref().map(|v| &v.0),"sha256":release.as_ref().map(|v| &v.1),"local_version":local.as_ref().map(|v| &v.0),"local_sha256":local.as_ref().map(|v| &v.1)}),
    ))
}

async fn probe_tasks(
    State(state): State<AppState>,
    probe: Option<Extension<ProbeCredential>>,
    Json(request): Json<ProbeTasksRequest>,
) -> Result<Json<Value>, ApiError> {
    let Some(Extension(key)) = probe else {
        return Err(ApiError::unauthorized());
    };
    let id = request.client_id;
    let tasks=state.with_database(move|db|{
        let bound:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM probe_keys k JOIN probe_key_clients c ON c.key_id=k.id WHERE k.token_hash=?1 AND c.client_id=?2)",params![key.0.as_slice(),id],|r|r.get(0))?;
        if !bound{return Err(ApiError::unauthorized())}
        let mut s=db.prepare("SELECT t.id,t.kind,t.detail FROM probe_tasks t JOIN probe_task_targets x ON x.task_id=t.id WHERE x.client_id=?1 AND x.status='queued' ORDER BY t.id LIMIT 20")?;
        let rows=s.query_map(params![id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?.collect::<Result<Vec<_>,_>>()?;
        for (task, _, _) in &rows { db.execute("UPDATE probe_task_targets SET status='issued',updated_at=?1 WHERE task_id=?2 AND client_id=?3",params![chrono::Utc::now().to_rfc3339(),task,id])?; }
        Ok(rows.into_iter().map(|(id,kind,detail)|json!({"id":id,"kind":kind,"detail":detail})).collect::<Vec<_>>())
    }).await?;
    Ok(Json(json!({"tasks":tasks})))
}
async fn probe_task_result(
    State(state): State<AppState>,
    probe: Option<Extension<ProbeCredential>>,
    JsonPath(id): JsonPath<i64>,
    Json(request): Json<ProbeTaskResult>,
) -> Result<Json<Value>, ApiError> {
    let Some(Extension(key)) = probe else {
        return Err(ApiError::unauthorized());
    };
    if !matches!(request.status.as_str(), "done" | "failed") {
        return Err(ApiError::bad_request("任务状态无效"));
    }
    let client = request.client_id;
    let status = request.status;
    let result = request.result.chars().take(8_000).collect::<String>();
    state.with_database(move|db|{let bound:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM probe_keys k JOIN probe_key_clients c ON c.key_id=k.id WHERE k.token_hash=?1 AND c.client_id=?2)",params![key.0.as_slice(),client],|r|r.get(0))?;if !bound{return Err(ApiError::unauthorized())};if db.execute("UPDATE probe_task_targets SET status=?1,result=?2,updated_at=?3 WHERE task_id=?4 AND client_id=?5",params![status,result,chrono::Utc::now().to_rfc3339(),id,client])?==0{return Err(ApiError::not_found("任务"))};db.execute("UPDATE probe_tasks SET status=CASE WHEN EXISTS(SELECT 1 FROM probe_task_targets WHERE task_id=?1 AND status IN ('queued','issued')) THEN 'running' WHEN EXISTS(SELECT 1 FROM probe_task_targets WHERE task_id=?1 AND status='failed') THEN 'failed' ELSE 'done' END WHERE id=?1",params![id])?;Ok(())}).await?;
    Ok(Json(json!({"ok":true})))
}

fn schedule_agnet_cache(proxy: Option<String>) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let previous = LAST.load(Ordering::Relaxed);
    if now.saturating_sub(previous) < 300
        || LAST
            .compare_exchange(previous, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return;
    }
    tokio::spawn(async move {
        if let Err(error) = crate::update::refresh_agnet_cache(proxy.as_deref()).await {
            eprintln!("agnet 缓存更新失败：{}", error.message);
        }
    });
}

async fn probe_asset_metadata(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let (enabled, proxy) = state.with_database(|db| proxy_from_db(db)).await?;
    schedule_agnet_cache(enabled.then_some(proxy));
    let (version, sha256) = crate::update::cached_agnet()
        .await
        .ok_or_else(|| ApiError::not_found("本地 agnet 缓存"))?;
    Ok(Json(json!({"version":version,"sha256":sha256})))
}

async fn probe_asset() -> Result<Response, ApiError> {
    let (version, _) = crate::update::cached_agnet()
        .await
        .ok_or_else(|| ApiError::not_found("本地 agnet 缓存"))?;
    let path = format!("/data/agnet-cache/furnace-agnet_{version}_x86_64-pc-windows-msvc.exe");
    let bytes = tokio::fs::read(path).await.map_err(ApiError::internal)?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        bytes,
    )
        .into_response())
}

async fn create_probe_key(
    State(state): State<AppState>,
    Json(request): Json<CreateProbeKey>,
) -> Result<Json<Value>, ApiError> {
    let url = reqwest::Url::parse(&request.server_url)
        .map_err(|_| ApiError::bad_request("服务器地址无效"))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err(ApiError::bad_request("请输入 HTTP(S) 服务器根地址"));
    }
    let server_url = url.origin().ascii_serialization();
    let name = request.name.trim().to_owned();
    if name.is_empty()
        || name.chars().count() > 80
        || name.chars().any(char::is_control)
        || !matches!(request.scope.as_str(), "single" | "shared")
    {
        return Err(ApiError::bad_request("名称或密钥类型无效"));
    }
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let hash = sha256(token.as_bytes());
    let encrypted = encrypt_probe_token(&state.token_hash, &token)?;
    let id = state
        .with_database(move |db| {
            db.execute(
                "INSERT INTO probe_keys(name,token_hash,scope,created_at,auto_update,encrypted_token) VALUES(?1,?2,?3,?4,?5,?6)",
                params![
                    name,
                    hash.as_slice(),
                    request.scope,
                    chrono::Utc::now().to_rfc3339(),
                    request.auto_update,
                    encrypted
                ],
            )?;
            Ok(db.last_insert_rowid())
        })
        .await?;
    let _ = server_url;
    Ok(Json(json!({"id":id,"token":token})))
}

async fn probe_install_script(
    State(state): State<AppState>,
    JsonPath((platform, token)): JsonPath<(String, String)>,
    JsonQuery(query): JsonQuery<InstallQuery>,
) -> Result<Response, ApiError> {
    if token.len() != 64
        || !token.bytes().all(|b| b.is_ascii_hexdigit())
        || !matches!(platform.as_str(), "windows" | "unix")
    {
        return Err(ApiError::unauthorized());
    }
    let url = reqwest::Url::parse(&query.server_url)
        .map_err(|_| ApiError::bad_request("服务器地址无效"))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err(ApiError::bad_request("服务器地址无效"));
    }
    let server_url = url.origin().ascii_serialization();
    let hash = sha256(token.as_bytes());
    let exists = state
        .with_database(move |db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM probe_keys WHERE token_hash=?1)",
                params![hash.as_slice()],
                |row| row.get::<_, bool>(0),
            )?)
        })
        .await?;
    if !exists {
        return Err(ApiError::unauthorized());
    }
    let (proxy_enabled, proxy_url) = state.with_database(|db| proxy_from_db(db)).await?;
    if platform == "windows" {
        schedule_agnet_cache(proxy_enabled.then_some(proxy_url.clone()));
    }
    let metadata = if platform == "windows" && proxy_enabled {
        match crate::update::cached_agnet().await {
            Some(local) => Some(local),
            None => crate::update::agnet_release_metadata().await.ok(),
        }
    } else {
        None
    };
    let safe_ps = server_url.replace('\'', "''");
    let safe_sh = server_url.replace('\'', "'\\''");
    let ps_template = include_str!("../templates/probe-install.ps1").trim_start_matches('\u{feff}');
    let sh_template = include_str!("../templates/probe-install.sh");
    let proxy_args = metadata
        .map(|(version, hash)| {
            format!(
                " -ProxyUrl '{}' -PinnedVersion '{}' -PinnedHash '{}'",
                proxy_url.replace('\'', "''"),
                version,
                hash
            )
        })
        .unwrap_or_default();
    let windows_script = format!(
        "$env:FURNACE_PROBE_TOKEN = '{token}'\r\ntry {{\r\n& {{\r\n{ps_template}\r\n}} -ServerUrl '{safe_ps}'{proxy_args}\r\n}} finally {{ Remove-Item Env:FURNACE_PROBE_TOKEN -ErrorAction SilentlyContinue }}\r\n"
    );
    let unix_script = format!(
        "#!/usr/bin/env bash\nset -euo pipefail\nif [ \"$(id -u)\" -ne 0 ]; then exec sudo bash \"$0\" \"$@\"; fi\nexport FURNACE_PROBE_TOKEN='{token}'\nset -- '{safe_sh}'\n{sh_template}\n"
    );
    let mut response = if platform == "windows" {
        windows_script
    } else {
        unix_script
    }
    .into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

async fn delete_probe_key(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            if db.execute("DELETE FROM probe_keys WHERE id=?1", params![id])? == 0 {
                return Err(ApiError::not_found("密钥"));
            }
            Ok(())
        })
        .await?;
    Ok(Json(json!({"ok":true})))
}

async fn upload(
    State(state): State<AppState>,
    probe: Option<Extension<ProbeCredential>>,
    UploadJson(payload): UploadJson,
) -> Result<Json<UploadResponse>, ApiError> {
    let result = state
        .with_database(move |connection| {
            if let Some(Extension(key)) = probe {
                db::validate_payload(&payload)?;
                if payload.client_kind != furnace_protocol::ClientKind::Probe {
                    return Err(ApiError::unauthorized());
                }
                authorize_probe(connection, &key.0, &payload.client_id)?;
            }
            db::upload(connection, payload)
        })
        .await?;
    Ok(Json(result))
}

async fn identity_distinct(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let decisions = state.with_database(|db| db::distinct_decisions(db)).await?;
    Ok(Json(json!({"decisions":decisions})))
}
async fn create_identity_distinct(
    State(state): State<AppState>,
    Json(request): Json<IdentityDistinctRequest>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| db::mark_distinct(db, &request.left_id, &request.right_id))
        .await?;
    Ok(Json(json!({"saved":true})))
}
async fn delete_identity_distinct(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| db::undo_distinct(db, id))
        .await?;
    Ok(Json(json!({"undone":true})))
}

async fn identity_merges(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let merges = state.with_database(|db| db::manual_merges(db)).await?;
    Ok(Json(json!({ "merges": merges })))
}

async fn client_events(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<String>,
) -> Result<Json<Value>, ApiError> {
    let events = state.with_database(move |db| {
        let mut statement = db.prepare("SELECT id, kind, occurred_at FROM device_events WHERE client_id=?1 ORDER BY id DESC LIMIT 500")?;
        let events = statement.query_map(params![id], |row| {
            Ok(json!({"id":row.get::<_, i64>(0)?,"kind":row.get::<_, String>(1)?,"occurred_at":row.get::<_, String>(2)?}))
        })?.collect::<Result<Vec<_>, _>>()?;
        Ok(events)
    }).await?;
    Ok(Json(json!({"events":events})))
}

async fn agent_errors(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<String>,
) -> Result<Json<Value>, ApiError> {
    let errors = state
        .with_database(move |db| {
            let payload: Option<String> = db
                .query_row(
                    "SELECT payload_json FROM telemetry_latest WHERE client_id=?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            let errors = payload
                .and_then(|text| serde_json::from_str::<TelemetryPayload>(&text).ok())
                .map(|p| p.recent_errors)
                .unwrap_or_default();
            Ok(errors)
        })
        .await?;
    Ok(Json(json!({"errors":errors})))
}

async fn all_events(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let events = state.with_database(|db| {
        let mut s = db.prepare("SELECT e.id,e.client_id,COALESCE(NULLIF(c.note,''),c.hostname,c.client_id),e.kind,e.occurred_at FROM device_events e JOIN clients c ON c.client_id=e.client_id WHERE c.deleted_at IS NULL ORDER BY e.id DESC LIMIT 500")?;
        Ok(s.query_map([], |r| Ok(json!({"id":r.get::<_,i64>(0)?,"client_id":r.get::<_,String>(1)?,"name":r.get::<_,String>(2)?,"kind":r.get::<_,String>(3)?,"occurred_at":r.get::<_,String>(4)?})))?.collect::<Result<Vec<_>,_>>()?)
    }).await?;
    Ok(json_with_etag(&headers, &json!({"events":events})))
}

async fn software_inventory(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let items = state.with_database(|db| {
        let mut statement = db.prepare("SELECT s.client_id,s.payload_json FROM snapshots s JOIN (SELECT client_id,MAX(id) id FROM snapshots GROUP BY client_id) x ON x.id=s.id JOIN clients c ON c.client_id=s.client_id WHERE c.deleted_at IS NULL")?;
        let rows=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?)))?.collect::<Result<Vec<_>,_>>()?;
        let mut inventory=std::collections::BTreeMap::<(String,String,String),(String,String,String,std::collections::BTreeSet<String>,std::collections::BTreeSet<String>)>::new();
        for (client_id,text) in rows {
            if let Ok(payload)=serde_json::from_str::<UploadPayload>(&text) {
                let mut seen=std::collections::HashSet::new();
                for program in payload.hardware.installed_programs {
                    let name=program.name.unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
                    let publisher=program.publisher.unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
                    if name.is_empty() { continue; }
                    let source=program.source.unwrap_or_else(|| "registry".into());
                    let key=(name.to_lowercase(),publisher.to_lowercase(),source.clone());
                    let version=program.version.unwrap_or_default().trim().to_owned();
                    if !seen.insert((key.clone(),version.clone())) { continue; }
                    let entry=inventory.entry(key).or_insert_with(||(name,publisher,source,std::collections::BTreeSet::new(),std::collections::BTreeSet::new()));
                    entry.3.insert(client_id.clone());
                    if !version.is_empty() { entry.4.insert(version); }
                }
            }
        }
        Ok(inventory.into_values().map(|(name,publisher,source,devices,versions)|json!({"name":name,"publisher":publisher,"source":source,"version":if versions.len()>1 { format!("{} 个版本",versions.len()) } else { versions.iter().next().cloned().unwrap_or_default() },"versions":versions,"devices":devices.len()})).collect::<Vec<_>>())
    }).await?;
    Ok(json_with_etag(&headers, &json!({"items":items})))
}

async fn active_alerts(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let alerts = state.with_database(|db| {
        // Acknowledging hides this occurrence only. Once the monitor changes the alert
        // state (recovery followed by a new trigger), `updated_at` becomes newer than
        // the acknowledgement and the alert is actionable again.
        let mut s = db.prepare(
            "SELECT a.client_id,COALESCE(NULLIF(c.note,''),c.hostname,c.client_id),a.kind,a.updated_at,ack.acknowledged_at,ack.note
             FROM device_alerts a
             JOIN clients c ON c.client_id=a.client_id
             LEFT JOIN alert_acknowledgements ack ON ack.client_id=a.client_id AND ack.kind=a.kind
             WHERE a.active=1
               AND c.deleted_at IS NULL
             ORDER BY a.updated_at DESC",
        )?;
        Ok(s.query_map([], |r| { let updated:String=r.get(3)?; let ack:Option<String>=r.get(4)?; let confirmed=ack.as_ref().is_some_and(|v| chrono::DateTime::parse_from_rfc3339(v).ok().zip(chrono::DateTime::parse_from_rfc3339(&updated).ok()).is_some_and(|(a,b)| a>=b)); Ok(json!({"client_id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"kind":r.get::<_,String>(2)?,"updated_at":updated,"status":if confirmed {"acknowledged"} else {"pending"},"acknowledged_at":if confirmed {ack} else {None},"note":if confirmed {r.get::<_,Option<String>>(5)?} else {None}})) })?.collect::<Result<Vec<_>,_>>()?)
    }).await?;
    Ok(json_with_etag(&headers, &json!({"alerts":alerts})))
}

/// A compact, stable operations summary for dashboards and external tooling.
/// It deliberately returns aggregate health only, never inventory serial numbers.
async fn operations_summary(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let summary = state.with_database(|db| {
        let total: i64 = db.query_row("SELECT COUNT(*) FROM clients WHERE deleted_at IS NULL", [], |r| r.get(0))?;
        let probes: i64 = db.query_row("SELECT COUNT(*) FROM clients WHERE deleted_at IS NULL AND client_kind='probe'", [], |r| r.get(0))?;
        let online: i64 = db.query_row("SELECT COUNT(*) FROM clients c JOIN telemetry_latest t ON t.client_id=c.client_id WHERE c.deleted_at IS NULL AND c.client_kind='probe' AND julianday(t.received_at) >= julianday('now','-90 seconds')", [], |r| r.get(0))?;
        let alerts: i64 = db.query_row(
            "SELECT COUNT(*)
             FROM device_alerts a
             JOIN clients c ON c.client_id=a.client_id
             LEFT JOIN alert_acknowledgements ack ON ack.client_id=a.client_id AND ack.kind=a.kind
             WHERE a.active=1
               AND c.deleted_at IS NULL
               AND (ack.acknowledged_at IS NULL OR julianday(ack.acknowledged_at) < julianday(a.updated_at))",
            [],
            |r| r.get(0),
        )?;
        let queued: i64 = db.query_row("SELECT COUNT(*) FROM probe_task_targets WHERE status IN ('queued','issued')", [], |r| r.get(0))?;
        let failed: i64 = db.query_row("SELECT COUNT(*) FROM probe_tasks WHERE status='failed' AND requested_at >= datetime('now','-7 days')", [], |r| r.get(0))?;
        let score = if probes == 0 { 100 } else { ((online * 70 / probes) + (30 - (alerts * 30 / probes).min(30))).clamp(0,100) };
        Ok(json!({"generated_at":chrono::Utc::now().to_rfc3339(),"endpoints":{"total":total,"probes":probes,"online":online},"health_score":score,"alerts":{"active":alerts},"tasks":{"pending":queued,"failed_7d":failed}}))
    }).await?;
    Ok(Json(summary))
}

pub(crate) fn audit(
    db: &rusqlite::Connection,
    action: &str,
    subject: &str,
    detail: &str,
) -> Result<(), ApiError> {
    db.execute(
        "INSERT INTO admin_audit_log(action,subject,detail,created_at) VALUES(?1,?2,?3,?4)",
        params![action, subject, detail, chrono::Utc::now().to_rfc3339()],
    )?;
    Ok(())
}

async fn list_groups(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let groups = state.with_database(|db| {
        let mut statement = db.prepare("SELECT id,name,color,created_at FROM device_groups ORDER BY name")?;
        let rows = statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?)))?.collect::<Result<Vec<_>, _>>()?;
        let mut groups = Vec::new();
        for (id, name, color, created_at) in rows {
            let mut members = db.prepare("SELECT client_id FROM device_group_members WHERE group_id=?1 ORDER BY client_id")?;
            let client_ids = members.query_map(params![id], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            groups.push(json!({"id":id,"name":name,"color":color,"created_at":created_at,"device_count":client_ids.len(),"client_ids":client_ids}));
        }
        Ok(groups)
    }).await?;
    Ok(json_with_etag(&headers, &json!({"groups":groups})))
}
async fn create_group(
    State(state): State<AppState>,
    Json(request): Json<GroupRequest>,
) -> Result<Json<Value>, ApiError> {
    let name = request.name.trim().to_owned();
    let color = if request.color.trim().is_empty() {
        "#75c8ff".to_owned()
    } else {
        request.color.trim().to_owned()
    };
    if name.is_empty() || name.chars().count() > 80 || !color.starts_with('#') || color.len() != 7 {
        return Err(ApiError::bad_request("分组名称或颜色无效"));
    }
    let id = state
        .with_database(move |db| {
            db.execute(
                "INSERT INTO device_groups(name,color,created_at) VALUES(?1,?2,?3)",
                params![name, color, chrono::Utc::now().to_rfc3339()],
            )?;
            let id = db.last_insert_rowid();
            audit(db, "group_create", &id.to_string(), "")?;
            Ok(id)
        })
        .await?;
    Ok(Json(json!({"id":id})))
}
async fn delete_group(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            if db.execute("DELETE FROM device_groups WHERE id=?1", params![id])? == 0 {
                return Err(ApiError::not_found("分组不存在或已删除"));
            }
            audit(db, "group_delete", &id.to_string(), "")
        })
        .await?;
    Ok(Json(json!({"deleted":true})))
}
async fn add_group_member(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
    Json(request): Json<GroupMemberRequest>,
) -> Result<Json<Value>, ApiError> {
    let client = request.client_id;
    state
        .with_database(move |db| {
            db.execute(
                "INSERT OR IGNORE INTO device_group_members(group_id,client_id) VALUES(?1,?2)",
                params![id, client],
            )?;
            audit(db, "group_add_device", &id.to_string(), &client)
        })
        .await?;
    Ok(Json(json!({"saved":true})))
}
async fn remove_group_member(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
    Json(request): Json<GroupMemberRequest>,
) -> Result<Json<Value>, ApiError> {
    let client = request.client_id;
    state
        .with_database(move |db| {
            db.execute(
                "DELETE FROM device_group_members WHERE group_id=?1 AND client_id=?2",
                params![id, client],
            )?;
            audit(db, "group_remove_device", &id.to_string(), &client)
        })
        .await?;
    Ok(Json(json!({"saved":true})))
}

async fn list_tags(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let tags = state.with_database(|db| {
        let mut statement = db.prepare("SELECT id,name,color FROM device_tags ORDER BY name")?;
        let rows = statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))?.collect::<Result<Vec<_>, _>>()?;
        let mut tags = Vec::new();
        for (id, name, color) in rows {
            let mut members = db.prepare("SELECT client_id FROM device_tag_members WHERE tag_id=?1 ORDER BY client_id")?;
            let client_ids = members.query_map(params![id], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            tags.push(json!({"id":id,"name":name,"color":color,"device_count":client_ids.len(),"client_ids":client_ids}));
        }
        Ok(tags)
    }).await?;
    Ok(json_with_etag(&headers, &json!({"tags":tags})))
}
async fn create_tag(
    State(state): State<AppState>,
    Json(request): Json<TagRequest>,
) -> Result<Json<Value>, ApiError> {
    let name = request.name.trim().to_owned();
    let color = if request.color.trim().is_empty() {
        "#b88a5b".to_owned()
    } else {
        request.color.trim().to_owned()
    };
    if name.is_empty() || name.chars().count() > 40 || !color.starts_with('#') || color.len() != 7 {
        return Err(ApiError::bad_request("标签名称或颜色无效"));
    }
    let id = state
        .with_database(move |db| {
            db.execute(
                "INSERT INTO device_tags(name,color,created_at) VALUES(?1,?2,?3)",
                params![name, color, chrono::Utc::now().to_rfc3339()],
            )?;
            let id = db.last_insert_rowid();
            audit(db, "tag_create", &id.to_string(), "")?;
            Ok(id)
        })
        .await?;
    Ok(Json(json!({"id":id})))
}
async fn delete_tag(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            if db.execute("DELETE FROM device_tags WHERE id=?1", params![id])? == 0 {
                return Err(ApiError::not_found("标签不存在或已删除"));
            }
            audit(db, "tag_delete", &id.to_string(), "")
        })
        .await?;
    Ok(Json(json!({"deleted":true})))
}
async fn add_tag_member(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
    Json(request): Json<GroupMemberRequest>,
) -> Result<Json<Value>, ApiError> {
    let client = request.client_id;
    state
        .with_database(move |db| {
            db.execute(
                "INSERT OR IGNORE INTO device_tag_members(tag_id,client_id) VALUES(?1,?2)",
                params![id, client],
            )?;
            audit(db, "tag_add_device", &id.to_string(), &client)
        })
        .await?;
    Ok(Json(json!({"saved":true})))
}
async fn remove_tag_member(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
    Json(request): Json<GroupMemberRequest>,
) -> Result<Json<Value>, ApiError> {
    let client = request.client_id;
    state
        .with_database(move |db| {
            db.execute(
                "DELETE FROM device_tag_members WHERE tag_id=?1 AND client_id=?2",
                params![id, client],
            )?;
            audit(db, "tag_remove_device", &id.to_string(), &client)
        })
        .await?;
    Ok(Json(json!({"saved":true})))
}

async fn list_tasks(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let tasks = state
        .with_database(|db| {
            let mut statement = db.prepare(
                "SELECT t.id,t.kind,t.requested_at,t.status,t.detail,COUNT(x.client_id),
                COALESCE(SUM(x.status='done'),0),COALESCE(SUM(x.status='failed'),0),
                COALESCE(SUM(x.status IN ('queued','issued')),0)
             FROM probe_tasks t LEFT JOIN probe_task_targets x ON x.task_id=t.id
             GROUP BY t.id ORDER BY t.id DESC LIMIT 200",
            )?;
            Ok(statement
                .query_map([], |row| {
                    Ok(json!({
                        "id":row.get::<_,i64>(0)?,"kind":row.get::<_,String>(1)?,
                        "requested_at":row.get::<_,String>(2)?,"status":row.get::<_,String>(3)?,
                        "detail":row.get::<_,String>(4)?,"targets":row.get::<_,i64>(5)?,
                        "done":row.get::<_,i64>(6)?,"failed":row.get::<_,i64>(7)?,
                        "pending":row.get::<_,i64>(8)?,
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    Ok(Json(json!({"tasks":tasks})))
}
async fn task_targets(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    let targets = state.with_database(move |db| {
        let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM probe_tasks WHERE id=?1)", params![id], |row| row.get(0))?;
        if !exists { return Err(ApiError::not_found("任务")); }
        let mut s = db.prepare("SELECT x.client_id, COALESCE(NULLIF(c.note,''), NULLIF(c.hostname,''), x.client_id), x.status, x.result, x.updated_at FROM probe_task_targets x LEFT JOIN clients c ON c.client_id=x.client_id WHERE x.task_id=?1 ORDER BY x.client_id")?;
        Ok(s.query_map(params![id], |r| Ok(json!({"client_id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"status":r.get::<_,String>(2)?,"result":r.get::<_,String>(3)?,"updated_at":r.get::<_,String>(4)?})))?.collect::<Result<Vec<_>,_>>()?)
    }).await?;
    Ok(Json(json!({"targets":targets})))
}
async fn retry_failed_task_targets(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    let (new_id, target_count) = state.with_database(move |db| {
        let tx = db.unchecked_transaction()?;
        let kind: String = tx.query_row("SELECT kind FROM probe_tasks WHERE id=?1", params![id], |row| row.get(0)).optional()?.ok_or_else(|| ApiError::not_found("任务"))?;
        let failed: i64 = tx.query_row("SELECT COUNT(*) FROM probe_task_targets WHERE task_id=?1 AND status='failed'", params![id], |row| row.get(0))?;
        if failed == 0 { return Err(ApiError::new(StatusCode::CONFLICT,"任务没有可重试的失败设备")); }
        tx.execute("INSERT INTO probe_tasks(kind,requested_at,detail) VALUES(?1,?2,?3)", params![kind,chrono::Utc::now().to_rfc3339(),format!("重试任务 #{id} 的失败设备")])?;
        let new_id = tx.last_insert_rowid();
        tx.execute("INSERT INTO probe_task_targets(task_id,client_id,updated_at) SELECT ?1,x.client_id,?2 FROM probe_task_targets x JOIN clients c ON c.client_id=x.client_id WHERE x.task_id=?3 AND x.status='failed' AND c.deleted_at IS NULL AND c.client_kind='probe'", params![new_id,chrono::Utc::now().to_rfc3339(),id])?;
        let target_count: i64 = tx.query_row("SELECT COUNT(*) FROM probe_task_targets WHERE task_id=?1", params![new_id], |row| row.get(0))?;
        if target_count == 0 { return Err(ApiError::new(StatusCode::CONFLICT,"失败设备已删除或不再是探针，无法重试")); }
        audit(&tx,"task_retry_failed",&new_id.to_string(),&format!("source_task={id};targets={target_count}"))?;
        tx.commit()?;
        Ok((new_id,target_count))
    }).await?;
    Ok(Json(
        json!({"id":new_id,"queued":true,"targets":target_count,"source_task_id":id}),
    ))
}
async fn create_task(
    State(state): State<AppState>,
    Json(request): Json<TaskRequest>,
) -> Result<Json<Value>, ApiError> {
    if !matches!(
        request.kind.as_str(),
        "collect" | "update" | "restart" | "diagnostics" | "network_test" | "service_status"
    ) || request.client_ids.is_empty()
        || request.client_ids.len() > 500
    {
        return Err(ApiError::bad_request("任务或设备列表无效"));
    }
    let kind = request.kind;
    let ids: Vec<String> = request
        .client_ids
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let task=state.with_database(move|db|{let tx=db.unchecked_transaction()?;tx.execute("INSERT INTO probe_tasks(kind,requested_at) VALUES(?1,?2)",params![kind,chrono::Utc::now().to_rfc3339()])?;let id=tx.last_insert_rowid();for client in &ids {tx.execute("INSERT INTO probe_task_targets(task_id,client_id,updated_at) SELECT ?1,client_id,?2 FROM clients WHERE client_id=?3 AND client_kind='probe' AND deleted_at IS NULL",params![id,chrono::Utc::now().to_rfc3339(),client])?;}let targets:i64=tx.query_row("SELECT COUNT(*) FROM probe_task_targets WHERE task_id=?1",params![id],|row|row.get(0))?;if targets==0{return Err(ApiError::bad_request("所选设备中没有可执行任务的有效探针"));}audit(&tx,"task_create",&id.to_string(),&kind)?;tx.commit()?;Ok((id,targets))}).await?;
    Ok(Json(json!({"id":task.0,"queued":true,"targets":task.1})))
}
async fn list_software_baselines(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let items = state.with_database(|db| {
        let mut s = db.prepare("SELECT id,name,program_name,required_version,mode,created_at FROM software_baselines ORDER BY name")?;
        Ok(s.query_map([], |r| Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"program_name":r.get::<_,String>(2)?,"required_version":r.get::<_,String>(3)?,"mode":r.get::<_,String>(4)?,"created_at":r.get::<_,String>(5)?})))?.collect::<Result<Vec<_>,_>>()?)
    }).await?;
    Ok(Json(json!({"items":items})))
}

/// 规则名称匹配采用“规范化后的完整名称相等”，不会把“火绒”误判为
/// “火绒安全软件”。旧版快照没有软件清单或采集该项目失败时，结果明确标记为
/// `unknown`，避免把“未采集”当成“未安装”。
fn normalized_program_name(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn baseline_outcome(
    mode: &str,
    expected_name: &str,
    expected_version: &str,
    inventory_present: bool,
    collection_failed: bool,
    programs: &[(String, String)],
) -> (&'static str, &'static str, Vec<String>) {
    if !inventory_present || collection_failed {
        return ("unknown", "软件清单未采集或采集失败", Vec::new());
    }
    let expected = normalized_program_name(expected_name);
    let matching = programs
        .iter()
        .filter(|(name, _)| normalized_program_name(name) == expected)
        .map(|(_, version)| version.trim().to_owned())
        .collect::<Vec<_>>();
    let expected_version = expected_version.trim();
    let version_match = !expected_version.is_empty()
        && matching
            .iter()
            .any(|version| version.eq_ignore_ascii_case(expected_version));
    let versions = matching
        .iter()
        .filter(|version| !version.is_empty())
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    match mode {
        "required" if matching.is_empty() => ("noncompliant", "缺少应安装的软件", versions),
        "required" if expected_version.is_empty() => ("compliant", "已安装", versions),
        "required" if version_match => ("compliant", "版本符合要求", versions),
        "required" if matching.iter().any(|version| version.is_empty()) => {
            ("unknown", "已安装，但版本未采集", versions)
        }
        "required" => ("noncompliant", "已安装，但版本不符合要求", versions),
        "blocked" if matching.is_empty() => ("compliant", "未发现受限软件", versions),
        "blocked" if expected_version.is_empty() => {
            ("noncompliant", "发现不应安装的软件", versions)
        }
        "blocked" if version_match => ("noncompliant", "发现受限版本", versions),
        "blocked" if matching.iter().any(|version| version.is_empty()) => {
            ("unknown", "发现同名软件，但版本未采集", versions)
        }
        "blocked" => ("compliant", "已安装版本不在限制范围", versions),
        _ => ("unknown", "规则类型无效", versions),
    }
}

async fn software_baseline_results(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let result = state.with_database(|db| {
        let mut rules_statement = db.prepare("SELECT id,name,program_name,required_version,mode,created_at FROM software_baselines ORDER BY name")?;
        let rules = rules_statement.query_map([], |r| Ok((
            r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
            r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?,
        )))?.collect::<Result<Vec<_>, _>>()?;
        let mut clients_statement = db.prepare(
            "SELECT c.client_id,COALESCE(NULLIF(c.note,''),c.hostname,c.client_id),s.payload_json,s.uploaded_at \
             FROM clients c LEFT JOIN snapshots s ON s.id=(SELECT MAX(id) FROM snapshots WHERE client_id=c.client_id) \
             WHERE c.deleted_at IS NULL AND c.client_kind='probe' ORDER BY c.hostname,c.client_id"
        )?;
        let clients = clients_statement.query_map([], |r| Ok((
            r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?,
        )))?.collect::<Result<Vec<_>, _>>()?;
        let items = rules.into_iter().map(|(id, name, program_name, required_version, mode, created_at)| {
            let mut compliant = 0_u64;
            let mut noncompliant = 0_u64;
            let mut unknown = 0_u64;
            let devices = clients.iter().map(|(client_id, client_name, payload_text, uploaded_at)| {
                let parsed = payload_text.as_deref().and_then(|text| serde_json::from_str::<Value>(text).ok());
                let inventory = parsed.as_ref().and_then(|payload| payload.pointer("/hardware/installed_programs")).and_then(Value::as_array);
                let inventory_present = inventory.is_some();
                let collection_failed = parsed.as_ref().and_then(|payload| payload.pointer("/hardware/errors")).and_then(Value::as_array)
                    .map(|errors| errors.iter().any(|error| error.get("section").and_then(Value::as_str).map(|section| section.contains("已安装程序") || section.to_lowercase().contains("software")).unwrap_or(false)))
                    .unwrap_or(false);
                let programs = inventory.map(|programs| programs.iter().filter_map(|program| {
                    // 商店应用（AppX）为独立来源，不参与软件基线的应有/受限判定。
                    if program.get("source").and_then(Value::as_str) == Some("appx") { return None; }
                    let name = program.get("name").and_then(Value::as_str)?.trim();
                    if name.is_empty() { return None; }
                    Some((name.to_owned(), program.get("version").and_then(Value::as_str).unwrap_or("").trim().to_owned()))
                }).collect::<Vec<_>>()).unwrap_or_default();
                let (status, reason, versions) = baseline_outcome(&mode, &program_name, &required_version, inventory_present, collection_failed, &programs);
                match status { "compliant" => compliant += 1, "noncompliant" => noncompliant += 1, _ => unknown += 1 }
                json!({"client_id":client_id,"name":client_name,"status":status,"reason":reason,"versions":versions,"snapshot_at":uploaded_at})
            }).collect::<Vec<_>>();
            json!({"id":id,"name":name,"program_name":program_name,"required_version":required_version,"mode":mode,"created_at":created_at,"summary":{"compliant":compliant,"noncompliant":noncompliant,"unknown":unknown,"total":clients.len()},"devices":devices})
        }).collect::<Vec<_>>();
        Ok(json!({"items":items}))
    }).await?;
    Ok(Json(result))
}
async fn create_software_baseline(
    State(state): State<AppState>,
    Json(request): Json<SoftwareBaselineRequest>,
) -> Result<Json<Value>, ApiError> {
    let name = request.name.trim().to_owned();
    let program = request.program_name.trim().to_owned();
    let version = request
        .required_version
        .trim()
        .chars()
        .take(120)
        .collect::<String>();
    let mode = request.mode;
    if name.is_empty()
        || program.is_empty()
        || name.chars().count() > 80
        || program.chars().count() > 160
        || !matches!(mode.as_str(), "required" | "blocked")
    {
        return Err(ApiError::bad_request("软件基线参数无效"));
    }
    let id=state.with_database(move|db| { db.execute("INSERT INTO software_baselines(name,program_name,required_version,mode,created_at) VALUES(?1,?2,?3,?4,?5)",params![name,program,version,mode,chrono::Utc::now().to_rfc3339()])?; let id=db.last_insert_rowid(); audit(db,"software_baseline_create",&id.to_string(),"")?; Ok(id) }).await?;
    Ok(Json(json!({"id":id})))
}
async fn delete_software_baseline(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            db.execute("DELETE FROM software_baselines WHERE id=?1", params![id])?;
            audit(db, "software_baseline_delete", &id.to_string(), "")
        })
        .await?;
    Ok(Json(json!({"deleted":true})))
}
async fn acknowledge_alert(
    State(state): State<AppState>,
    JsonPath((client_id, kind)): JsonPath<(String, String)>,
    headers: HeaderMap,
    Json(request): Json<AlertAckRequest>,
) -> Result<Json<Value>, ApiError> {
    let note = request.note.trim().chars().take(500).collect::<String>();
    let actor = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .and_then(|(_, v)| STANDARD.decode(v.trim()).ok())
        .and_then(|v| String::from_utf8(v).ok())
        .and_then(|v| v.split_once(':').map(|(user, _)| user.to_owned()))
        .unwrap_or_default();
    state.with_database(move|db|{let tx=db.transaction()?; let now=chrono::Utc::now().to_rfc3339(); if tx.execute("UPDATE alert_occurrences SET acknowledged_at=?3,acknowledged_by=?4,acknowledgement_note=?5 WHERE client_id=?1 AND kind=?2 AND recovered_at IS NULL AND acknowledged_at IS NULL",params![client_id,kind,now,actor,note])? == 0 { return Err(ApiError::new(StatusCode::CONFLICT,"告警已恢复或已确认")); } tx.execute("INSERT INTO alert_acknowledgements(client_id,kind,acknowledged_at,note) VALUES(?1,?2,?3,?4) ON CONFLICT(client_id,kind) DO UPDATE SET acknowledged_at=excluded.acknowledged_at,note=excluded.note",params![client_id,kind,now,note])?;audit(&tx,"alert_ack",&client_id,&kind)?;tx.commit()?;Ok(())}).await?;
    Ok(Json(json!({"acknowledged":true})))
}
async fn alert_history(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let items = state.with_database(|db| {
        let mut s = db.prepare("SELECT o.id,o.client_id,COALESCE(NULLIF(c.note,''),NULLIF(c.hostname,''),o.client_id),o.kind,o.started_at,o.recovered_at,o.acknowledged_at,o.acknowledged_by,o.acknowledgement_note FROM alert_occurrences o LEFT JOIN clients c ON c.client_id=o.client_id ORDER BY o.started_at DESC,o.id DESC LIMIT 500")?;
        Ok(s.query_map([], |r| Ok(json!({"id":r.get::<_,i64>(0)?,"client_id":r.get::<_,String>(1)?,"name":r.get::<_,String>(2)?,"kind":r.get::<_,String>(3)?,"started_at":r.get::<_,String>(4)?,"recovered_at":r.get::<_,Option<String>>(5)?,"acknowledged_at":r.get::<_,Option<String>>(6)?,"acknowledged_by":r.get::<_,Option<String>>(7)?,"note":r.get::<_,String>(8)?})))?.collect::<Result<Vec<_>,_>>()?)
    }).await?;
    Ok(Json(json!({"items":items})))
}
async fn audit_log(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let entries=state.with_database(|db|{let mut s=db.prepare("SELECT id,action,subject,detail,created_at FROM admin_audit_log ORDER BY id DESC LIMIT 500")?;Ok(s.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"action":r.get::<_,String>(1)?,"subject":r.get::<_,String>(2)?,"detail":r.get::<_,String>(3)?,"created_at":r.get::<_,String>(4)?})))?.collect::<Result<Vec<_>,_>>()?)}).await?;
    Ok(Json(json!({"entries":entries})))
}
const DEFAULT_RETENTION: &str =
    r#"{"telemetry_days":90,"events_days":365,"snapshots_per_device":100}"#;
async fn retention(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let v = state
        .with_database(|db| {
            let s: Option<String> = db
                .query_row(
                    "SELECT value FROM meta WHERE key='retention_rules'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            serde_json::from_str::<Value>(s.as_deref().unwrap_or(DEFAULT_RETENTION))
                .map_err(ApiError::internal)
        })
        .await?;
    Ok(Json(v))
}
async fn save_retention(
    State(state): State<AppState>,
    Json(rules): Json<RetentionRequest>,
) -> Result<Json<Value>, ApiError> {
    if !(7..=3650).contains(&rules.telemetry_days)
        || !(30..=3650).contains(&rules.events_days)
        || !(10..=1000).contains(&rules.snapshots_per_device)
    {
        return Err(ApiError::bad_request("保留策略无效"));
    }
    let text = serde_json::to_string(&rules).map_err(ApiError::internal)?;
    state.with_database(move|db|{db.execute("INSERT INTO meta(key,value) VALUES('retention_rules',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![text])?;audit(db,"retention_save","server","")}).await?;
    Ok(Json(json!({"saved":true})))
}

const DEFAULT_ALERT_RULES: &str =
    r#"{"offline_minutes":5,"disk_free_percent":10,"ping_failures":3}"#;

async fn alert_rules(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let rules = state
        .with_database(|db| {
            let text: Option<String> = db
                .query_row(
                    "SELECT value FROM meta WHERE key='alert_rules'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            serde_json::from_str::<Value>(text.as_deref().unwrap_or(DEFAULT_ALERT_RULES))
                .map_err(ApiError::internal)
        })
        .await?;
    Ok(Json(rules))
}

async fn save_alert_rules(
    State(state): State<AppState>,
    Json(rules): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let valid = |key: &str, min: u64, max: u64| {
        rules
            .get(key)
            .and_then(Value::as_u64)
            .is_some_and(|value| (min..=max).contains(&value))
    };
    if !valid("offline_minutes", 2, 10080)
        || !valid("disk_free_percent", 1, 99)
        || !valid("ping_failures", 1, 100)
    {
        return Err(ApiError::bad_request("告警阈值无效"));
    }
    let text = rules.to_string();
    state.with_database(move |db| { db.execute("INSERT INTO meta(key,value) VALUES('alert_rules',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![text])?; Ok(()) }).await?;
    Ok(Json(rules))
}

async fn agnet_status(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<String>,
) -> Result<Json<Value>, ApiError> {
    let (enabled, recent_errors) = state.with_database(move |db| {
        let value: Option<bool> = db.query_row(
            "SELECT k.auto_update FROM probe_keys k JOIN probe_key_clients p ON p.key_id=k.id WHERE p.client_id=?1 LIMIT 1",
            params![&id], |row| row.get(0),
        ).optional()?;
        let payload: Option<String> = db.query_row("SELECT payload_json FROM telemetry_latest WHERE client_id=?1",params![&id],|row|row.get(0)).optional()?;
        let errors = payload.and_then(|v| serde_json::from_str::<TelemetryPayload>(&v).ok()).map(|v| v.recent_errors.len()).unwrap_or(0);
        Ok((value, errors))
    }).await?;
    Ok(Json(
        json!({"auto_update":enabled,"recent_error_count":recent_errors,"service":"FurnaceEEAgnet","task_interval_seconds":30,"update_interval_seconds":300}),
    ))
}
async fn create_identity_merge(
    State(state): State<AppState>,
    Json(request): Json<IdentityMergeRequest>,
) -> Result<Json<Value>, ApiError> {
    let id = state
        .with_database(move |db| db::merge_identity(db, &request.source_id, &request.target_id))
        .await?;
    Ok(Json(json!({ "id": id })))
}
async fn undo_identity_merge(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| db::undo_identity_merge(db, id))
        .await?;
    Ok(Json(json!({ "undone": true })))
}

async fn identity_candidates(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let (candidates, truncated) = state
        .with_database(|connection| db::identity_candidates(connection))
        .await?;
    Ok(Json(
        json!({ "candidates": candidates, "truncated": truncated }),
    ))
}

async fn clients(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    let clients = state
        .with_database(|connection| db::clients(connection))
        .await?;
    Ok(json_with_etag(&headers, &json!({ "clients": clients })))
}

async fn search(
    State(state): State<AppState>,
    JsonQuery(query): JsonQuery<SearchQuery>,
) -> Result<Json<Value>, ApiError> {
    if query.q.len() > 512 {
        return Err(ApiError::bad_request("搜索内容过长"));
    }
    let ids = state
        .with_database(move |connection| db::search_snapshot_clients(connection, &query.q))
        .await?;
    Ok(Json(json!(ids)))
}

async fn client(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<String>,
) -> Result<Json<ClientDetails>, ApiError> {
    let details = state
        .with_database(move |connection| db::client_details(connection, &id))
        .await?;
    Ok(Json(details))
}

async fn snapshot(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<i64>,
) -> Result<Json<SnapshotDetails>, ApiError> {
    let details = state
        .with_database(move |connection| db::snapshot_details(connection, id))
        .await?;
    Ok(Json(details))
}

async fn client_snapshot(
    State(state): State<AppState>,
    JsonPath((client_id, snapshot_id)): JsonPath<(String, i64)>,
) -> Result<Json<SnapshotDetails>, ApiError> {
    let details = state
        .with_database(move |connection| db::snapshot_details(connection, snapshot_id))
        .await?;
    if details.snapshot.client_id != client_id {
        return Err(ApiError::not_found("设备快照"));
    }
    Ok(Json(details))
}

async fn compare(
    State(state): State<AppState>,
    JsonQuery(query): JsonQuery<CompareQuery>,
) -> Result<Json<Comparison>, ApiError> {
    let comparison = state
        .with_database(move |connection| db::compare(connection, query.from, query.to))
        .await?;
    Ok(Json(comparison))
}

async fn ingest_telemetry(
    State(state): State<AppState>,
    probe: Option<Extension<ProbeCredential>>,
    Json(payload): Json<TelemetryPayload>,
) -> Result<Json<TelemetryResponse>, ApiError> {
    let response = state
        .with_database(move |connection| {
            if let Some(Extension(key)) = probe {
                db::validate_telemetry(&payload)?;
                authorize_probe(connection, &key.0, &payload.client_id)?;
                let id = payload.client_id.clone();
                let result = db::ingest_telemetry(connection, payload)?;
                connection.execute(
                    "UPDATE clients SET client_kind='probe' WHERE client_id=?1",
                    params![id],
                )?;
                Ok(result)
            } else {
                db::ingest_telemetry(connection, payload)
            }
        })
        .await?;
    Ok(Json(response))
}

async fn network_statistics_samples(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<String>,
    JsonQuery(query): JsonQuery<StatisticsQuery>,
) -> Result<Json<Value>, ApiError> {
    let hours = match query.period.as_str() {
        "point" => 1,
        "day" => 24,
        "week" => 24 * 7,
        "month" => 24 * 30,
        _ => return Err(ApiError::bad_request("invalid period")),
    };
    let since = (chrono::Utc::now() - chrono::Duration::hours(hours))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let stats = state
        .with_database(move |db| db::network_statistics(db, &id, &since))
        .await?;
    Ok(Json(json!(stats)))
}

async fn telemetry_history(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<String>,
    JsonQuery(query): JsonQuery<HistoryQuery>,
) -> Result<Json<TelemetryHistory>, ApiError> {
    let history = state
        .with_database(move |connection| {
            db::telemetry_history(connection, &id, query.limit.unwrap_or(120))
        })
        .await?;
    Ok(Json(history))
}

async fn client_changes(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<String>,
) -> Result<Json<Value>, ApiError> {
    let changes = state
        .with_database(move |connection| db::client_changes(connection, &id))
        .await?;
    Ok(Json(json!({ "changes": changes })))
}

async fn admin_delete_client(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<String>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |connection| db::delete_client(connection, &id))
        .await?;
    Ok(Json(json!({ "deleted": true })))
}

async fn admin_set_note(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<String>,
    Json(request): Json<NoteRequest>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |connection| db::set_note(connection, &id, &request.note))
        .await?;
    Ok(Json(json!({ "updated": true })))
}

async fn admin_set_asset_overrides(
    State(state): State<AppState>,
    JsonPath(id): JsonPath<String>,
    Json(request): Json<AssetOverrideRequest>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |connection| {
            db::set_asset_overrides(connection, &id, &request.asset_code, &request.user_name)
        })
        .await?;
    Ok(Json(json!({"updated": true})))
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "service": "furnace-server" }))
}

async fn index() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; \
                 img-src 'self' data:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        ant_assets::INDEX_HTML,
    )
}

// 前端产物由 build.rs 内嵌：带哈希的入口/chunk 使用 immutable 长缓存，
// 其余（如 theme-init.js）保持 no-cache；响应由 CompressionLayer 按 Accept-Encoding 压缩。
async fn ant_asset(Path(path): Path<String>, headers: HeaderMap) -> Response {
    let Some(asset) = ant_assets::ASSETS.iter().find(|asset| asset.name == path) else {
        return not_found().await.into_response();
    };
    let hashed = asset.name.starts_with("app.") || asset.name.starts_with("chunk-");
    let cache_control = if hashed {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let not_modified = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .any(|candidate| candidate.trim() == asset.etag)
        });
    let mut response = if not_modified {
        Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .body(axum::body::Body::empty())
            .unwrap_or_else(|_| Response::new(axum::body::Body::empty()))
    } else {
        Response::builder()
            .header(header::CONTENT_TYPE, asset.content_type)
            .body(axum::body::Body::from(asset.body))
            .unwrap_or_else(|_| Response::new(axum::body::Body::empty()))
    };
    let response_headers = response.headers_mut();
    response_headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static(cache_control),
    );
    if let Ok(etag) = header::HeaderValue::from_str(asset.etag) {
        response_headers.insert(header::ETAG, etag);
    }
    response_headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    response
}

async fn not_found() -> (StatusCode, Json<Value>) {
    (StatusCode::NOT_FOUND, error_body("接口或页面不存在"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use furnace_protocol::{
        CpuTelemetry, DiskTelemetry, MemoryTelemetry, SCHEMA_VERSION, TELEMETRY_SCHEMA_VERSION,
        TelemetryPayload,
    };
    use hwinfo::{HardwareInfo, Os, SerialInfo};

    #[test]
    fn canonical_asset_serial_ignores_case_and_separators() {
        assert_eq!(
            canonical_asset_serial("XQ1S-9HA 001179"),
            canonical_asset_serial("xq1s9ha001179")
        );
        assert!(canonical_asset_serial("---").is_empty());
        assert_eq!(serial_similarity("33231Z0176107", "33231Z0176108"), 92);
        assert_eq!(serial_similarity("ABC", "ABC"), 100);
        assert_eq!(serial_similarity("ABC", "XYZ"), 0);
    }
    use tower::ServiceExt;

    const TOKEN: &str = "test-token-1234567890";
    const ADMIN_USER: &str = "admin";
    const ADMIN_PASSWORD: &str = "password-123";

    #[test]
    fn software_baseline_does_not_confuse_missing_data_with_missing_program() {
        let programs = vec![("火绒安全软件".to_owned(), "6.0.1".to_owned())];
        assert_eq!(
            baseline_outcome("required", "火绒", "", true, false, &programs).0,
            "noncompliant"
        );
        assert_eq!(
            baseline_outcome("required", "火绒安全软件", "6.0.1", true, false, &programs).0,
            "compliant"
        );
        assert_eq!(
            baseline_outcome("blocked", "火绒安全软件", "6.0.1", true, false, &programs).0,
            "noncompliant"
        );
        assert_eq!(
            baseline_outcome("required", "火绒安全软件", "", false, false, &programs).0,
            "unknown"
        );
        assert_eq!(
            baseline_outcome("required", "火绒安全软件", "", true, true, &programs).0,
            "unknown"
        );
    }

    fn telemetry(client_id: &str) -> TelemetryPayload {
        TelemetryPayload {
            schema_version: TELEMETRY_SCHEMA_VERSION,
            client_id: client_id.into(),
            agent_version: "0.1.1".into(),
            collected_at: chrono::Utc::now().to_rfc3339(),
            uptime_seconds: 3600,
            cpu: CpuTelemetry {
                usage_percent: 12.5,
                logical_cores: 16,
            },
            memory: MemoryTelemetry {
                total_bytes: 32 * 1024 * 1024 * 1024,
                used_bytes: 8 * 1024 * 1024 * 1024,
                available_bytes: 24 * 1024 * 1024 * 1024,
                usage_percent: 25.0,
            },
            gpus: Vec::new(),
            temperatures: Default::default(),
            battery: None,
            sampling_interval_seconds: Some(30),
            disks: vec![DiskTelemetry {
                mount: "C:\\".into(),
                total_bytes: 100,
                free_bytes: 40,
                usage_percent: 60.0,
            }],
            disk_io: None,
            network: Vec::new(),
            wifi: None,
            connectivity: Vec::new(),
            recent_errors: Vec::new(),
            backfill: Vec::new(),
            ip_addresses: vec!["192.168.1.10".into()],
            mac_addresses: vec!["AA:BB:CC:DD:EE:FF".into()],
        }
    }

    fn payload(client_id: &str) -> UploadPayload {
        UploadPayload {
            schema_version: SCHEMA_VERSION,
            client_id: client_id.into(),
            app_version: "0.1.1".into(),
            client_kind: furnace_protocol::ClientKind::Desktop,
            hardware: HardwareInfo {
                os: Some(Os {
                    hostname: Some(format!("host-{client_id}")),
                    ..Default::default()
                }),
                ..Default::default()
            },
            serials: SerialInfo::default(),
        }
    }

    fn test_app() -> (Router, tempfile::TempDir) {
        let directory = tempfile::tempdir().unwrap();
        let connection = crate::db::open(&directory.path().join("test.db")).unwrap();
        (
            router(AppState::new(
                connection,
                sha256(TOKEN.as_bytes()),
                admin_hash_for(ADMIN_USER, ADMIN_PASSWORD),
                ItAssetsConfig::default(),
                crate::nms::NmsRuntime::ephemeral(),
            )),
            directory,
        )
    }

    fn authorized(path: &str) -> axum::http::Request<Body> {
        axum::http::Request::builder()
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap()
    }

    fn admin_header() -> String {
        format!(
            "Basic {}",
            STANDARD.encode(format!("{ADMIN_USER}:{ADMIN_PASSWORD}"))
        )
    }

    #[tokio::test]
    async fn api_token_is_read_only_and_revocation_is_immediate() {
        let (app, _directory) = test_app();
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/admin/api-tokens")
            .header(header::AUTHORIZATION, admin_header())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({"name":"integration"}).to_string()))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let token = data["token"].as_str().unwrap();
        let id = data["id"].as_i64().unwrap();
        for (path, expected) in [
            ("/api/v1/clients", StatusCode::OK),
            ("/api/clients", StatusCode::UNAUTHORIZED),
            ("/api/admin/api-tokens", StatusCode::UNAUTHORIZED),
        ] {
            let request = axum::http::Request::builder()
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                app.clone().oneshot(request).await.unwrap().status(),
                expected
            );
        }
        let list = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/admin/api-tokens")
                    .header(header::AUTHORIZATION, admin_header())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let list_body = to_bytes(list.into_body(), usize::MAX).await.unwrap();
        assert!(!String::from_utf8_lossy(&list_body).contains(token));
        let revoke = axum::http::Request::builder()
            .method("DELETE")
            .uri(format!("/api/admin/api-tokens/{id}"))
            .header(header::AUTHORIZATION, admin_header())
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(revoke).await.unwrap().status(),
            StatusCode::OK
        );
        let request = axum::http::Request::builder()
            .uri("/api/v1/clients")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.oneshot(request).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
    }

    #[test]
    fn existing_probe_binding_survives_merged_desktop_metadata() {
        let directory = tempfile::tempdir().unwrap();
        let mut db = crate::db::open(&directory.path().join("test.db")).unwrap();
        let one = sha256(b"first-key");
        let two = sha256(b"second-key");
        db.execute("INSERT INTO probe_keys(id,name,token_hash,scope,created_at) VALUES(1,'one',?1,'shared','now')",params![one.as_slice()]).unwrap();
        db.execute("INSERT INTO probe_keys(id,name,token_hash,scope,created_at) VALUES(2,'two',?1,'shared','now')",params![two.as_slice()]).unwrap();
        db.execute("INSERT INTO clients(client_id,first_seen,last_seen,client_kind) VALUES('probe-id','now','now','desktop')",[]).unwrap();
        db.execute(
            "INSERT INTO probe_key_clients(key_id,client_id) VALUES(1,'probe-id')",
            [],
        )
        .unwrap();
        assert!(authorize_probe(&mut db, &one, "probe-id").is_ok());
        assert!(authorize_probe(&mut db, &two, "probe-id").is_err());
    }

    #[tokio::test]
    async fn agnet_key_can_read_cached_asset_and_unknown_key_cannot() {
        let (app, _directory) = test_app();
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/admin/probe-keys")
            .header(header::AUTHORIZATION, admin_header())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"name":"cache test","scope":"shared","server_url":"http://localhost:8787"})
                    .to_string(),
            ))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let token = data["token"].as_str().unwrap();
        for path in ["/api/probe/asset/metadata", "/api/probe/asset"] {
            let request = axum::http::Request::builder()
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_ne!(response.status(), StatusCode::UNAUTHORIZED);
            let request = axum::http::Request::builder()
                .uri(path)
                .header(header::AUTHORIZATION, "Bearer invalid-key")
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                app.clone().oneshot(request).await.unwrap().status(),
                StatusCode::UNAUTHORIZED
            );
        }
    }

    #[tokio::test]
    async fn identity_candidates_require_admin() {
        let (app, _directory) = test_app();
        let response = app
            .clone()
            .oneshot(authorized("/api/admin/identity/candidates"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let request = axum::http::Request::builder()
            .uri("/api/admin/identity/candidates")
            .header(header::AUTHORIZATION, admin_header())
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.oneshot(request).await.unwrap().status(), StatusCode::OK);
    }

    async fn upload_client(app: &Router, client_id: &str) -> UploadResponse {
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/upload")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&payload(client_id)).unwrap()))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn acknowledged_alert_remains_visible_and_becomes_pending_when_it_reoccurs() {
        let (app, directory) = test_app();
        upload_client(&app, "client-1").await;
        let db = crate::db::open(&directory.path().join("test.db")).unwrap();
        db.execute(
            "INSERT INTO device_alerts(client_id,kind,active,updated_at) VALUES('client-1','disk_low',1,'2000-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO alert_occurrences(client_id,kind,started_at) VALUES('client-1','disk_low','2000-01-01T00:00:00Z')",
            [],
        ).unwrap();

        let before = app
            .clone()
            .oneshot(authorized("/api/alerts"))
            .await
            .unwrap();
        let before: Value =
            serde_json::from_slice(&to_bytes(before.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(before["alerts"].as_array().unwrap().len(), 1);

        let acknowledgement = axum::http::Request::builder()
            .method("POST")
            .uri("/api/admin/alerts/client-1/disk_low/ack")
            .header(header::AUTHORIZATION, admin_header())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"note":""}"#))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(acknowledgement).await.unwrap().status(),
            StatusCode::OK
        );

        let acknowledged = app
            .clone()
            .oneshot(authorized("/api/alerts"))
            .await
            .unwrap();
        let acknowledged: Value = serde_json::from_slice(
            &to_bytes(acknowledged.into_body(), usize::MAX)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(acknowledged["alerts"].as_array().unwrap().len(), 1);
        assert_eq!(acknowledged["alerts"][0]["status"], "acknowledged");
        assert_eq!(acknowledged["alerts"][0]["note"], "");

        db.execute("UPDATE device_alerts SET updated_at='2999-01-01T00:00:00Z' WHERE client_id='client-1' AND kind='disk_low'", []).unwrap();
        let repeated = app.oneshot(authorized("/api/alerts")).await.unwrap();
        let repeated: Value =
            serde_json::from_slice(&to_bytes(repeated.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(repeated["alerts"].as_array().unwrap().len(), 1);
        assert_eq!(repeated["alerts"][0]["status"], "pending");
    }

    #[tokio::test]
    async fn collection_quality_includes_probes_without_snapshots() {
        let (app, directory) = test_app();
        let db = crate::db::open(&directory.path().join("test.db")).unwrap();
        db.execute("INSERT INTO clients(client_id,hostname,first_seen,last_seen,client_kind) VALUES('probe-empty','probe-empty','now','now','probe')", []).unwrap();
        let request = axum::http::Request::builder()
            .uri("/api/admin/collection-quality")
            .header(header::AUTHORIZATION, admin_header())
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["devices"].as_array().unwrap().len(), 1);
        assert_eq!(data["devices"][0]["snapshot_state"], "missing");
        assert_eq!(data["devices"][0]["status_available"], false);
    }

    #[tokio::test]
    async fn collection_quality_exposes_update_check_state() {
        let (app, directory) = test_app();
        let db = crate::db::open(&directory.path().join("test.db")).unwrap();
        db.execute(
            "INSERT INTO clients(client_id,hostname,first_seen,last_seen,client_kind) VALUES('probe-policy','probe-policy','now','now','probe')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO probe_policy_checks(client_id,agent_version,checked_at,update_checked_at,update_error)
             VALUES('probe-policy','2.2.4','2026-12-24T00:00:00Z','2026-12-24T00:00:00Z','下载更新超时')",
            [],
        )
        .unwrap();
        let request = axum::http::Request::builder()
            .uri("/api/admin/collection-quality")
            .header(header::AUTHORIZATION, admin_header())
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["devices"][0]["update_error"], "下载更新超时");
        assert_eq!(
            data["devices"][0]["update_checked_at"],
            "2026-12-24T00:00:00Z"
        );
        assert_eq!(data["versions"][0]["update_errors"], 1);
    }

    #[tokio::test]
    async fn task_result_and_retry_only_requeue_failed_targets() {
        let (app, directory) = test_app();
        let db = crate::db::open(&directory.path().join("test.db")).unwrap();
        for id in ["probe-ok", "probe-failed", "probe-pending"] {
            db.execute("INSERT INTO clients(client_id,hostname,first_seen,last_seen,client_kind) VALUES(?1,?1,'now','now','probe')", params![id]).unwrap();
        }
        db.execute("INSERT INTO probe_tasks(id,kind,requested_at,status) VALUES(1,'collect','now','failed')", []).unwrap();
        db.execute("INSERT INTO probe_task_targets(task_id,client_id,status,result,updated_at) VALUES(1,'probe-ok','done','采集成功','now'),(1,'probe-failed','failed','连接超时','now'),(1,'probe-pending','issued','','now')", []).unwrap();
        let request = axum::http::Request::builder()
            .uri("/api/admin/tasks/1/targets")
            .header(header::AUTHORIZATION, admin_header())
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let results: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(results["targets"].as_array().unwrap().len(), 3);
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/admin/tasks/1/retry-failed")
            .header(header::AUTHORIZATION, admin_header())
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let retry: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(retry["targets"], 1);
        let retry_id = retry["id"].as_i64().unwrap();
        let request = axum::http::Request::builder()
            .uri(format!("/api/admin/tasks/{retry_id}/targets"))
            .header(header::AUTHORIZATION, admin_header())
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let results: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(results["targets"].as_array().unwrap().len(), 1);
        assert_eq!(results["targets"][0]["client_id"], "probe-failed");
        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/admin/tasks/{retry_id}/retry-failed"))
            .header(header::AUTHORIZATION, admin_header())
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.oneshot(request).await.unwrap().status(),
            StatusCode::CONFLICT
        );
    }

    #[tokio::test]
    async fn probe_keys_bind_limit_access_and_revoke() {
        let (app, _directory) = test_app();
        async fn create(app: &Router, scope: &str) -> (i64, String) {
            let req = axum::http::Request::builder()
                .method("POST")
                .uri("/api/admin/probe-keys")
                .header(header::AUTHORIZATION, admin_header())
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"name":"test","scope":scope,"server_url":"http://localhost:8787"})
                        .to_string(),
                ))
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            let data: Value =
                serde_json::from_slice(&to_bytes(res.into_body(), usize::MAX).await.unwrap())
                    .unwrap();
            (
                data["id"].as_i64().unwrap(),
                data["token"].as_str().unwrap().to_owned(),
            )
        }
        async fn submit(app: &Router, token: &str, id: &str, probe: bool) -> StatusCode {
            let mut data = payload(id);
            if probe {
                data.client_kind = furnace_protocol::ClientKind::Probe;
            }
            let req = axum::http::Request::builder()
                .method("POST")
                .uri("/api/upload")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&data).unwrap()))
                .unwrap();
            app.clone().oneshot(req).await.unwrap().status()
        }
        let (id, token) = create(&app, "single").await;
        for platform in ["windows", "unix"] {
            let req = axum::http::Request::builder()
                .uri(format!(
                    "/api/probe/install/{platform}/{token}?server_url=http%3A%2F%2Flocalhost%3A8787"
                ))
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            let script = String::from_utf8(
                to_bytes(res.into_body(), usize::MAX)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap();
            assert!(!script.starts_with('\u{feff}'));
            assert!(script.contains("http://localhost:8787") && script.contains(&token));
            assert!(!script.contains("releases/latest/download/furnace-probe-install"));
        }
        assert_eq!(
            submit(&app, &token, "probe-a", false).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(submit(&app, &token, "probe-a", true).await, StatusCode::OK);
        async fn policy(app: &Router, token: &str, id: &str) -> Value {
            let req = axum::http::Request::builder()
                .method("POST")
                .uri("/api/probe/policy")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"client_id":id,"agent_version":"1.0.6"}).to_string(),
                ))
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            serde_json::from_slice(&to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap()
        }
        assert_eq!(policy(&app, &token, "probe-a").await["auto_update"], false);
        let req = axum::http::Request::builder()
            .method("PUT")
            .uri(format!("/api/admin/probe-keys/{id}"))
            .header(header::AUTHORIZATION, admin_header())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({"auto_update":true}).to_string()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(policy(&app, &token, "probe-a").await["auto_update"], true);
        // Older agents omit the updater version and must never be asked to self-update.
        let old = axum::http::Request::builder()
            .method("POST")
            .uri("/api/probe/policy")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({"client_id":"probe-a"}).to_string()))
            .unwrap();
        let response = app.clone().oneshot(old).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(body["auto_update"], false);

        assert_eq!(
            submit(&app, &token, "probe-b", true).await,
            StatusCode::UNAUTHORIZED
        );
        let req = axum::http::Request::builder()
            .uri("/api/clients")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let req = axum::http::Request::builder()
            .method("DELETE")
            .uri(format!("/api/admin/probe-keys/{id}"))
            .header(header::AUTHORIZATION, admin_header())
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(
            submit(&app, &token, "probe-a", true).await,
            StatusCode::UNAUTHORIZED
        );
        let (_, shared) = create(&app, "shared").await;
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/telemetry")
            .header(header::AUTHORIZATION, format!("Bearer {shared}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&telemetry("probe-first-telemetry")).unwrap(),
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(
            submit(&app, &shared, "probe-first-telemetry", true).await,
            StatusCode::OK
        );
        assert_eq!(submit(&app, &shared, "probe-c", true).await, StatusCode::OK);
        assert_eq!(submit(&app, &shared, "probe-d", true).await, StatusCode::OK);
        upload_client(&app, "desktop").await;
        assert_eq!(
            submit(&app, &shared, "desktop", true).await,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn agnet_proxy_settings_require_admin_and_https() {
        let (app, _directory) = test_app();
        async fn save(app: &Router, authorization: &str, url: &str, enabled: bool) -> StatusCode {
            let request = axum::http::Request::builder()
                .method("PUT")
                .uri("/api/admin/agnet-proxy")
                .header(header::AUTHORIZATION, authorization)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"enabled":enabled,"url":url}).to_string()))
                .unwrap();
            app.clone().oneshot(request).await.unwrap().status()
        }
        assert_eq!(
            save(
                &app,
                &format!("Bearer {TOKEN}"),
                "https://example.test",
                true
            )
            .await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            save(&app, &admin_header(), "http://example.test", true).await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            save(
                &app,
                &admin_header(),
                "https://user:password@example.test",
                true
            )
            .await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            save(&app, &admin_header(), "https://example.test/path", true).await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            save(&app, &admin_header(), "https://example.test/", true).await,
            StatusCode::OK
        );
        let request = axum::http::Request::builder()
            .uri("/api/admin/agnet-proxy")
            .header(header::AUTHORIZATION, admin_header())
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["enabled"], true);
        assert_eq!(data["url"], "https://example.test");
    }

    #[tokio::test]
    async fn probe_key_can_be_reused_and_legacy_key_restored() {
        let directory = tempfile::tempdir().unwrap();
        let connection = crate::db::open(&directory.path().join("test.db")).unwrap();
        let state = AppState::new(
            connection,
            sha256(TOKEN.as_bytes()),
            admin_hash_for(ADMIN_USER, ADMIN_PASSWORD),
            ItAssetsConfig::default(),
            crate::nms::NmsRuntime::ephemeral(),
        );
        let app = router(state.clone());
        let create = axum::http::Request::builder()
            .method("POST")
            .uri("/api/admin/probe-keys")
            .header(header::AUTHORIZATION, admin_header())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"name":"reuse","scope":"shared","server_url":"http://localhost:8787"})
                    .to_string(),
            ))
            .unwrap();
        let response = app.clone().oneshot(create).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let id = data["id"].as_i64().unwrap();
        let token = data["token"].as_str().unwrap().to_owned();
        let encrypted: Vec<u8> = state
            .database
            .lock()
            .unwrap()
            .query_row(
                "SELECT encrypted_token FROM probe_keys WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            !encrypted
                .windows(token.len())
                .any(|part| part == token.as_bytes())
        );
        async fn detail(app: &Router, id: i64) -> Value {
            let req = axum::http::Request::builder()
                .uri(format!("/api/admin/probe-keys/{id}"))
                .header(header::AUTHORIZATION, admin_header())
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(
                res.headers().get(header::CACHE_CONTROL).unwrap(),
                "no-store"
            );
            serde_json::from_slice(&to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap()
        }
        assert_eq!(detail(&app, id).await["token"], token);
        state
            .database
            .lock()
            .unwrap()
            .execute(
                "UPDATE probe_keys SET encrypted_token=NULL WHERE id=?1",
                params![id],
            )
            .unwrap();
        assert!(detail(&app, id).await["token"].is_null());
        let bad = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/admin/probe-keys/{id}/recover"))
            .header(header::AUTHORIZATION, admin_header())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({"token":"a".repeat(64)}).to_string()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(bad).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        let recover = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/admin/probe-keys/{id}/recover"))
            .header(header::AUTHORIZATION, admin_header())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({"token":token}).to_string()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(recover).await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(detail(&app, id).await["token"], token);
        state
            .database
            .lock()
            .unwrap()
            .execute(
                "UPDATE probe_keys SET encrypted_token=NULL WHERE id=?1",
                params![id],
            )
            .unwrap();
        let mut payload = payload("legacy-probe");
        payload.client_kind = furnace_protocol::ClientKind::Probe;
        let upload = axum::http::Request::builder()
            .method("POST")
            .uri("/api/upload")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&payload).unwrap()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(upload).await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(detail(&app, id).await["token"], token);
        let unauth = axum::http::Request::builder()
            .uri(format!("/api/admin/probe-keys/{id}"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.oneshot(unauth).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn 健康检查公开且数据接口要求令牌() {
        let (app, _directory) = test_app();
        let health = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(health.status(), StatusCode::OK);
        let denied = app
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/clients")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        let body = to_bytes(denied.into_body(), usize::MAX).await.unwrap();
        let error: Value = serde_json::from_slice(&body).unwrap();
        assert!(error["error"].is_string());
    }

    #[tokio::test]
    async fn 上传查询和快照接口返回统一结构() {
        let (app, _directory) = test_app();
        let upload = upload_client(&app, "client-1").await;
        let response = app
            .clone()
            .oneshot(authorized("/api/clients"))
            .await
            .unwrap();
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["clients"][0]["client_id"], "client-1");
        let response = app
            .clone()
            .oneshot(authorized(&format!(
                "/api/snapshots/{}",
                upload.snapshot_id
            )))
            .await
            .unwrap();
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["payload"]["client_id"], "client-1");
        assert!(data["changes"].is_array());
    }

    #[tokio::test]
    async fn 错误请求和未知路由均为_json_错误() {
        let (app, _directory) = test_app();
        for (path, expected) in [
            ("/api/compare", StatusCode::BAD_REQUEST),
            ("/api/missing", StatusCode::NOT_FOUND),
            ("/api/snapshots/nope", StatusCode::BAD_REQUEST),
            (
                "/api/agent/commands?client_id=client-1",
                StatusCode::NOT_FOUND,
            ),
        ] {
            let response = app.clone().oneshot(authorized(path)).await.unwrap();
            assert_eq!(response.status(), expected, "{path}");
            assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
            let data: Value =
                serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                    .unwrap();
            assert!(data["error"].is_string());
        }
    }

    #[tokio::test]
    async fn 超过八_mib_的上传返回_413_json() {
        let (app, _directory) = test_app();
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/upload")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(vec![b' '; MAX_UPLOAD_BYTES + 1]))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["error"], "上传请求体不能超过 8 MiB");
    }

    #[tokio::test]
    async fn 遥测写入后出现在设备列表与历史中() {
        let (app, _directory) = test_app();
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/telemetry")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&telemetry("client-1")).unwrap(),
            ))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response = app
            .clone()
            .oneshot(authorized("/api/clients"))
            .await
            .unwrap();
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["clients"][0]["client_id"], "client-1");
        assert_eq!(data["clients"][0]["cpu_percent"], 12.5);
        let response = app
            .oneshot(authorized("/api/clients/client-1/telemetry?limit=10"))
            .await
            .unwrap();
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["samples"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn agnet_version_uses_latest_telemetry() {
        let (app, _directory) = test_app();
        let mut inventory = payload("version-probe");
        inventory.client_kind = furnace_protocol::ClientKind::Probe;
        let upload = axum::http::Request::builder()
            .method("POST")
            .uri("/api/upload")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&inventory).unwrap()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(upload).await.unwrap().status(),
            StatusCode::OK
        );
        let mut telemetry = telemetry("version-probe");
        telemetry.agent_version = "1.0.3".into();
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/telemetry")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&telemetry).unwrap()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::OK
        );
        let response = app.oneshot(authorized("/api/clients")).await.unwrap();
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["clients"][0]["app_version"], "1.0.3");
    }

    #[tokio::test]
    async fn 拒绝异常遥测数值() {
        let (app, _directory) = test_app();
        let mut payload = telemetry("client-1");
        payload.cpu.usage_percent = 150.0;
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/telemetry")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&payload).unwrap()))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn 备注需要管理员权限且不改动原始主机名() {
        let (app, _directory) = test_app();
        upload_client(&app, "client-1").await;

        let denied = axum::http::Request::builder()
            .method("PUT")
            .uri("/api/admin/clients/client-1/note")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"note":"前台显示器"}"#))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(denied).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );

        let request = axum::http::Request::builder()
            .method("PUT")
            .uri("/api/admin/clients/client-1/note")
            .header(header::AUTHORIZATION, admin_header())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"note":"前台显示器"}"#))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["updated"], true);

        let response = app
            .clone()
            .oneshot(authorized("/api/clients"))
            .await
            .unwrap();
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["clients"][0]["note"], "前台显示器");
        assert_eq!(data["clients"][0]["hostname"], "host-client-1");
        let response = app
            .oneshot(authorized("/api/clients/client-1"))
            .await
            .unwrap();
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["client"]["note"], "前台显示器");
    }

    #[tokio::test]
    async fn 删除设备需要正确的用户名密码() {
        let (app, _directory) = test_app();
        upload_client(&app, "client-1").await;

        let missing = axum::http::Request::builder()
            .method("DELETE")
            .uri("/api/admin/clients/client-1")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(missing).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );

        let legacy = axum::http::Request::builder()
            .method("DELETE")
            .uri("/api/admin/clients/client-1")
            .header("x-furnace-admin", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(legacy).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );

        let wrong = axum::http::Request::builder()
            .method("DELETE")
            .uri("/api/admin/clients/client-1")
            .header(
                header::AUTHORIZATION,
                format!("Basic {}", STANDARD.encode("admin:wrong-password")),
            )
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(wrong).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );

        let request = axum::http::Request::builder()
            .method("DELETE")
            .uri("/api/admin/clients/client-1")
            .header(header::AUTHORIZATION, admin_header())
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(data["deleted"], true);

        let response = app
            .clone()
            .oneshot(authorized("/api/clients"))
            .await
            .unwrap();
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert!(data["clients"].as_array().unwrap().is_empty());
        let response = app
            .oneshot(authorized("/api/clients/client-1"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn index_references_hashed_assets_and_theme_bootstrap() {
        let (app, _dir) = test_app();
        let response = app
            .oneshot(
                axum::http::Request::builder()
                    .uri("/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok()),
            Some("no-cache")
        );
        let body = String::from_utf8(
            to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(body.contains("/ant/theme-init.js"));
        assert!(body.contains("/ant/app."));
        assert!(body.contains("type=\"module\""));
    }

    #[tokio::test]
    async fn list_endpoints_support_etag_revalidation() {
        let (app, _dir) = test_app();
        let response = app
            .clone()
            .oneshot(authorized("/api/clients"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let etag = response
            .headers()
            .get(header::ETAG)
            .and_then(|value| value.to_str().ok())
            .expect("列表接口应返回 ETag")
            .to_string();
        assert!(etag.starts_with('"') && etag.ends_with('"'));
        let request = axum::http::Request::builder()
            .uri("/api/clients")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::IF_NONE_MATCH, &etag)
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(
            response
                .headers()
                .get(header::ETAG)
                .and_then(|value| value.to_str().ok()),
            Some(etag.as_str())
        );
        assert!(
            to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn hashed_assets_are_immutable_compressible_and_revalidate_by_etag() {
        let (app, _dir) = test_app();
        let script = ant_assets::ASSETS
            .iter()
            .find(|asset| asset.name.starts_with("app.") && asset.name.ends_with(".js"))
            .expect("应存在带哈希的入口脚本");
        let request = axum::http::Request::builder()
            .uri(format!("/ant/{}", script.name))
            .header(header::ACCEPT_ENCODING, "gzip")
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok()),
            Some("public, max-age=31536000, immutable")
        );
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_ENCODING)
                .and_then(|value| value.to_str().ok()),
            Some("gzip")
        );
        let etag = response
            .headers()
            .get(header::ETAG)
            .and_then(|value| value.to_str().ok())
            .expect("应返回 ETag")
            .to_string();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert!(body.len() < script.body.len(), "gzip 响应应小于原文");

        let request = axum::http::Request::builder()
            .uri(format!("/ant/{}", script.name))
            .header(header::IF_NONE_MATCH, &etag)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED);

        let request = axum::http::Request::builder()
            .uri("/ant/missing.js")
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn probe_tasks_accept_probe_key_and_complete_result() {
        let (app, _directory) = test_app();
        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/api/admin/probe-keys")
            .header(header::AUTHORIZATION, admin_header())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"name":"probe","scope":"single","server_url":"http://localhost:8787"})
                    .to_string(),
            ))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let data: Value =
            serde_json::from_slice(&to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap();
        let token = data["token"].as_str().unwrap().to_owned();

        let mut upload = payload("probe-a");
        upload.client_kind = furnace_protocol::ClientKind::Probe;
        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/api/upload")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&upload).unwrap()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::OK
        );

        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/api/admin/tasks")
            .header(header::AUTHORIZATION, admin_header())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"kind":"collect","client_ids":["probe-a"]}).to_string(),
            ))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let task: Value =
            serde_json::from_slice(&to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap();
        let task_id = task["id"].as_i64().unwrap();
        assert_eq!(task["targets"], 1);

        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/api/probe/tasks")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({"client_id":"probe-a"}).to_string()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let tasks: Value =
            serde_json::from_slice(&to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap();
        assert_eq!(tasks["tasks"][0]["id"], task_id);
        assert_eq!(tasks["tasks"][0]["kind"], "collect");

        let req = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/probe/tasks/{task_id}/result"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"client_id":"probe-a","status":"done","result":"已安排立即采集"})
                    .to_string(),
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::OK
        );

        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/api/probe/tasks")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({"client_id":"someone-else"}).to_string()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
    }
}
