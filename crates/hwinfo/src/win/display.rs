//! 显示器:`EnumDisplayDevices` 找出接在桌面上的输出和显示器,`EnumDisplaySettings` 取当前分辨率
//! 和刷新率;型号名和尺寸从注册表里的 EDID 解析。

use super::{SectionResult, util};
use crate::{DeviceSerial, Display, parse};
use serde::Deserialize;
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW,
    ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplaySettingsW,
};
use windows::core::{HSTRING, PCWSTR};

/// `EnumDisplayDevicesW` 的标志:返回设备接口路径(里面带注册表位置)
const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 1;

/// WMI 的物理显示器枚举可在 Windows 服务的 Session 0 中工作；GDI 桌面枚举通常不可见。
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WmiMonitorId {
    instance_name: Option<String>,
    user_friendly_name: Option<Vec<u16>>,
    manufacturer_name: Option<Vec<u16>>,
    product_code_id: Option<Vec<u16>>,
    serial_number_id: Option<Vec<u16>>,
    active: Option<bool>,
}

struct DisplayReading {
    display: Display,
    serial: Option<String>,
    /// 文本 EDID 描述符比 32 位二进制编号可靠；只有低置信度编号时可由 WMI 补全。
    serial_from_descriptor: bool,
}

pub fn collect() -> SectionResult<Vec<Display>> {
    let displays = read_attached();
    let displays = if displays.is_empty() {
        read_wmi_best()?
    } else {
        merge_wmi_serials(displays, read_wmi(false).unwrap_or_default())
    };
    if displays.is_empty() {
        return Err("GDI 和 ROOT\\WMI 均未枚举到物理显示器".to_string());
    }
    Ok(displays
        .into_iter()
        .map(|reading| reading.display)
        .collect())
}

pub fn collect_serials() -> SectionResult<Vec<DeviceSerial>> {
    let mut displays = read_attached();
    if displays.is_empty() {
        displays = read_wmi_best()?;
    } else {
        displays = merge_wmi_serials(displays, read_wmi(false).unwrap_or_default());
    }
    Ok(displays
        .into_iter()
        .map(|reading| DeviceSerial {
            name: reading.display.name.or(reading.display.manufacturer),
            serial: reading.serial,
        })
        .collect())
}

fn read_wmi(active_only: bool) -> SectionResult<Vec<DisplayReading>> {
    let connection = util::wmi("ROOT\\WMI")?;
    let monitors = util::query::<WmiMonitorId>(
        &connection,
        "SELECT InstanceName, UserFriendlyName, ManufacturerName, ProductCodeID, SerialNumberID, Active FROM WmiMonitorID",
    )?;
    let mut displays = Vec::new();
    for monitor in monitors {
        if active_only && monitor.active == Some(false) {
            continue;
        }
        let decode = |value: Option<Vec<u16>>| {
            value.and_then(|units| {
                let text = String::from_utf16_lossy(&units);
                parse::clean(text.trim_matches('\0'))
            })
        };
        let wmi_name = decode(monitor.user_friendly_name);
        let wmi_manufacturer = decode(monitor.manufacturer_name);
        let wmi_product_code = decode(monitor.product_code_id);
        let wmi_serial =
            decode(monitor.serial_number_id).and_then(|value| parse::clean_serial(&value));
        let edid = monitor
            .instance_name
            .as_deref()
            .and_then(parse::monitor_registry_path_from_instance)
            .and_then(|path| util::reg_binary(&path, "EDID"))
            .and_then(|bytes| parse::parse_edid(&bytes));
        let name = edid
            .as_ref()
            .and_then(|info| info.name.clone())
            .or(wmi_name);
        let manufacturer = edid
            .as_ref()
            .and_then(|info| info.manufacturer.clone())
            .or(wmi_manufacturer);
        let product_code = edid
            .as_ref()
            .and_then(|info| info.product_code.clone())
            .or(wmi_product_code);
        // 文本 EDID 序列号优先；WMI 读取的是同一物理显示器的 PnP 属性，
        // 应优先于容易重复的 EDID 32 位二进制编号。
        let serial = edid
            .as_ref()
            .and_then(|info| info.descriptor_serial.clone())
            .or_else(|| wmi_serial.clone())
            .or_else(|| edid.as_ref().and_then(|info| info.serial.clone()));
        let serial_source = if edid
            .as_ref()
            .and_then(|info| info.descriptor_serial.as_ref())
            .is_some()
        {
            Some("edid_text".to_string())
        } else if serial.is_some() && wmi_serial.is_some() {
            Some("wmi".to_string())
        } else if serial.is_some() {
            Some("edid_numeric".to_string())
        } else {
            None
        };
        if name.is_none() && manufacturer.is_none() && serial.is_none() {
            continue;
        }
        displays.push(DisplayReading {
            display: Display {
                name,
                manufacturer,
                serial: serial.clone(),
                serial_source,
                product_code,
                pnp_id: edid
                    .as_ref()
                    .and_then(|info| info.pnp_id.clone())
                    .or_else(|| monitor.instance_name.as_deref().and_then(monitor_model_id)),
                manufactured: edid.as_ref().and_then(|info| info.manufactured.clone()),
                diagonal_inch: edid.as_ref().and_then(|info| info.diagonal_inch),
                edid_version: edid.as_ref().and_then(|info| info.edid_version.clone()),
                width_mm: edid.as_ref().and_then(|info| info.size_mm.map(|(w, _)| w)),
                height_mm: edid.as_ref().and_then(|info| info.size_mm.map(|(_, h)| h)),
                native_width: edid.as_ref().and_then(|info| info.native.map(|(w, _)| w)),
                native_height: edid.as_ref().and_then(|info| info.native.map(|(_, h)| h)),
                input_type: edid.as_ref().and_then(|info| info.input_type.clone()),
                gamma: edid.as_ref().and_then(|info| info.gamma),
                ..Default::default()
            },
            serial,
            serial_from_descriptor: edid
                .as_ref()
                .and_then(|info| info.descriptor_serial.as_ref())
                .is_some(),
        });
    }
    Ok(displays)
}

fn read_wmi_best() -> SectionResult<Vec<DisplayReading>> {
    match read_wmi(true) {
        Ok(rows) if !rows.is_empty() => Ok(rows),
        // Windows 服务运行在 Session 0 时，WMI 有时不标记 Active；此时仍可从
        // 同一类中读取 EDID 与序列号，优先保证物理面板信息不被遗漏。
        _ => read_wmi(false),
    }
}

fn read_attached() -> Vec<DisplayReading> {
    let mut out = Vec::new();
    for i in 0.. {
        let mut adapter = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut adapter, 0) }.as_bool() {
            break;
        }
        if !adapter
            .StateFlags
            .contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP)
        {
            continue;
        }
        let device_name = HSTRING::from(util::wide(&adapter.DeviceName));

        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let has_mode =
            unsafe { EnumDisplaySettingsW(&device_name, ENUM_CURRENT_SETTINGS, &mut mode) }
                .as_bool();

        let mut child_index = 0;
        let mut found_monitor = false;
        loop {
            let mut monitor = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            if !unsafe {
                EnumDisplayDevicesW(
                    &device_name,
                    child_index,
                    &mut monitor,
                    EDD_GET_DEVICE_INTERFACE_NAME,
                )
            }
            .as_bool()
            {
                break;
            }
            child_index += 1;
            if !monitor
                .StateFlags
                .contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP)
            {
                continue;
            }
            found_monitor = true;
            let edid = parse::monitor_registry_path(&util::wide(&monitor.DeviceID))
                .and_then(|path| util::reg_binary(&path, "EDID"))
                .and_then(|bytes| parse::parse_edid(&bytes));
            let fallback_name = parse::clean(&util::wide(&monitor.DeviceString));
            let serial = edid.as_ref().and_then(|info| info.serial.clone());
            out.push(DisplayReading {
                display: Display {
                    name: edid
                        .as_ref()
                        .and_then(|info| info.name.clone())
                        .or(fallback_name),
                    manufacturer: edid.as_ref().and_then(|info| info.manufacturer.clone()),
                    width: has_mode.then_some(mode.dmPelsWidth).filter(|&v| v > 0),
                    height: has_mode.then_some(mode.dmPelsHeight).filter(|&v| v > 0),
                    // 0 和 1 表示"硬件默认刷新率",不是真实值
                    refresh_hz: has_mode
                        .then_some(mode.dmDisplayFrequency)
                        .filter(|&v| v > 1),
                    diagonal_inch: edid.as_ref().and_then(|info| info.diagonal_inch),
                    primary: adapter.StateFlags.contains(DISPLAY_DEVICE_PRIMARY_DEVICE),
                    manufactured: edid.as_ref().and_then(|info| info.manufactured.clone()),
                    serial: serial.clone(),
                    serial_source: serial.as_ref().map(|_| {
                        if edid
                            .as_ref()
                            .and_then(|info| info.descriptor_serial.as_ref())
                            .is_some()
                        {
                            "edid_text"
                        } else {
                            "edid_numeric"
                        }
                        .to_string()
                    }),
                    product_code: edid.as_ref().and_then(|info| info.product_code.clone()),
                    pnp_id: edid
                        .as_ref()
                        .and_then(|info| info.pnp_id.clone())
                        .or_else(|| monitor_model_id(&util::wide(&monitor.DeviceID))),
                    edid_version: edid.as_ref().and_then(|info| info.edid_version.clone()),
                    width_mm: edid.as_ref().and_then(|info| info.size_mm.map(|(w, _)| w)),
                    height_mm: edid.as_ref().and_then(|info| info.size_mm.map(|(_, h)| h)),
                    native_width: edid.as_ref().and_then(|info| info.native.map(|(w, _)| w)),
                    native_height: edid.as_ref().and_then(|info| info.native.map(|(_, h)| h)),
                    input_type: edid.as_ref().and_then(|info| info.input_type.clone()),
                    gamma: edid.as_ref().and_then(|info| info.gamma),
                },
                serial,
                serial_from_descriptor: edid
                    .as_ref()
                    .and_then(|info| info.descriptor_serial.as_ref())
                    .is_some(),
            });
        }
        if !found_monitor {
            out.push(DisplayReading {
                display: Display {
                    width: has_mode.then_some(mode.dmPelsWidth).filter(|&v| v > 0),
                    height: has_mode.then_some(mode.dmPelsHeight).filter(|&v| v > 0),
                    refresh_hz: has_mode
                        .then_some(mode.dmDisplayFrequency)
                        .filter(|&v| v > 1),
                    primary: adapter.StateFlags.contains(DISPLAY_DEVICE_PRIMARY_DEVICE),
                    ..Default::default()
                },
                serial: None,
                serial_from_descriptor: false,
            });
        }
    }
    // 主显示器排第一
    out.sort_by_key(|d| !d.display.primary);
    out
}

/// 从 GDI/WMI 的显示器设备路径提取 PnP 型号标识（如 `GSM5B7F`）。
/// 这是跨 GDI 与 WMI 关联同一块物理面板的稳定键，不会把实例路径展示给用户。
fn monitor_model_id(path: &str) -> Option<String> {
    let mut parts = path
        .trim_start_matches(r"\\?\")
        .split(['#', '\\', '/'])
        .filter(|part| !part.is_empty());
    if !parts.next()?.eq_ignore_ascii_case("DISPLAY") {
        return None;
    }
    parse::clean(parts.next()?).map(|value| value.to_ascii_uppercase())
}

fn merge_wmi_serials(
    mut attached: Vec<DisplayReading>,
    wmi: Vec<DisplayReading>,
) -> Vec<DisplayReading> {
    let attached_counts: Vec<usize> = attached
        .iter()
        .map(|reading| {
            attached
                .iter()
                .filter(|candidate| same_monitor(&reading.display, &candidate.display))
                .count()
        })
        .collect();
    for (reading, attached_count) in attached.iter_mut().zip(attached_counts) {
        if reading.serial_from_descriptor {
            continue;
        }
        let candidates = wmi
            .iter()
            .filter(|candidate| {
                candidate.serial.is_some() && same_monitor(&reading.display, &candidate.display)
            })
            .collect::<Vec<_>>();
        // 同型号多台显示器无法可靠配对时宁可保留原值，避免串号。
        if attached_count == 1 && candidates.len() == 1 {
            reading.serial = candidates[0].serial.clone();
            reading.display.serial = candidates[0].serial.clone();
            reading.display.serial_source = candidates[0].display.serial_source.clone();
        }
    }
    attached
}

fn same_monitor(left: &Display, right: &Display) -> bool {
    match (left.pnp_id.as_deref(), right.pnp_id.as_deref()) {
        (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
        _ => match (left.name.as_deref(), right.name.as_deref()) {
            (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
            _ => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(pnp_id: &str, name: &str, serial: Option<&str>, descriptor: bool) -> DisplayReading {
        DisplayReading {
            display: Display {
                pnp_id: Some(pnp_id.into()),
                name: Some(name.into()),
                serial: serial.map(str::to_owned),
                ..Default::default()
            },
            serial: serial.map(str::to_owned),
            serial_from_descriptor: descriptor,
        }
    }

    #[test]
    fn monitor_model_id_handles_gdi_and_wmi_paths() {
        assert_eq!(
            monitor_model_id(r"\\?\DISPLAY#GSM5B7F#5&2a1&0&UID4352#{guid}").as_deref(),
            Some("GSM5B7F")
        );
        assert_eq!(
            monitor_model_id(r"DISPLAY\CMN14D5\4&f0c2_0").as_deref(),
            Some("CMN14D5")
        );
        assert_eq!(monitor_model_id(r"ROOT\DISPLAY\0000"), None);
    }

    #[test]
    fn wmi_serial_replaces_only_low_confidence_unique_match() {
        let attached = vec![reading("GSM5B7F", "LG", Some("42"), false)];
        let wmi = vec![reading("gsm5b7f", "LG", Some("TEXT-SERIAL"), true)];
        let merged = merge_wmi_serials(attached, wmi);
        assert_eq!(merged[0].serial.as_deref(), Some("TEXT-SERIAL"));

        let attached = vec![reading("GSM5B7F", "LG", Some("EDID-TEXT"), true)];
        let wmi = vec![reading("GSM5B7F", "LG", Some("WMI"), true)];
        assert_eq!(
            merge_wmi_serials(attached, wmi)[0].serial.as_deref(),
            Some("EDID-TEXT")
        );
    }

    #[test]
    fn wmi_serial_does_not_cross_assign_same_model_panels() {
        let attached = vec![reading("GSM5B7F", "LG", None, false)];
        let wmi = vec![
            reading("GSM5B7F", "LG", Some("ONE"), true),
            reading("GSM5B7F", "LG", Some("TWO"), true),
        ];
        assert!(merge_wmi_serials(attached, wmi)[0].serial.is_none());
        let attached = vec![
            reading("GSM5B7F", "LG", None, false),
            reading("GSM5B7F", "LG", None, false),
        ];
        let wmi = vec![reading("GSM5B7F", "LG", Some("ONE"), true)];
        assert!(
            merge_wmi_serials(attached, wmi)
                .iter()
                .all(|item| item.serial.is_none())
        );
    }
}
