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
}

pub fn collect() -> SectionResult<Vec<Display>> {
    let displays = read_attached();
    let displays = if displays.is_empty() {
        read_wmi()?
    } else {
        displays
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
        displays = read_wmi()?;
    }
    Ok(displays
        .into_iter()
        .map(|reading| DeviceSerial {
            name: reading.display.name.or(reading.display.manufacturer),
            serial: reading.serial,
        })
        .collect())
}

fn read_wmi() -> SectionResult<Vec<DisplayReading>> {
    let connection = util::wmi("ROOT\\WMI")?;
    let monitors = util::query::<WmiMonitorId>(
        &connection,
        "SELECT InstanceName, UserFriendlyName, ManufacturerName, ProductCodeID, SerialNumberID, Active FROM WmiMonitorID",
    )?;
    let mut displays = Vec::new();
    for monitor in monitors {
        if monitor.active == Some(false) {
            continue;
        }
        let decode = |value: Option<Vec<u16>>| {
            value.and_then(|units| {
                let text = String::from_utf16_lossy(&units);
                parse::clean(text.trim_matches('\0'))
            })
        };
        let name = decode(monitor.user_friendly_name);
        let manufacturer = decode(monitor.manufacturer_name);
        let product_code = decode(monitor.product_code_id);
        let serial = decode(monitor.serial_number_id).and_then(|value| parse::clean_serial(&value));
        if name.is_none() && manufacturer.is_none() && serial.is_none() {
            continue;
        }
        displays.push(DisplayReading {
            display: Display {
                name,
                manufacturer,
                serial: serial.clone(),
                product_code,
                pnp_id: monitor.instance_name,
                ..Default::default()
            },
            serial,
        });
    }
    Ok(displays)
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

        let mut monitor = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        let has_monitor = unsafe {
            EnumDisplayDevicesW(&device_name, 0, &mut monitor, EDD_GET_DEVICE_INTERFACE_NAME)
        }
        .as_bool();

        let edid = has_monitor
            .then(|| parse::monitor_registry_path(&util::wide(&monitor.DeviceID)))
            .flatten()
            .and_then(|path| util::reg_binary(&path, "EDID"))
            .and_then(|bytes| parse::parse_edid(&bytes));

        let fallback_name = has_monitor
            .then(|| parse::clean(&util::wide(&monitor.DeviceString)))
            .flatten();

        let serial = edid.as_ref().and_then(|e| e.serial.clone());
        out.push(DisplayReading {
            display: Display {
                name: edid.as_ref().and_then(|e| e.name.clone()).or(fallback_name),
                manufacturer: edid.as_ref().and_then(|e| e.manufacturer.clone()),
                width: has_mode.then_some(mode.dmPelsWidth).filter(|&v| v > 0),
                height: has_mode.then_some(mode.dmPelsHeight).filter(|&v| v > 0),
                // 0 和 1 表示"硬件默认刷新率",不是真实值
                refresh_hz: has_mode
                    .then_some(mode.dmDisplayFrequency)
                    .filter(|&v| v > 1),
                diagonal_inch: edid.as_ref().and_then(|e| e.diagonal_inch),
                primary: adapter.StateFlags.contains(DISPLAY_DEVICE_PRIMARY_DEVICE),
                manufactured: edid.as_ref().and_then(|e| e.manufactured.clone()),
                serial: serial.clone(),
                product_code: edid.as_ref().and_then(|e| e.product_code.clone()),
                pnp_id: edid.as_ref().and_then(|e| e.pnp_id.clone()),
                edid_version: edid.as_ref().and_then(|e| e.edid_version.clone()),
                width_mm: edid.as_ref().and_then(|e| e.size_mm.map(|(w, _)| w)),
                height_mm: edid.as_ref().and_then(|e| e.size_mm.map(|(_, h)| h)),
                native_width: edid.as_ref().and_then(|e| e.native.map(|(w, _)| w)),
                native_height: edid.as_ref().and_then(|e| e.native.map(|(_, h)| h)),
                input_type: edid.as_ref().and_then(|e| e.input_type.clone()),
                gamma: edid.as_ref().and_then(|e| e.gamma),
            },
            serial,
        });
    }
    // 主显示器排第一
    out.sort_by_key(|d| !d.display.primary);
    out
}
