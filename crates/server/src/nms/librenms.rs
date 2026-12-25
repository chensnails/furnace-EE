//! LibreNMS 只读 API 客户端与响应解析。
//!
//! 新版 JSON:API（`/api/v1/*`）使用 `Authorization: Bearer`；旧版接口（`/api/v0/*`）
//! 使用 `X-Auth-Token`，用于读取活动告警、LLDP 链路、FDB 地址表与端口实时速率。所有解析只提取
//! 白名单字段，绝不读取或保存 v0 设备响应中的 SNMP `community` 明文。

use crate::error::ApiError;
use axum::http::StatusCode;
use serde_json::Value;
use std::time::Duration;

const REQUEST_TIMEOUT_SEC: u64 = 12;

#[derive(Debug, Clone, Default)]
pub struct SystemInfo {
    pub version: String,
    pub devices: i64,
    pub ports: i64,
    pub sensors: i64,
}

#[derive(Debug, Clone)]
pub struct DeviceRow {
    pub id: i64,
    pub hostname: String,
    pub mgmt_ip: String,
    pub display_name: String,
    pub system_name: String,
    pub vendor: String,
    pub model: String,
    pub serial: String,
    pub sys_descr: String,
    pub sys_contact: String,
    pub sys_object_id: String,
    pub os: String,
    pub os_version: String,
    pub device_type: String,
    pub location: String,
    pub status: String,
    pub uptime_sec: i64,
    pub last_polled_at: String,
    pub notes: String,
    pub disabled: bool,
    pub ignored: bool,
}

#[derive(Debug, Clone)]
pub struct PortRow {
    pub id: i64,
    pub if_index: i64,
    pub name: String,
    pub description: String,
    pub interface_type: String,
    pub is_physical: bool,
    pub admin_status: String,
    pub oper_status: String,
    pub speed_bps: i64,
    pub mac: String,
    pub vlan: String,
}

#[derive(Debug, Clone)]
pub struct LinkRow {
    pub id: i64,
    pub local_device_id: i64,
    pub local_port_id: i64,
    pub remote_device_id: i64,
    pub remote_hostname: String,
    pub remote_port: String,
    pub protocol: String,
    pub active: bool,
}

#[derive(Debug, Clone)]
pub struct AlertRow {
    pub id: i64,
    pub device_id: i64,
    pub rule_id: i64,
    pub rule_name: String,
    pub severity: String,
    pub state: i64,
    pub message: String,
    pub timestamp: String,
    pub notes: String,
    pub info_json: String,
}

#[derive(Debug, Clone)]
pub struct FdbRow {
    pub id: i64,
    pub device_id: i64,
    pub port_id: i64,
    pub mac: String,
    pub vlan: i64,
    pub updated_at: String,
}

/// LibreNMS `/api/v0/resources/ip/networks/ipv4` 中的网段观测行。
#[derive(Debug, Clone)]
pub struct IpNetworkRow {
    pub id: i64,
    pub cidr: String,
}

/// LibreNMS `/api/v0/resources/ip/addresses/ipv4` 中的接口 IP 观测行。
#[derive(Debug, Clone)]
pub struct IpAddressRow {
    pub address: String,
    pub network_id: i64,
}

/// LibreNMS `/api/v0/resources/ip/arp/all` 中的网关 ARP 观测行。
#[derive(Debug, Clone)]
pub struct ArpRow {
    pub address: String,
    pub mac: String,
    pub device_id: i64,
}

#[derive(Debug, Clone, Default)]
pub struct PortLive {
    pub oper_status: String,
    pub admin_status: String,
    pub speed_bps: i64,
    pub in_bps: Option<f64>,
    pub out_bps: Option<f64>,
    pub in_perc: Option<f64>,
    pub out_perc: Option<f64>,
    pub in_errors_delta: Option<i64>,
    pub out_errors_delta: Option<i64>,
    pub last_polled_at: String,
}

pub fn str_value(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|item| {
            if item.is_string() {
                item.as_str().map(str::to_owned)
            } else if item.is_number() || item.is_boolean() {
                Some(item.to_string())
            } else {
                None
            }
        })
        .unwrap_or_default()
        .trim()
        .to_owned()
}

pub fn i64_value(value: &Value, key: &str) -> i64 {
    value
        .get(key)
        .and_then(|item| {
            item.as_i64().or_else(|| {
                item.as_str()
                    .and_then(|text| text.trim().parse::<i64>().ok())
            })
        })
        .unwrap_or(0)
}

pub fn f64_value(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(|item| {
        item.as_f64().or_else(|| {
            item.as_str()
                .and_then(|text| text.trim().trim_end_matches('%').parse::<f64>().ok())
        })
    })
}

pub fn bool_value(value: &Value, key: &str) -> bool {
    value
        .get(key)
        .and_then(|item| {
            item.as_bool().or_else(|| match item.as_i64() {
                Some(1) => Some(true),
                Some(0) => Some(false),
                _ => None,
            })
        })
        .unwrap_or(false)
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

pub fn infer_vendor(sys_descr: &str, sys_object_id: &str, os: &str) -> String {
    let oid = sys_object_id.trim_start_matches('.');
    let lower = format!(
        "{} {}",
        sys_descr.to_ascii_lowercase(),
        os.to_ascii_lowercase()
    );
    let by_oid = [
        ("1.3.6.1.4.1.2011", "Huawei"),
        ("1.3.6.1.4.1.25506", "H3C"),
        ("1.3.6.1.4.1.9.", "Cisco"),
        ("1.3.6.1.4.1.4881", "Ruijie"),
        ("1.3.6.1.4.1.11886", "TP-Link"),
        ("1.3.6.1.4.1.14863", "Aruba"),
        ("1.3.6.1.4.1.2636", "Juniper"),
        ("1.3.6.1.4.1.12356", "Fortinet"),
        ("1.3.6.1.4.1.41112", "Ubiquiti"),
        ("1.3.6.1.4.1.14988", "MikroTik"),
        ("1.3.6.1.4.1.171.", "D-Link"),
    ];
    for (prefix, vendor) in by_oid {
        if oid.starts_with(prefix) || oid == prefix.trim_end_matches('.') {
            return vendor.to_owned();
        }
    }
    for (keyword, vendor) in [
        ("huawei", "Huawei"),
        ("h3c", "H3C"),
        ("cisco", "Cisco"),
        ("ruijie", "Ruijie"),
        ("tp-link", "TP-Link"),
        ("aruba", "Aruba"),
        ("juniper", "Juniper"),
        ("fortinet", "Fortinet"),
        ("ubiquiti", "Ubiquiti"),
        ("mikrotik", "MikroTik"),
        ("d-link", "D-Link"),
    ] {
        if lower.contains(keyword) {
            return vendor.to_owned();
        }
    }
    String::new()
}

pub fn infer_device_type(sys_descr: &str, os: &str, librenms_type: &str) -> String {
    let text = format!(
        "{} {} {}",
        sys_descr.to_ascii_lowercase(),
        os.to_ascii_lowercase(),
        librenms_type.to_ascii_lowercase()
    );
    if text.contains("firewall") || text.contains("fortigate") || text.contains("usg") {
        "firewall"
    } else if text.contains("access point") || text.contains("wireless") || text.contains("ap-") {
        "ap"
    } else if text.contains("router") || text.contains("msr") || text.contains("ne40") {
        "router"
    } else if text.contains("switch")
        || text.contains("s5700")
        || text.contains("s5130")
        || text.contains("comware")
        || text.contains("cloudengine")
    {
        "switch"
    } else if text.contains("server") || text.contains("windows") || text.contains("linux") {
        "server"
    } else {
        "other"
    }
    .to_owned()
}

pub fn is_physical_interface(interface_type: &str, name: &str) -> bool {
    let lower = format!(
        "{} {}",
        interface_type.to_ascii_lowercase(),
        name.to_ascii_lowercase()
    );
    if lower.contains("softwareloopback")
        || lower.contains("l2vlan")
        || lower.contains("tunnel")
        || lower.contains("propvirtual")
        || lower.contains("ieee8023adlag")
        || lower.contains("eth-trunk")
        || lower.contains("null")
        || lower.contains("loopback")
        || lower.contains("vlanif")
        || lower.contains("vsi")
    {
        return false;
    }
    interface_type.is_empty() || interface_type.to_ascii_lowercase().contains("ethernet")
}

pub fn parse_system(body: &Value) -> SystemInfo {
    let meta = body.get("meta").unwrap_or(&Value::Null);
    let stats = meta.get("statistics").unwrap_or(&Value::Null);
    SystemInfo {
        version: meta
            .pointer("/application/version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        devices: i64_value(stats, "devices"),
        ports: i64_value(stats, "ports"),
        sensors: i64_value(stats, "sensors"),
    }
}

pub fn parse_devices(body: &Value) -> Vec<DeviceRow> {
    let Some(items) = body.get("devices").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = i64_value(item, "device_id");
            let hostname = str_value(item, "hostname");
            if id <= 0 || hostname.is_empty() {
                return None;
            }
            let system_name = str_value(item, "sysName");
            let mgmt_ip = str_value(item, "ip");
            let sys_descr = str_value(item, "sysDescr");
            let sys_object_id = str_value(item, "sysObjectID");
            let os = str_value(item, "os");
            let hardware = str_value(item, "hardware");
            let vendor = infer_vendor(&sys_descr, &sys_object_id, &os);
            let device_type = infer_device_type(&sys_descr, &os, &str_value(item, "type"));
            let status = if i64_value(item, "status") == 1 && !bool_value(item, "disabled") {
                "up"
            } else {
                "down"
            };
            Some(DeviceRow {
                id,
                display_name: if system_name.is_empty() {
                    hostname.clone()
                } else {
                    system_name.clone()
                },
                hostname,
                mgmt_ip,
                system_name,
                vendor,
                model: hardware,
                serial: str_value(item, "serial"),
                sys_descr,
                sys_contact: str_value(item, "sysContact"),
                sys_object_id,
                os_version: str_value(item, "version"),
                device_type,
                location: str_value(item, "location"),
                status: status.to_owned(),
                uptime_sec: i64_value(item, "uptime"),
                last_polled_at: str_value(item, "last_polled"),
                notes: str_value(item, "notes"),
                disabled: bool_value(item, "disabled"),
                ignored: bool_value(item, "ignore"),
                os,
            })
        })
        .collect()
}

pub fn parse_ports(body: &Value) -> Vec<PortRow> {
    let Some(items) = body.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let attrs = item.get("attributes")?;
            let id = str_value(item, "id").parse::<i64>().unwrap_or(0);
            if id <= 0 || bool_value(attrs, "isDeleted") {
                return None;
            }
            let interface_type = str_value(attrs, "interfaceType");
            let name = if str_value(attrs, "name").is_empty() {
                str_value(attrs, "displayName")
            } else {
                str_value(attrs, "name")
            };
            if name.is_empty() {
                return None;
            }
            let oper_raw = str_value(attrs, "operationalStatus").to_ascii_lowercase();
            let admin_raw = str_value(attrs, "administrativeStatus").to_ascii_lowercase();
            let oper_status = if oper_raw == "up" {
                "up"
            } else if oper_raw == "down" {
                "down"
            } else {
                "unknown"
            };
            let admin_status = if admin_raw == "up" {
                "up"
            } else if admin_raw == "down" {
                "down"
            } else {
                "unknown"
            };
            Some(PortRow {
                id,
                if_index: i64_value(attrs, "ifIndex"),
                name: name.clone(),
                description: str_value(attrs, "description"),
                is_physical: is_physical_interface(&interface_type, &name),
                interface_type,
                admin_status: admin_status.to_owned(),
                oper_status: oper_status.to_owned(),
                speed_bps: i64_value(attrs, "speed"),
                mac: str_value(attrs, "macAddress"),
                vlan: str_value(attrs, "untaggedVlan"),
            })
        })
        .collect()
}

pub fn parse_links(body: &Value) -> Vec<LinkRow> {
    let Some(items) = body.get("links").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = i64_value(item, "id");
            if id <= 0 {
                return None;
            }
            Some(LinkRow {
                id,
                local_device_id: i64_value(item, "local_device_id"),
                local_port_id: i64_value(item, "local_port_id"),
                remote_device_id: i64_value(item, "remote_device_id"),
                remote_hostname: str_value(item, "remote_hostname"),
                remote_port: str_value(item, "remote_port"),
                protocol: str_value(item, "protocol"),
                active: bool_value(item, "active"),
            })
        })
        .collect()
}

/// 归一化 MAC 为 12 位小写十六进制；非法或全零地址返回空串。
pub fn normalize_mac(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .filter(|ch| !matches!(ch, ':' | '-' | '.' | ' '))
        .flat_map(|ch| ch.to_lowercase())
        .collect();
    if cleaned.len() != 12 || !cleaned.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return String::new();
    }
    if cleaned.chars().all(|ch| ch == '0') {
        return String::new();
    }
    cleaned
}

pub fn parse_fdb(body: &Value) -> Vec<FdbRow> {
    let Some(items) = body.get("ports_fdb").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = i64_value(item, "ports_fdb_id");
            let port_id = i64_value(item, "port_id");
            let mac = normalize_mac(&str_value(item, "mac_address"));
            if id <= 0 || port_id <= 0 || mac.is_empty() {
                return None;
            }
            Some(FdbRow {
                id,
                device_id: i64_value(item, "device_id"),
                port_id,
                mac,
                vlan: i64_value(item, "vlan"),
                updated_at: str_value(item, "updated_at"),
            })
        })
        .collect()
}

pub fn parse_ip_networks(body: &Value) -> Vec<IpNetworkRow> {
    let Some(items) = body.get("ip_networks").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let cidr = str_value(item, "ipv4_network");
            if cidr.is_empty() {
                return None;
            }
            Some(IpNetworkRow {
                id: i64_value(item, "ipv4_network_id"),
                cidr,
            })
        })
        .collect()
}

pub fn parse_ip_addresses(body: &Value) -> Vec<IpAddressRow> {
    let Some(items) = body.get("ip_addresses").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let address = str_value(item, "ipv4_address");
            if address.is_empty() {
                return None;
            }
            Some(IpAddressRow {
                address,
                network_id: i64_value(item, "ipv4_network_id"),
            })
        })
        .collect()
}

pub fn parse_arp(body: &Value) -> Vec<ArpRow> {
    let Some(items) = body.get("arp").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let address = str_value(item, "ipv4_address");
            let mac = normalize_mac(&str_value(item, "mac_address"));
            if address.is_empty() || mac.is_empty() {
                return None;
            }
            Some(ArpRow {
                address,
                mac,
                device_id: i64_value(item, "device_id"),
            })
        })
        .collect()
}

pub fn parse_alerts(body: &Value) -> Vec<AlertRow> {
    let Some(items) = body.get("alerts").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = i64_value(item, "id");
            if id <= 0 {
                return None;
            }
            let info = item.get("info").cloned().unwrap_or(Value::Null);
            let info = if info.is_string() {
                serde_json::from_str::<Value>(info.as_str().unwrap_or("{}")).unwrap_or(Value::Null)
            } else {
                info
            };
            let rule_name = if !str_value(&info, "rule_name").is_empty() {
                str_value(&info, "rule_name")
            } else {
                str_value(&info, "name")
            };
            let severity = if !str_value(&info, "severity").is_empty() {
                str_value(&info, "severity")
            } else {
                str_value(item, "severity")
            };
            let message = if !str_value(&info, "message").is_empty() {
                str_value(&info, "message")
            } else {
                str_value(item, "message")
            };
            let timestamp = if !str_value(item, "timestamp").is_empty() {
                str_value(item, "timestamp")
            } else {
                str_value(item, "alerted")
            };
            let notes = str_value(item, "notes");
            let info_json = if info.is_object() {
                serde_json::to_string(&info).unwrap_or_else(|_| "{}".into())
            } else {
                "{}".into()
            };
            Some(AlertRow {
                id,
                device_id: i64_value(item, "device_id"),
                rule_id: i64_value(item, "rule_id"),
                rule_name,
                severity,
                state: i64_value(item, "state"),
                message,
                timestamp,
                notes,
                info_json,
            })
        })
        .collect()
}

pub fn parse_port_live(body: &Value) -> PortLive {
    let port = body.get("port").unwrap_or(&Value::Null);
    let oper_raw = str_value(port, "ifOperStatus").to_ascii_lowercase();
    let admin_raw = str_value(port, "ifAdminStatus").to_ascii_lowercase();
    PortLive {
        oper_status: if oper_raw == "up" {
            "up"
        } else if oper_raw == "down" {
            "down"
        } else {
            "unknown"
        }
        .to_owned(),
        admin_status: if admin_raw == "up" {
            "up"
        } else if admin_raw == "down" {
            "down"
        } else {
            "unknown"
        }
        .to_owned(),
        speed_bps: i64_value(port, "ifSpeed"),
        in_bps: f64_value(port, "ifInOctets_rate").map(|v| v * 8.0),
        out_bps: f64_value(port, "ifOutOctets_rate").map(|v| v * 8.0),
        in_perc: f64_value(port, "in_perc"),
        out_perc: f64_value(port, "out_perc"),
        in_errors_delta: f64_value(port, "ifInErrors_delta").map(|v| v.round() as i64),
        out_errors_delta: f64_value(port, "ifOutErrors_delta").map(|v| v.round() as i64),
        last_polled_at: str_value(port, "poll_time"),
    }
}

#[derive(Clone)]
pub struct LibreNmsClient {
    base_url: String,
    token: String,
    http: reqwest::Client,
}

impl LibreNmsClient {
    pub fn new(base_url: &str, token: &str) -> Result<Self, ApiError> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SEC))
            .build()
            .map_err(|error| ApiError::internal(format!("无法初始化 LibreNMS 客户端：{error}")))?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
            http,
        })
    }

    async fn get_json(&self, path: &str, legacy: bool) -> Result<Value, ApiError> {
        let url = format!("{}{}", self.base_url, path);
        let mut request = self
            .http
            .get(&url)
            .header(reqwest::header::ACCEPT, "application/json");
        request = if legacy {
            request.header("X-Auth-Token", &self.token)
        } else {
            request.header(
                reqwest::header::AUTHORIZATION,
                format!("Bearer {}", self.token),
            )
        };
        let response = request.send().await.map_err(|error| {
            ApiError::new(
                StatusCode::BAD_GATEWAY,
                format!("无法连接 LibreNMS（{}）：{error}", self.base_url),
            )
        })?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(ApiError::new(
                StatusCode::BAD_GATEWAY,
                format!(
                    "LibreNMS 返回 HTTP {}：{}",
                    status.as_u16(),
                    if text.len() > 240 {
                        &text[..240]
                    } else {
                        &text
                    }
                ),
            ));
        }
        serde_json::from_str::<Value>(&text).map_err(|error| {
            ApiError::new(
                StatusCode::BAD_GATEWAY,
                format!("LibreNMS 响应不是合法 JSON：{error}"),
            )
        })
    }

    pub async fn system(&self) -> Result<SystemInfo, ApiError> {
        let body = self.get_json("/api/v1/system", false).await?;
        Ok(parse_system(&body))
    }

    pub async fn devices(&self) -> Result<Vec<DeviceRow>, ApiError> {
        let body = self.get_json("/api/v0/devices", true).await?;
        Ok(parse_devices(&body))
    }

    pub async fn ports(&self, device_id: i64) -> Result<Vec<PortRow>, ApiError> {
        let mut result = Vec::new();
        let mut page = 1;
        loop {
            let body = self
                .get_json(
                    &format!(
                        "/api/v1/devices/{device_id}/ports?page[size]=200&page[number]={page}"
                    ),
                    false,
                )
                .await?;
            let mut rows = parse_ports(&body);
            if rows.is_empty() {
                break;
            }
            result.append(&mut rows);
            let last_page = body
                .pointer("/meta/page/lastPage")
                .and_then(Value::as_i64)
                .unwrap_or(page);
            if page >= last_page || page >= 50 {
                break;
            }
            page += 1;
        }
        Ok(result)
    }

    pub async fn links(&self) -> Result<Vec<LinkRow>, ApiError> {
        let body = self.get_json("/api/v0/resources/links", true).await?;
        Ok(parse_links(&body))
    }

    pub async fn alerts(&self) -> Result<Vec<AlertRow>, ApiError> {
        let body = self.get_json("/api/v0/alerts", true).await?;
        Ok(parse_alerts(&body))
    }

    /// LibreNMS 已采集的交换机 FDB（端口 MAC 学习表）；旧版本无该端点时返回空列表。
    pub async fn fdb(&self) -> Result<Vec<FdbRow>, ApiError> {
        match self.get_json("/api/v0/resources/fdb", true).await {
            Ok(body) => Ok(parse_fdb(&body)),
            Err(error) if error.message.contains("HTTP 404") => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// LibreNMS 已发现的 IPv4 网段（来自设备接口 IP 与掩码聚合）。
    pub async fn ip_networks(&self) -> Result<Vec<IpNetworkRow>, ApiError> {
        match self
            .get_json("/api/v0/resources/ip/networks/ipv4", true)
            .await
        {
            Ok(body) => Ok(parse_ip_networks(&body)),
            Err(error) if error.message.contains("HTTP 404") => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// LibreNMS 采集到的设备接口 IPv4 地址。
    pub async fn ip_addresses(&self) -> Result<Vec<IpAddressRow>, ApiError> {
        match self
            .get_json("/api/v0/resources/ip/addresses/ipv4", true)
            .await
        {
            Ok(body) => Ok(parse_ip_addresses(&body)),
            Err(error) if error.message.contains("HTTP 404") => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// LibreNMS 从网关学习的 ARP 表（IP → MAC）。
    pub async fn arp_all(&self) -> Result<Vec<ArpRow>, ApiError> {
        match self.get_json("/api/v0/resources/ip/arp/all", true).await {
            Ok(body) => Ok(parse_arp(&body)),
            Err(error) if error.message.contains("HTTP 404") => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    pub async fn port_detail(&self, hostname: &str, if_name: &str) -> Result<PortLive, ApiError> {
        let body = self
            .get_json(
                &format!(
                    "/api/v0/devices/{}/ports/{}",
                    encode_segment(hostname),
                    encode_segment(if_name)
                ),
                true,
            )
            .await?;
        Ok(parse_port_live(&body))
    }
}

pub fn validate_base_url(value: &str) -> Result<String, ApiError> {
    let trimmed = value.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.len() > 200 {
        return Err(ApiError::bad_request(
            "LibreNMS 地址不能为空且不超过 200 个字符",
        ));
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err(ApiError::bad_request(
            "LibreNMS 地址必须以 http:// 或 https:// 开头",
        ));
    }
    let parsed =
        reqwest::Url::parse(trimmed).map_err(|_| ApiError::bad_request("LibreNMS 地址格式无效"))?;
    if parsed.username() != "" || parsed.password().is_some() {
        return Err(ApiError::bad_request(
            "LibreNMS 地址中不允许包含用户名或密码",
        ));
    }
    if parsed.path() != "/" && !parsed.path().is_empty() {
        return Err(ApiError::bad_request("LibreNMS 地址只填写协议、主机与端口"));
    }
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn 解析设备端口告警与链路并忽略多余字段() {
        let devices = parse_devices(&json!({"status":"ok","devices":[{
            "device_id": 1, "hostname": "10.0.0.1", "sysName": "core-01", "ip": "10.0.0.1",
            "status": 1, "disabled": 0, "ignore": 0, "serial": "SN1",
            "hardware": "S5735", "os": "yunshan", "version": "V600",
            "sysObjectID": ".1.3.6.1.4.1.2011.2.23.1354",
            "sysDescr": "Huawei S5735 Switch", "location": "DC-3F",
            "uptime": 3600, "last_polled": "2026-12-24T01:00:00Z",
            "community": "must-not-be-parsed"
        }]}));
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].vendor, "Huawei");
        assert_eq!(devices[0].device_type, "switch");
        assert_eq!(devices[0].status, "up");
        assert_eq!(devices[0].location, "DC-3F");

        let ports = parse_ports(&json!({"data":[
            {"id":"10","type":"ports","attributes":{
                "name":"GE1/0/1","ifIndex":1,"interfaceType":"ethernetCsmacd",
                "administrativeStatus":"up","operationalStatus":"up","speed":1000000000,
                "macAddress":"aa:bb:cc:dd:ee:ff","untaggedVlan":"100","isDeleted":false}},
            {"id":"11","type":"ports","attributes":{
                "name":"Vlanif100","ifIndex":2,"interfaceType":"l2vlan",
                "administrativeStatus":"up","operationalStatus":"down","isDeleted":false}},
            {"id":"12","type":"ports","attributes":{
                "name":"Deleted","isDeleted":true}}
        ]}));
        assert_eq!(ports.len(), 2);
        assert!(ports[0].is_physical);
        assert!(!ports[1].is_physical);
        assert_eq!(ports[0].speed_bps, 1_000_000_000);

        let alerts = parse_alerts(&json!({"status":"ok","alerts":[{
            "id": 5, "device_id": 1, "rule_id": 2, "state": 1,
            "timestamp": "2026-12-24T01:02:00Z",
            "info": "{\"rule_name\":\"Port Down\",\"severity\":\"critical\",\"message\":\"GE1/0/1 down\"}"
        }]}));
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].rule_name, "Port Down");
        assert_eq!(alerts[0].severity, "critical");
        assert_eq!(alerts[0].message, "GE1/0/1 down");

        let system = parse_system(&json!({"meta":{
            "application":{"name":"LibreNMS","version":"26.12.0"},
            "statistics":{"devices":64,"ports":3420,"sensors":1478}
        }}));
        assert_eq!(system.version, "26.12.0");
        assert_eq!(system.ports, 3420);
    }
}
