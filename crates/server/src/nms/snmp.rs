//! 纯 Rust 的 SNMP v2c 客户端（无第三方依赖）：
//! - BER/ASN.1 编解码（INTEGER / OCTET STRING / OID / NULL / Counter / TimeTicks / Counter64）
//! - GET（0xA0）、GETNEXT（0xA1）、GETBULK（0xA5）请求与 RESPONSE（0xA2）解析
//! - 系统信息（sys*）、IF-MIB / ifXTable 接口表、常见厂商 CPU/内存/温度私有 OID 尽力采集
//! - 基于 sysObjectID 前缀与 sysDescr 关键字的厂商 / 型号 / 设备类型识别
//!
//! 所有请求都带超时与一次重试；GETBULK 不被支持时自动退回 GETNEXT 逐条遍历。

use chrono::{DateTime, SecondsFormat, Utc};
use std::collections::BTreeMap;
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

pub type Oid = Vec<u64>;

/// SNMP 变量值：统一为非负计数（Counter32/Gauge32/TimeTicks/Counter64）或其它类型。
#[derive(Debug, Clone, PartialEq)]
pub enum SnmpValue {
    Integer(i64),
    Counter(u64),
    String(Vec<u8>),
    Oid(Oid),
    Ip(String),
    Null,
    Exception,
    Other,
}

impl SnmpValue {
    pub fn as_text(&self) -> Option<String> {
        match self {
            SnmpValue::String(bytes) => Some(String::from_utf8_lossy(bytes).trim().to_owned()),
            SnmpValue::Oid(oid) => Some(format_oid(oid)),
            SnmpValue::Ip(ip) => Some(ip.clone()),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            SnmpValue::Counter(value) => Some(*value),
            SnmpValue::Integer(value) if *value >= 0 => Some(*value as u64),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            SnmpValue::Integer(value) => Some(*value),
            SnmpValue::Counter(value) => i64::try_from(*value).ok(),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// OID
// ---------------------------------------------------------------------------

pub fn parse_oid(text: &str) -> Result<Oid, String> {
    let trimmed = text.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        return Err("OID 为空".into());
    }
    let mut oid = Vec::new();
    for part in trimmed.split('.') {
        let value: u64 = part.parse().map_err(|_| format!("OID 段无效：{part}"))?;
        oid.push(value);
    }
    if oid.len() < 2 {
        return Err("OID 至少需要两段".into());
    }
    Ok(oid)
}

pub fn format_oid(oid: &[u64]) -> String {
    oid.iter().map(u64::to_string).collect::<Vec<_>>().join(".")
}

fn oid(text: &str) -> Oid {
    parse_oid(text).expect("常量 OID 必须有效")
}

fn is_prefix(oid: &[u64], root: &[u64]) -> bool {
    oid.len() >= root.len() && oid[..root.len()] == *root
}

fn encode_oid_content(oid: &[u64]) -> Vec<u8> {
    if oid.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    encode_base128(oid[0].saturating_mul(40).saturating_add(oid[1]), &mut out);
    for arc in &oid[2..] {
        encode_base128(*arc, &mut out);
    }
    out
}

fn encode_base128(mut value: u64, out: &mut Vec<u8>) {
    let mut chunks = vec![(value & 0x7f) as u8];
    value >>= 7;
    while value > 0 {
        chunks.push(((value & 0x7f) as u8) | 0x80);
        value >>= 7;
    }
    chunks.reverse();
    out.extend_from_slice(&chunks);
}

fn decode_oid_content(bytes: &[u8]) -> Result<Oid, String> {
    if bytes.is_empty() {
        return Err("OID 内容为空".into());
    }
    let mut values = Vec::new();
    let mut current: u64 = 0;
    for byte in bytes {
        current = current
            .checked_shl(7)
            .ok_or_else(|| "OID 过长".to_string())?
            | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            values.push(current);
            current = 0;
        }
    }
    if bytes[bytes.len() - 1] & 0x80 != 0 || values.is_empty() {
        return Err("OID 编码未结束".into());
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
    Ok(oid)
}

// ---------------------------------------------------------------------------
// BER 编码
// ---------------------------------------------------------------------------

fn encode_length(length: usize, out: &mut Vec<u8>) {
    if length < 0x80 {
        out.push(length as u8);
        return;
    }
    let mut bytes = Vec::new();
    let mut value = length;
    while value > 0 {
        bytes.push((value & 0xff) as u8);
        value >>= 8;
    }
    bytes.reverse();
    out.push(0x80 | bytes.len() as u8);
    out.extend_from_slice(&bytes);
}

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 5);
    out.push(tag);
    encode_length(content.len(), &mut out);
    out.extend_from_slice(content);
    out
}

fn signed_integer_content(value: i64) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let mut start = 0;
    while start < bytes.len() - 1 {
        let current = bytes[start];
        let next = bytes[start + 1];
        if (current == 0x00 && next & 0x80 == 0) || (current == 0xff && next & 0x80 != 0) {
            start += 1;
        } else {
            break;
        }
    }
    bytes[start..].to_vec()
}

fn build_request(
    community: &str,
    pdu_tag: u8,
    request_id: i32,
    field1: i64,
    field2: i64,
    oids: &[Oid],
) -> Vec<u8> {
    let mut varbind_list = Vec::new();
    for item in oids {
        let mut varbind = Vec::new();
        varbind.extend(tlv(0x06, &encode_oid_content(item)));
        varbind.extend(tlv(0x05, &[]));
        varbind_list.extend(tlv(0x30, &varbind));
    }
    let mut pdu = Vec::new();
    pdu.extend(tlv(0x02, &signed_integer_content(i64::from(request_id))));
    pdu.extend(tlv(0x02, &signed_integer_content(field1)));
    pdu.extend(tlv(0x02, &signed_integer_content(field2)));
    pdu.extend(tlv(0x30, &varbind_list));
    let mut message = Vec::new();
    message.extend(tlv(0x02, &signed_integer_content(1))); // SNMP v2c
    message.extend(tlv(0x04, community.as_bytes()));
    message.extend(tlv(pdu_tag, &pdu));
    tlv(0x30, &message)
}

// ---------------------------------------------------------------------------
// BER 解码
// ---------------------------------------------------------------------------

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_tlv(&mut self) -> Result<(u8, &'a [u8]), String> {
        if self.remaining() < 2 {
            return Err("报文长度不足".into());
        }
        let tag = self.data[self.pos];
        self.pos += 1;
        let first = self.data[self.pos];
        self.pos += 1;
        let length = if first & 0x80 == 0 {
            usize::from(first)
        } else {
            let count = usize::from(first & 0x7f);
            if count == 0 || count > 4 || self.remaining() < count {
                return Err("报文长度编码无效".into());
            }
            let mut value = 0usize;
            for _ in 0..count {
                value = (value << 8) | usize::from(self.data[self.pos]);
                self.pos += 1;
            }
            value
        };
        if self.remaining() < length {
            return Err("报文体长度不足".into());
        }
        let content = &self.data[self.pos..self.pos + length];
        self.pos += length;
        Ok((tag, content))
    }

    fn expect(&mut self, tag: u8) -> Result<&'a [u8], String> {
        let (actual, content) = self.read_tlv()?;
        if actual != tag {
            return Err(format!("报文标签不符：期望 {tag:#x}，实际 {actual:#x}"));
        }
        Ok(content)
    }
}

fn decode_signed_integer(bytes: &[u8]) -> Result<i64, String> {
    if bytes.is_empty() || bytes.len() > 8 {
        return Err("整数编码无效".into());
    }
    let mut value: i64 = if bytes[0] & 0x80 != 0 { -1 } else { 0 };
    for byte in bytes {
        value = (value << 8) | i64::from(*byte);
    }
    Ok(value)
}

fn decode_unsigned(bytes: &[u8]) -> Result<u64, String> {
    if bytes.len() > 9 {
        return Err("计数器过长".into());
    }
    let mut value: u64 = 0;
    for byte in bytes {
        value = (value << 8) | u64::from(*byte);
    }
    Ok(value)
}

fn decode_value(tag: u8, content: &[u8]) -> Result<SnmpValue, String> {
    Ok(match tag {
        0x02 => SnmpValue::Integer(decode_signed_integer(content)?),
        0x04 => SnmpValue::String(content.to_vec()),
        0x06 => SnmpValue::Oid(decode_oid_content(content)?),
        0x05 => SnmpValue::Null,
        0x40 => {
            if content.len() == 4 {
                SnmpValue::Ip(format!(
                    "{}.{}.{}.{}",
                    content[0], content[1], content[2], content[3]
                ))
            } else {
                SnmpValue::Other
            }
        }
        0x41 | 0x42 | 0x43 | 0x46 => SnmpValue::Counter(decode_unsigned(content)?),
        0x80..=0x82 => SnmpValue::Exception,
        _ => SnmpValue::Other,
    })
}

struct Response {
    request_id: i64,
    error_status: i64,
    error_index: i64,
    varbinds: Vec<(Oid, SnmpValue)>,
}

fn parse_response(packet: &[u8]) -> Result<Response, String> {
    let mut reader = Reader::new(packet);
    let message = reader.expect(0x30)?;
    let mut body = Reader::new(message);
    let version = decode_signed_integer(body.expect(0x02)?)?;
    if version != 1 {
        return Err(format!("不支持的 SNMP 版本：{version}"));
    }
    let _community = body.expect(0x04)?;
    let (pdu_tag, pdu_content) = body.read_tlv()?;
    if pdu_tag != 0xa2 {
        return Err(format!("非 SNMP 响应报文：{pdu_tag:#x}"));
    }
    let mut pdu = Reader::new(pdu_content);
    let request_id = decode_signed_integer(pdu.expect(0x02)?)?;
    let error_status = decode_signed_integer(pdu.expect(0x02)?)?;
    let error_index = decode_signed_integer(pdu.expect(0x02)?)?;
    let varbind_list = pdu.expect(0x30)?;
    let mut varbinds_reader = Reader::new(varbind_list);
    let mut varbinds = Vec::new();
    while varbinds_reader.remaining() > 0 {
        let varbind = varbinds_reader.expect(0x30)?;
        let mut vb = Reader::new(varbind);
        let name = decode_oid_content(vb.expect(0x06)?)?;
        let (value_tag, value_content) = vb.read_tlv()?;
        let value = decode_value(value_tag, value_content)?;
        varbinds.push((name, value));
    }
    Ok(Response {
        request_id,
        error_status,
        error_index,
        varbinds,
    })
}

// ---------------------------------------------------------------------------
// 客户端
// ---------------------------------------------------------------------------

/// 单次 SNMP 请求超时；实际等待最长为 timeout × 2（含一次重试）。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(3);

pub struct SnmpClient {
    addr: SocketAddr,
    community: String,
    timeout: Duration,
    request_id: i32,
    bulk: bool,
}

impl SnmpClient {
    pub fn new(addr: SocketAddr, community: impl Into<String>, timeout: Duration) -> Self {
        Self {
            addr,
            community: community.into(),
            timeout,
            request_id: 0,
            bulk: true,
        }
    }

    fn exchange(&mut self, packet: &[u8]) -> Result<Vec<u8>, String> {
        let bind = if self.addr.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };
        let socket =
            UdpSocket::bind(bind).map_err(|error| format!("无法创建 UDP 套接字：{error}"))?;
        socket
            .connect(self.addr)
            .map_err(|error| format!("无法连接 SNMP 目标：{error}"))?;
        let _ = socket.set_read_timeout(Some(self.timeout));
        let _ = socket.set_write_timeout(Some(self.timeout));
        let mut buffer = vec![0u8; 65_535];
        for attempt in 0..2 {
            socket
                .send(packet)
                .map_err(|error| format!("发送 SNMP 请求失败：{error}"))?;
            match socket.recv(&mut buffer) {
                Ok(length) => {
                    buffer.truncate(length);
                    return Ok(buffer);
                }
                Err(error)
                    if attempt == 0
                        && matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                {
                    continue;
                }
                Err(error) => {
                    return Err(
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) {
                            "SNMP 请求超时".to_string()
                        } else {
                            format!("接收 SNMP 响应失败：{error}")
                        },
                    );
                }
            }
        }
        Err("SNMP 请求超时".into())
    }

    fn request(
        &mut self,
        pdu_tag: u8,
        oids: &[Oid],
        field1: i64,
        field2: i64,
    ) -> Result<Vec<(Oid, SnmpValue)>, String> {
        self.request_id = self.request_id.wrapping_add(1).max(1);
        let packet = build_request(
            &self.community,
            pdu_tag,
            self.request_id,
            field1,
            field2,
            oids,
        );
        let response = self.exchange(&packet)?;
        let parsed = parse_response(&response)?;
        if parsed.request_id != i64::from(self.request_id) {
            return Err("SNMP 响应编号不匹配".into());
        }
        if parsed.error_status != 0 {
            return Err(format!(
                "SNMP 代理返回错误状态 {}（索引 {}）",
                parsed.error_status, parsed.error_index
            ));
        }
        Ok(parsed.varbinds)
    }

    pub fn get(&mut self, oids: &[Oid]) -> Result<Vec<(Oid, SnmpValue)>, String> {
        self.request(0xa0, oids, 0, 0)
    }

    pub fn walk(&mut self, root: &Oid) -> Result<Vec<(Oid, SnmpValue)>, String> {
        let use_bulk = self.bulk;
        match self.walk_inner(root, use_bulk) {
            Ok(rows) => Ok(rows),
            Err(error) if use_bulk => {
                // 部分设备不支持 GETBULK，退回 GETNEXT 逐条遍历；仍失败时返回原始错误。
                self.bulk = false;
                self.walk_inner(root, false).map_err(|_| error)
            }
            Err(error) => Err(error),
        }
    }

    fn walk_inner(&mut self, root: &Oid, bulk: bool) -> Result<Vec<(Oid, SnmpValue)>, String> {
        let mut rows: Vec<(Oid, SnmpValue)> = Vec::new();
        let mut current = root.clone();
        for _ in 0..4000 {
            let batch = if bulk {
                self.request(0xa5, std::slice::from_ref(&current), 0, 25)?
            } else {
                self.request(0xa1, std::slice::from_ref(&current), 0, 0)?
            };
            if batch.is_empty() {
                break;
            }
            let mut progressed = false;
            let mut finished = false;
            for (value_oid, value) in batch {
                if !is_prefix(&value_oid, root) || matches!(value, SnmpValue::Exception) {
                    finished = true;
                    break;
                }
                if value_oid <= current {
                    continue;
                }
                current = value_oid.clone();
                rows.push((value_oid, value));
                progressed = true;
                if rows.len() >= 5000 {
                    finished = true;
                    break;
                }
            }
            if finished || !progressed {
                break;
            }
        }
        Ok(rows)
    }
}

// ---------------------------------------------------------------------------
// 系统信息与厂商识别
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct SystemInfo {
    pub descr: String,
    pub object_id: String,
    pub name: String,
    pub uptime_seconds: Option<i64>,
    pub contact: String,
    pub location: String,
}

fn sys_oids() -> [Oid; 6] {
    [
        oid("1.3.6.1.2.1.1.1.0"),
        oid("1.3.6.1.2.1.1.2.0"),
        oid("1.3.6.1.2.1.1.3.0"),
        oid("1.3.6.1.2.1.1.4.0"),
        oid("1.3.6.1.2.1.1.5.0"),
        oid("1.3.6.1.2.1.1.6.0"),
    ]
}

pub fn fetch_system(client: &mut SnmpClient) -> Result<SystemInfo, String> {
    let keys = sys_oids();
    let rows = client.get(&keys)?;
    let mut info = SystemInfo::default();
    for (index, (key, (value_oid, value))) in keys.iter().zip(rows).enumerate() {
        if &value_oid != key {
            continue;
        }
        match index {
            0 => info.descr = value.as_text().unwrap_or_default(),
            1 => info.object_id = value.as_text().unwrap_or_default(),
            2 => info.uptime_seconds = value.as_u64().map(|ticks| (ticks / 100) as i64),
            3 => info.contact = value.as_text().unwrap_or_default(),
            4 => info.name = value.as_text().unwrap_or_default(),
            5 => info.location = value.as_text().unwrap_or_default(),
            _ => {}
        }
    }
    if info.descr.is_empty() && info.name.is_empty() && info.object_id.is_empty() {
        return Err("SNMP 响应缺少系统信息".into());
    }
    Ok(info)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Identification {
    pub vendor: String,
    pub model: String,
    pub device_type: String,
}

const VENDORS: &[(&str, &str)] = &[
    ("1.3.6.1.4.1.2011", "华为"),
    ("1.3.6.1.4.1.25506", "华三 H3C"),
    ("1.3.6.1.4.1.9.", "思科 Cisco"),
    ("1.3.6.1.4.1.4881", "锐捷 Ruijie"),
    ("1.3.6.1.4.1.3902", "中兴 ZTE"),
    ("1.3.6.1.4.1.12356", "飞塔 Fortinet"),
    ("1.3.6.1.4.1.11863", "TP-Link"),
    ("1.3.6.1.4.1.14988", "MikroTik"),
    ("1.3.6.1.4.1.14823", "Aruba"),
    ("1.3.6.1.4.1.11", "HPE"),
    ("1.3.6.1.4.1.674", "Dell"),
    ("1.3.6.1.4.1.4526", "Netgear"),
    ("1.3.6.1.4.1.2636", "Juniper"),
    ("1.3.6.1.4.1.41112", "Ubiquiti"),
    ("1.3.6.1.4.1.1588", "Brocade"),
    ("1.3.6.1.4.1.8072", "Net-SNMP"),
];

fn looks_like_model(token: &str) -> bool {
    (3..=40).contains(&token.len())
        && token
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && token.chars().any(|c| c.is_ascii_digit())
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/'))
}

fn skip_model_word(lower: &str) -> bool {
    [
        "version", "software", "platform", "comware", "release", "linux", "ethernet", "gigabit",
        "huawei", "cisco", "h3c", "ruijie", "zte",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

fn parenthesized_model(descr: &str) -> Option<String> {
    for segment in descr.split('(').skip(1) {
        let inner = segment.split(')').next().unwrap_or("");
        if let Some(token) = inner.split_whitespace().next()
            && looks_like_model(token)
            && !skip_model_word(&token.to_ascii_lowercase())
        {
            return Some(token.to_string());
        }
    }
    None
}

fn token_model(descr: &str) -> Option<String> {
    for raw in descr.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')')) {
        let token = raw.trim_matches(|c: char| matches!(c, '.' | ':' | '/' | '-'));
        if token.is_empty() || skip_model_word(&token.to_ascii_lowercase()) {
            continue;
        }
        let token = token.trim_end_matches('-');
        if looks_like_model(token) && token.chars().any(|c| c.is_ascii_digit()) {
            return Some(token.to_string());
        }
    }
    None
}

/// 依据 sysObjectID 的企业号前缀识别厂商，结合 sysDescr 猜测型号与设备类型；识别不到时返回空字符串。
pub fn identify(system: &SystemInfo) -> Identification {
    let vendor = VENDORS
        .iter()
        .find(|(prefix, _)| system.object_id.starts_with(prefix))
        .map(|(_, name)| (*name).to_string())
        .unwrap_or_default();
    let lower = system.descr.to_ascii_lowercase();
    let vendor_key = vendor.to_ascii_lowercase();
    let model =
        if vendor_key.contains("华为") || vendor_key.contains("h3c") || vendor_key.contains("华三")
        {
            parenthesized_model(&system.descr).or_else(|| token_model(&system.descr))
        } else if vendor_key.contains("cisco") {
            token_model(&system.descr).or_else(|| parenthesized_model(&system.descr))
        } else {
            token_model(&system.descr).or_else(|| parenthesized_model(&system.descr))
        }
        .unwrap_or_default();
    let device_type = if ["firewall", "fortigate", "usg", "防火墙", "secpath"]
        .iter()
        .any(|word| lower.contains(word))
    {
        "firewall"
    } else if ["access point", "aironet", "无线 ap", "wireless"]
        .iter()
        .any(|word| lower.contains(word))
    {
        "ap"
    } else if ["router", "路由", "ne40", "ne20", "ar2200", "isr4"]
        .iter()
        .any(|word| lower.contains(word))
    {
        "router"
    } else if vendor.is_empty() {
        "other"
    } else {
        "switch"
    };
    Identification {
        vendor,
        model,
        device_type: device_type.to_string(),
    }
}

// ---------------------------------------------------------------------------
// 接口表采集（IF-MIB / ifXTable）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct InterfaceRaw {
    pub if_index: i64,
    pub if_name: String,
    pub if_descr: String,
    pub if_alias: String,
    pub if_type: i64,
    pub admin_status: i64,
    pub oper_status: i64,
    pub speed_bps: i64,
    pub mac_address: String,
    pub mtu: i64,
    pub last_change_at: Option<String>,
    pub in_octets: Option<u64>,
    pub out_octets: Option<u64>,
    pub in_packets: Option<u64>,
    pub out_packets: Option<u64>,
    pub in_errors: Option<u64>,
    pub out_errors: Option<u64>,
}

pub fn format_mac(bytes: &[u8]) -> String {
    if bytes.len() != 6 || bytes.iter().all(|byte| *byte == 0) {
        return String::new();
    }
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn index_from(oid: &[u64], prefix_len: usize, column: u64) -> Option<i64> {
    // 形如 prefix.column.index（index 可能带多段子索引，取最后一段）。
    let rel = oid.get(prefix_len..)?;
    if rel.first() != Some(&column) || rel.len() < 2 {
        return None;
    }
    i64::try_from(*rel.last()?).ok()
}

fn walk_column(
    client: &mut SnmpClient,
    prefix: &[u64],
    column: u64,
    required: bool,
) -> Result<Vec<(i64, SnmpValue)>, String> {
    let mut root = prefix.to_vec();
    root.push(column);
    match client.walk(&root) {
        Ok(rows) => Ok(rows
            .into_iter()
            .filter_map(|(oid, value)| {
                index_from(&oid, prefix.len(), column).map(|index| (index, value))
            })
            .collect()),
        Err(error) if required => Err(error),
        Err(_) => Ok(Vec::new()),
    }
}

fn insert_string(
    map: &mut BTreeMap<i64, InterfaceRaw>,
    rows: Vec<(i64, SnmpValue)>,
    apply: impl Fn(&mut InterfaceRaw, SnmpValue),
) {
    for (index, value) in rows {
        apply(map.entry(index).or_default(), value);
    }
}

pub fn fetch_interfaces(
    client: &mut SnmpClient,
    uptime_seconds: Option<i64>,
    now: DateTime<Utc>,
) -> Result<Vec<InterfaceRaw>, String> {
    let if_table = oid("1.3.6.1.2.1.2.2.1");
    let ifx_table = oid("1.3.6.1.2.1.31.1.1.1");
    let mut map: BTreeMap<i64, InterfaceRaw> = BTreeMap::new();

    let descr = walk_column(client, &if_table, 2, true)?;
    insert_string(&mut map, descr, |row, value| {
        row.if_descr = value.as_text().unwrap_or_default()
    });
    let oper = walk_column(client, &if_table, 8, true)?;
    insert_string(&mut map, oper, |row, value| {
        row.oper_status = value.as_i64().unwrap_or(0)
    });
    let admin = walk_column(client, &if_table, 7, true)?;
    insert_string(&mut map, admin, |row, value| {
        row.admin_status = value.as_i64().unwrap_or(0)
    });
    let if_type = walk_column(client, &if_table, 3, false)?;
    insert_string(&mut map, if_type, |row, value| {
        row.if_type = value.as_i64().unwrap_or(0)
    });
    let mtu = walk_column(client, &if_table, 4, false)?;
    insert_string(&mut map, mtu, |row, value| {
        row.mtu = value.as_i64().unwrap_or(0)
    });
    let speed = walk_column(client, &if_table, 5, false)?;
    insert_string(&mut map, speed, |row, value| {
        row.speed_bps = value.as_u64().map(|v| v as i64).unwrap_or(0);
    });
    let phys = walk_column(client, &if_table, 6, false)?;
    insert_string(&mut map, phys, |row, value| {
        if let SnmpValue::String(bytes) = value {
            row.mac_address = format_mac(&bytes);
        }
    });
    let last_change = walk_column(client, &if_table, 9, false)?;
    let mut last_change_ticks: BTreeMap<i64, u64> = BTreeMap::new();
    for (index, value) in last_change {
        if let Some(ticks) = value.as_u64() {
            last_change_ticks.insert(index, ticks);
        }
    }
    let in_octets = walk_column(client, &if_table, 10, false)?;
    insert_string(&mut map, in_octets, |row, value| {
        row.in_octets = value.as_u64()
    });
    let out_octets = walk_column(client, &if_table, 16, false)?;
    insert_string(&mut map, out_octets, |row, value| {
        row.out_octets = value.as_u64()
    });
    let in_errors = walk_column(client, &if_table, 14, false)?;
    insert_string(&mut map, in_errors, |row, value| {
        row.in_errors = value.as_u64()
    });
    let out_errors = walk_column(client, &if_table, 20, false)?;
    insert_string(&mut map, out_errors, |row, value| {
        row.out_errors = value.as_u64()
    });

    // ifXTable：64 位计数器、高速率、别名与名称。
    let name = walk_column(client, &ifx_table, 1, false)?;
    insert_string(&mut map, name, |row, value| {
        row.if_name = value.as_text().unwrap_or_default()
    });
    let alias = walk_column(client, &ifx_table, 18, false)?;
    insert_string(&mut map, alias, |row, value| {
        row.if_alias = value.as_text().unwrap_or_default()
    });
    let high_speed = walk_column(client, &ifx_table, 15, false)?;
    insert_string(&mut map, high_speed, |row, value| {
        if let Some(mbps) = value.as_u64()
            && mbps > 0
        {
            row.speed_bps = (mbps as i64).saturating_mul(1_000_000);
        }
    });
    let hc_in = walk_column(client, &ifx_table, 6, false)?;
    insert_string(&mut map, hc_in, |row, value| {
        if let Some(v) = value.as_u64() {
            row.in_octets = Some(v);
        }
    });
    let hc_out = walk_column(client, &ifx_table, 10, false)?;
    insert_string(&mut map, hc_out, |row, value| {
        if let Some(v) = value.as_u64() {
            row.out_octets = Some(v);
        }
    });
    let hc_in_pkts = walk_column(client, &ifx_table, 7, false)?;
    insert_string(&mut map, hc_in_pkts, |row, value| {
        row.in_packets = value.as_u64()
    });
    let hc_out_pkts = walk_column(client, &ifx_table, 11, false)?;
    insert_string(&mut map, hc_out_pkts, |row, value| {
        row.out_packets = value.as_u64()
    });

    if map.is_empty() {
        return Err("设备未返回接口表".into());
    }
    let boot_time = uptime_seconds.map(|uptime| now - chrono::Duration::seconds(uptime.max(0)));
    let mut interfaces = Vec::with_capacity(map.len());
    for (index, mut row) in map {
        row.if_index = index;
        if row.if_name.is_empty() {
            row.if_name = row.if_descr.clone();
        }
        if row.if_name.is_empty() {
            row.if_name = format!("if{index}");
        }
        if let (Some(ticks), Some(boot)) = (last_change_ticks.get(&index), boot_time) {
            let millis = (*ticks).min(i64::MAX as u64 / 10) as i64 * 10;
            let changed = boot + chrono::Duration::milliseconds(millis);
            row.last_change_at = Some(changed.to_rfc3339_opts(SecondsFormat::Secs, true));
        }
        interfaces.push(row);
    }
    Ok(interfaces)
}

// ---------------------------------------------------------------------------
// 厂商私有指标（CPU / 内存 / 温度）尽力采集
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct DeviceMetricsRaw {
    pub cpu_percent: Option<f64>,
    pub mem_percent: Option<f64>,
    pub temperature_c: Option<f64>,
    pub extra: serde_json::Value,
}

struct MetricCandidates {
    cpu: Vec<Oid>,
    mem_used: Vec<Oid>,
    mem_free: Vec<Oid>,
    mem_percent: Vec<Oid>,
    temperature: Vec<Oid>,
}

fn metric_candidates(vendor: &str) -> MetricCandidates {
    let all = vendor.is_empty();
    let huawei = all || vendor.contains("华为");
    let h3c = all || vendor.contains("H3C") || vendor.contains("华三");
    let cisco = all || vendor.contains("Cisco") || vendor.contains("思科");
    let mut candidates = MetricCandidates {
        cpu: Vec::new(),
        mem_used: Vec::new(),
        mem_free: Vec::new(),
        mem_percent: Vec::new(),
        temperature: Vec::new(),
    };
    if huawei {
        // hwEntityCpuUsage / hwEntityMemUsage / hwEntityTemperature（实体索引 1 起）。
        candidates
            .cpu
            .push(oid("1.3.6.1.4.1.2011.5.25.31.1.1.1.1.5.1"));
        candidates
            .mem_percent
            .push(oid("1.3.6.1.4.1.2011.5.25.31.1.1.1.1.7.1"));
        candidates
            .temperature
            .push(oid("1.3.6.1.4.1.2011.5.25.31.1.1.1.1.11.1"));
    }
    if h3c {
        // hh3cEntityExtCpuUsage / hh3cEntityExtMemUsage / hh3cEntityExtTemperature。
        candidates
            .cpu
            .push(oid("1.3.6.1.4.1.25506.2.6.1.1.1.1.6.1"));
        candidates
            .mem_percent
            .push(oid("1.3.6.1.4.1.25506.2.6.1.1.1.1.8.1"));
        candidates
            .temperature
            .push(oid("1.3.6.1.4.1.25506.2.6.1.1.1.1.12.1"));
    }
    if cisco {
        // cpmCPUTotal5minRev / ciscoMemoryPoolUsed+Free / ciscoEnvMonTemperatureStatusValue。
        candidates.cpu.push(oid("1.3.6.1.4.1.9.9.109.1.1.1.1.8.1"));
        candidates
            .mem_used
            .push(oid("1.3.6.1.4.1.9.9.48.1.1.1.5.1"));
        candidates
            .mem_free
            .push(oid("1.3.6.1.4.1.9.9.48.1.1.1.6.1"));
        candidates
            .temperature
            .push(oid("1.3.6.1.4.1.9.9.13.1.3.1.3.1"));
    }
    candidates
}

pub fn fetch_metrics(client: &mut SnmpClient, vendor: &str) -> Option<DeviceMetricsRaw> {
    let candidates = metric_candidates(vendor);
    let mut oids = Vec::new();
    oids.extend(candidates.cpu.iter().cloned());
    oids.extend(candidates.mem_percent.iter().cloned());
    oids.extend(candidates.mem_used.iter().cloned());
    oids.extend(candidates.mem_free.iter().cloned());
    oids.extend(candidates.temperature.iter().cloned());
    if oids.is_empty() {
        return None;
    }
    let rows = client.get(&oids).ok()?;
    let mut metrics = DeviceMetricsRaw {
        extra: serde_json::json!({}),
        ..Default::default()
    };
    let value_for = |roots: &[Oid]| -> Option<f64> {
        rows.iter()
            .find(|(name, value)| roots.contains(name) && value.as_u64().is_some())
            .and_then(|(_, value)| value.as_u64())
            .map(|value| value as f64)
    };
    metrics.cpu_percent = value_for(&candidates.cpu);
    metrics.mem_percent = value_for(&candidates.mem_percent);
    if metrics.mem_percent.is_none()
        && let (Some(used), Some(free)) = (
            value_for(&candidates.mem_used),
            value_for(&candidates.mem_free),
        )
        && used + free > 0.0
    {
        metrics.mem_percent = Some((used / (used + free) * 100.0 * 10.0).round() / 10.0);
    }
    metrics.temperature_c = value_for(&candidates.temperature);
    if metrics.cpu_percent.is_none()
        && metrics.mem_percent.is_none()
        && metrics.temperature_c.is_none()
    {
        None
    } else {
        Some(metrics)
    }
}

// ---------------------------------------------------------------------------
// 完整探测
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ProbeOutput {
    pub system: SystemInfo,
    pub interfaces: Option<Vec<InterfaceRaw>>,
    pub interface_error: Option<String>,
    pub metrics: Option<DeviceMetricsRaw>,
}

/// 对目标执行一次 SNMP 探测：先取系统信息（失败直接返回错误），再尽力采集接口表与私有指标。
pub fn probe(
    addr: SocketAddr,
    community: &str,
    now: DateTime<Utc>,
    timeout: Duration,
) -> Result<ProbeOutput, String> {
    let mut client = SnmpClient::new(addr, community, timeout);
    let system = fetch_system(&mut client)?;
    let (interfaces, interface_error) =
        match fetch_interfaces(&mut client, system.uptime_seconds, now) {
            Ok(list) => (Some(list), None),
            Err(error) => (None, Some(error)),
        };
    let identification = identify(&system);
    let metrics = fetch_metrics(&mut client, &identification.vendor);
    Ok(ProbeOutput {
        system,
        interfaces,
        interface_error,
        metrics,
    })
}

/// 仅供单元测试与调试：把给定 UDP 地址视为 SNMP 代理，返回系统信息。
pub fn probe_system_only(
    addr: SocketAddr,
    community: &str,
    timeout: Duration,
) -> Result<(SystemInfo, Identification), String> {
    let mut client = SnmpClient::new(addr, community, timeout);
    let system = fetch_system(&mut client)?;
    let identification = identify(&system);
    Ok((system, identification))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oid_编解码往返与大于127的子标识() {
        for text in [
            "1.3.6.1.2.1.1.1.0",
            "1.3.6.1.4.1.2011.5.25.31.1.1.1.1.5.1",
            "2.999.3.40000",
        ] {
            let parsed = parse_oid(text).unwrap();
            let encoded = encode_oid_content(&parsed);
            let decoded = decode_oid_content(&encoded).unwrap();
            assert_eq!(parsed, decoded);
            assert_eq!(format_oid(&parsed), text);
        }
        assert!(parse_oid("abc").is_err());
        assert!(parse_oid("1").is_err());
    }

    #[test]
    fn ber_整数与报文解析往返() {
        for value in [
            0i64,
            1,
            127,
            128,
            255,
            256,
            -1,
            -128,
            -129,
            32768,
            1_700_000_000,
        ] {
            let content = signed_integer_content(value);
            assert_eq!(decode_signed_integer(&content).unwrap(), value);
        }
        let packet = build_request("public", 0xa0, 42, 0, 0, &[oid("1.3.6.1.2.1.1.1.0")]);
        let mut reader = Reader::new(&packet);
        let message = reader.expect(0x30).unwrap();
        let mut body = Reader::new(message);
        assert_eq!(
            decode_signed_integer(body.expect(0x02).unwrap()).unwrap(),
            1
        );
        assert_eq!(body.expect(0x04).unwrap(), b"public");
        let (tag, _) = body.read_tlv().unwrap();
        assert_eq!(tag, 0xa0);
    }

    #[test]
    fn 厂商与型号识别() {
        let huawei = SystemInfo {
            descr: "Huawei Versatile Routing Platform Software VRP (R) software, Version 5.170 (S5735-L24T4S-A1 V200R022C00SPC500)".into(),
            object_id: "1.3.6.1.4.1.2011.2.23.473".into(),
            ..Default::default()
        };
        let id = identify(&huawei);
        assert_eq!(id.vendor, "华为");
        assert_eq!(id.model, "S5735-L24T4S-A1");
        assert_eq!(id.device_type, "switch");

        let cisco = SystemInfo {
            descr: "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E10"
                .into(),
            object_id: "1.3.6.1.4.1.9.1.1208".into(),
            ..Default::default()
        };
        let id = identify(&cisco);
        assert_eq!(id.vendor, "思科 Cisco");
        assert_eq!(id.model, "C2960X");

        let h3c = SystemInfo {
            descr: "H3C Comware Platform Software, Software Version 7.1.070, Release 6126P01 H3C S5130S-28S-EI".into(),
            object_id: "1.3.6.1.4.1.25506.1.1166".into(),
            ..Default::default()
        };
        let id = identify(&h3c);
        assert_eq!(id.vendor, "华三 H3C");
        assert_eq!(id.model, "S5130S-28S-EI");
    }
}
