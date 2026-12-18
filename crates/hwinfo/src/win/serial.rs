use serde::Deserialize;

use super::{SectionResult, spawn, take, util};
use crate::{DeviceSerial, SerialInfo, parse};
use std::time::{Duration, Instant};

/// 序列号采集和主采集一样给 5 秒:WMI 首次初始化本身就要 1~2 秒,
/// 2 秒会让慢机器上的硬盘/内存序列号被误判为超时。
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SystemEnclosure {
    manufacturer: Option<String>,
    model: Option<String>,
    serial_number: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ComputerProduct {
    identifying_number: Option<String>,
}

#[derive(Deserialize)]
struct SystemUuid {
    #[serde(rename = "UUID")]
    uuid: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BaseBoard {
    manufacturer: Option<String>,
    product: Option<String>,
    serial_number: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Bios {
    manufacturer: Option<String>,
    serial_number: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PhysicalDisk {
    device_id: Option<String>,
    friendly_name: Option<String>,
    model: Option<String>,
    serial_number: Option<String>,
}

/// 老接口 `Win32_DiskDrive`,存储命名空间不可用时兜底。
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DiskDrive {
    index: Option<u32>,
    model: Option<String>,
    serial_number: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PhysicalMemory {
    device_locator: Option<String>,
    bank_label: Option<String>,
    part_number: Option<String>,
    serial_number: Option<String>,
}

pub fn collect() -> SerialInfo {
    let start = Instant::now();
    let deadline = start + TIMEOUT;
    let mut info = SerialInfo {
        collected_at: util::local_time_text(),
        ..Default::default()
    };
    let mut errors = Vec::new();

    let system_uuid = spawn(collect_system_uuid);
    let computer = spawn(collect_computer);
    let motherboard = spawn(collect_motherboard);
    let bios = spawn(collect_bios);
    let disks = spawn(collect_disks);
    let memory = spawn(collect_memory);
    let displays = spawn(super::display::collect_serials);

    info.system_uuid = take("系统 UUID", system_uuid, deadline, &mut errors).flatten();
    if let Some((computer, evidence)) = take("整机序列号", computer, deadline, &mut errors) {
        info.computer = computer;
        info.serial_evidence = evidence;
    }
    info.motherboard = take("主板序列号", motherboard, deadline, &mut errors).flatten();
    info.bios = take("BIOS 序列号", bios, deadline, &mut errors).flatten();
    info.disks = take("硬盘序列号", disks, deadline, &mut errors).unwrap_or_default();
    info.memory = take("内存序列号", memory, deadline, &mut errors).unwrap_or_default();
    info.displays = take("显示器序列号", displays, deadline, &mut errors).unwrap_or_default();
    info.collection_status = [
        ("系统 UUID", info.system_uuid.is_some()),
        (
            "整机序列号",
            info.computer
                .as_ref()
                .is_some_and(|item| item.serial.is_some()),
        ),
        (
            "主板序列号",
            info.motherboard
                .as_ref()
                .is_some_and(|item| item.serial.is_some()),
        ),
        (
            "BIOS 序列号",
            info.bios.as_ref().is_some_and(|item| item.serial.is_some()),
        ),
        (
            "硬盘序列号",
            info.disks.iter().any(|item| item.serial.is_some()),
        ),
        (
            "内存序列号",
            info.memory.iter().any(|item| item.serial.is_some()),
        ),
        (
            "显示器序列号",
            info.displays.iter().any(|item| item.serial.is_some()),
        ),
    ]
    .into_iter()
    .map(|(section, has_data)| crate::model::collection_status(section, has_data, &errors))
    .collect();
    for (section, rows) in [
        ("硬盘序列号", &info.disks),
        ("内存序列号", &info.memory),
        ("显示器序列号", &info.displays),
    ] {
        if !rows.is_empty()
            && rows.iter().any(|item| item.serial.is_some())
            && rows.iter().any(|item| item.serial.is_none())
            && let Some(status) = info
                .collection_status
                .iter_mut()
                .find(|status| status.section == section && status.state == "success")
        {
            status.state = "partial".into();
        }
    }
    info.errors = errors;
    info.elapsed_ms = start.elapsed().as_millis() as u64;
    info
}

fn collect_system_uuid() -> SectionResult<Option<String>> {
    let con = util::wmi("ROOT\\CIMV2")?;
    let rows: Vec<SystemUuid> = util::query(&con, "SELECT UUID FROM Win32_ComputerSystemProduct")?;
    Ok(rows
        .into_iter()
        .filter_map(|row| row.uuid)
        .find(|value| valid_system_uuid(value)))
}

fn valid_system_uuid(value: &str) -> bool {
    let compact: String = value.chars().filter(|c| *c != '-').collect();
    compact.len() == 32
        && compact.chars().all(|c| c.is_ascii_hexdigit())
        && !compact.chars().all(|c| c == '0')
        && !compact.chars().all(|c| c.eq_ignore_ascii_case(&'f'))
}

fn collect_computer() -> SectionResult<(Option<DeviceSerial>, Vec<crate::SerialEvidence>)> {
    let con = util::wmi("ROOT\\CIMV2")?;
    let enclosure: SectionResult<Vec<SystemEnclosure>> = util::query(
        &con,
        "SELECT Manufacturer, Model, SerialNumber FROM Win32_SystemEnclosure",
    );
    let mut result = enclosure.as_ref().ok().and_then(|rows| {
        rows.iter()
            .find(|row| {
                row.serial_number
                    .as_deref()
                    .and_then(parse::clean_serial)
                    .is_some()
            })
            .or_else(|| rows.first())
            .map(|row| DeviceSerial {
                name: join_name(row.manufacturer.clone(), row.model.clone()),
                serial: row.serial_number.as_deref().and_then(parse::clean_serial),
            })
    });
    // `ComputerSystemProduct.IdentifyingNumber` 是厂商登记的整机编号；当它有效时
    // 比机箱栏位更贴近资产标签。机箱序列号只作为兼容旧机型的回退。
    let product: SectionResult<Vec<ComputerProduct>> = util::query(
        &con,
        "SELECT IdentifyingNumber FROM Win32_ComputerSystemProduct",
    );
    if enclosure.is_err() && product.is_err() {
        return Err(enclosure.err().unwrap());
    }
    let enclosure_serial = result.as_ref().and_then(|item| item.serial.clone());
    let product_serial = product
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| row.identifying_number)
        .find_map(|value| parse::clean_serial(&value));
    if let Some(serial) = product_serial.as_ref() {
        result.get_or_insert_with(DeviceSerial::default).serial = Some(serial.clone());
    }
    let mut evidence = Vec::new();
    if let Some(serial) = product_serial {
        evidence.push(crate::SerialEvidence {
            section: "整机".into(),
            source: "Win32_ComputerSystemProduct".into(),
            serial,
            selected: true,
        });
    }
    if let Some(serial) = enclosure_serial {
        evidence.push(crate::SerialEvidence {
            section: "整机".into(),
            source: "Win32_SystemEnclosure".into(),
            serial,
            selected: evidence.is_empty(),
        });
    }
    Ok((result, evidence))
}

fn collect_motherboard() -> SectionResult<Option<DeviceSerial>> {
    let con = util::wmi("ROOT\\CIMV2")?;
    let rows: Vec<BaseBoard> = util::query(
        &con,
        "SELECT Manufacturer, Product, SerialNumber FROM Win32_BaseBoard",
    )?;
    Ok(rows.into_iter().next().map(|row| DeviceSerial {
        name: join_name(row.manufacturer, row.product),
        serial: row.serial_number.as_deref().and_then(parse::clean_serial),
    }))
}

fn collect_bios() -> SectionResult<Option<DeviceSerial>> {
    let con = util::wmi("ROOT\\CIMV2")?;
    let rows: Vec<Bios> = util::query(&con, "SELECT Manufacturer, SerialNumber FROM Win32_BIOS")?;
    Ok(rows.into_iter().next().map(|row| DeviceSerial {
        name: parse::clean_opt(row.manufacturer),
        serial: row.serial_number.as_deref().and_then(parse::clean_serial),
    }))
}

fn collect_disks() -> SectionResult<Vec<DeviceSerial>> {
    let storage = storage_disks();
    if storage
        .as_ref()
        .is_ok_and(|rows| !rows.is_empty() && rows.iter().all(|row| row.serial.is_some()))
    {
        return storage.map(strip_disk_match_keys);
    }
    let legacy = (|| {
        let con = util::wmi("ROOT\\CIMV2")?;
        let rows: Vec<DiskDrive> = util::query(
            &con,
            "SELECT Index, Model, SerialNumber FROM Win32_DiskDrive",
        )?;
        Ok::<_, String>(
            rows.into_iter()
                .map(|row| DeviceSerial {
                    name: disk_key(row.index, row.model),
                    serial: row.serial_number.as_deref().and_then(parse::clean_serial),
                })
                .collect::<Vec<_>>(),
        )
    })();
    let rows = match (storage, legacy) {
        (Ok(mut primary), Ok(fallback)) if !primary.is_empty() => {
            merge_disk_serials(&mut primary, &fallback);
            Ok(primary)
        }
        (Ok(primary), Err(_)) if !primary.is_empty() => Ok(primary),
        (_, Ok(fallback)) => Ok(fallback),
        (Err(error), Err(_)) => Err(error),
        (Ok(primary), Err(_)) => Ok(primary),
    }?;
    Ok(strip_disk_match_keys(rows))
}

fn merge_disk_serials(primary: &mut [DeviceSerial], fallback: &[DeviceSerial]) {
    let names = primary
        .iter()
        .filter_map(|row| row.name.clone())
        .collect::<Vec<_>>();
    for row in primary {
        if row.serial.is_some() {
            continue;
        }
        let Some(name) = row.name.as_deref() else {
            continue;
        };
        if names
            .iter()
            .filter(|other| other.eq_ignore_ascii_case(name))
            .count()
            != 1
        {
            continue;
        }
        let mut matches = fallback.iter().filter(|candidate| {
            candidate
                .name
                .as_deref()
                .is_some_and(|other| other.eq_ignore_ascii_case(name))
        });
        if let Some(candidate) = matches.next()
            && matches.next().is_none()
        {
            row.serial = candidate.serial.clone();
        }
    }
}

fn storage_disks() -> SectionResult<Vec<DeviceSerial>> {
    let con = util::wmi("ROOT\\Microsoft\\Windows\\Storage")?;
    let rows: Vec<PhysicalDisk> = util::query(
        &con,
        "SELECT DeviceId, FriendlyName, Model, SerialNumber FROM MSFT_PhysicalDisk",
    )?;
    Ok(rows
        .into_iter()
        .map(|row| DeviceSerial {
            name: disk_key(
                row.device_id
                    .as_deref()
                    .and_then(|value| value.trim().parse::<u32>().ok()),
                row.friendly_name.or(row.model),
            ),
            serial: row.serial_number.as_deref().and_then(parse::clean_serial),
        })
        .collect())
}

/// 把磁盘编号带入内部匹配键，优先确保 Storage 与 CIMV2 里的同一物理盘对应。
/// 页面会使用采集快照中的硬件型号，序列号页不展示这个内部编号。
fn disk_key(index: Option<u32>, model: Option<String>) -> Option<String> {
    let model = parse::clean_opt(model);
    match (index, model) {
        (Some(index), Some(model)) => Some(format!("#{index} · {model}")),
        (Some(index), None) => Some(format!("#{index}")),
        (None, model) => model,
    }
}

fn strip_disk_match_keys(rows: Vec<DeviceSerial>) -> Vec<DeviceSerial> {
    rows.into_iter()
        .map(|mut row| {
            row.name = row.name.map(|name| match name.split_once(" · ") {
                Some((prefix, model)) if prefix.starts_with('#') => model.to_string(),
                _ => name,
            });
            row
        })
        .collect()
}

fn collect_memory() -> SectionResult<Vec<DeviceSerial>> {
    let con = util::wmi("ROOT\\CIMV2")?;
    let rows: Vec<PhysicalMemory> = util::query(
        &con,
        "SELECT DeviceLocator, BankLabel, PartNumber, SerialNumber FROM Win32_PhysicalMemory",
    )?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let slot = join_name(row.bank_label, row.device_locator);
            let part = parse::clean_opt(row.part_number);
            let name = match (slot, part) {
                (Some(slot), Some(part)) => Some(format!("{slot} · {part}")),
                (slot, part) => slot.or(part),
            };
            DeviceSerial {
                name,
                serial: row.serial_number.as_deref().and_then(parse::clean_serial),
            }
        })
        .collect())
}

fn join_name(first: Option<String>, second: Option<String>) -> Option<String> {
    match (
        first.as_deref().and_then(parse::clean),
        second.as_deref().and_then(parse::clean),
    ) {
        (Some(first), Some(second)) => Some(format!("{first} {second}")),
        (first, second) => first.or(second),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(name: &str, serial: Option<&str>) -> DeviceSerial {
        DeviceSerial {
            name: Some(name.into()),
            serial: serial.map(str::to_owned),
        }
    }

    #[test]
    fn disk_serial_fallback_requires_unique_names() {
        let mut primary = vec![
            disk("A", None),
            disk("B", None),
            disk("B", None),
            disk("C", Some("existing")),
        ];
        let fallback = vec![
            disk("a", Some("serial-a")),
            disk("B", Some("wrong")),
            disk("C", Some("other")),
        ];
        merge_disk_serials(&mut primary, &fallback);
        assert_eq!(primary[0].serial.as_deref(), Some("serial-a"));
        assert!(primary[1].serial.is_none());
        assert!(primary[2].serial.is_none());
        assert_eq!(primary[3].serial.as_deref(), Some("existing"));
        let mut primary = vec![disk("A", None)];
        merge_disk_serials(&mut primary, &[disk("A", Some("1")), disk("A", Some("2"))]);
        assert!(primary[0].serial.is_none());
    }

    #[test]
    fn disk_match_key_is_not_exposed_to_users() {
        assert_eq!(
            strip_disk_match_keys(vec![DeviceSerial {
                name: Some("#0 · NVMe SSD".into()),
                serial: Some("disk-serial".into()),
            }])[0]
                .name
                .as_deref(),
            Some("NVMe SSD")
        );
        assert_eq!(
            strip_disk_match_keys(vec![DeviceSerial {
                name: Some("USB Disk".into()),
                serial: None,
            }])[0]
                .name
                .as_deref(),
            Some("USB Disk")
        );
    }
}
