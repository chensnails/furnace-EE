//! v2.6.0 统一告警、运维清单与资产对账（只读融合查询）。
//!
//! - 统一告警：合并 LibreNMS 设备告警快照与终端 `device_alerts`/`alert_acknowledgements`，
//!   两类确认机制各自独立，仅新增本地视图，不修改 LibreNMS 或终端告警状态。
//! - 运维清单：Down 端口按「LLDP 链路中断 / 曾有 FDB 学习 / 空闲预留」分层降噪，
//!   未关联资产标注序列号缺失与非网络设备疑似项，并汇总设备↔资产台账差异。
//! - 高利用率端口：按需从 LibreNMS 读取上联与高扇出端口实时速率（复用 60 秒缓存），
//!   避免全量轮询 3420 个端口，也避免依赖同步快照中恒为空的利用率字段。

use crate::api::AppState;
use crate::error::ApiError;
use axum::Json;
use axum::extract::{Query, State};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::task::JoinSet;

use super::{client_from_db, now_text};

fn has_table(db: &Connection, name: &str) -> Result<bool, ApiError> {
    let found: Option<i64> = db
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1",
            params![name],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

fn ack_state(updated_at: &str, ack_at: Option<&str>) -> (&'static str, bool) {
    let confirmed = ack_at.is_some_and(|ack| {
        chrono::DateTime::parse_from_rfc3339(ack)
            .ok()
            .zip(chrono::DateTime::parse_from_rfc3339(updated_at).ok())
            .is_some_and(|(a, b)| a >= b)
    });
    if confirmed {
        ("acknowledged", true)
    } else {
        ("pending", false)
    }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "offline" => "终端离线",
        "ping_gateway" => "网关连通性异常",
        "disk_low" => "磁盘空间不足",
        "cpu_high" => "CPU 占用过高",
        "memory_high" => "内存占用过高",
        "battery_low" => "电池电量低",
        _ => "终端告警",
    }
}

#[derive(Deserialize)]
pub struct UnifiedAlertQuery {
    pub source: Option<String>,
    pub status: Option<String>,
    pub q: Option<String>,
}

/// 合并网络侧与终端侧活动告警，返回统一口径的告警条目与分组计数。
pub async fn unified_alerts(
    State(state): State<AppState>,
    Query(query): Query<UnifiedAlertQuery>,
) -> Result<Json<Value>, ApiError> {
    let source = query.source.unwrap_or_else(|| "all".into());
    let status = query.status.unwrap_or_else(|| "all".into());
    let keyword = query.q.unwrap_or_default().trim().to_lowercase();
    let want_network = matches!(source.as_str(), "all" | "network");
    let want_client = matches!(source.as_str(), "all" | "client");

    let payload = state.with_database(move |db| {
        let mut items: Vec<Value> = Vec::new();
        if want_network {
            let mut stmt = db.prepare(
                "SELECT a.id,a.device_id,a.rule_name,a.severity,a.message,a.timestamp,
                        a.ack_at,a.ack_by,a.ack_note,
                        coalesce(d.display_name,''),coalesce(d.mgmt_ip,''),coalesce(d.hostname,'')
                 FROM nms_alerts a LEFT JOIN nms_devices d ON d.id=a.device_id
                 WHERE a.active=1 ORDER BY a.timestamp DESC LIMIT 500",
            )?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                        row.get::<_, String>(8)?,
                        row.get::<_, String>(9)?,
                        row.get::<_, String>(10)?,
                        row.get::<_, String>(11)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (
                id,
                device_id,
                rule_name,
                severity,
                message,
                timestamp,
                ack_at,
                ack_by,
                ack_note,
                device_name,
                device_ip,
                hostname,
            ) in rows
            {
                let (state_text, confirmed) = ack_state(&timestamp, (!ack_at.is_empty()).then_some(ack_at.as_str()));
                items.push(json!({
                    "uid": format!("network-{id}"),
                    "source": "network",
                    "source_id": id,
                    "target": if device_name.is_empty() { device_ip.clone() } else { device_name.clone() },
                    "detail": device_ip,
                    "rule": rule_name,
                    "severity": severity,
                    "status": state_text,
                    "timestamp": timestamp,
                    "message": message,
                    "ack_by": if confirmed { Some(ack_by) } else { None },
                    "ack_note": if confirmed { Some(ack_note) } else { None },
                    "device_id": device_id,
                    "hostname": hostname,
                    "ack_endpoint": format!("/api/admin/nms/alerts/{id}/ack"),
                }));
            }
        }
        if want_client {
            let mut stmt = db.prepare(
                "SELECT a.client_id,COALESCE(NULLIF(c.note,''),c.hostname,c.client_id),a.kind,a.updated_at,
                        ack.acknowledged_at,ack.note,c.client_kind
                 FROM device_alerts a
                 JOIN clients c ON c.client_id=a.client_id
                 LEFT JOIN alert_acknowledgements ack ON ack.client_id=a.client_id AND ack.kind=a.kind
                 WHERE a.active=1 AND c.deleted_at IS NULL
                 ORDER BY a.updated_at DESC",
            )?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, String>(6)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (client_id, name, kind, updated_at, ack_at, ack_note, client_kind) in rows {
                let (state_text, confirmed) = ack_state(&updated_at, ack_at.as_deref());
                let title = kind_label(&kind);
                items.push(json!({
                    "uid": format!("client-{client_id}-{kind}"),
                    "source": "client",
                    "source_id": client_id,
                    "target": name,
                    "detail": client_kind,
                    "rule": title,
                    "severity": if kind == "offline" { "critical" } else { "warning" },
                    "status": state_text,
                    "timestamp": updated_at,
                    "message": title,
                    "ack_by": if confirmed { ack_at.clone() } else { None },
                    "ack_note": if confirmed { ack_note } else { None },
                    "client_id": client_id,
                    "kind": kind,
                    "ack_endpoint": format!("/api/admin/alerts/{client_id}/{kind}/ack"),
                }));
            }
        }
        items.sort_by(|a, b| {
            b.get("timestamp")
                .and_then(Value::as_str)
                .cmp(&a.get("timestamp").and_then(Value::as_str))
        });
        let counts = json!({
            "network": items.iter().filter(|v| v.get("source") == Some(&json!("network"))).count(),
            "client": items.iter().filter(|v| v.get("source") == Some(&json!("client"))).count(),
            "pending": items.iter().filter(|v| v.get("status") == Some(&json!("pending"))).count(),
            "acknowledged": items.iter().filter(|v| v.get("status") == Some(&json!("acknowledged"))).count(),
        });
        let filtered: Vec<Value> = items
            .into_iter()
            .filter(|item| {
                if status != "all" && item.get("status").and_then(Value::as_str) != Some(status.as_str()) {
                    return false;
                }
                if keyword.is_empty() {
                    return true;
                }
                ["target", "detail", "rule", "message"]
                    .iter()
                    .any(|field| {
                        item.get(*field)
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_lowercase()
                            .contains(&keyword)
                    })
            })
            .collect();
        let total = filtered.len();
        Ok::<_, ApiError>(json!({
            "items": filtered,
            "total": total,
            "counts": counts,
            "synced_at": now_text(),
        }))
    })
    .await?;
    Ok(Json(payload))
}

#[derive(Deserialize)]
pub struct OperationsQuery {
    pub include_idle: Option<String>,
}

/// 运维清单与资产对账：Down 端口降噪、未关联资产、人工覆盖与台账差异。
pub async fn operations(
    State(state): State<AppState>,
    Query(query): Query<OperationsQuery>,
) -> Result<Json<Value>, ApiError> {
    let include_idle = matches!(query.include_idle.as_deref(), Some("1" | "true"));
    let payload = state.with_database(move |db| {
        let has_assets = has_table(db, "it_assets")?;
        let mut stmt = db.prepare(
            "SELECT i.id,i.device_id,i.name,i.description,i.admin_status,i.oper_status,i.speed_bps,
                    coalesce(d.display_name,''),coalesce(d.mgmt_ip,''),
                    EXISTS(SELECT 1 FROM nms_links l WHERE l.local_port_id=i.id AND l.active=1) AS link_down,
                    EXISTS(SELECT 1 FROM nms_fdb f WHERE f.port_id=i.id) AS fdb_seen
             FROM nms_interfaces i JOIN nms_devices d ON d.id=i.device_id
             WHERE i.is_physical=1 AND i.oper_status='down'
             ORDER BY link_down DESC, fdb_seen DESC, i.speed_bps DESC, i.name LIMIT 500",
        )?;
        let down_rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, i64>(9)? != 0,
                    row.get::<_, i64>(10)? != 0,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut attention = 0usize;
        let mut idle_suppressed = 0usize;
        let mut by_device: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        let mut down_ports: Vec<Value> = Vec::new();
        for (
            id,
            device_id,
            name,
            description,
            admin_status,
            oper_status,
            speed_bps,
            device_name,
            device_ip,
            link_down,
            fdb_seen,
        ) in down_rows
        {
            let category = if link_down {
                "link_down"
            } else if fdb_seen {
                "recently_active"
            } else {
                "idle"
            };
            if category == "idle" {
                idle_suppressed += 1;
                if !include_idle {
                    continue;
                }
            } else {
                attention += 1;
                *by_device.entry(device_name.clone()).or_default() += 1;
            }
            down_ports.push(json!({
                "id": id,
                "device_id": device_id,
                "name": name,
                "description": description,
                "admin_status": admin_status,
                "oper_status": oper_status,
                "speed_bps": speed_bps,
                "device_name": device_name,
                "device_ip": device_ip,
                "category": category,
            }));
        }
        let by_device: Vec<Value> = by_device
            .into_iter()
            .map(|(device, count)| json!({ "device": device, "count": count }))
            .collect();

        let unlinked_sql = if has_assets {
            "SELECT d.id,d.display_name,d.mgmt_ip,d.serial,d.vendor,d.model,d.system_name,d.status,
                    d.ipam_notes,d.last_polled_at,
                    (SELECT a.asset_code FROM it_assets a WHERE a.serial_no<>'' AND a.serial_no=d.serial LIMIT 1),
                    (SELECT a.asset_code FROM it_assets a WHERE d.mgmt_ip<>'' AND instr(a.asset_name,d.mgmt_ip)>0 LIMIT 1)
             FROM nms_devices d WHERE d.asset_id=''
             ORDER BY (d.serial=''), d.display_name"
        } else {
            "SELECT d.id,d.display_name,d.mgmt_ip,d.serial,d.vendor,d.model,d.system_name,d.status,
                    d.ipam_notes,d.last_polled_at,NULL,NULL
             FROM nms_devices d WHERE d.asset_id=''
             ORDER BY (d.serial=''), d.display_name"
        };
        let mut stmt = db.prepare(unlinked_sql)?;
        let unlinked = stmt
            .query_map([], |row| {
                let serial: String = row.get(3)?;
                let name: String = row.get(1)?;
                let vendor: String = row.get(4)?;
                let model: String = row.get(5)?;
                let serial_hint: Option<String> = row.get(10)?;
                let ip_hint: Option<String> = row.get(11)?;
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "name": name,
                    "mgmt_ip": row.get::<_, String>(2)?,
                    "serial": serial,
                    "vendor": vendor,
                    "model": model,
                    "system_name": row.get::<_, String>(6)?,
                    "status": row.get::<_, String>(7)?,
                    "ipam_notes": row.get::<_, String>(8)?,
                    "last_polled_at": row.get::<_, String>(9)?,
                    "serial_missing": serial.is_empty(),
                    "suspect_non_network": name.contains("网络适配器") || (vendor.is_empty() && model.is_empty() && serial.is_empty()),
                    "asset_candidate": serial_hint.or(ip_hint),
                }))
            })?
            .collect::<rusqlite::Result<Vec<Value>>>()?;

        let overrides: i64 =
            db.query_row("SELECT count(*) FROM nms_devices WHERE asset_override=1", [], |row| row.get(0))?;
        let duplicate_sql = "SELECT asset_id,count(*) c FROM nms_devices WHERE asset_id<>'' GROUP BY asset_id HAVING c>1";
        let mut stmt = db.prepare(duplicate_sql)?;
        let duplicates = stmt
            .query_map([], |row| {
                Ok(json!({
                    "asset_id": row.get::<_, String>(0)?,
                    "devices": row.get::<_, i64>(1)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<Value>>>()?;
        let mismatch_sql = if has_assets {
            "SELECT count(*) FROM nms_devices d JOIN it_assets a ON a.epandian_id=d.asset_id
             WHERE d.asset_id<>'' AND d.serial<>'' AND a.serial_no<>'' AND d.serial<>a.serial_no"
        } else {
            "SELECT 0"
        };
        let serial_mismatch: i64 = db.query_row(mismatch_sql, [], |row| row.get(0))?;
        let unreconciled: i64 = db.query_row(
            "SELECT count(*) FROM nms_devices WHERE asset_id='' AND ipam_notes<>''",
            [],
            |row| row.get(0),
        )?;
        Ok::<_, ApiError>(json!({
            "down_ports": {
                "items": down_ports,
                "attention": attention,
                "idle_suppressed": idle_suppressed,
                "include_idle": include_idle,
                "by_device": by_device,
            },
            "unlinked_devices": unlinked,
            "reconciliation": {
                "unlinked": unlinked.len(),
                "serial_missing": unlinked.iter().filter(|v| v.get("serial_missing") == Some(&json!(true))).count(),
                "suspect_non_network": unlinked.iter().filter(|v| v.get("suspect_non_network") == Some(&json!(true))).count(),
                "overrides": overrides,
                "duplicate_asset": duplicates,
                "serial_mismatch": serial_mismatch,
                "ipam_hint_unlinked": unreconciled,
            },
        }))
    })
    .await?;
    Ok(Json(payload))
}

#[derive(Deserialize)]
pub struct HighUtilizationQuery {
    pub limit: Option<usize>,
    pub threshold: Option<f64>,
}

/// 按需读取 LLDP 上联口与 FDB 高扇出端口的实时利用率，返回 TopN。
pub async fn high_utilization(
    State(state): State<AppState>,
    Query(query): Query<HighUtilizationQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = query.limit.unwrap_or(20).clamp(1, 50);
    let threshold = query.threshold.unwrap_or(70.0).clamp(1.0, 100.0);
    let candidates = state
        .with_database(move |db| {
            let mut stmt = db.prepare(
                "SELECT DISTINCT i.id,i.device_id,i.name,i.speed_bps,
                        coalesce(d.display_name,''),coalesce(d.hostname,''),coalesce(d.mgmt_ip,'')
                 FROM nms_interfaces i JOIN nms_devices d ON d.id=i.device_id
                 WHERE i.is_physical=1 AND i.oper_status='up' AND (
                    i.id IN (SELECT local_port_id FROM nms_links WHERE active=1)
                    OR i.id IN (SELECT port_id FROM (SELECT port_id FROM nms_fdb GROUP BY port_id ORDER BY count(*) DESC LIMIT 20))
                 )
                 ORDER BY i.speed_bps DESC LIMIT 60",
            )?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok::<_, ApiError>(rows)
        })
        .await?;
    let client = {
        let db = state
            .database
            .lock()
            .map_err(|_| ApiError::internal("数据库锁已失效"))?;
        client_from_db(&db, &state.nms).ok()
    };
    let Some(client) = client else {
        return Err(ApiError::bad_request("尚未配置有效的 LibreNMS 接入信息"));
    };
    let mut items: Vec<Value> = Vec::new();
    let mut fetched = 0usize;
    for chunk in candidates.chunks(8) {
        let mut tasks = JoinSet::new();
        for (id, device_id, name, speed_bps, device_name, hostname, mgmt_ip) in chunk {
            if let Some(live) = state.nms.cache_get(&(*id, name.clone())) {
                fetched += 1;
                let peak = live
                    .in_perc
                    .unwrap_or(0.0)
                    .max(live.out_perc.unwrap_or(0.0));
                if peak >= threshold {
                    items.push(json!({
                        "id": id,
                        "device_id": device_id,
                        "name": name,
                        "device_name": device_name,
                        "device_ip": mgmt_ip,
                        "speed_bps": speed_bps,
                        "in_perc": live.in_perc,
                        "out_perc": live.out_perc,
                        "in_bps": live.in_bps,
                        "out_bps": live.out_bps,
                        "peak_perc": peak,
                        "last_polled_at": live.last_polled_at,
                    }));
                }
                continue;
            }
            let client = client.clone();
            let hostname = hostname.clone();
            let name = name.clone();
            let id = *id;
            let device_id = *device_id;
            let speed_bps = *speed_bps;
            let device_name = device_name.clone();
            let mgmt_ip = mgmt_ip.clone();
            tasks.spawn(async move {
                let live = client.port_detail(&hostname, &name).await;
                (id, device_id, name, speed_bps, device_name, mgmt_ip, live)
            });
        }
        while let Some(joined) = tasks.join_next().await {
            let Ok((id, device_id, name, speed_bps, device_name, mgmt_ip, live)) = joined else {
                continue;
            };
            let Ok(live) = live else { continue };
            fetched += 1;
            state.nms.cache_put((id, name.clone()), live.clone());
            let peak = live
                .in_perc
                .unwrap_or(0.0)
                .max(live.out_perc.unwrap_or(0.0));
            if peak >= threshold {
                items.push(json!({
                    "id": id,
                    "device_id": device_id,
                    "name": name,
                    "device_name": device_name,
                    "device_ip": mgmt_ip,
                    "speed_bps": speed_bps,
                    "in_perc": live.in_perc,
                    "out_perc": live.out_perc,
                    "in_bps": live.in_bps,
                    "out_bps": live.out_bps,
                    "peak_perc": peak,
                    "last_polled_at": live.last_polled_at,
                }));
            }
        }
    }
    items.sort_by(|a, b| {
        b.get("peak_perc")
            .and_then(Value::as_f64)
            .partial_cmp(&a.get("peak_perc").and_then(Value::as_f64))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    items.truncate(limit);
    Ok(Json(json!({
        "items": items,
        "total": items.len(),
        "candidates": candidates.len(),
        "fetched": fetched,
        "threshold": threshold,
        "live_ttl_sec": super::LIVE_CACHE_TTL_SEC,
    })))
}
