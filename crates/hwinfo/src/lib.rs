//! 硬件配置检测。
//!
//! 每一项独立采集,任何一项失败只把那一项记为"未知"(字段为 `None` / 列表为空),
//! 错误写进 [`HardwareInfo::errors`],不影响其他项。序列号通过独立接口采集,不进入普通配置。

mod model;
pub mod parse;
pub mod sampling;
mod serial;
mod text;
#[cfg(windows)]
mod win;

pub use model::*;
pub use serial::{DeviceSerial, SerialEvidence, SerialInfo, collect_serials};
pub use text::to_text;

/// 当前本地时间 `YYYY-MM-DD HH:MM:SS`(非 Windows 返回空串)。
pub fn now_text() -> String {
    #[cfg(windows)]
    {
        win::local_time_text()
    }
    #[cfg(not(windows))]
    {
        String::new()
    }
}

/// 采集本机全部硬件信息。各项并行采集,目标总耗时 < 2 秒。
pub fn collect() -> HardwareInfo {
    #[cfg(windows)]
    {
        win::collect()
    }
    #[cfg(not(windows))]
    {
        HardwareInfo {
            errors: vec![CollectError {
                section: "全部".into(),
                message: "当前只支持 Windows".into(),
            }],
            ..Default::default()
        }
    }
}

/// Windows-only live sensors. Missing sensors remain unknown.
#[cfg(windows)]
pub mod live {
    pub fn disk_io() -> Option<(u64, u64)> {
        crate::win::telemetry::disk_io()
    }
    pub fn network_adapters() -> Vec<crate::NetAdapter> {
        crate::win::netapi::collect_live().unwrap_or_default()
    }
    #[derive(Debug, Default)]
    pub struct BatteryReading {
        pub state: String,
        pub charge_percent: Option<f32>,
        pub charge_power_w: Option<f32>,
        pub discharge_power_w: Option<f32>,
    }
    pub fn gpu_usage() -> Vec<(String, f32)> {
        crate::win::telemetry::gpu_usage()
    }
    pub fn temperatures() -> (Option<u8>, Option<u8>) {
        crate::win::telemetry::temperatures()
    }
    pub fn battery() -> Option<BatteryReading> {
        let value = crate::win::power::power_state()?;
        Some(BatteryReading {
            state: value.state,
            charge_percent: value.charge_percent,
            charge_power_w: value.charge.map(|v| v as f32),
            discharge_power_w: value.discharge.map(|v| v as f32),
        })
    }
    /// Connected Wi-Fi only; does not scan nearby access points.
    pub fn wifi() -> Option<crate::WifiInfo> {
        crate::win::devices::collect_wifi_by_mac()
            .ok()?
            .into_values()
            .next()
    }
}
