//! NMS 轮询结果落库与告警判定：
//! - 接口计数器差分 → 速率、利用率、错包率；首次采集不做差分避免假峰值
//! - 告警：设备失联（连续失败达到阈值）、端口 Down（up→非 up 翻转）、带宽利用率超阈值（持续窗口）、错包率超阈值
//! - 活动告警以 (device_id, kind, subject) 唯一，恢复后写 resolved_at，再次触发会生成新的告警记录

use super::NmsSettings;
use super::snmp::{DeviceMetricsRaw, InterfaceRaw, ProbeOutput};
use crate::error::ApiError;
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub const ALERT_DEVICE_OFFLINE: &str = "device_offline";
pub const ALERT_PORT_DOWN: &str = "port_down";
pub const ALERT_UTILIZATION_HIGH: &str = "utilization_high";
pub const ALERT_ERRORS_HIGH: &str = "errors_high";

#[derive(Debug, Clone, Serialize)]
pub struct PollReport {
    pub ok: bool,
    pub status: String,
    pub error: Option<String>,
    pub warning: Option<String>,
    pub latency_ms: Option<i64>,
    pub interfaces: Option<usize>,
    pub interfaces_up: Option<usize>,
    pub active_alerts: i64,
}

/// 判断接口是否为物理端口（用于端口告警与默认展示），排除 Loopback / VLANIF / Tunnel / Null 等虚拟接口。
pub fn is_physical_interface(if_type: i64, name: &str, descr: &str) -> bool {
    const VIRTUAL_TYPES: [i64; 6] = [24, 53, 131, 135, 136, 150];
    if VIRTUAL_TYPES.contains(&if_type) {
        return false;
    }
    const VIRTUAL_HINTS: [&str; 14] = [
        "loopback",
        "vlanif",
        "vlan-interface",
        "vlanid",
        "inloopback",
        "null",
        "tunnel",
        "virtual",
        "nve",
        "vbdif",
        "mgmt",
        "meth",
        "aux",
        "console",
    ];
    let lower = format!("{name} {descr}").to_ascii_lowercase();
    !VIRTUAL_HINTS.iter().any(|hint| lower.contains(hint))
}

fn counter_delta(current: u64, previous: u64) -> u64 {
    if current >= previous {
        current - previous
    } else if previous <= u64::from(u32::MAX) && current <= u64::from(u32::MAX) {
        // 32 位计数器回绕
        (1u64 << 32) - previous + current
    } else {
        // 64 位计数器回绕或设备重启，按 0 处理
        0
    }
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// 写入或刷新一条活动告警；同一 (device_id, kind, subject) 只保留一条活动记录。
pub fn raise_alert(
    db: &Connection,
    device_id: i64,
    kind: &str,
    subject: &str,
    severity: &str,
    detail: &Value,
    now: &str,
) -> Result<i64, ApiError> {
    let detail_json = detail.to_string();
    let existing: Option<i64> = db
        .query_row(
            "SELECT id FROM nms_alerts WHERE device_id=?1 AND kind=?2 AND subject=?3 AND active=1",
            params![device_id, kind, subject],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        db.execute(
            "UPDATE nms_alerts SET last_seen_at=?2, detail_json=?3, severity=?4 WHERE id=?1",
            params![id, now, detail_json, severity],
        )?;
        Ok(id)
    } else {
        db.execute(
            "INSERT INTO nms_alerts(device_id, kind, subject, severity, active, detail_json, first_seen_at, last_seen_at)
             VALUES(?1, ?2, ?3, ?4, 1, ?5, ?6, ?6)",
            params![device_id, kind, subject, severity, detail_json, now],
        )?;
        Ok(db.last_insert_rowid())
    }
}

/// 恢复活动告警；返回受影响行数（0 表示当时没有活动告警）。
pub fn resolve_alert(
    db: &Connection,
    device_id: i64,
    kind: &str,
    subject: &str,
    now: &str,
) -> Result<usize, ApiError> {
    Ok(db.execute(
        "UPDATE nms_alerts SET active=0, resolved_at=?4, last_seen_at=?4
         WHERE device_id=?1 AND kind=?2 AND subject=?3 AND active=1",
        params![device_id, kind, subject, now],
    )?)
}

struct PrevInterface {
    oper_status: i64,
    high_util_since: Option<String>,
    in_octets: Option<i64>,
    out_octets: Option<i64>,
    in_packets: Option<i64>,
    out_packets: Option<i64>,
    in_errors: Option<i64>,
    out_errors: Option<i64>,
    counter_at: Option<String>,
}

struct InterfaceStats {
    total: usize,
    up: usize,
}

fn delta_to_bps(current: Option<u64>, previous: Option<i64>, seconds: f64) -> f64 {
    match (current, previous) {
        (Some(current), Some(previous)) if previous >= 0 && seconds > 0.0 => {
            round1(counter_delta(current, previous as u64) as f64 * 8.0 / seconds)
        }
        _ => 0.0,
    }
}

fn apply_interfaces(
    db: &Connection,
    device_id: i64,
    interfaces: &[InterfaceRaw],
    settings: &NmsSettings,
    now: DateTime<Utc>,
    now_text: &str,
) -> Result<InterfaceStats, ApiError> {
    let mut previous: HashMap<i64, PrevInterface> = HashMap::new();
    {
        let mut statement = db.prepare(
            "SELECT if_index, oper_status, high_util_since, in_octets, out_octets, in_packets, out_packets,
                    in_errors, out_errors, counter_at
             FROM nms_interfaces WHERE device_id=?1",
        )?;
        let rows = statement.query_map(params![device_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                PrevInterface {
                    oper_status: row.get(1)?,
                    high_util_since: row.get(2)?,
                    in_octets: row.get(3)?,
                    out_octets: row.get(4)?,
                    in_packets: row.get(5)?,
                    out_packets: row.get(6)?,
                    in_errors: row.get(7)?,
                    out_errors: row.get(8)?,
                    counter_at: row.get(9)?,
                },
            ))
        })?;
        for row in rows {
            let (index, prev) = row?;
            previous.insert(index, prev);
        }
    }

    let mut seen = HashSet::new();
    let mut total = 0usize;
    let mut up = 0usize;

    for iface in interfaces {
        seen.insert(iface.if_index);
        let physical = is_physical_interface(iface.if_type, &iface.if_name, &iface.if_descr);
        if physical {
            total += 1;
            if iface.oper_status == 1 {
                up += 1;
            }
        }
        let subject = iface.if_index.to_string();
        let prev = previous.get(&iface.if_index);
        let dt = prev
            .and_then(|item| item.counter_at.as_deref())
            .and_then(|text| DateTime::parse_from_rfc3339(text).ok())
            .map(|at| (now - at.with_timezone(&Utc)).num_milliseconds() as f64 / 1000.0)
            .filter(|seconds| *seconds >= 1.0);

        let mut in_bps = 0.0f64;
        let mut out_bps = 0.0f64;
        let mut utilization = 0.0f64;
        let mut in_errors_delta = 0u64;
        let mut out_errors_delta = 0u64;

        if let (Some(prev), Some(dt)) = (prev, dt) {
            in_bps = delta_to_bps(iface.in_octets, prev.in_octets, dt);
            out_bps = delta_to_bps(iface.out_octets, prev.out_octets, dt);
            if iface.speed_bps > 0 {
                utilization = round1(in_bps.max(out_bps) / iface.speed_bps as f64 * 100.0);
            }
            if let (Some(current), Some(previous)) = (iface.in_errors, prev.in_errors) {
                in_errors_delta = counter_delta(current, previous.max(0) as u64);
            }
            if let (Some(current), Some(previous)) = (iface.out_errors, prev.out_errors) {
                out_errors_delta = counter_delta(current, previous.max(0) as u64);
            }
            let packets = {
                let in_packets = iface
                    .in_packets
                    .zip(prev.in_packets)
                    .map(|(cur, old)| counter_delta(cur, old.max(0) as u64))
                    .unwrap_or(0);
                let out_packets = iface
                    .out_packets
                    .zip(prev.out_packets)
                    .map(|(cur, old)| counter_delta(cur, old.max(0) as u64))
                    .unwrap_or(0);
                in_packets + out_packets
            };
            let errors = in_errors_delta + out_errors_delta;
            let ratio = if errors > 0 {
                if packets > 0 {
                    errors as f64 / packets as f64 * 100.0
                } else {
                    100.0
                }
            } else {
                0.0
            };
            if physical {
                let triggered = errors > 0
                    && ratio >= settings.error_rate_threshold
                    && (errors >= 10 || packets >= 100);
                if triggered {
                    let detail = json!({
                        "if_index": iface.if_index,
                        "if_name": iface.if_name,
                        "errors": errors,
                        "in_errors": in_errors_delta,
                        "out_errors": out_errors_delta,
                        "packets": packets,
                        "ratio_percent": round1(ratio),
                        "threshold": settings.error_rate_threshold,
                    });
                    raise_alert(
                        db,
                        device_id,
                        ALERT_ERRORS_HIGH,
                        &subject,
                        "warning",
                        &detail,
                        now_text,
                    )?;
                } else {
                    resolve_alert(db, device_id, ALERT_ERRORS_HIGH, &subject, now_text)?;
                }
            }
        }

        // 端口状态翻转：只在「先前观测为 up、本次不是 up」时告警，首次采集不产生噪音。
        if physical && let Some(prev) = prev {
            if prev.oper_status == 1 && iface.oper_status != 1 {
                let detail = json!({
                    "if_index": iface.if_index,
                    "if_name": iface.if_name,
                    "if_descr": iface.if_descr,
                    "status": iface.oper_status,
                    "last_change_at": iface.last_change_at,
                });
                raise_alert(
                    db,
                    device_id,
                    ALERT_PORT_DOWN,
                    &subject,
                    "warning",
                    &detail,
                    now_text,
                )?;
            } else if iface.oper_status == 1 {
                resolve_alert(db, device_id, ALERT_PORT_DOWN, &subject, now_text)?;
            }
        }

        // 带宽利用率：达到阈值后持续指定窗口才告警。
        let high_since = if physical
            && iface.speed_bps > 0
            && dt.is_some()
            && utilization >= settings.utilization_threshold
        {
            let since = prev
                .and_then(|item| item.high_util_since.clone())
                .unwrap_or_else(|| now_text.to_owned());
            let elapsed = DateTime::parse_from_rfc3339(&since)
                .map(|at| (now - at.with_timezone(&Utc)).num_seconds())
                .unwrap_or(0);
            if elapsed >= settings.utilization_sustain_sec {
                let detail = json!({
                    "if_index": iface.if_index,
                    "if_name": iface.if_name,
                    "utilization_percent": utilization,
                    "threshold": settings.utilization_threshold,
                    "sustain_seconds": settings.utilization_sustain_sec,
                    "since": since,
                    "speed_bps": iface.speed_bps,
                    "in_bps": in_bps,
                    "out_bps": out_bps,
                });
                raise_alert(
                    db,
                    device_id,
                    ALERT_UTILIZATION_HIGH,
                    &subject,
                    "warning",
                    &detail,
                    now_text,
                )?;
            }
            Some(since)
        } else {
            if physical {
                resolve_alert(db, device_id, ALERT_UTILIZATION_HIGH, &subject, now_text)?;
            }
            None
        };

        // 每次采集都记录本次计数器对应的时刻，下一次采集据此计算差分。
        let counter_at = Some(now_text.to_owned());
        db.execute(
            "INSERT INTO nms_interfaces (
                device_id, if_index, if_name, if_descr, if_alias, if_type, admin_status, oper_status,
                speed_bps, mac_address, mtu, is_physical, last_change_at, in_bps, out_bps, utilization_percent,
                in_errors_delta, out_errors_delta, high_util_since, in_octets, out_octets, in_packets, out_packets,
                in_errors, out_errors, counter_at, last_poll_at, updated_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?27
             )
             ON CONFLICT(device_id, if_index) DO UPDATE SET
                if_name=excluded.if_name, if_descr=excluded.if_descr, if_alias=excluded.if_alias,
                if_type=excluded.if_type, admin_status=excluded.admin_status, oper_status=excluded.oper_status,
                speed_bps=excluded.speed_bps, mac_address=excluded.mac_address, mtu=excluded.mtu,
                is_physical=excluded.is_physical, last_change_at=excluded.last_change_at,
                in_bps=excluded.in_bps, out_bps=excluded.out_bps, utilization_percent=excluded.utilization_percent,
                in_errors_delta=excluded.in_errors_delta, out_errors_delta=excluded.out_errors_delta,
                high_util_since=excluded.high_util_since, in_octets=excluded.in_octets, out_octets=excluded.out_octets,
                in_packets=excluded.in_packets, out_packets=excluded.out_packets, in_errors=excluded.in_errors,
                out_errors=excluded.out_errors, counter_at=excluded.counter_at, last_poll_at=excluded.last_poll_at,
                updated_at=excluded.updated_at",
            params![
                device_id,
                iface.if_index,
                iface.if_name,
                iface.if_descr,
                iface.if_alias,
                iface.if_type,
                iface.admin_status,
                iface.oper_status,
                iface.speed_bps,
                iface.mac_address,
                iface.mtu,
                physical,
                iface.last_change_at,
                in_bps,
                out_bps,
                utilization,
                in_errors_delta as i64,
                out_errors_delta as i64,
                high_since,
                iface.in_octets.map(|value| value as i64),
                iface.out_octets.map(|value| value as i64),
                iface.in_packets.map(|value| value as i64),
                iface.out_packets.map(|value| value as i64),
                iface.in_errors.map(|value| value as i64),
                iface.out_errors.map(|value| value as i64),
                counter_at,
                now_text,
            ],
        )?;

        // 只为物理端口或有流量的接口写采样，避免大量空闲/虚拟接口占满保留期空间；
        // 采样里的 in_errors/out_errors 记录本次间隔的错包增量，供趋势图直接聚合。
        if physical || in_bps > 0.0 || out_bps > 0.0 {
            db.execute(
                "INSERT INTO nms_interface_samples(device_id, if_index, sampled_at, in_bps, out_bps, in_errors, out_errors, oper_status)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    device_id,
                    iface.if_index,
                    now_text,
                    in_bps,
                    out_bps,
                    in_errors_delta as i64,
                    out_errors_delta as i64,
                    iface.oper_status,
                ],
            )?;
        }
    }

    // 设备侧消失的接口：删除快照并恢复其告警（历史采样保留）。
    for index in previous.keys().filter(|index| !seen.contains(index)) {
        let subject = index.to_string();
        db.execute(
            "DELETE FROM nms_interfaces WHERE device_id=?1 AND if_index=?2",
            params![device_id, index],
        )?;
        for kind in [ALERT_PORT_DOWN, ALERT_UTILIZATION_HIGH, ALERT_ERRORS_HIGH] {
            resolve_alert(db, device_id, kind, &subject, now_text)?;
        }
    }

    Ok(InterfaceStats { total, up })
}

/// 写入一次成功的轮询结果：更新设备状态与系统信息、接口快照与采样、设备指标采样、恢复失联告警。
pub fn apply_success(
    db: &mut Connection,
    device_id: i64,
    output: &ProbeOutput,
    latency_ms: i64,
    settings: &NmsSettings,
    now: DateTime<Utc>,
) -> Result<PollReport, ApiError> {
    let now_text = now.to_rfc3339_opts(SecondsFormat::Secs, true);
    let transaction = db.transaction()?;
    let existing: Option<(String, String, String)> = transaction
        .query_row(
            "SELECT COALESCE(vendor,''), COALESCE(model,''), COALESCE(device_type,'')
             FROM nms_devices WHERE id=?1 AND deleted_at IS NULL",
            params![device_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((vendor, model, device_type)) = existing else {
        return Err(ApiError::not_found("网络设备"));
    };
    let identification = super::snmp::identify(&output.system);
    let vendor = if vendor.trim().is_empty() {
        identification.vendor.clone()
    } else {
        vendor
    };
    let model = if model.trim().is_empty() {
        identification.model.clone()
    } else {
        model
    };
    let device_type = if (device_type.trim().is_empty() || device_type == "other")
        && identification.device_type != "other"
    {
        identification.device_type.clone()
    } else {
        device_type
    };
    let sys_descr: String = output.system.descr.chars().take(600).collect();
    let sys_object_id: String = output.system.object_id.chars().take(128).collect();
    let sys_location: String = output.system.location.chars().take(200).collect();
    let sys_contact: String = output.system.contact.chars().take(200).collect();
    transaction.execute(
        "UPDATE nms_devices SET
            status='up', last_poll_at=?2, last_success_at=?2, last_error='', consecutive_failures=0,
            uptime_seconds=?3, sys_object_id=?4, sys_descr=?5, sys_location=?6, sys_contact=?7,
            vendor=?8, model=?9, device_type=?10, updated_at=?2
         WHERE id=?1",
        params![
            device_id,
            now_text,
            output.system.uptime_seconds,
            sys_object_id,
            sys_descr,
            sys_location,
            sys_contact,
            vendor,
            model,
            device_type,
        ],
    )?;
    resolve_alert(&transaction, device_id, ALERT_DEVICE_OFFLINE, "", &now_text)?;

    let mut interfaces_total = None;
    let mut interfaces_up = None;
    if let Some(interfaces) = &output.interfaces {
        let stats = apply_interfaces(
            &transaction,
            device_id,
            interfaces,
            settings,
            now,
            &now_text,
        )?;
        interfaces_total = Some(stats.total);
        interfaces_up = Some(stats.up);
    }

    let metrics: Option<&DeviceMetricsRaw> = output.metrics.as_ref();
    transaction.execute(
        "INSERT INTO nms_device_samples(device_id, sampled_at, cpu_percent, mem_percent, temperature_c, uptime_seconds, extra_json)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            device_id,
            now_text,
            metrics.and_then(|item| item.cpu_percent),
            metrics.and_then(|item| item.mem_percent),
            metrics.and_then(|item| item.temperature_c),
            output.system.uptime_seconds,
            metrics
                .map(|item| item.extra.to_string())
                .unwrap_or_else(|| "{}".into()),
        ],
    )?;

    transaction.commit()?;
    let active_alerts: i64 = db.query_row(
        "SELECT count(*) FROM nms_alerts WHERE device_id=?1 AND active=1",
        params![device_id],
        |row| row.get(0),
    )?;
    Ok(PollReport {
        ok: true,
        status: "up".into(),
        error: None,
        warning: output
            .interface_error
            .as_ref()
            .map(|error| format!("接口表采集失败：{error}")),
        latency_ms: Some(latency_ms),
        interfaces: interfaces_total,
        interfaces_up,
        active_alerts,
    })
}

/// 写入一次失败的轮询结果：累计连续失败次数，达到阈值后将设备置为 down 并产生失联告警。
pub fn apply_failure(
    db: &mut Connection,
    device_id: i64,
    error: &str,
    settings: &NmsSettings,
    now: DateTime<Utc>,
) -> Result<PollReport, ApiError> {
    let now_text = now.to_rfc3339_opts(SecondsFormat::Secs, true);
    let transaction = db.transaction()?;
    let existing: Option<(String, i64, Option<String>)> = transaction
        .query_row(
            "SELECT status, consecutive_failures, last_success_at
             FROM nms_devices WHERE id=?1 AND deleted_at IS NULL",
            params![device_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((status, failures, last_success_at)) = existing else {
        return Err(ApiError::not_found("网络设备"));
    };
    let failures = failures + 1;
    let next_status = if failures >= settings.offline_failures.max(1) {
        "down".to_string()
    } else {
        status
    };
    let error_text: String = error.chars().take(300).collect();
    transaction.execute(
        "UPDATE nms_devices SET status=?2, last_poll_at=?3, last_error=?4, consecutive_failures=?5, updated_at=?3
         WHERE id=?1",
        params![device_id, next_status, now_text, error_text, failures],
    )?;
    if next_status == "down" {
        let detail = json!({
            "error": error_text,
            "failures": failures,
            "offline_threshold": settings.offline_failures,
            "last_success_at": last_success_at,
        });
        raise_alert(
            &transaction,
            device_id,
            ALERT_DEVICE_OFFLINE,
            "",
            "critical",
            &detail,
            &now_text,
        )?;
    }
    transaction.commit()?;
    let active_alerts: i64 = db.query_row(
        "SELECT count(*) FROM nms_alerts WHERE device_id=?1 AND active=1",
        params![device_id],
        |row| row.get(0),
    )?;
    Ok(PollReport {
        ok: false,
        status: next_status,
        error: Some(error_text),
        warning: None,
        latency_ms: None,
        interfaces: None,
        interfaces_up: None,
        active_alerts,
    })
}
