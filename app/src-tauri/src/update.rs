//! GitHub Releases 一键更新：下载并校验，退出旧进程后替换并重启。

use furnace_protocol::version_newer;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static DOWNLOADING: AtomicBool = AtomicBool::new(false);
const MAX_ASSET: u64 = 100 * 1024 * 1024;

fn digest_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

const LATEST_RELEASE: &str = "https://api.github.com/repos/chensnails/furnace-EE/releases/latest";
const USER_AGENT: &str = "furnace-desktop-updater";

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    published_at: Option<String>,
    body: Option<String>,
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    size: u64,
    browser_download_url: String,
}

#[derive(Serialize, Deserialize)]
struct PendingUpdate {
    version: String,
    sha256: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub published_at: Option<String>,
    pub notes: Option<String>,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
}

fn asset_name(version: &str) -> String {
    let edition = if cfg!(feature = "installed") {
        "installed"
    } else {
        "portable"
    };
    format!("furnace-clinet_{version}_{edition}_x64.exe")
}

fn valid_tag(tag: &str) -> bool {
    let version = tag.trim_start_matches('v');
    !version.is_empty()
        && version.split('.').count() >= 2
        && version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit()))
}

fn checksum_for(text: &str, filename: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let hash = fields.next()?;
        let name = fields.next()?.trim_start_matches('*');
        (name == filename
            && fields.next().is_none()
            && hash.len() == 64
            && hash.bytes().all(|c| c.is_ascii_hexdigit()))
        .then(|| hash.to_ascii_lowercase())
    })
}

fn pending_paths(
    target: &std::path::Path,
) -> Result<(std::path::PathBuf, std::path::PathBuf, std::path::PathBuf), String> {
    let root = std::env::var_os("LOCALAPPDATA").ok_or("无法确定本地更新目录")?;
    let key = digest_hex(target.to_string_lossy().to_lowercase().as_bytes());
    let dir = std::path::PathBuf::from(root)
        .join("FurnaceEE")
        .join("updates")
        .join(key);
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建更新目录：{e}"))?;
    Ok((
        dir.join("pending.exe"),
        dir.join("pending.json"),
        dir.join("helper.exe"),
    ))
}

async fn download_asset(
    client: &reqwest::Client,
    asset: &GitHubAsset,
    limit: u64,
) -> Result<Vec<u8>, String> {
    if asset.size == 0 || asset.size > limit {
        return Err("更新文件大小不符合要求".into());
    }
    let mut response = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("下载更新失败：{e}"))?
        .error_for_status()
        .map_err(|e| format!("下载更新失败：{e}"))?;
    if response.content_length().is_some_and(|n| n > limit) {
        return Err("更新文件过大".into());
    }
    let mut data = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("读取更新失败：{e}"))?
    {
        if data.len() as u64 + chunk.len() as u64 > limit {
            return Err("更新文件过大".into());
        }
        data.extend_from_slice(&chunk);
    }
    if data.len() as u64 != asset.size {
        return Err("更新文件大小与发布信息不符".into());
    }
    Ok(data)
}

async fn official_checksum(
    release: &GitHubRelease,
    version: &str,
    client: &reqwest::Client,
) -> Result<(String, String), String> {
    if !valid_tag(&release.tag_name) || release.tag_name.trim_start_matches('v') != version {
        return Err("发布版本已变化，请重新检查更新".into());
    }
    let filename = asset_name(version);
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == filename)
        .ok_or("发布版本缺少对应的客户端文件")?;
    let sums = release
        .assets
        .iter()
        .find(|asset| asset.name == "SHA256SUMS.txt")
        .ok_or("发布版本缺少 SHA-256 校验文件")?;
    for item in [asset, sums] {
        let expected = format!(
            "https://github.com/chensnails/furnace-EE/releases/download/{}/{}",
            release.tag_name, item.name
        );
        if item.browser_download_url != expected {
            return Err("更新文件地址不属于指定的 GitHub 发布版本".into());
        }
    }
    let checksum = download_asset(client, sums, 1024 * 1024).await?;
    let expected = checksum_for(
        std::str::from_utf8(&checksum).map_err(|_| "校验文件编码无效")?,
        &filename,
    )
    .ok_or("校验文件没有对应客户端的有效 SHA-256")?;
    Ok((filename, expected))
}

#[tauri::command]
pub async fn prepare_update() -> Result<String, String> {
    if cfg!(feature = "installed") && !crate::elevate::is_elevated() {
        return Err("安装版更新需要管理员权限，请重启程序并允许管理员授权".into());
    }
    if DOWNLOADING.swap(true, Ordering::SeqCst) {
        return Err("更新下载正在进行".into());
    }
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            DOWNLOADING.store(false, Ordering::SeqCst);
        }
    }
    let _guard = Guard;
    let release = latest_release().await?;
    if !valid_tag(&release.tag_name) {
        return Err("发布版本格式无效".into());
    }
    let version = release.tag_name.trim_start_matches('v');
    if !version_newer(version, env!("CARGO_PKG_VERSION")) {
        return Err("已是最新版本，无需更新".into());
    }
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| e.to_string())?;
    let (filename, expected) = official_checksum(&release, version, &client).await?;
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == filename)
        .ok_or("发布版本缺少客户端文件")?;
    let data = download_asset(&client, asset, MAX_ASSET).await?;
    if digest_hex(&data) != expected {
        return Err("更新文件 SHA-256 校验失败".into());
    }
    if !data.starts_with(b"MZ") {
        return Err("更新文件不是有效的 Windows 程序".into());
    }
    let target = std::env::current_exe().map_err(|e| e.to_string())?;
    let (pending, marker, _) = pending_paths(&target)?;
    let tmp = pending.with_extension("download");
    std::fs::write(&tmp, &data).map_err(|e| format!("保存更新失败：{e}"))?;
    let _ = std::fs::remove_file(&marker);
    if pending.exists() {
        std::fs::remove_file(&pending).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, &pending).map_err(|e| e.to_string())?;
    let metadata = serde_json::to_vec(&PendingUpdate {
        version: version.into(),
        sha256: expected,
    })
    .map_err(|e| e.to_string())?;
    std::fs::write(&marker, metadata).map_err(|e| e.to_string())?;
    Ok(format!("已下载并校验 {version}"))
}

fn verified_pending(
    target: &std::path::Path,
) -> Result<(std::path::PathBuf, std::path::PathBuf, std::path::PathBuf), String> {
    let (pending, marker, helper) = pending_paths(target)?;
    let metadata: PendingUpdate =
        serde_json::from_slice(&std::fs::read(&marker).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    if !valid_tag(&metadata.version) || !version_newer(&metadata.version, env!("CARGO_PKG_VERSION"))
    {
        return Err("没有适用的新版本".into());
    }
    if std::fs::metadata(&pending)
        .map_err(|e| e.to_string())?
        .len()
        > MAX_ASSET
    {
        return Err("待安装更新过大".into());
    }
    let data = std::fs::read(&pending).map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_ASSET
        || !data.starts_with(b"MZ")
        || digest_hex(&data) != metadata.sha256
    {
        return Err("待安装更新校验失败".into());
    }
    Ok((pending, marker, helper))
}

/// 由用户点击后启动更新助手，再通知托盘和界面退出。
#[tauri::command]
pub fn install_update(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::Foundation::{CloseHandle, LPARAM, WPARAM};
        use windows::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_COMMAND,
        };
        use windows::core::{PCWSTR, w};
        let target = std::env::current_exe().map_err(|e| e.to_string())?;
        let (_, _, helper) = verified_pending(&target)?;
        std::fs::copy(&target, &helper).map_err(|e| format!("无法启动更新助手：{e}"))?;
        let tray = unsafe { FindWindowW(w!("FurnaceAgentTrayWindow"), PCWSTR::null()) }.ok();
        let mut tray_pid = 0;
        if let Some(window) = tray {
            unsafe {
                GetWindowThreadProcessId(window, Some(&mut tray_pid));
            }
        }
        let mut command = std::process::Command::new(helper);
        command
            .arg("--apply-pending-update")
            .arg(target)
            .arg(std::process::id().to_string())
            .arg(tray_pid.to_string());
        command
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("无法启动更新助手：{e}"))?;
        if let Some(window) = tray {
            let _ = unsafe { PostMessageW(Some(window), WM_COMMAND, WPARAM(2), LPARAM(0)) };
        }
        if let Ok(event) =
            unsafe { OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\FurnaceAgentExit")) }
        {
            let _ = unsafe { SetEvent(event) };
            let _ = unsafe { CloseHandle(event) };
        }
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            app.exit(0);
        });
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err("当前平台不支持一键更新".into())
    }
}

fn replace_executable(
    target: &std::path::Path,
    contents: &[u8],
    backup: &std::path::Path,
) -> Result<(), String> {
    replace_with_writer(target, contents, backup, |path, bytes| {
        std::fs::write(path, bytes)
    })
}

fn replace_with_writer(
    target: &std::path::Path,
    contents: &[u8],
    backup: &std::path::Path,
    writer: impl FnOnce(&std::path::Path, &[u8]) -> std::io::Result<()>,
) -> Result<(), String> {
    let mut moved = false;
    for _ in 0..100 {
        if std::fs::rename(target, backup).is_ok() {
            moved = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if !moved {
        return Err("原程序仍被占用或没有写入权限".into());
    }
    if let Err(error) = writer(target, contents) {
        let _ = std::fs::remove_file(target);
        std::fs::rename(backup, target).map_err(|e| {
            format!(
                "更新失败且恢复失败：{error}；{e}。原程序备份：{}",
                backup.display()
            )
        })?;
        return Err(format!("更新失败，已恢复原程序：{error}"));
    }
    Ok(())
}

/// 安装版替换主程序后，同步 Windows 应用列表版本；只更新安装目录与目标一致的记录。
#[cfg(all(windows, feature = "installed"))]
fn update_installed_version(target: &std::path::Path, version: &str) -> Result<(), String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_32KEY, REG_SZ,
        RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    };
    use windows::core::{PCWSTR, w};
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\炉大师"),
            None,
            KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_32KEY,
            &mut key,
        )
    };
    if status != ERROR_SUCCESS {
        return Err("无法打开安装记录".into());
    }
    let result = (|| {
        let mut size = 0u32;
        let status = unsafe {
            RegGetValueW(
                key,
                PCWSTR::null(),
                w!("InstallLocation"),
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut size),
            )
        };
        if status != ERROR_SUCCESS || size > 65536 || !size.is_multiple_of(2) {
            return Err("无法读取安装目录".into());
        }
        let mut value = vec![0u16; size as usize / 2];
        let status = unsafe {
            RegGetValueW(
                key,
                PCWSTR::null(),
                w!("InstallLocation"),
                RRF_RT_REG_SZ,
                None,
                Some(value.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if status != ERROR_SUCCESS {
            return Err("无法读取安装目录".into());
        }
        let location = String::from_utf16_lossy(&value)
            .trim_end_matches('\0')
            .trim_matches('"')
            .trim_end_matches('\\')
            .to_lowercase();
        let parent = target
            .parent()
            .ok_or("无法确定程序目录")?
            .to_string_lossy()
            .trim_end_matches('\\')
            .to_lowercase();
        if location != parent {
            return Err("安装记录与当前程序目录不一致".into());
        }
        let bytes: Vec<u8> = version
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        let status =
            unsafe { RegSetValueExW(key, w!("DisplayVersion"), None, REG_SZ, Some(&bytes)) };
        if status != ERROR_SUCCESS {
            return Err("无法更新安装记录中的版本".into());
        }
        Ok(())
    })();
    let _ = unsafe { RegCloseKey(key) };
    result
}

/// 更新辅助进程在旧进程退出后替换原文件；失败则恢复原文件并启动原版本。
pub fn handle_update_helper() -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--apply-pending-update")) {
        return false;
    }
    let Some(target) = args.next().map(std::path::PathBuf::from) else {
        return true;
    };
    let Some(parent_pid) = args
        .next()
        .and_then(|arg| arg.to_string_lossy().parse::<u32>().ok())
    else {
        return true;
    };
    let Some(tray_pid) = args
        .next()
        .and_then(|arg| arg.to_string_lossy().parse::<u32>().ok())
    else {
        return true;
    };
    let minimized = args.any(|arg| arg == "--minimized");
    let result = (|| -> Result<(), String> {
        let (pending, marker, helper) = verified_pending(&target)?;
        if std::env::current_exe().map_err(|e| e.to_string())? != helper {
            return Err("更新助手路径无效".into());
        }
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
            use windows::Win32::System::Threading::{
                OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
            };
            for pid in [parent_pid, tray_pid] {
                if pid != 0
                    && let Ok(handle) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }
                {
                    let result = unsafe { WaitForSingleObject(handle, 30_000) };
                    let _ = unsafe { CloseHandle(handle) };
                    if result != WAIT_OBJECT_0 {
                        return Err("等待原程序或托盘退出超时".into());
                    }
                }
            }
        }
        #[cfg(not(windows))]
        let _ = (parent_pid, tray_pid);
        // 缓存位于用户目录；提权助手必须重新从 GitHub 获取校验值，不能信任本地标记。
        let metadata: PendingUpdate =
            serde_json::from_slice(&std::fs::read(&marker).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        let data = std::fs::read(&pending).map_err(|e| e.to_string())?;
        if data.len() as u64 > MAX_ASSET || !data.starts_with(b"MZ") {
            return Err("待安装更新无效".into());
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let expected = runtime.block_on(async {
            let release = latest_release().await?;
            let client = reqwest::Client::builder()
                .user_agent(USER_AGENT)
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .build()
                .map_err(|e| e.to_string())?;
            official_checksum(&release, &metadata.version, &client)
                .await
                .map(|(_, hash)| hash)
        })?;
        if digest_hex(&data) != expected {
            return Err("待安装更新的 GitHub SHA-256 校验失败".into());
        }
        let mut backup = target.as_os_str().to_os_string();
        backup.push(format!(".furnace-backup-{}", uuid::Uuid::new_v4()));
        let backup = std::path::PathBuf::from(backup);
        replace_executable(&target, &data, &backup)?;
        let mut restart = std::process::Command::new(&target);
        if minimized {
            restart.arg("--minimized");
        }
        if let Err(error) = restart.spawn() {
            let _ = std::fs::remove_file(&target);
            std::fs::rename(&backup, &target).map_err(|e| {
                format!(
                    "重启失败且恢复失败：{error}；{e}。原程序备份：{}",
                    backup.display()
                )
            })?;
            return Err(format!("重启失败，已恢复原程序：{error}"));
        }
        #[cfg(all(windows, feature = "installed"))]
        if let Err(error) = update_installed_version(&target, &metadata.version) {
            crate::elevate::log(&format!("安装记录更新失败：{error}"));
        }
        let _ = std::fs::remove_file(marker);
        let _ = std::fs::remove_file(pending);
        let _ = std::fs::remove_file(backup);
        Ok(())
    })();
    if let Err(error) = result {
        crate::elevate::log(&format!("自动更新失败：{error}"));
        #[cfg(windows)]
        {
            use windows::Win32::UI::WindowsAndMessaging::{
                MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW,
            };
            use windows::core::HSTRING;
            let _ = unsafe {
                MessageBoxW(
                    None,
                    &HSTRING::from(format!("更新失败：{error}")),
                    &HSTRING::from("炉大师更新"),
                    MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
                )
            };
        }
        let mut restart = std::process::Command::new(target);
        restart.arg("--skip-pending-update");
        if minimized {
            restart.arg("--minimized");
        }
        let _ = restart.spawn();
    }
    true
}

async fn latest_release() -> Result<GitHubRelease, String> {
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("创建更新客户端失败：{e}"))?;
    let response = client
        .get(LATEST_RELEASE)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("查询 GitHub 更新失败：{e}"))?
        .error_for_status()
        .map_err(|e| format!("查询 GitHub 更新失败：{e}"))?;
    response
        .json::<GitHubRelease>()
        .await
        .map_err(|e| format!("解析 GitHub 发布信息失败：{e}"))
}

/// 查询是否有新版本；不下载任何文件。
#[tauri::command]
pub async fn check_update() -> Result<UpdateInfo, String> {
    let release = latest_release().await?;
    let current = env!("CARGO_PKG_VERSION").to_string();
    let latest = release.tag_name.trim_start_matches(['v', 'V']).to_string();
    let filename = asset_name(&latest);
    let asset = release.assets.iter().find(|asset| asset.name == filename);
    Ok(UpdateInfo {
        current_version: current.clone(),
        latest_version: latest.clone(),
        update_available: version_newer(&latest, &current),
        published_at: release.published_at,
        notes: release.body,
        asset_name: asset.map(|item| item.name.clone()),
        asset_size: asset.map(|item| item.size),
    })
}

/// 在浏览器里打开发布页，由用户自行下载并覆盖。
/// 地址固定为本项目仓库，前端传不进任意网址。
#[tauri::command]
pub fn open_release_page() -> Result<(), String> {
    let url = format!("{}/releases/latest", env!("CARGO_PKG_REPOSITORY"));
    std::process::Command::new("explorer")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_tags_and_checksum_are_strict() {
        assert!(valid_tag("v0.1.21"));
        for tag in ["../bad", "v1.2/evil", "v1..2", "latest", "1"] {
            assert!(!valid_tag(tag));
        }
        let hash = "a".repeat(64);
        let file = "furnace-clinet_0.1.21_x64.exe";
        assert_eq!(checksum_for(&format!("{hash}  {file}\n"), file), Some(hash));
        assert!(checksum_for("not-a-hash  furnace-clinet_0.1.21_x64.exe", file).is_none());
        assert!(checksum_for(&format!("{}  other.exe", "b".repeat(64)), file).is_none());
    }

    #[test]
    fn updates_use_the_matching_edition_asset() {
        let expected = if cfg!(feature = "installed") {
            "furnace-clinet_1.2.3_installed_x64.exe"
        } else {
            "furnace-clinet_1.2.3_portable_x64.exe"
        };
        assert_eq!(asset_name("1.2.3"), expected);
    }

    #[test]
    fn replacement_restores_original_when_copy_fails() {
        let dir =
            std::env::temp_dir().join(format!("furnace-update-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let original = dir.join("program.exe");
        let backup = dir.join("backup.exe");
        std::fs::write(&original, b"old").unwrap();
        assert!(
            replace_with_writer(&original, b"new", &backup, |_, _| Err(
                std::io::Error::other("test failure")
            ))
            .is_err()
        );
        assert_eq!(std::fs::read(&original).unwrap(), b"old");
        replace_executable(&original, b"new", &backup).unwrap();
        assert_eq!(std::fs::read(&original).unwrap(), b"new");
        assert_eq!(std::fs::read(&backup).unwrap(), b"old");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
