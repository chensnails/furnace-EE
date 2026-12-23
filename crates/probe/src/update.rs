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
    #[serde(default)]
    local_version: Option<String>,
    #[serde(default)]
    local_sha256: Option<String>,
}
#[derive(Deserialize)]
pub struct Task {
    pub id: i64,
    pub kind: String,
    #[serde(default)]
    pub detail: String,
}

pub async fn tasks(
    client: &reqwest::Client,
    settings: &Config,
    id: &str,
) -> Result<Vec<Task>, String> {
    client
        .post(format!(
            "{}/api/probe/tasks",
            settings.server_url.trim_end_matches('/')
        ))
        .bearer_auth(&settings.token)
        .json(&serde_json::json!({"client_id":id}))
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?
        .error_for_status()
        .map_err(|e| e.without_url().to_string())?
        .json::<serde_json::Value>()
        .await
        .map_err(|e| e.without_url().to_string())?
        .get("tasks")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())
        .map(|v| v.unwrap_or_default())
}
pub async fn task_result(
    client: &reqwest::Client,
    settings: &Config,
    client_id: &str,
    task: &Task,
    status: &str,
    result: &str,
) -> Result<(), String> {
    client
        .post(format!(
            "{}/api/probe/tasks/{}/result",
            settings.server_url.trim_end_matches('/'),
            task.id
        ))
        .bearer_auth(&settings.token)
        .json(&serde_json::json!({"client_id":client_id,"status":status,"result":result}))
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?
        .error_for_status()
        .map_err(|e| e.without_url().to_string())?;
    Ok(())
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

/// 上一次更新检查的结果，在下一次策略请求时携带给服务端，用于“更新检查可观测性”。
/// `None` 表示进程启动后还没有完成过一次检查；首次请求不携带该字段。
static PREVIOUS_CHECK: std::sync::Mutex<Option<Result<(), String>>> = std::sync::Mutex::new(None);

pub async fn check(client: &reqwest::Client, settings: &Config, id: &str) -> Result<bool, String> {
    let result = check_inner(client, settings, id).await;
    let summary = match &result {
        Ok(_) => Ok(()),
        Err(error) => Err(error.chars().take(300).collect::<String>()),
    };
    if let Ok(mut previous) = PREVIOUS_CHECK.lock() {
        *previous = Some(summary);
    }
    result
}

async fn check_inner(
    client: &reqwest::Client,
    settings: &Config,
    id: &str,
) -> Result<bool, String> {
    let url = format!(
        "{}/api/probe/policy",
        settings.server_url.trim_end_matches('/')
    );
    let mut request = serde_json::json!({"client_id":id,"agent_version":env!("CARGO_PKG_VERSION")});
    if let Some(previous) = PREVIOUS_CHECK.lock().ok().and_then(|state| state.clone()) {
        request["last_update_ok"] = serde_json::json!(previous.is_ok());
        if let Err(error) = previous {
            request["last_update_error"] = serde_json::json!(error);
        }
    }
    let policy: Policy = client
        .post(url)
        .bearer_auth(&settings.token)
        .json(&request)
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
    let local = if target == "x86_64-pc-windows-msvc.exe" {
        policy
            .local_version
            .as_deref()
            .zip(policy.local_sha256.as_deref())
            .filter(|(version, hash)| {
                version.split('.').count() == 3
                    && version
                        .split('.')
                        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
                    && hash.len() == 64
                    && hash.bytes().all(|b| b.is_ascii_hexdigit())
                    && furnace_protocol::version_newer(version, env!("CARGO_PKG_VERSION"))
            })
    } else {
        None
    };
    let local_bytes = if let Some((version, expected)) = local {
        let url = format!(
            "{}/api/probe/asset",
            settings.server_url.trim_end_matches('/')
        );
        let response = client.get(url).bearer_auth(&settings.token).send().await;
        match response {
            Ok(mut response)
                if response.status().is_success()
                    && response
                        .content_length()
                        .is_none_or(|n| n <= MAX_BINARY as u64) =>
            {
                let mut bytes = Vec::new();
                let mut failed = false;
                loop {
                    match response.chunk().await {
                        Ok(Some(chunk))
                            if bytes.len().saturating_add(chunk.len()) <= MAX_BINARY =>
                        {
                            bytes.extend_from_slice(&chunk)
                        }
                        Ok(None) => break,
                        _ => {
                            failed = true;
                            break;
                        }
                    }
                }
                if !failed
                    && bytes.len() >= 4096
                    && Sha256::digest(&bytes)
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                        .eq_ignore_ascii_case(expected)
                {
                    Some((version.to_string(), bytes))
                } else {
                    None
                }
            }
            _ => None,
        }
    } else {
        None
    };
    let tag = if let Some((version, _)) = &local_bytes {
        format!("v{version}")
    } else if let Some(version) = policy.latest_version.as_deref() {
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
    let bytes = if let Some((_, bytes)) = local_bytes {
        bytes
    } else {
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
        bytes
    };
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
        std::fs::copy(&stage, &helper).map_err(|e| e.to_string())?;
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
    use std::ffi::OsStr;
    use windows_service::service::{ServiceAccess, ServiceState};
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

    let dir = crate::config_dir()?;
    let binary = dir.join("furnace-agnet.exe");
    let stage = dir.join("furnace-agnet.pending.exe");
    let backup = dir.join("furnace-agnet.previous.exe");
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|e| format!("连接服务管理器失败：{e}"))?;
    let service = manager
        .open_service(
            "FurnaceEEAgnet",
            ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::START,
        )
        .map_err(|e| format!("打开agnet服务失败：{e}"))?;
    let wait = |desired: ServiceState| -> Result<(), String> {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            let state = service
                .query_status()
                .map_err(|e| format!("查询服务状态失败：{e}"))?
                .current_state;
            if state == desired {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!("等待服务状态 {desired:?} 超时，当前 {state:?}"));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    };
    let state = service
        .query_status()
        .map_err(|e| format!("查询服务状态失败：{e}"))?
        .current_state;
    if state != ServiceState::Stopped && state != ServiceState::StopPending {
        service
            .stop()
            .map_err(|e| format!("停止旧agnet失败：{e}"))?;
    }
    wait(ServiceState::Stopped)?;
    if backup.exists() {
        std::fs::remove_file(&backup).map_err(|e| format!("清理旧备份失败：{e}"))?;
    }
    if let Err(error) = std::fs::rename(&binary, &backup) {
        let _ = service.start::<&OsStr>(&[]);
        return Err(format!("备份旧agnet失败：{error}"));
    }
    if let Err(error) = std::fs::rename(&stage, &binary) {
        let restored = std::fs::rename(&backup, &binary).is_ok();
        if restored {
            let _ = service.start::<&OsStr>(&[]);
        }
        return Err(format!(
            "更新替换失败：{error}；旧版本恢复{}",
            if restored { "成功" } else { "失败" }
        ));
    }
    let started = service
        .start::<&OsStr>(&[])
        .map_err(|e| format!("启动新agnet失败：{e}"))
        .and_then(|()| wait(ServiceState::Running));
    if let Err(error) = started {
        if service
            .query_status()
            .is_ok_and(|s| s.current_state != ServiceState::Stopped)
        {
            let _ = service.stop();
            let _ = wait(ServiceState::Stopped);
        }
        let restored =
            std::fs::remove_file(&binary).is_ok() && std::fs::rename(&backup, &binary).is_ok();
        let restarted =
            restored && service.start::<&OsStr>(&[]).is_ok() && wait(ServiceState::Running).is_ok();
        return Err(format!(
            "{error}；旧版本恢复{}，服务启动{}",
            if restored { "成功" } else { "失败" },
            if restarted { "成功" } else { "失败" }
        ));
    }
    crate::log("agnet更新完成，服务已启动");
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
