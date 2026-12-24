//! 四大子系统总览：桌面运维系统、资产系统、IP 管理系统、网络管理系统。
//!
//! 各子系统共用同一 Rust 服务端进程、同一 SQLite 数据库与同一套管理端鉴权；
//! 本接口汇总各子系统的启用状态与关键指标，供管理端总览与导航分组使用。

use crate::api::AppState;
use crate::error::ApiError;
use axum::Json;
use axum::extract::State;
use chrono::{SecondsFormat, Utc};
use rusqlite::Connection;
use serde_json::{Value, json};

struct OverviewCounts {
    devices: i64,
    active_alerts: i64,
    assets: i64,
    asset_configured: bool,
    last_asset_sync: Option<(String, Option<String>, Option<String>)>,
    asset_present: i64,
    asset_missing: i64,
    ipam_networks: i64,
    ipam_addresses: i64,
    ipam_used: i64,
    linkage_anomalies: i64,
    linked_devices: i64,
    nms_devices: i64,
    nms_up: i64,
    nms_ports_down: i64,
    nms_alerts: i64,
}

fn scalar(db: &Connection, sql: &str) -> Result<i64, ApiError> {
    Ok(db.query_row(sql, [], |row| row.get(0))?)
}

fn load_counts(db: &Connection, asset_configured: bool) -> Result<OverviewCounts, ApiError> {
    let devices = scalar(db, "SELECT count(*) FROM clients WHERE deleted_at IS NULL")?;
    let active_alerts = scalar(db, "SELECT count(*) FROM device_alerts WHERE active=1")?;
    let assets = scalar(db, "SELECT count(*) FROM it_assets")?;
    let last_asset_sync = db
        .query_row(
            "SELECT status, COALESCE(finished_at, started_at), error
             FROM it_asset_sync_runs ORDER BY id DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .ok();
    let asset_present = scalar(
        db,
        "SELECT count(*) FROM it_assets WHERE sync_presence='present'",
    )?;
    let asset_missing = scalar(
        db,
        "SELECT count(*) FROM it_assets WHERE sync_presence='missing'",
    )?;
    let ipam_networks = scalar(db, "SELECT count(*) FROM ipam_networks")?;
    let ipam_addresses = scalar(db, "SELECT count(*) FROM ipam_addresses")?;
    let ipam_used = scalar(
        db,
        "SELECT count(*) FROM ipam_addresses WHERE status NOT IN ('available','free')",
    )?;
    let linkage_anomalies = scalar(
        db,
        "SELECT count(*) FROM linkage_anomalies WHERE status='open'",
    )?;
    let linked_devices = scalar(
        db,
        "SELECT count(DISTINCT l.client_id)
         FROM device_asset_links l
         JOIN clients c ON c.client_id=l.client_id AND c.deleted_at IS NULL
         WHERE l.scope='host' AND l.state IN ('suggested','confirmed')",
    )?;
    let nms_devices = scalar(
        db,
        "SELECT count(*) FROM nms_devices WHERE deleted_at IS NULL",
    )?;
    let nms_up = scalar(
        db,
        "SELECT count(*) FROM nms_devices WHERE deleted_at IS NULL AND status='up'",
    )?;
    let nms_ports_down = scalar(
        db,
        "SELECT count(*) FROM nms_interfaces i JOIN nms_devices d ON d.id=i.device_id
         WHERE d.deleted_at IS NULL AND i.is_physical=1 AND i.oper_status!=1",
    )?;
    let nms_alerts = scalar(
        db,
        "SELECT count(*) FROM nms_alerts a JOIN nms_devices d ON d.id=a.device_id
         WHERE a.active=1 AND d.deleted_at IS NULL",
    )?;
    Ok(OverviewCounts {
        devices,
        active_alerts,
        assets,
        asset_configured,
        last_asset_sync,
        asset_present,
        asset_missing,
        ipam_networks,
        ipam_addresses,
        ipam_used,
        linkage_anomalies,
        linked_devices,
        nms_devices,
        nms_up,
        nms_ports_down,
        nms_alerts,
    })
}

pub async fn overview(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let asset_configured = state.it_assets.configured();
    let counts = state
        .with_database(move |db| load_counts(db, asset_configured))
        .await?;
    let asset_status = if !counts.asset_configured && counts.assets == 0 {
        "unconfigured"
    } else {
        "active"
    };
    let asset_sync = counts
        .last_asset_sync
        .as_ref()
        .map(|(status, at, error)| json!({"status": status, "at": at, "error": error}))
        .unwrap_or(Value::Null);
    let generated_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);

    Ok(Json(json!({
        "generated_at": generated_at,
        "items": [
            {
                "key": "desktop_ops",
                "name": "桌面运维系统",
                "status": "active",
                "status_label": "运行中",
                "description": "终端资产采集、设备台账、运行监控、告警与运维任务、身份归并、采集节点与转发密钥管理。",
                "entry": "#/devices",
                "pending": false,
                "capabilities": ["设备", "告警", "运维", "节点", "身份", "接口"],
                "metrics": [
                    {"label": "纳管设备", "value": counts.devices},
                    {"label": "活动告警", "value": counts.active_alerts},
                    {"label": "联动异常", "value": counts.linkage_anomalies},
                ],
            },
            {
                "key": "assets",
                "name": "资产系统",
                "status": asset_status,
                "status_label": match asset_status {
                    "active" => "运行中",
                    _ => "未配置",
                },
                "description": "易盘点 IT 资产台账同步、资产分布大屏、多条件查询、同步计划与接口令牌。",
                "entry": "#/assets",
                "pending": false,
                "capabilities": ["资产大屏", "资产查询", "同步计划", "接口令牌", "部件关联"],
                "configured": counts.asset_configured,
                "metrics": [
                    {"label": "资产总数", "value": counts.assets},
                    {"label": "当前批次", "value": counts.asset_present},
                    {"label": "待核对(缺失)", "value": counts.asset_missing},
                    {"label": "已匹配设备", "value": counts.linked_devices},
                ],
                "last_sync": asset_sync,
            },
            {
                "key": "ipam",
                "name": "IP 管理系统",
                "status": "active",
                "status_label": "运行中",
                "description": "网段规划、IP 地址台账、分配与回收、网段重叠检测、ARP/Ping/TCP 探测与容量告警。",
                "entry": "#/ipam",
                "pending": false,
                "capabilities": ["网段管理", "地址台账", "地址探测", "容量策略", "导入导出"],
                "metrics": [
                    {"label": "网段数", "value": counts.ipam_networks},
                    {"label": "地址数", "value": counts.ipam_addresses},
                    {"label": "已占用", "value": counts.ipam_used},
                ],
            },
            {
                "key": "nms",
                "name": "网络管理系统",
                "status": "active",
                "status_label": "运行中",
                "description": "网络设备纳管与 SNMP 探测、端口与链路监控、带宽/错包阈值告警与网络告警中心（拓扑与配置备份规划中）。",
                "entry": "#/nms",
                "pending": false,
                "capabilities": ["设备纳管", "凭证管理", "端口监控", "指标趋势", "网络告警"],
                "metrics": [
                    {"label": "纳管网元", "value": counts.nms_devices},
                    {"label": "在线设备", "value": counts.nms_up},
                    {"label": "端口 Down", "value": counts.nms_ports_down},
                    {"label": "活动告警", "value": counts.nms_alerts},
                ],
            },
        ],
    })))
}
