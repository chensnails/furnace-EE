//! 已安装程序与 Windows 更新。程序只读 Uninstall 注册表,不调用 Win32_Product。

use super::{SectionResult, util};
use crate::{InstalledProgram, WindowsHotfix, parse};
use serde::Deserialize;
use std::collections::HashSet;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
};

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

pub fn collect_installed_programs() -> SectionResult<Vec<InstalledProgram>> {
    let mut programs = Vec::new();
    let mut seen = HashSet::new();
    read_registry(
        HKEY_LOCAL_MACHINE,
        Some(KEY_WOW64_64KEY),
        &mut programs,
        &mut seen,
    );
    read_registry(
        HKEY_LOCAL_MACHINE,
        Some(KEY_WOW64_32KEY),
        &mut programs,
        &mut seen,
    );
    read_registry(HKEY_CURRENT_USER, None, &mut programs, &mut seen);
    if programs.is_empty() {
        return Err("注册表里没有读到已安装程序".into());
    }
    // Keep the newest installations at the top. Missing dates are placed last;
    // ISO formatted dates (`YYYY-MM-DD`) sort correctly as strings.
    programs.sort_by(|a, b| {
        b.installed_on.cmp(&a.installed_on).then_with(|| {
            a.name
                .as_deref()
                .unwrap_or_default()
                .to_ascii_lowercase()
                .cmp(&b.name.as_deref().unwrap_or_default().to_ascii_lowercase())
        })
    });
    Ok(programs)
}

fn read_registry(
    root: HKEY,
    view: Option<windows::Win32::System::Registry::REG_SAM_FLAGS>,
    programs: &mut Vec<InstalledProgram>,
    seen: &mut HashSet<(String, String, String)>,
) {
    for key in util::reg_subkeys(root, UNINSTALL, view) {
        let path = format!(r"{UNINSTALL}\{key}");
        if util::reg_dword_at(root, &path, "SystemComponent") == Some(1) {
            continue;
        }
        let program = InstalledProgram {
            name: util::reg_string_at(root, &path, "DisplayName")
                .and_then(|value| parse::clean_opt(Some(value))),
            version: util::reg_string_at(root, &path, "DisplayVersion")
                .and_then(|value| parse::clean_opt(Some(value))),
            publisher: util::reg_string_at(root, &path, "Publisher")
                .and_then(|value| parse::clean_opt(Some(value))),
            installed_on: util::reg_string_at(root, &path, "InstallDate")
                .and_then(|date| compact_date(&date)),
        };
        let Some(name) = program.name.clone() else {
            continue;
        };
        let identity = (
            name.to_ascii_lowercase(),
            program
                .version
                .clone()
                .unwrap_or_default()
                .to_ascii_lowercase(),
            program
                .publisher
                .clone()
                .unwrap_or_default()
                .to_ascii_lowercase(),
        );
        if seen.insert(identity) {
            programs.push(program);
        }
    }
}

fn compact_date(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.len() != 8 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year = value.get(..4)?.parse::<u32>().ok()?;
    let month = value.get(4..6)?.parse::<u32>().ok()?;
    let day = value.get(6..8)?.parse::<u32>().ok()?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (year > 0 && day > 0 && day <= days).then(|| format!("{year:04}-{month:02}-{day:02}"))
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct HotfixRow {
    #[serde(default)]
    hot_fix_id: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    installed_on: Option<String>,
    #[serde(default)]
    install_date: Option<String>,
}

/// WMI 查询按兼容性从高到低尝试。部分 Windows 版本的
/// `Win32_QuickFixEngineering` 没有 InstallDate/InstalledOn 属性,
/// SELECT 里只要带一个不存在的字段整段查询就会失败。
const HOTFIX_QUERIES: [&str; 5] = [
    "SELECT HotFixID, Description, InstalledOn, InstallDate FROM Win32_QuickFixEngineering",
    "SELECT HotFixID, Description, InstalledOn FROM Win32_QuickFixEngineering",
    "SELECT HotFixID, Description FROM Win32_QuickFixEngineering",
    "SELECT HotFixID FROM Win32_QuickFixEngineering",
    "SELECT * FROM Win32_QuickFixEngineering",
];

pub fn collect_hotfixes() -> SectionResult<Vec<WindowsHotfix>> {
    let mut last_error = String::from("无可用 WMI 查询");
    let mut rows: Vec<HotfixRow> = Vec::new();
    // 连接失败也继续走注册表兜底,不能直接返回错误。
    if let Ok(con) = util::wmi(r"ROOT\CIMV2") {
        match util::query_first_ok::<HotfixRow>(&con, &HOTFIX_QUERIES) {
            Ok(found) => rows = found,
            Err(e) => last_error = e,
        }
    }
    let mut hotfixes = if rows.is_empty() {
        registry_hotfixes()
    } else {
        rows.into_iter()
            .filter_map(|row| {
                let id = row.hot_fix_id.as_deref().and_then(parse::clean)?;
                // InstallDate 是标准 CIM DATETIME,比区域化的 InstalledOn 可靠;两者都不认识才留空
                let installed_on = row
                    .install_date
                    .as_deref()
                    .and_then(parse::cim_date)
                    .or_else(|| {
                        row.installed_on
                            .as_deref()
                            .and_then(parse::hotfix_installed_on)
                    });
                Some(WindowsHotfix {
                    id: Some(id),
                    description: parse::clean_opt(row.description),
                    installed_on,
                })
            })
            .collect::<Vec<_>>()
    };
    // WMI 查到了行但一条都解析不出来(全是空 ID),也要走注册表兜底,
    // 否则界面会显示"没有更新记录"而实际是解析失败。
    if hotfixes.is_empty() {
        hotfixes = registry_hotfixes();
    }
    if hotfixes.is_empty() {
        return Err(last_error);
    }
    // 先按编号聚拢再去重:同一条补丁在 WMI 里可能重复出现,日期不同。
    hotfixes.sort_by(|a, b| {
        a.id.cmp(&b.id)
            .then_with(|| b.installed_on.cmp(&a.installed_on))
    });
    hotfixes.dedup_by(|a, b| a.id == b.id);
    hotfixes.sort_by(|a, b| {
        b.installed_on
            .cmp(&a.installed_on)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(hotfixes)
}

/// 注册表兜底:`HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Hotfix\KBxxxx`
/// 的 Installed 有两种形态,DWORD 是 Unix 秒,REG_BINARY 是 FILETIME。
fn registry_hotfixes() -> Vec<WindowsHotfix> {
    const ROOT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Hotfix";
    let mut result = Vec::new();
    for name in util::reg_subkeys(HKEY_LOCAL_MACHINE, ROOT, None) {
        let Some(id) = parse::clean_opt(Some(name)) else {
            continue;
        };
        if !id.to_ascii_uppercase().starts_with("KB") {
            continue;
        }
        let path = format!(r"{ROOT}\{id}");
        let installed_on = util::reg_dword_at(HKEY_LOCAL_MACHINE, &path, "Installed")
            .map(|secs| parse::unix_to_date(secs.into()))
            .or_else(|| {
                let bytes = util::reg_binary(&path, "Installed")?;
                let filetime = u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?);
                parse::hotfix_installed_on(&format!("{filetime:016X}"))
            });
        result.push(WindowsHotfix {
            id: Some(id),
            description: None,
            installed_on,
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 安装日期格式正确才转换() {
        assert_eq!(compact_date("20260229"), None);
        assert_eq!(compact_date("20240229"), Some("2024-02-29".into()));
        assert_eq!(compact_date("2026-11-30"), None);
        assert_eq!(compact_date(""), None);
    }
}
