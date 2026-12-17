//! 30 秒级遥测用的轻量 Windows 查询：GPU 引擎使用率与温度。
//! 这些值本来就不保证每台机器都能读到，读不到一律返回空/None。

use super::util;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct GpuEngineRow {
    name: Option<String>,
    utilization_percentage: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct OhwSensorRow {
    value: Option<f32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DiskIoRow {
    disk_read_bytes_persec: Option<u64>,
    disk_write_bytes_persec: Option<u64>,
}

/// System-wide physical disk throughput in bytes/s. An unavailable counter is unknown.
pub fn disk_io() -> Option<(u64, u64)> {
    let con = util::wmi("ROOT\\CIMV2").ok()?;
    let rows: Vec<DiskIoRow> = util::query(&con, "SELECT DiskReadBytesPersec, DiskWriteBytesPersec FROM Win32_PerfFormattedData_PerfDisk_PhysicalDisk WHERE Name = '_Total'").ok()?;
    let row = rows.into_iter().next()?;
    Some((row.disk_read_bytes_persec?, row.disk_write_bytes_persec?))
}

/// Windows GPU Engine 计数器按 LUID 聚合，返回 (显示名, 使用率 0~100)。
/// 多引擎（3D / Compute / Copy）相加后封顶 100，避免同一张卡重复算成 300%。
pub fn gpu_usage() -> Vec<(String, f32)> {
    let Ok(con) = util::wmi("ROOT\\CIMV2") else {
        return Vec::new();
    };
    let rows: Vec<GpuEngineRow> = util::query(
        &con,
        "SELECT Name, UtilizationPercentage FROM Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine",
    )
    .unwrap_or_default();

    let mut groups: Vec<(String, f64)> = Vec::new();
    for row in rows {
        let name = row.name.unwrap_or_default();
        let luid = luid_of(&name).unwrap_or(name.as_str()).to_string();
        let Some(value) = row.utilization_percentage else {
            continue;
        };
        let value = value as f64;
        match groups.iter_mut().find(|(key, _)| key == &luid) {
            Some((_, total)) => *total += value,
            None => groups.push((luid, value)),
        }
    }
    // WMI GPU names and engine groups have no guaranteed ordering; avoid mislabelling.
    groups
        .into_iter()
        .enumerate()
        .map(|(index, (_, total))| (format!("GPU {}", index + 1), total.clamp(0.0, 100.0) as f32))
        .collect()
}

/// 从 `luid_0x00000000_0x0000ADBD_phys_0_eng_0_engtype_3D` 里取 LUID。
fn luid_of(name: &str) -> Option<&str> {
    let start = name.find("luid_")? + 5;
    let rest = &name[start..];
    let end = rest.find("_phys")?;
    Some(&rest[..end])
}

/// CPU / GPU 温度。GPU 没有系统级 API，只有装了 OpenHardwareMonitor / HWiNFO 等
/// 把传感器写进 WMI 时才读得到；没装就返回 None，界面显示「—」。
pub fn temperatures() -> (Option<u8>, Option<u8>) {
    (cpu_temperature(), gpu_temperature())
}

fn gpu_temperature() -> Option<u8> {
    let con = util::wmi("ROOT\\OpenHardwareMonitor").ok()?;
    let rows: Vec<OhwSensorRow> = util::query(
        &con,
        "SELECT Value FROM Sensor WHERE SensorType = 'Temperature' AND Name = 'GPU Core'",
    )
    .ok()?;
    rows.into_iter()
        .filter_map(|row| row.value)
        .filter(|value| value.is_finite() && (0.0..=150.0).contains(value))
        .map(|value| value.round() as u8)
        .max()
}

/// Only explicitly named CPU temperature sensors are reported as CPU temperature.
/// ACPI thermal zones may describe the chassis rather than the CPU.
pub fn cpu_temperature() -> Option<u8> {
    let con = util::wmi("ROOT\\OpenHardwareMonitor").ok()?;
    let rows: Vec<OhwSensorRow> = util::query(&con,
        "SELECT Value FROM Sensor WHERE SensorType = 'Temperature' AND (Name = 'CPU Package' OR Name = 'CPU Core')").ok()?;
    rows.into_iter()
        .filter_map(|row| row.value)
        .filter(|value| value.is_finite() && (0.0..=150.0).contains(value))
        .map(|value| value.round() as u8)
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luid提取() {
        assert_eq!(
            luid_of("pid_10288_luid_0x00000000_0x0000ADBD_phys_0_eng_0_engtype_3D"),
            Some("0x00000000_0x0000ADBD")
        );
        assert_eq!(luid_of("unknown"), None);
    }

    #[test]
    fn 采集接口不崩溃() {
        let _ = gpu_usage();
        let _ = cpu_temperature();
        let _ = disk_io();
    }
}
