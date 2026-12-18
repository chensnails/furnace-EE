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
    name: Option<String>,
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

/// CPU / GPU 温度。Windows 没有通用的标准温度接口；优先读取
/// LibreHardwareMonitor，再兼容 OpenHardwareMonitor 的 WMI 数据源。
pub fn temperatures() -> (Option<u8>, Option<u8>) {
    let rows = temperature_sensors();
    (
        max_sensor_value(&rows, is_cpu_sensor),
        max_sensor_value(&rows, is_gpu_sensor),
    )
}

fn temperature_sensors() -> Vec<OhwSensorRow> {
    for namespace in ["ROOT\\LibreHardwareMonitor", "ROOT\\OpenHardwareMonitor"] {
        let Ok(connection) = util::wmi(namespace) else {
            continue;
        };
        let Ok(rows) = util::query(
            &connection,
            "SELECT Name, Value FROM Sensor WHERE SensorType = 'Temperature'",
        ) else {
            continue;
        };
        if !rows.is_empty() {
            return rows;
        }
    }
    Vec::new()
}

fn max_sensor_value(rows: &[OhwSensorRow], matches: fn(&str) -> bool) -> Option<u8> {
    rows.iter()
        .filter(|row| row.name.as_deref().is_some_and(matches))
        .filter_map(|row| row.value)
        .filter(|value| value.is_finite() && (1.0..=150.0).contains(value))
        .map(|value| value.round() as u8)
        .max()
}

fn is_cpu_sensor(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    name == "cpu package"
        || name == "cpu core"
        || name.starts_with("cpu core #")
        || name == "cpu die"
        || ((name.contains("tctl") || name.contains("tdie"))
            && (name.contains("cpu") || name.starts_with("core")))
}

fn is_gpu_sensor(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    name.contains("gpu core")
        || name.contains("gpu temperature")
        || name.contains("gpu hotspot")
        || name.contains("gpu hot spot")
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
        let _ = temperatures();
        let _ = disk_io();
        let _ = super::super::disk::sample_temperatures();
    }

    #[test]
    fn 温度名称筛选不把机箱温度误标成处理器温度() {
        assert!(is_cpu_sensor("CPU Package"));
        assert!(is_cpu_sensor("Core (Tctl/Tdie)"));
        assert!(!is_cpu_sensor("System 1"));
        assert!(!is_cpu_sensor("CPU VRM"));
        assert!(is_gpu_sensor("GPU Core"));
        assert!(is_gpu_sensor("GPU Hot Spot"));
        assert!(!is_gpu_sensor("GPU Memory Junction"));
    }
}
