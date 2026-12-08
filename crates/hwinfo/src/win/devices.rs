//! 整机型号、网卡、声卡。都走 WMI;网络地址与 Wi-Fi 信息只保留在本机。

use super::{SectionResult, util};
use crate::{AudioDevice, Computer, parse};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ComputerSystem {
    manufacturer: Option<String>,
    model: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BaseBoard {
    product: Option<String>,
}

/// 组装机的型号是 "System Product Name" 之类的占位符,或者干脆填的主板型号,这时整项为 None
pub fn collect_computer() -> SectionResult<Option<Computer>> {
    let con = util::wmi("ROOT\\CIMV2")?;
    let rows: Vec<ComputerSystem> =
        util::query(&con, "SELECT Manufacturer, Model FROM Win32_ComputerSystem")?;
    // 主板型号读不到就不做比较
    let board = util::query::<BaseBoard>(&con, "SELECT Product FROM Win32_BaseBoard")
        .ok()
        .and_then(|rows| rows.into_iter().next())
        .and_then(|b| b.product);
    Ok(rows.into_iter().next().and_then(|r| {
        let model = parse::computer_model(r.model.as_deref()?, board.as_deref())?;
        Some(Computer {
            manufacturer: r.manufacturer.as_deref().and_then(parse::manufacturer),
            model: Some(model),
        })
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct NetworkAdapter {
    #[serde(rename = "GUID", default)]
    guid: Option<String>,
    #[serde(default)]
    index: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct NetworkConfiguration {
    #[serde(default)]
    index: Option<u32>,
    #[serde(default)]
    mac_address: Option<String>,
}

/// 给原生 API 的网卡数据补 Wi-Fi 详情:WMI 只负责把 GUID 映射到 MAC。
/// 查询失败返回 Err,调用方忽略即可,不影响主路径。
pub fn collect_wifi_by_mac() -> SectionResult<std::collections::HashMap<String, crate::WifiInfo>> {
    let con = util::wmi("ROOT\\CIMV2")?;
    // 只取必需的两列:多选一个这台机器上没有的属性,整段查询就会失败;
    // `WHERE PhysicalAdapter = TRUE` 在部分系统上不存在,干脆不写条件。
    let rows: Vec<NetworkAdapter> = util::query_first_ok(
        &con,
        &[
            "SELECT GUID, Index FROM Win32_NetworkAdapter",
            "SELECT * FROM Win32_NetworkAdapter",
        ],
    )?;
    // IPAddress 是数组属性,混进 SELECT 容易让反序列化整段失败,这里只要 MAC。
    let configurations: Vec<NetworkConfiguration> = util::query_first_ok(
        &con,
        &[
            "SELECT Index, MACAddress FROM Win32_NetworkAdapterConfiguration",
            "SELECT * FROM Win32_NetworkAdapterConfiguration",
        ],
    )
    .unwrap_or_default();
    let wifi = super::wifi::collect().unwrap_or_default();
    let mut result = std::collections::HashMap::new();
    for row in rows {
        let Some(guid) = row.guid.as_deref() else {
            continue;
        };
        let Some(index) = row.index else { continue };
        let info = wifi.get(&guid_key(guid)).cloned();
        let Some(info) = info else { continue };
        if let Some(config) = configurations.iter().find(|c| c.index == Some(index)) {
            let key = mac_address(config).unwrap_or_default().to_ascii_uppercase();
            if !key.is_empty() {
                result.insert(key, info);
            }
        }
    }
    Ok(result)
}

fn guid_key(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SoundDevice {
    name: Option<String>,
    #[serde(rename = "PNPDeviceID")]
    pnp_device_id: Option<String>,
}

pub fn collect_audio() -> SectionResult<Vec<AudioDevice>> {
    let con = util::wmi("ROOT\\CIMV2")?;
    let rows: Vec<SoundDevice> =
        util::query(&con, "SELECT Name, PNPDeviceID FROM Win32_SoundDevice")?;
    Ok(rows
        .into_iter()
        .filter(|r| {
            r.pnp_device_id
                .as_deref()
                .is_some_and(parse::is_physical_device)
        })
        .map(|r| AudioDevice {
            name: parse::clean_opt(r.name),
        })
        .collect())
}

fn mac_address(config: &NetworkConfiguration) -> Option<String> {
    config.mac_address.as_deref().and_then(format_mac)
}

fn format_mac(raw: &str) -> Option<String> {
    let digits = raw
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>();
    if digits.len() != 12 {
        return parse::clean_opt(Some(raw.to_string()));
    }
    Some(
        digits
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                std::str::from_utf8(pair)
                    .unwrap_or_default()
                    .to_ascii_uppercase()
            })
            .collect::<Vec<_>>()
            .join(":"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 禁用网卡仍采集_mac() {
        let config = NetworkConfiguration {
            index: Some(3),
            mac_address: Some("10-6F-D9-75-D3-03".into()),
        };
        assert_eq!(mac_address(&config).as_deref(), Some("10:6F:D9:75:D3:03"));
    }
}
