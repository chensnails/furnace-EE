//! 定期读取服务端策略，校验 GitHub 发布附件后更新服务程序。
use crate::Config;
use serde::Deserialize;
use sha2::{Digest, Sha256};
#[cfg(windows)]
use std::time::Duration;

const REPO: &str = "https://github.com/chensnails/furnace-EE/releases/download";
#[cfg(not(windows))]
const API: &str = "https://api.github.com/repos/chensnails/furnace-EE/releases/latest";
#[cfg(windows)]
const LATEST_RELEASE: &str = "https://github.com/chensnails/furnace-EE/releases/latest";
const MAX_BINARY: usize = 100 * 1024 * 1024;

#[derive(Deserialize)]
struct Policy {
    auto_update: bool,
    #[serde(default)]
    github_proxy: Option<String>,
    #[serde(default)]
    latest_version: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
}
#[cfg(not(windows))]
#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

#[cfg(windows)]
fn release_tag(url: &reqwest::Url) -> Option<String> {
    if url.scheme() != "https"
        || url.host_str()? != "github.com"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let version = url
        .path()
        .strip_prefix("/chensnails/furnace-EE/releases/tag/v")?;
    if version.split('.').count() != 3
        || version
            .split('.')
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    Some(format!("v{version}"))
}

#[cfg(windows)]
async fn latest_tag(client: &reqwest::Client) -> Result<String, String> {
    let response = client
        .head(LATEST_RELEASE)
        .header(reqwest::header::USER_AGENT, "furnace-probe-updater")
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?
        .error_for_status()
        .map_err(|e| e.without_url().to_string())?;
    release_tag(response.url()).ok_or_else(|| "GitHub 发布地址无效".into())
}

#[cfg(not(windows))]
async fn latest_tag(client: &reqwest::Client) -> Result<String, String> {
    let release: Release = serde_json::from_slice(&download(client, API, 512 * 1024).await?)
        .map_err(|e| e.to_string())?;
    Ok(release.tag_name)
}

fn target() -> Option<&'static str> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc.exe")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("aarch64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("x86_64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else {
        None
    }
}

async fn download(client: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let mut response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, "furnace-probe-updater")
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?
        .error_for_status()
        .map_err(|e| e.without_url().to_string())?;
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err("更新文件过大".into());
    }
    let mut result = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| e.without_url().to_string())?
    {
        if result.len().saturating_add(chunk.len()) > limit {
            return Err("更新文件过大".into());
        }
        result.extend_from_slice(&chunk);
    }
    Ok(result)
}

fn checksum(text: &str, filename: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let hash = fields.next()?;
        let name = fields.next()?;
        (name == filename
            && fields.next().is_none()
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hash.to_ascii_lowercase())
    })
}

pub async fn check(client: &reqwest::Client, settings: &Config, id: &str) -> Result<bool, String> {
    let url = format!(
        "{}/api/probe/policy",
        settings.server_url.trim_end_matches('/')
    );
    let policy: Policy = client
        .post(url)
        .bearer_auth(&settings.token)
        .json(&serde_json::json!({"client_id":id}))
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?
        .error_for_status()
        .map_err(|e| e.without_url().to_string())?
        .json()
        .await
        .map_err(|e| e.without_url().to_string())?;
    if !policy.auto_update {
        return Ok(false);
    }
    let target = target().ok_or("不支持的更新平台")?;
    let tag = if let Some(version) = policy.latest_version.as_deref() {
        format!("v{version}")
    } else {
        latest_tag(client).await?
    };
    let version = tag.strip_prefix('v').ok_or("版本号格式无效")?;
    if version.split('.').count() != 3
        || version
            .split('.')
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err("版本号格式无效".into());
    }
    if !furnace_protocol::version_newer(version, env!("CARGO_PKG_VERSION")) {
        return Ok(false);
    }
    let name = format!("furnace-agnet_{version}_{target}");
    let base = format!("{REPO}/{tag}");
    let (expected, download_url) = if let Some(proxy) = policy.github_proxy.as_deref() {
        let proxy = reqwest::Url::parse(proxy).map_err(|_| "加速站地址无效")?;
        if proxy.scheme() != "https"
            || !proxy.username().is_empty()
            || proxy.password().is_some()
            || proxy.query().is_some()
            || proxy.fragment().is_some()
            || proxy.path() != "/"
        {
            return Err("加速站地址无效".into());
        }
        let expected = policy
            .sha256
            .as_deref()
            .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("服务端缺少校验值")?
            .to_ascii_lowercase();
        (
            expected,
            format!("{}/{base}/{name}", proxy.origin().ascii_serialization()),
        )
    } else {
        let sums = download(client, &format!("{base}/SHA256SUMS.txt"), 256 * 1024).await?;
        let expected = checksum(
            std::str::from_utf8(&sums).map_err(|_| "校验文件格式无效")?,
            &name,
        )
        .ok_or("缺少agnet校验值")?;
        (expected, format!("{base}/{name}"))
    };
    let bytes = download(client, &download_url, MAX_BINARY).await?;
    let actual: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if actual != expected || bytes.len() < 4096 {
        return Err("agnet文件校验失败".into());
    }
    let dir = crate::config_dir()?;
    let stage = dir.join(if cfg!(windows) {
        "furnace-agnet.pending.exe"
    } else {
        "furnace-probe.pending"
    });
    std::fs::write(&stage, bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stage, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
        let binary = dir.join("furnace-probe");
        let backup = dir.join("furnace-probe.previous");
        std::fs::copy(&binary, &backup).map_err(|e| format!("备份失败：{e}"))?;
        std::fs::rename(&stage, &binary).map_err(|e| format!("替换失败：{e}"))?;
        crate::log(&format!("agnet已更新至 {version}，服务将重新启动"));
        Ok(true)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let helper = dir.join("furnace-agnet.updater.exe");
        std::fs::copy(std::env::current_exe().map_err(|e| e.to_string())?, &helper)
            .map_err(|e| e.to_string())?;
        std::process::Command::new(helper)
            .arg("--update-helper")
            .creation_flags(0x0800_0000 | 0x0000_0008)
            .spawn()
            .map_err(|e| e.to_string())?;
        crate::log(&format!("正在更新agnet至 {version}"));
        Ok(false)
    }
}

#[cfg(windows)]
pub fn windows_helper() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let dir = crate::config_dir()?;
    let binary = dir.join("furnace-agnet.exe");
    let stage = dir.join("furnace-agnet.pending.exe");
    let backup = dir.join("furnace-agnet.previous.exe");
    let sc = |action| {
        std::process::Command::new("sc.exe")
            .args([action, "FurnaceEEAgnet"])
            .creation_flags(0x0800_0000)
            .status()
    };
    let _ = sc("stop");
    let _ = std::fs::remove_file(&backup);
    let mut renamed = false;
    for _ in 0..60 {
        if std::fs::rename(&binary, &backup).is_ok() {
            renamed = true;
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    if !renamed {
        let _ = sc("start");
        return Err("无法停止旧agnet并备份程序".into());
    }
    if let Err(error) = std::fs::rename(&stage, &binary) {
        let _ = std::fs::rename(&backup, &binary);
        let _ = sc("start");
        return Err(format!("更新替换失败：{error}"));
    }
    if !sc("start").is_ok_and(|status| status.success()) {
        let _ = std::fs::remove_file(&binary);
        let _ = std::fs::rename(&backup, &binary);
        let _ = sc("start");
        return Err("更新后服务启动失败，已尝试恢复旧版本".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::checksum;
    #[test]
    fn checksum_must_match_exact_asset_and_valid_digest() {
        let hash = "a".repeat(64);
        let sums = format!("{hash}  furnace-agnet_1.2.3_x86_64-pc-windows-msvc.exe\n");
        assert_eq!(
            checksum(&sums, "furnace-agnet_1.2.3_x86_64-pc-windows-msvc.exe"),
            Some(hash)
        );
        assert_eq!(
            checksum(&sums, "furnace-agnet_1.2.4_x86_64-pc-windows-msvc.exe"),
            None
        );
        assert_eq!(checksum("bad  probe", "probe"), None);
    }

    #[cfg(windows)]
    #[test]
    fn release_redirect_accepts_only_the_expected_repository() {
        let valid =
            reqwest::Url::parse("https://github.com/chensnails/furnace-EE/releases/tag/v1.2.3")
                .unwrap();
        assert_eq!(super::release_tag(&valid).as_deref(), Some("v1.2.3"));
        for value in [
            "https://example.com/chensnails/furnace-EE/releases/tag/v1.2.3",
            "https://github.com/other/repo/releases/tag/v1.2.3",
            "https://github.com/chensnails/furnace-EE/releases/tag/v1.2.3-rc1",
        ] {
            assert_eq!(
                super::release_tag(&reqwest::Url::parse(value).unwrap()),
                None
            );
        }
    }
}
