//! 显卡:DXGI 为主(名称、厂商、专用显存),`Win32_VideoController` 按名称补驱动版本和日期。
//! `AdapterRAM` 是 32 位的,超过 4GB 会错,所以显存只认 DXGI 的 `DedicatedVideoMemory`。
//! 没装驱动、远程桌面会话里 DXGI 可能只枚举到软件渲染器,这时退回 WMI 的名称列表(显存未知)。

use super::{SectionResult, util};
use crate::{Gpu, parse};
use serde::Deserialize;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct VideoController {
    name: Option<String>,
    #[serde(rename = "PNPDeviceID")]
    pnp_device_id: Option<String>,
    driver_version: Option<String>,
    driver_date: Option<String>,
}

pub fn collect() -> SectionResult<Vec<Gpu>> {
    // 驱动信息读不到不影响显卡本身
    let wmi = util::wmi("ROOT\\CIMV2").and_then(|con| {
        util::query::<VideoController>(
            &con,
            "SELECT Name, PNPDeviceID, DriverVersion, DriverDate FROM Win32_VideoController",
        )
    });
    let controllers: &[VideoController] = wmi.as_deref().unwrap_or_default();

    let dxgi_reason = match from_dxgi(controllers) {
        Ok(gpus) if !gpus.is_empty() => return Ok(gpus),
        Ok(_) => "DXGI 只枚举到软件渲染器".to_string(),
        Err(e) => e,
    };

    let gpus = from_wmi(controllers);
    if !gpus.is_empty() {
        return Ok(gpus);
    }
    Err(match &wmi {
        Ok(_) => format!("{dxgi_reason},WMI 里也没有显卡(可能没装显卡驱动)"),
        Err(e) => format!("{dxgi_reason};{e}"),
    })
}

fn from_dxgi(controllers: &[VideoController]) -> SectionResult<Vec<Gpu>> {
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|e| format!("创建 DXGI 工厂失败:{e}"))?;

    let mut gpus = Vec::new();
    // (厂商, 设备, 子系统, 修订) → 已列出几块
    let mut seen: Vec<((u32, u32, u32, u32), usize)> = Vec::new();
    for i in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(i) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        let name = util::wide(&desc.Description);
        let software = desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
        if !parse::is_real_gpu(&name, software) {
            continue;
        }
        let name = parse::clean(&name);
        // 同名显卡（尤其是核显/独显或多卡机器）不能只靠名称关联；优先用
        // PCI 厂商/设备 ID，再退回名称以兼容旧驱动未填 PNPDeviceID 的情况。
        let by_pci = matching_pci(controllers, desc.VendorId, desc.DeviceId).collect::<Vec<_>>();
        let matched: Vec<&VideoController> = if by_pci.is_empty() {
            name.as_deref()
                .map(|n| matching(controllers, n).collect())
                .unwrap_or_default()
        } else {
            by_pci
        };
        // 虚拟显示器驱动(模拟器、远程桌面的 IDD)会让同一块卡以不同 LUID 再出现一次。
        // 同型号的卡最多列 WMI 里实际有几块,两块一样的独显仍会都列出来。
        let identity = (desc.VendorId, desc.DeviceId, desc.SubSysId, desc.Revision);
        let physical = matched.len().max(1);
        match seen.iter_mut().find(|(id, _)| *id == identity) {
            Some((_, listed)) if *listed >= physical => continue,
            Some((_, listed)) => *listed += 1,
            None => seen.push((identity, 1)),
        }

        let vendor = parse::pci_vendor(desc.VendorId);
        // 多个候选不能可靠归属时保持未知，避免把同型号不同驱动的资料串到另一张卡。
        let (driver_version, driver_date) =
            driver_info(vendor, (matched.len() == 1).then(|| matched[0]));
        gpus.push(Gpu {
            name,
            vendor: vendor.map(String::from),
            vram_bytes: Some(desc.DedicatedVideoMemory as u64).filter(|&v| v > 0),
            driver_version,
            driver_date,
        });
    }
    Ok(gpus)
}

/// DXGI 一块都没筛出来时的兜底:只有名称、厂商和驱动信息,显存未知。
fn from_wmi(controllers: &[VideoController]) -> Vec<Gpu> {
    controllers
        .iter()
        .filter_map(|c| {
            let name = c.name.as_deref().and_then(parse::clean)?;
            if !parse::is_real_gpu(&name, false) {
                return None;
            }
            let vendor = c
                .pnp_device_id
                .as_deref()
                .and_then(parse::pnp_vendor_id)
                .and_then(parse::pci_vendor);
            let (driver_version, driver_date) = driver_info(vendor, Some(c));
            Some(Gpu {
                name: Some(name),
                vendor: vendor.map(String::from),
                vram_bytes: None,
                driver_version,
                driver_date,
            })
        })
        .collect()
}

/// WMI 里名称和 DXGI 名称一致(忽略大小写)的显卡。
fn matching<'a>(
    controllers: &'a [VideoController],
    name: &'a str,
) -> impl Iterator<Item = &'a VideoController> {
    controllers.iter().filter(move |c| {
        c.name
            .as_deref()
            .and_then(parse::clean)
            .is_some_and(|cn| cn.eq_ignore_ascii_case(name))
    })
}

fn matching_pci(
    controllers: &[VideoController],
    vendor_id: u32,
    device_id: u32,
) -> impl Iterator<Item = &VideoController> {
    let vendor = format!("VEN_{vendor_id:04X}");
    let device = format!("DEV_{device_id:04X}");
    controllers.iter().filter(move |controller| {
        controller.pnp_device_id.as_deref().is_some_and(|pnp| {
            let pnp = pnp.to_ascii_uppercase();
            pnp.contains(&vendor) && pnp.contains(&device)
        })
    })
}

/// (驱动版本, 驱动日期)。NVIDIA 的版本号换算成官网版本,括号里留 Windows 版本号。
fn driver_info(
    vendor: Option<&str>,
    controller: Option<&VideoController>,
) -> (Option<String>, Option<String>) {
    let Some(c) = controller else {
        return (None, None);
    };
    let raw = parse::clean_opt(c.driver_version.clone());
    let version = match (vendor, raw) {
        (Some("NVIDIA"), Some(raw)) => Some(
            parse::nvidia_driver_version(&raw)
                .map(|nv| format!("{nv}({raw})"))
                .unwrap_or(raw),
        ),
        (_, raw) => raw,
    };
    let date = c.driver_date.as_deref().and_then(parse::cim_date);
    (version, date)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pci_matching_uses_vendor_and_device_not_display_name() {
        let controllers = vec![
            VideoController {
                name: Some("Generic GPU".into()),
                pnp_device_id: Some("PCI\\VEN_10DE&DEV_28E0&SUBSYS_00000000".into()),
                driver_version: None,
                driver_date: None,
            },
            VideoController {
                name: Some("Generic GPU".into()),
                pnp_device_id: Some("PCI\\VEN_1002&DEV_164E&SUBSYS_00000000".into()),
                driver_version: None,
                driver_date: None,
            },
        ];
        let matched = matching_pci(&controllers, 0x10de, 0x28e0).collect::<Vec<_>>();
        assert_eq!(matched.len(), 1);
        assert_eq!(
            matched[0].pnp_device_id.as_deref(),
            Some("PCI\\VEN_10DE&DEV_28E0&SUBSYS_00000000")
        );
    }
}
