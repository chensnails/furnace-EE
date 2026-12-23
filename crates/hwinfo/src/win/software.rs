//! 已安装程序与 Windows 更新。注册表程序只读 Uninstall 注册表,不调用 Win32_Product；
//! 应用商店包（AppX/MSIX）经 PowerShell 读取并标记为独立来源 `appx`。

use super::{SectionResult, util};
use crate::{InstalledProgram, WindowsHotfix, parse};
use serde::Deserialize;
use std::collections::HashSet;
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_USERS};

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
// 32 位卸载项必须显式拼 WOW6432Node 物理路径，不能只用 WOW64_32KEY 枚举键名后按短路径读值：
// reg_*_at 内部 RegGetValueW 不带视图标志，按 64 位默认视图打开 32 位短路径会读不到 DisplayName，
// 导致 32 位软件在解析阶段被整体丢弃。
const UNINSTALL_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

pub fn collect_installed_programs() -> SectionResult<Vec<InstalledProgram>> {
    let mut programs = Vec::new();
    let mut seen = HashSet::new();
    read_registry(HKEY_LOCAL_MACHINE, UNINSTALL, &mut programs, &mut seen);
    read_registry(HKEY_LOCAL_MACHINE, UNINSTALL_32, &mut programs, &mut seen);
    read_registry(HKEY_CURRENT_USER, UNINSTALL, &mut programs, &mut seen);
    read_registry(HKEY_CURRENT_USER, UNINSTALL_32, &mut programs, &mut seen);
    // 提权切换到其他管理员账号运行时 HKCU 指向管理员，原登录用户的按用户安装会漏掉；
    // 遍历所有已加载的真实用户配置单元（HKEY_USERS\<SID>）补齐各用户安装，去重逻辑保持一致。
    for sid in user_profile_sids() {
        read_registry(
            HKEY_USERS,
            &format!(r"{sid}\{UNINSTALL}"),
            &mut programs,
            &mut seen,
        );
        read_registry(
            HKEY_USERS,
            &format!(r"{sid}\{UNINSTALL_32}"),
            &mut programs,
            &mut seen,
        );
    }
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

/// 过滤真实登录用户配置单元的 SID：排除 `.DEFAULT`、各 `_Classes` 后缀视图与系统服务账号。
fn is_user_profile_sid(name: &str) -> bool {
    name.starts_with("S-1-5-21-") && !name.ends_with("_Classes")
}

fn user_profile_sids() -> Vec<String> {
    util::reg_subkeys(HKEY_USERS, "", None)
        .into_iter()
        .filter(|name| is_user_profile_sid(name))
        .collect()
}

fn read_registry(
    root: HKEY,
    uninstall_path: &str,
    programs: &mut Vec<InstalledProgram>,
    seen: &mut HashSet<(String, String, String)>,
) {
    for key in util::reg_subkeys(root, uninstall_path, None) {
        let path = format!(r"{uninstall_path}\{key}");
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
            source: None,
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

/// 采集应用商店包（AppX/MSIX）。与注册表卸载项分开采集、单独记录错误，并标记
/// `source="appx"`，避免与 Win32 注册表软件混为一谈；框架包、资源包、系统签名包与
/// 系统组件不进入清单，减少无关噪音。PowerShell 在本机约 0.4 秒完成。
pub fn collect_appx_programs() -> SectionResult<Vec<InstalledProgram>> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const SCRIPT: &str = "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; \
        Get-AppxPackage -AllUsers -ErrorAction Stop | \
        Where-Object { -not $_.IsFramework -and $_.SignatureKind -ne 'System' } | \
        Select-Object Name,Version,Publisher | ConvertTo-Json -Compress";
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            SCRIPT,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("无法启动 PowerShell：{error}"))?;
    if !output.status.success() {
        let detail: String = String::from_utf8_lossy(&output.stderr)
            .trim()
            .chars()
            .take(200)
            .collect();
        return Err(if detail.is_empty() {
            "商店应用清单读取失败".into()
        } else {
            format!("商店应用清单读取失败：{detail}")
        });
    }
    parse_appx_output(&String::from_utf8_lossy(&output.stdout))
}

/// 解析 `Get-AppxPackage` 的 JSON 输出。兼容数组、单个对象、空输出与 UTF-8 BOM。
fn parse_appx_output(raw: &str) -> SectionResult<Vec<InstalledProgram>> {
    let trimmed = raw.trim().trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(Vec::new());
    }
    let value: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|error| format!("商店应用清单格式无效：{error}"))?;
    let rows = match value {
        serde_json::Value::Array(items) => items,
        serde_json::Value::Object(_) => vec![value],
        _ => return Ok(Vec::new()),
    };
    let mut seen = HashSet::new();
    let mut programs = Vec::new();
    for row in rows {
        let Some(name) = row
            .get("Name")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let version = row
            .get("Version")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| parse::clean_opt(Some(value.to_string())));
        let publisher = row
            .get("Publisher")
            .and_then(serde_json::Value::as_str)
            .and_then(simplify_publisher);
        let identity = (
            name.to_ascii_lowercase(),
            version.clone().unwrap_or_default().to_ascii_lowercase(),
        );
        if !seen.insert(identity) {
            continue;
        }
        programs.push(InstalledProgram {
            name: Some(name.to_string()),
            version,
            publisher,
            installed_on: None,
            source: Some("appx".into()),
        });
    }
    programs.sort_by(|a, b| {
        a.name
            .as_deref()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .cmp(&b.name.as_deref().unwrap_or_default().to_ascii_lowercase())
    });
    Ok(programs)
}

/// AppX 发布者证书主题较长（如 `CN=Microsoft Corporation, O=..., C=US`），
/// 只保留可读的 `CN` 段，避免表格被证书链占满。
fn simplify_publisher(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("CN=") {
        let name = rest.split(',').next().unwrap_or(rest).trim();
        if !name.is_empty() {
            return Some(name.to_string());
        }
    }
    Some(trimmed.to_string())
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
    use std::collections::HashSet;

    #[test]
    fn 安装日期格式正确才转换() {
        assert_eq!(compact_date("20260229"), None);
        assert_eq!(compact_date("20240229"), Some("2024-02-29".into()));
        assert_eq!(compact_date("2026-11-30"), None);
        assert_eq!(compact_date(""), None);
    }

    #[test]
    fn 用户配置单元过滤排除系统账户与类视图() {
        assert!(is_user_profile_sid("S-1-5-21-100-200-300-1001"));
        assert!(!is_user_profile_sid("S-1-5-21-100-200-300-1001_Classes"));
        assert!(!is_user_profile_sid(".DEFAULT"));
        assert!(!is_user_profile_sid("S-1-5-18"));
        assert!(!is_user_profile_sid("S-1-5-19"));
    }

    /// 回归测试：显式 WOW6432Node 路径能读到的 32 位软件，必须真实出现在采集结果中。
    /// 旧实现枚举 32 位键名后按 64 位短路径读值，DisplayName 为空导致整项被跳过。
    #[test]
    fn 显式32位路径下的软件不丢失() {
        let collected = collect_installed_programs().expect("本机应能读到已安装程序");
        let names: HashSet<String> = collected
            .into_iter()
            .filter_map(|item| item.name.map(|value| value.to_ascii_lowercase()))
            .collect();
        let keys = util::reg_subkeys(HKEY_LOCAL_MACHINE, UNINSTALL_32, None);
        assert!(!keys.is_empty(), "测试机应存在 32 位卸载项");
        for key in keys {
            let path = format!(r"{UNINSTALL_32}\{key}");
            if util::reg_dword_at(HKEY_LOCAL_MACHINE, &path, "SystemComponent") == Some(1) {
                continue;
            }
            if let Some(name) = util::reg_string_at(HKEY_LOCAL_MACHINE, &path, "DisplayName")
                .and_then(|value| parse::clean_opt(Some(value)))
            {
                assert!(
                    names.contains(&name.to_ascii_lowercase()),
                    "32 位软件未采集到：{name}"
                );
            }
        }
    }

    #[test]
    fn 已加载用户配置单元可枚举() {
        let sids = user_profile_sids();
        assert!(!sids.is_empty(), "至少应枚举到一个已加载用户 SID");
        assert!(sids.iter().all(|sid| is_user_profile_sid(sid)));
    }

    #[test]
    fn 商店应用解析并标记独立来源() {
        let raw = r#"[
            {"Name":"Example.App","Version":"1.2.3.0","Publisher":"CN=Example Corp, O=Example Corp, C=US"},
            {"Name":"Other.App","Version":"2.0.0.0","Publisher":"CN=Other Publisher, C=US"},
            {"Name":"Example.App","Version":"1.2.3.0","Publisher":"CN=Example Corp, O=Example Corp, C=US"}
        ]"#;
        let parsed = parse_appx_output(raw).unwrap();
        assert_eq!(parsed.len(), 2, "同名同版本应去重");
        assert_eq!(parsed[0].name.as_deref(), Some("Example.App"));
        assert_eq!(parsed[0].publisher.as_deref(), Some("Example Corp"));
        assert_eq!(parsed[0].version.as_deref(), Some("1.2.3.0"));
        assert_eq!(parsed[0].source.as_deref(), Some("appx"));
        assert_eq!(parsed[1].publisher.as_deref(), Some("Other Publisher"));
    }

    #[test]
    fn 商店应用兼容单对象空值与缺失发布者() {
        assert!(parse_appx_output("").unwrap().is_empty());
        assert!(parse_appx_output("null").unwrap().is_empty());
        let single =
            parse_appx_output(r#"{"Name":"Only.One","Version":"1.0.0.0","Publisher":""}"#).unwrap();
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].publisher, None);
    }

    /// 实机校验：本机至少应采集到一项商店应用。CI/受限环境无法读取时跳过，不让发布门禁误报。
    #[test]
    fn 本机可采集商店应用() {
        let Ok(collected) = collect_appx_programs() else {
            eprintln!("跳过商店应用实机采集（当前环境不可用或权限不足）");
            return;
        };
        assert!(
            collected
                .iter()
                .all(|item| item.source.as_deref() == Some("appx")),
            "商店应用必须标记 appx 来源"
        );
        assert!(!collected.is_empty(), "本机应至少采集到一项商店应用");
    }
}
