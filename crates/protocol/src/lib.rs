//! 客户端与收集端共享的上传协议和快照差异计算。

use hwinfo::{HardwareInfo, SerialInfo};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const SCHEMA_VERSION: u32 = 1;
pub const TELEMETRY_SCHEMA_VERSION: u32 = 1;

/// 解析版本号用于比较：去掉 `v` 前缀与 `+构建元数据`、`-预发布`后缀，只比较数字主版本。
/// 两端共用同一套逻辑，避免桌面端与服务端判断不一致。
pub fn version_parts(version: &str) -> Vec<u64> {
    let core = version.trim_start_matches(['v', 'V']);
    let core = core.split('+').next().unwrap_or(core);
    let core = core.split('-').next().unwrap_or(core);
    core.split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

/// `latest` 是否比 `current` 新；段数不同时按 0 补齐。
pub fn version_newer(latest: &str, current: &str) -> bool {
    let mut latest = version_parts(latest);
    let mut current = version_parts(current);
    let len = latest.len().max(current.len());
    latest.resize(len, 0);
    current.resize(len, 0);
    latest > current
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct UploadPayload {
    pub schema_version: u32,
    pub client_id: String,
    pub app_version: String,
    /// 探针仅上报本平台可采集的字段。
    #[serde(default)]
    pub client_kind: ClientKind,
    pub hardware: HardwareInfo,
    pub serials: SerialInfo,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    #[default]
    Desktop,
    Probe,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Added,
    Removed,
    Changed,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Change {
    pub path: String,
    pub kind: ChangeKind,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct UploadResponse {
    pub snapshot_id: i64,
    pub uploaded_at: String,
    pub changes: Vec<Change>,
    pub duplicate: bool,
}

// ---------------------------------------------------------------- 后台代理遥测

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct TelemetryPayload {
    pub schema_version: u32,
    pub client_id: String,
    pub agent_version: String,
    /// RFC 3339 UTC
    pub collected_at: String,
    pub uptime_seconds: u64,
    pub cpu: CpuTelemetry,
    pub memory: MemoryTelemetry,
    /// 显卡实时使用率（Windows GPU Engine 计数器聚合，读不到为空）
    #[serde(default)]
    pub gpus: Vec<GpuTelemetry>,
    /// CPU / GPU / 硬盘温度（°C），读不到为空
    #[serde(default)]
    pub temperatures: TemperatureTelemetry,
    /// 电池充放电状态与功率，台式机为 None
    #[serde(default)]
    pub battery: Option<BatteryTelemetry>,
    /// 本次自适应采样实际采用的间隔（秒）
    #[serde(default)]
    pub sampling_interval_seconds: Option<u32>,
    pub disks: Vec<DiskTelemetry>,
    /// Aggregate physical disk throughput, not per-partition activity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_io: Option<DiskIoTelemetry>,
    pub network: Vec<NetworkTelemetry>,
    /// 当前已连接 Wi-Fi 的链路指标；仅采集当前关联网络，不扫描周边热点。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi: Option<WifiTelemetry>,
    /// ICMP observations collected by the agnet, including buffered observations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connectivity: Vec<ConnectivityObservation>,
    /// 最近的 agnet 运行错误；只保留本机日志末尾的少量非敏感行。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_errors: Vec<String>,
    /// 断网期间的轻量摘要；仅在服务端确认接收后删除本地副本。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub backfill: Vec<TelemetrySummary>,
    /// 本次采样时活动网卡的地址，仅用于 Dashboard 检索。
    /// IP 可能被 DHCP 回收后分给别的机器，MAC 也可能随机化，不能当作设备身份。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ip_addresses: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mac_addresses: Vec<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct TelemetrySummary {
    pub collected_at: String,
    pub cpu_percent: f32,
    pub memory_percent: f32,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct ConnectivityObservation {
    pub target: String,
    pub address: String,
    pub observed_at: String,
    pub success: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<f64>,
    /// Number of probes aggregated into this observation (normally three).
    #[serde(default = "one")]
    pub attempts: u8,
    #[serde(default)]
    pub successful_attempts: u8,
    /// `icmp` when echo replies were received, `tcp` when ICMP was blocked but a TCP
    /// connection proved reachability, and `icmp+tcp` when both were attempted.
    #[serde(default)]
    pub method: String,
}

fn one() -> u8 {
    1
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct CpuTelemetry {
    pub usage_percent: f32,
    pub logical_cores: u32,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct MemoryTelemetry {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub usage_percent: f32,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct GpuTelemetry {
    pub name: String,
    /// 同一 GPU 各引擎合计使用率，已经限制在 0~100
    pub usage_percent: Option<f32>,
    pub temperature_celsius: Option<u8>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct TemperatureTelemetry {
    pub cpu_celsius: Option<u8>,
    pub gpu_celsius: Option<u8>,
    /// 所有硬盘里的最高温度
    pub disk_celsius: Option<u8>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct BatteryTelemetry {
    /// charging / discharging / idle
    pub state: Option<String>,
    pub charge_percent: Option<f32>,
    pub charge_power_w: Option<f32>,
    pub discharge_power_w: Option<f32>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct DiskTelemetry {
    /// 盘符，如 `C:\`
    pub mount: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub usage_percent: f32,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct DiskIoTelemetry {
    pub read_bytes_per_second: u64,
    pub write_bytes_per_second: u64,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct NetworkTelemetry {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac_address: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ip_addresses: Vec<String>,
    pub interface_index: u32,
    /// 已确认的系统接口索引；旧版客户端缺失此字段时为未知。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface_index_value: Option<u32>,
    pub received_bytes_total: u64,
    pub sent_bytes_total: u64,
    pub receive_bytes_per_second: u64,
    pub send_bytes_per_second: u64,
    pub link_speed_bps: u64,
    /// 已确认的链路速率；未知与真实的零速率分开表示。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_speed_bps_value: Option<u64>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct WifiTelemetry {
    pub ssid: Option<String>,
    pub signal_percent: Option<u32>,
    pub channel: Option<u32>,
    pub frequency_mhz: Option<u32>,
    pub receive_mbps: Option<f64>,
    pub transmit_mbps: Option<f64>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
pub struct TelemetryResponse {
    pub accepted: bool,
    pub received_at: String,
    #[serde(default)]
    pub backfill_accepted: bool,
}

/// 只比较序列号：资产是否更换零部件由各部件序列号决定，其他硬件字段不再进入历史。
pub fn diff_serials(before: &UploadPayload, after: &UploadPayload) -> Vec<Change> {
    let before = serde_json::json!({ "serials": normalize_serials(before) });
    let after = serde_json::json!({ "serials": normalize_serials(after) });
    diff_values(Some(&before), &after)
        .into_iter()
        .filter(|change| {
            change.kind != ChangeKind::Changed
                || change
                    .path
                    .rsplit('.')
                    .next()
                    .is_some_and(|field| field == "serial")
        })
        .collect()
}

/// 序列号指纹用于判断版本是否变化：只保留实际采集到的序列号，
/// 名称、采集时间、采集错误和顺序变化都不会制造新版本。
pub fn serials_fingerprint(payload: &UploadPayload) -> Value {
    let serials = normalize_serials(payload);
    let single = |part: Option<&Value>| {
        part.and_then(|value| value.get("serial"))
            .and_then(Value::as_str)
            .map(|serial| Value::String(serial.to_string()))
            .unwrap_or(Value::Null)
    };
    let many = |parts: Option<&Value>| {
        let mut serials = parts
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("serial").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        serials.sort();
        Value::Array(serials.into_iter().map(Value::String).collect())
    };
    serde_json::json!({
        "computer": single(serials.get("computer")),
        "motherboard": single(serials.get("motherboard")),
        "bios": single(serials.get("bios")),
        "disks": many(serials.get("disks")),
        "memory": many(serials.get("memory")),
        "displays": many(serials.get("displays")),
    })
}

/// 规范化序列号用于比较与展示：保留带序列号的部件名称，
/// 去掉采集时间/耗时/错误和无序列号的占位项，并排序数组。
pub fn normalize_serials(payload: &UploadPayload) -> Value {
    // 纯内存序列化理论上不会失败；真失败时返回 Null，不让整个上报流程 panic。
    let Ok(mut value) = serde_json::to_value(&payload.serials) else {
        return Value::Null;
    };
    // 先清洗再过滤：老客户端采到的 USB 序列号尾部可能带不可见控制字符，
    // 不清掉既会显示成方框，也会和新采集的干净序列号误判为不同。
    sanitize_strings(&mut value);
    if let Some(object) = value.as_object_mut() {
        object.retain(|key, _| {
            matches!(
                key.as_str(),
                "computer" | "motherboard" | "bios" | "disks" | "memory" | "displays"
            )
        });
        for key in ["computer", "motherboard", "bios"] {
            if object.get(key).is_some_and(|part| !has_serial(part)) {
                object.remove(key);
            }
        }
        for key in ["disks", "memory", "displays"] {
            if let Some(Value::Array(items)) = object.get_mut(key) {
                items.retain(|item| {
                    has_serial(item) && (key != "disks" || !is_small_usb_disk(item, payload))
                });
            }
        }
    }
    sort_arrays(&mut value);
    value
}

/// 仅当名称能确定对应到小容量 USB 磁盘时排除；不确定时保留以免漏报。
fn is_small_usb_disk(item: &Value, payload: &UploadPayload) -> bool {
    const LIMIT: u64 = 128 * 1024 * 1024 * 1024;
    let Some(name) = item
        .get("name")
        .and_then(Value::as_str)
        .and_then(hwinfo::parse::clean)
    else {
        return false;
    };
    let matches: Vec<_> = payload
        .hardware
        .disks
        .iter()
        .filter(|disk| {
            disk.model
                .as_deref()
                .and_then(hwinfo::parse::clean)
                .is_some_and(|model| model.eq_ignore_ascii_case(&name))
        })
        .collect();
    !matches.is_empty()
        && matches.iter().all(|disk| {
            disk.bus
                .as_deref()
                .is_some_and(|bus| bus.trim().eq_ignore_ascii_case("USB"))
                && disk
                    .size_bytes
                    .is_some_and(|size| size > 0 && size <= LIMIT)
        })
}

fn has_serial(value: &Value) -> bool {
    value
        .get("serial")
        .and_then(Value::as_str)
        .is_some_and(|serial| !serial.trim().is_empty())
}

/// 去掉所有字符串里的不可见控制字符并修剪空白。
fn sanitize_strings(value: &mut Value) {
    match value {
        Value::String(text) => {
            *text = text
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim()
                .to_string();
        }
        Value::Array(items) => items.iter_mut().for_each(sanitize_strings),
        Value::Object(map) => map.values_mut().for_each(sanitize_strings),
        _ => {}
    }
}

fn sort_arrays(value: &mut Value) {
    match value {
        Value::Array(items) => {
            for item in items.iter_mut() {
                sort_arrays(item);
            }
            items.sort_by_cached_key(array_sort_key);
        }
        Value::Object(map) => {
            for value in map.values_mut() {
                sort_arrays(value);
            }
        }
        _ => {}
    }
}

/// 优先用稳定标识字段排序数组元素，避免版本号等易变字段影响元素位置；
/// 标识相同（或非对象元素）时退回规范 JSON 文本。
fn array_sort_key(item: &Value) -> String {
    if let Value::Object(map) = item {
        for field in ["name", "id", "slot", "model", "mount", "serial", "path"] {
            if let Some(Value::String(text)) = map.get(field)
                && !text.is_empty()
            {
                return format!("{text}\u{0}{item}");
            }
        }
    }
    item.to_string()
}

fn diff_values(before: Option<&Value>, after: &Value) -> Vec<Change> {
    let mut changes = Vec::new();
    diff_at("", before, after, &mut changes);
    changes
}

fn diff_at(path: &str, before: Option<&Value>, after: &Value, changes: &mut Vec<Change>) {
    if path
        .rsplit('.')
        .next()
        .is_some_and(|key| matches!(key, "collected_at" | "elapsed_ms"))
    {
        return;
    }
    match (before, after) {
        (Some(Value::Object(left)), Value::Object(right)) => {
            let keys = left
                .keys()
                .chain(right.keys())
                .cloned()
                .collect::<BTreeSet<_>>();
            for key in keys {
                let child = join_path(path, &key);
                diff_at(
                    &child,
                    left.get(&key),
                    right.get(&key).unwrap_or(&Value::Null),
                    changes,
                );
            }
        }
        (Some(Value::Array(left)), Value::Array(right)) => {
            diff_arrays(path, left, right, changes);
        }
        (Some(left), right) if left == right => {}
        (None, Value::Null) => {}
        (None, right) => changes.push(Change {
            path: path.to_string(),
            kind: ChangeKind::Added,
            before: None,
            after: Some(right.clone()),
        }),
        (Some(left), Value::Null) => changes.push(Change {
            path: path.to_string(),
            kind: ChangeKind::Removed,
            before: Some(left.clone()),
            after: None,
        }),
        (Some(left), right) => changes.push(Change {
            path: path.to_string(),
            kind: ChangeKind::Changed,
            before: Some(left.clone()),
            after: Some(right.clone()),
        }),
    }
}

fn join_path(parent: &str, key: &str) -> String {
    if parent.is_empty() {
        key.to_string()
    } else {
        format!("{parent}.{key}")
    }
}

/// 数组元素优先用稳定标识（插槽/编号/序列号/名称/型号等）配对，
/// 避免插入或换序时把整段数组误判为先删后增。
const IDENTITY_FIELDS: &[&str] = &["slot", "id", "serial", "mount", "path", "name", "model"];

fn item_identity(item: &Value) -> Option<String> {
    let map = item.as_object()?;
    for field in IDENTITY_FIELDS {
        match map.get(*field) {
            Some(Value::String(text)) if !text.trim().is_empty() => {
                return Some(text.trim().to_string());
            }
            Some(Value::Number(number)) => return Some(number.to_string()),
            _ => {}
        }
    }
    None
}

fn labeled_items(items: &[Value]) -> Option<Vec<(String, &Value)>> {
    let mut labeled = Vec::with_capacity(items.len());
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for item in items {
        let label = item_identity(item)?;
        let count = seen.entry(label.clone()).or_insert(0);
        *count += 1;
        let unique = if *count > 1 {
            format!("{label} ({count})")
        } else {
            label
        };
        labeled.push((unique, item));
    }
    Some(labeled)
}

fn diff_arrays(path: &str, left: &[Value], right: &[Value], changes: &mut Vec<Change>) {
    if let (Some(left_items), Some(right_items)) = (labeled_items(left), labeled_items(right)) {
        let right_index: BTreeMap<&str, &Value> = right_items
            .iter()
            .map(|(label, item)| (label.as_str(), *item))
            .collect();
        let left_labels: BTreeSet<&str> =
            left_items.iter().map(|(label, _)| label.as_str()).collect();
        for (label, item) in &left_items {
            let child = join_path(path, label);
            match right_index.get(label.as_str()) {
                Some(new_item) => diff_at(&child, Some(item), new_item, changes),
                None => changes.push(Change {
                    path: child,
                    kind: ChangeKind::Removed,
                    before: Some((*item).clone()),
                    after: None,
                }),
            }
        }
        for (label, item) in &right_items {
            if left_labels.contains(label.as_str()) {
                continue;
            }
            changes.push(Change {
                path: join_path(path, label),
                kind: ChangeKind::Added,
                before: None,
                after: Some((*item).clone()),
            });
        }
        return;
    }
    let count = left.len().max(right.len());
    for index in 0..count {
        let child = join_path(path, &index.to_string());
        let old = left.get(index);
        let new = right.get(index).unwrap_or(&Value::Null);
        if old.is_none() {
            changes.push(Change {
                path: child,
                kind: ChangeKind::Added,
                before: None,
                after: Some(new.clone()),
            });
        } else if index >= right.len() {
            changes.push(Change {
                path: child,
                kind: ChangeKind::Removed,
                before: old.cloned(),
                after: None,
            });
        } else {
            diff_at(&child, old, new, changes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(hostname: &str, serial: &str) -> UploadPayload {
        let hardware = HardwareInfo {
            collected_at: "2026-11-30 10:00:00".into(),
            elapsed_ms: 100,
            os: Some(hwinfo::Os {
                hostname: Some(hostname.into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let serials = SerialInfo {
            collected_at: "2026-11-30 10:00:00".into(),
            elapsed_ms: 50,
            motherboard: Some(hwinfo::DeviceSerial {
                name: Some("Board".into()),
                serial: Some(serial.into()),
            }),
            ..Default::default()
        };
        UploadPayload {
            schema_version: SCHEMA_VERSION,
            client_id: "client-1".into(),
            app_version: "0.1.1".into(),
            client_kind: ClientKind::Desktop,
            hardware,
            serials,
        }
    }

    fn disk(name: &str, serial: &str) -> hwinfo::DeviceSerial {
        hwinfo::DeviceSerial {
            name: Some(name.into()),
            serial: Some(serial.into()),
        }
    }

    #[test]
    fn legacy_payload_without_kind_defaults_to_desktop() {
        let mut value = serde_json::to_value(payload("host", "serial")).unwrap();
        value.as_object_mut().unwrap().remove("client_kind");
        let decoded: UploadPayload = serde_json::from_value(value).unwrap();
        assert_eq!(decoded.client_kind, ClientKind::Desktop);
    }

    #[test]
    fn small_usb_disks_do_not_create_part_changes() {
        let before = payload("host", "board");
        let mut after = before.clone();
        after.serials.disks.push(disk("USB drive", "USB-123"));
        after.hardware.disks.push(hwinfo::Disk {
            model: Some("usb DRIVE".into()),
            bus: Some("USB".into()),
            size_bytes: Some(128 * 1024 * 1024 * 1024),
            ..Default::default()
        });
        assert_eq!(serials_fingerprint(&before), serials_fingerprint(&after));
        assert!(diff_serials(&before, &after).is_empty());
        assert_eq!(after.serials.disks.len(), 1);

        after.hardware.disks[0].size_bytes = Some(128 * 1024 * 1024 * 1024 + 1);
        assert_ne!(serials_fingerprint(&before), serials_fingerprint(&after));
        after.hardware.disks[0].size_bytes = None;
        assert_ne!(serials_fingerprint(&before), serials_fingerprint(&after));
        after.hardware.disks[0].size_bytes = Some(1024);
        after.hardware.disks[0].bus = Some("NVMe".into());
        assert_ne!(serials_fingerprint(&before), serials_fingerprint(&after));
        after.hardware.disks[0].bus = Some("USB".into());
        after.hardware.disks.push(hwinfo::Disk {
            model: Some("USB drive".into()),
            bus: Some("SATA".into()),
            size_bytes: Some(1024),
            ..Default::default()
        });
        assert_ne!(serials_fingerprint(&before), serials_fingerprint(&after));
    }

    #[test]
    fn 序列号变化产生变更并忽略硬件差异() {
        let changes = diff_serials(
            &payload("old-host", "old-serial"),
            &payload("new-host", "new-serial"),
        );
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "serials.motherboard.serial");
        assert_eq!(changes[0].kind, ChangeKind::Changed);
    }

    #[test]
    fn 相同序列号没有差异() {
        assert!(
            diff_serials(
                &payload("host", "serial"),
                &payload("another-host", "serial")
            )
            .is_empty()
        );
    }

    #[test]
    fn 序列号指纹忽略名称采集时间与顺序() {
        let mut first = payload("host", "serial");
        first.serials.disks = vec![disk("Samsung", "D1"), disk("WD", "D2")];
        let mut second = payload("host", "serial");
        second.serials.disks = vec![disk("WD", "D2"), disk("Samsung", "D1")];
        second.serials.collected_at = "2027-01-01 00:00:00".into();
        second.serials.elapsed_ms = 999;
        second
            .serials
            .collection_status
            .push(hwinfo::CollectionStatus {
                section: "显示器序列号".into(),
                state: "timeout".into(),
                detail: Some("读取超时".into()),
            });
        second.serials.serial_evidence.push(hwinfo::SerialEvidence {
            section: "整机".into(),
            source: "WMI".into(),
            serial: "other-source".into(),
            selected: false,
        });
        assert_eq!(serials_fingerprint(&first), serials_fingerprint(&second));
        assert!(diff_serials(&first, &second).is_empty());

        second.serials.disks[0].serial = Some("D3".into());
        assert_ne!(serials_fingerprint(&first), serials_fingerprint(&second));
        let changes = diff_serials(&first, &second);
        assert!(
            changes
                .iter()
                .any(|change| change.kind == ChangeKind::Removed
                    && change.path.starts_with("serials.disks."))
        );
        assert!(
            changes.iter().any(|change| change.kind == ChangeKind::Added
                && change.path.starts_with("serials.disks."))
        );
    }

    #[test]
    fn 未采集到序列号的部件不参与比较() {
        let first = payload("host", "serial");
        let mut second = payload("host", "serial");
        second.serials.bios = Some(hwinfo::DeviceSerial {
            name: Some("BIOS".into()),
            serial: None,
        });
        assert_eq!(serials_fingerprint(&first), serials_fingerprint(&second));
        assert!(diff_serials(&first, &second).is_empty());
    }

    #[test]
    fn 序列号尾部控制字符不参与比较() {
        let mut dirty = payload("host", "serial");
        dirty.serials.disks = vec![disk("Kingston DataTraveler 3.0", "0000000005\u{6}\u{18}")];
        let mut clean = payload("host", "serial");
        clean.serials.disks = vec![disk("Kingston DataTraveler 3.0", "0000000005")];
        assert_eq!(serials_fingerprint(&dirty), serials_fingerprint(&clean));
        assert!(diff_serials(&dirty, &clean).is_empty());
    }

    #[test]
    fn 版本号比较() {
        assert!(version_newer("v0.1.8", "0.1.7"));
        assert!(!version_newer("0.1.7", "v0.1.7"));
        assert!(!version_newer("v0.1.7", "0.1.8"));
        assert!(version_newer("0.2.0", "0.1.9"));
        // 段数不同按 0 补齐
        assert!(!version_newer("0.1.8", "0.1.8.0"));
        assert!(version_newer("0.1.8.1", "0.1.8"));
    }

    #[test]
    fn 版本号解析忽略预发布与构建元数据() {
        assert_eq!(version_parts("v0.1.8+build"), vec![0, 1, 8]);
        assert_eq!(version_parts("0.1.8-rc1"), vec![0, 1, 8]);
        // 预发布与构建元数据都不高于同一主版本的正式版
        assert!(!version_newer("0.1.8-rc1", "0.1.8"));
        assert!(!version_newer("0.1.8+build.5", "0.1.8"));
    }
}
