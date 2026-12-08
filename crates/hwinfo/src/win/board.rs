//! 主板与 BIOS:`Win32_BaseBoard`、`Win32_BIOS`。不查序列号。

use super::{SectionResult, util};
use crate::{Motherboard, parse};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BaseBoard {
    manufacturer: Option<String>,
    product: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Bios {
    manufacturer: Option<String>,
    #[serde(rename = "SMBIOSBIOSVersion")]
    smbios_bios_version: Option<String>,
    release_date: Option<String>,
}

pub fn collect() -> SectionResult<Motherboard> {
    let con = util::wmi("ROOT\\CIMV2")?;
    // 主板和 BIOS 分开查:其中一个属性缺失不该把另一个也拖成"读取失败"。
    let board: Vec<BaseBoard> =
        util::query(&con, "SELECT Manufacturer, Product FROM Win32_BaseBoard").unwrap_or_default();
    let bios: Vec<Bios> = util::query(
        &con,
        "SELECT Manufacturer, SMBIOSBIOSVersion, ReleaseDate FROM Win32_BIOS",
    )
    .unwrap_or_default();
    if board.is_empty() && bios.is_empty() {
        return Err("WMI 没有返回主板和 BIOS 信息".into());
    }
    let board = board.into_iter().next();
    let bios = bios.into_iter().next();
    Ok(Motherboard {
        manufacturer: board
            .as_ref()
            .and_then(|b| b.manufacturer.as_deref().and_then(parse::manufacturer)),
        product: board
            .as_ref()
            .and_then(|b| parse::clean_opt(b.product.clone())),
        bios_vendor: bios
            .as_ref()
            .and_then(|b| parse::clean_opt(b.manufacturer.clone())),
        bios_version: bios
            .as_ref()
            .and_then(|b| parse::clean_opt(b.smbios_bios_version.clone())),
        bios_date: bios
            .as_ref()
            .and_then(|b| b.release_date.as_deref())
            .and_then(parse::cim_date),
    })
}
