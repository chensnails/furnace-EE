//! 硬盘:`ROOT\Microsoft\Windows\Storage` 的 `MSFT_PhysicalDisk`,再用 `MSFT_Partition`
//! 查出每块盘上有哪些盘符。不取序列号。

use super::device::Device;
use super::{SectionResult, ata, nvme, util};
use crate::{Disk, PartitionSpace, parse};
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PhysicalDisk {
    device_id: Option<String>,
    friendly_name: Option<String>,
    model: Option<String>,
    size: Option<u64>,
    media_type: Option<u16>,
    bus_type: Option<u16>,
    health_status: Option<u16>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct StorageReliabilityCounter {
    device_id: Option<String>,
    temperature: Option<u8>,
    temperature_max: Option<u8>,
    wear: Option<u8>,
    power_on_hours: Option<u16>,
    read_errors_uncorrected: Option<u64>,
    write_errors_uncorrected: Option<u64>,
}

fn read_reliability_counters() -> Vec<StorageReliabilityCounter> {
    let Ok(con) = util::wmi("ROOT\\Microsoft\\Windows\\Storage") else {
        return Vec::new();
    };
    util::query(
        &con,
        "SELECT DeviceId, Temperature, TemperatureMax, Wear, PowerOnHours, ReadErrorsUncorrected, WriteErrorsUncorrected FROM MSFT_StorageReliabilityCounter",
    ).unwrap_or_default()
}

fn merge_counter(
    health: Option<crate::DiskHealth>,
    counter: Option<&StorageReliabilityCounter>,
) -> Option<crate::DiskHealth> {
    let counter = counter.cloned().unwrap_or_default();
    parse::merge_storage_reliability(
        health,
        counter.temperature,
        counter.temperature_max,
        counter.wear,
        counter.power_on_hours,
        counter.read_errors_uncorrected,
        counter.write_errors_uncorrected,
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Partition {
    disk_number: Option<u32>,
    // WMI 的 char16,wmi crate 转成单字符字符串;没盘符的分区是 NUL 字符
    drive_letter: Option<String>,
}

/// 只读取每块盘 SMART 里的当前温度，供 30 秒级遥测使用。
/// 不取分区、序列号和健康详情；休眠的 SATA 盘仍由 ATA 直通的超时逻辑跳过。
pub fn sample_temperatures() -> Vec<(String, u8)> {
    read_reliability_counters()
        .into_iter()
        .filter_map(|counter| {
            let number = counter.device_id.as_deref()?.trim().parse::<u32>().ok()?;
            let temperature = merge_counter(None, Some(&counter))?.temperature_celsius?;
            Some((format!("Disk {number}"), temperature))
        })
        .collect()
}

pub fn collect() -> SectionResult<Vec<Disk>> {
    match collect_storage() {
        Ok(disks) if !disks.is_empty() => Ok(disks),
        Ok(_) => collect_legacy(),
        // 存储命名空间的 WMI 提供程序在某些精简/损坏的系统上不可用,
        // 这时退回老接口 Win32_DiskDrive,至少保住型号、容量和接口。
        Err(storage) => collect_legacy().map_err(|legacy| format!("{storage};{legacy}")),
    }
}

fn collect_storage() -> SectionResult<Vec<Disk>> {
    let con = util::wmi("ROOT\\Microsoft\\Windows\\Storage")?;
    let rows: Vec<PhysicalDisk> = util::query(
        &con,
        "SELECT DeviceId, FriendlyName, Model, Size, MediaType, BusType, HealthStatus \
         FROM MSFT_PhysicalDisk",
    )?;
    // 盘符查不到只是少了这一栏
    let partitions: Vec<Partition> =
        util::query(&con, "SELECT DiskNumber, DriveLetter FROM MSFT_Partition").unwrap_or_default();
    // Prefer Microsoft's storage provider counters as a broad fallback. The direct
    // NVMe/ATA readers below still fill richer vendor SMART attributes when exposed.
    let reliability = read_reliability_counters();

    let mut disks: Vec<(Option<u32>, Disk)> = rows
        .into_iter()
        .map(|r| {
            let number = r.device_id.as_deref().and_then(|d| d.trim().parse().ok());
            let mut letters: Vec<String> = partitions
                .iter()
                .filter(|p| number.is_some() && p.disk_number == number)
                .filter_map(|p| p.drive_letter.as_deref().and_then(|s| s.chars().next()))
                .filter(char::is_ascii_alphabetic)
                .map(|c| format!("{}:", c.to_ascii_uppercase()))
                .collect();
            letters.sort();
            let media = parse::disk_media(r.media_type, r.bus_type);
            let bus = parse::disk_bus(r.bus_type);
            // NVMe 日志页不需要额外权限;SATA SSD 和机械盘的 SMART 需要管理员权限。
            // ATA 直通带 DRDY_REQUIRED + 2 秒超时,休眠盘直接跳过,不会被查询唤醒。
            let smart = number.and_then(|n| match bus {
                Some("NVMe") => Device::physical_drive(n).and_then(|dev| nvme::health(&dev)),
                Some("SATA") | Some("ATA") | Some("RAID")
                    if media == Some("SSD") || media == Some("HDD") =>
                {
                    Device::physical_drive_rw(n)
                        .and_then(|dev| ata::health(&dev, media == Some("SSD")))
                }
                _ => None,
            });
            let counter = number.and_then(|n| {
                reliability.iter().find(|item| {
                    item.device_id
                        .as_deref()
                        .and_then(|value| value.trim().parse::<u32>().ok())
                        == Some(n)
                })
            });
            let health_detail = merge_counter(smart, counter);
            let partitions = letters
                .iter()
                .filter_map(|l| {
                    let (free, total) = util::disk_space(Path::new(&format!("{l}\\")))?;
                    Some(PartitionSpace {
                        letter: l.clone(),
                        total_bytes: total,
                        free_bytes: free,
                    })
                })
                .collect();
            let disk = Disk {
                model: parse::clean_opt(r.friendly_name).or_else(|| parse::clean_opt(r.model)),
                size_bytes: r.size.filter(|&s| s > 0),
                media: media.map(Into::into),
                bus: bus.map(Into::into),
                health: parse::disk_health(r.health_status).map(Into::into),
                letters,
                partitions,
                health_detail,
            };
            (number, disk)
        })
        .collect();
    // 按磁盘编号排,系统盘通常是 0 号
    disks.sort_by_key(|(n, _)| n.unwrap_or(u32::MAX));
    Ok(disks.into_iter().map(|(_, d)| d).collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct LegacyDisk {
    model: Option<String>,
    size: Option<u64>,
    interface_type: Option<String>,
    media_type: Option<String>,
}

/// 老接口兜底:只保证型号、容量、接口类型,健康与分区留空。
fn collect_legacy() -> SectionResult<Vec<Disk>> {
    let con = util::wmi("ROOT\\CIMV2")?;
    let rows: Vec<LegacyDisk> = util::query(
        &con,
        "SELECT Model, Size, InterfaceType, MediaType FROM Win32_DiskDrive",
    )?;
    if rows.is_empty() {
        return Err("没有读到任何硬盘".into());
    }
    Ok(rows
        .into_iter()
        .map(|r| Disk {
            model: parse::clean_opt(r.model),
            size_bytes: r.size.filter(|&s| s > 0),
            media: legacy_media(r.media_type.as_deref()).map(Into::into),
            bus: legacy_bus(r.interface_type.as_deref()).map(Into::into),
            health: None,
            letters: Vec::new(),
            partitions: Vec::new(),
            health_detail: None,
        })
        .collect())
}

fn legacy_media(media_type: Option<&str>) -> Option<&'static str> {
    let value = media_type?.to_ascii_lowercase();
    if value.contains("removable") {
        None
    } else if value.contains("ssd") || value.contains("solid state") {
        Some("SSD")
    } else if value.contains("fixed") || value.contains("hard disk") {
        Some("HDD")
    } else {
        None
    }
}

fn legacy_bus(interface_type: Option<&str>) -> Option<&'static str> {
    Some(match interface_type?.to_ascii_uppercase().as_str() {
        "SCSI" => "SCSI",
        "IDE" => "ATA",
        "USB" => "USB",
        "1394" => "1394",
        "SAS" => "SAS",
        "NVME" => "NVMe",
        "RAID" => "RAID",
        _ => return None,
    })
}
