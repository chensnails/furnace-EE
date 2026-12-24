//! 收集端版本检查。
//!
//! 服务端从 v0.1.8 起不再分发 Linux 二进制：部署和更新统一在服务器上用
//! Docker Compose 从源码重建镜像。这里只查询 GitHub Releases 版本号，
//! 管理端显示更新提示和执行命令，不再下载/替换进程二进制。

use crate::error::ApiError;
use axum::Json;
use furnace_protocol::version_newer;
use serde::Serialize;
use std::time::Duration;

fn is_semver(version: &str) -> bool {
    version.split('.').count() == 3
        && version
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// 宽松读取清单中的版本号，不校验安装包是否存在或哈希是否匹配。
/// 用于在缓存缺失/损坏时仍能清理目录中的历史版本孤儿文件。
fn parse_manifest_version(data: &[u8]) -> Option<String> {
    let manifest: serde_json::Value = serde_json::from_slice(data).ok()?;
    let version = manifest.get("version")?.as_str()?;
    is_semver(version).then(|| version.to_owned())
}

async fn cached_manifest_version() -> Option<String> {
    let data = tokio::fs::read("/data/agnet-cache/manifest.json")
        .await
        .ok()?;
    parse_manifest_version(&data)
}

/// The server's previously verified Windows agnet release, persisted in its data volume.
pub async fn cached_agnet() -> Option<(String, String)> {
    let data = tokio::fs::read("/data/agnet-cache/manifest.json")
        .await
        .ok()?;
    let manifest: serde_json::Value = serde_json::from_slice(&data).ok()?;
    let version = manifest.get("version")?.as_str()?;
    let hash = manifest.get("sha256")?.as_str()?;
    if !is_semver(version) || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let path = format!("/data/agnet-cache/furnace-agnet_{version}_x86_64-pc-windows-msvc.exe");
    let bytes = tokio::fs::read(path).await.ok()?;
    if bytes.len() < 4096 || bytes.len() > 100 * 1024 * 1024 {
        return None;
    }
    let actual = crate::config::sha256(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if !actual.eq_ignore_ascii_case(hash) {
        return None;
    }
    Some((version.to_owned(), actual))
}

/// 仅清理本系统生成的旧版 agnet 缓存与临时文件，保留当前版本与清单。
fn should_prune_cache_file(name: &str, keep_version: &str) -> bool {
    if name == "manifest.json" {
        return false;
    }
    if name == "manifest.tmp" {
        return true;
    }
    let Some(rest) = name.strip_prefix("furnace-agnet_") else {
        return false;
    };
    if name.ends_with(".exe.tmp") {
        return true;
    }
    let Some(version) = rest.strip_suffix("_x86_64-pc-windows-msvc.exe") else {
        return false;
    };
    !version.is_empty() && version != keep_version
}

/// 清理 `/data/agnet-cache` 中非当前版本的安装包与残留临时文件。
/// 失败只记录告警，不影响缓存刷新主流程。
pub async fn prune_agnet_cache(keep_version: &str) {
    let Ok(mut entries) = tokio::fs::read_dir("/data/agnet-cache").await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if should_prune_cache_file(&name, keep_version)
            && let Err(error) = tokio::fs::remove_file(entry.path()).await
        {
            eprintln!("清理旧版 agnet 缓存失败（{name}）：{error}");
        }
    }
}

/// Download only the exact published asset and retain it only after SHA-256 verification.
pub async fn refresh_agnet_cache(proxy: Option<&str>) -> Result<(), ApiError> {
    // 先按清单记录的版本清理历史安装包：即使当前 exe 缺失或哈希不匹配、
    // 或 GitHub 不可达，也不会留下与清单不一致的旧版本孤儿文件。
    if let Some(manifest_version) = cached_manifest_version().await {
        prune_agnet_cache(&manifest_version).await;
    }
    let (version, expected) = agnet_release_metadata().await?;
    if let Some((cached_version, cached_hash)) = cached_agnet().await {
        // A manually staged local release can be newer than GitHub's latest
        // release. Never replace it with an older GitHub asset.
        if !version_newer(&version, &cached_version) {
            if cached_version == version && cached_hash != expected {
                eprintln!("agnet 本地缓存与 GitHub 同版本校验和不同，保留本地缓存");
            }
            return Ok(());
        }
    }
    let name = format!("furnace-agnet_{version}_x86_64-pc-windows-msvc.exe");
    let source =
        format!("https://github.com/chensnails/furnace-EE/releases/download/v{version}/{name}");
    let url = proxy.map_or(source.clone(), |base| {
        format!("{}/{source}", base.trim_end_matches('/'))
    });
    let mut response = client()
        .await?
        .get(url)
        .send()
        .await
        .map_err(|_| ApiError::bad_request("无法下载 agnet"))?
        .error_for_status()
        .map_err(|_| ApiError::bad_request("无法下载 agnet"))?;
    if response
        .content_length()
        .is_some_and(|n| n > 100 * 1024 * 1024)
    {
        return Err(ApiError::bad_request("agnet 文件过大"));
    }
    let mut data = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| ApiError::bad_request("读取 agnet 失败"))?
    {
        if data.len().saturating_add(chunk.len()) > 100 * 1024 * 1024 {
            return Err(ApiError::bad_request("agnet 文件过大"));
        }
        data.extend_from_slice(&chunk);
    }
    let actual = crate::config::sha256(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if data.len() < 4096 || actual != expected {
        return Err(ApiError::bad_request("agnet SHA-256 校验失败"));
    }
    tokio::fs::create_dir_all("/data/agnet-cache")
        .await
        .map_err(ApiError::internal)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions("/data/agnet-cache", std::fs::Permissions::from_mode(0o700))
            .await
            .map_err(ApiError::internal)?;
    }
    let file = format!("/data/agnet-cache/{name}");
    tokio::fs::write(format!("{file}.tmp"), data)
        .await
        .map_err(ApiError::internal)?;
    #[cfg(unix)]
    tokio::fs::set_permissions(format!("{file}.tmp"), {
        use std::os::unix::fs::PermissionsExt;
        std::fs::Permissions::from_mode(0o600)
    })
    .await
    .map_err(ApiError::internal)?;
    tokio::fs::rename(format!("{file}.tmp"), file)
        .await
        .map_err(ApiError::internal)?;
    let manifest = serde_json::to_vec(&serde_json::json!({"version":version,"sha256":expected}))
        .map_err(ApiError::internal)?;
    tokio::fs::write("/data/agnet-cache/manifest.tmp", manifest)
        .await
        .map_err(ApiError::internal)?;
    #[cfg(unix)]
    tokio::fs::set_permissions("/data/agnet-cache/manifest.tmp", {
        use std::os::unix::fs::PermissionsExt;
        std::fs::Permissions::from_mode(0o600)
    })
    .await
    .map_err(ApiError::internal)?;
    tokio::fs::rename(
        "/data/agnet-cache/manifest.tmp",
        "/data/agnet-cache/manifest.json",
    )
    .await
    .map_err(ApiError::internal)?;
    prune_agnet_cache(&version).await;
    Ok(())
}

const LATEST_RELEASE: &str = "https://github.com/chensnails/furnace-EE/releases/latest";
const COMPOSE_COMMAND: &str = "在服务器源码目录执行：\ngit pull --ff-only\ndocker compose -f docker/compose.yaml up -d --build";

#[derive(Debug)]
struct GitHubRelease {
    tag_name: String,
    published_at: Option<String>,
    body: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ServerUpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub published_at: Option<String>,
    pub notes: Option<String>,
    /// 兼容旧版管理端；false 表示没有可下载的二进制安装包
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    /// 兼容旧版管理端；不再支持二进制一键更新
    pub supported: bool,
    /// 服务端升级方式，固定为 docker-compose
    pub method: String,
    /// 在服务器上执行的升级命令
    pub command: String,
}

#[derive(Debug, Serialize)]
pub struct InstallResult {
    pub version: String,
    pub message: String,
}

async fn client() -> Result<reqwest::Client, ApiError> {
    reqwest::Client::builder()
        .user_agent("furnace-server-updater")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| ApiError::internal(format!("创建更新客户端失败：{e}")))
}

async fn latest_release(http: &reqwest::Client) -> Result<GitHubRelease, ApiError> {
    let response = http
        .head(LATEST_RELEASE)
        .send()
        .await
        .map_err(|e| ApiError::bad_request(format!("查询 GitHub 更新失败：{e}")))?
        .error_for_status()
        .map_err(|e| ApiError::bad_request(format!("查询 GitHub 更新失败：{e}")))?;
    let tag =
        release_tag(response.url()).ok_or_else(|| ApiError::bad_request("GitHub 发布地址无效"))?;
    Ok(GitHubRelease {
        tag_name: tag.to_owned(),
        published_at: None,
        body: None,
    })
}

pub async fn agnet_release_metadata() -> Result<(String, String), ApiError> {
    let http = client().await?;
    let release = latest_release(&http).await?;
    let version = release.tag_name;
    let name = format!("furnace-agnet_{version}_x86_64-pc-windows-msvc.exe");
    let url = format!(
        "https://github.com/chensnails/furnace-EE/releases/download/v{version}/SHA256SUMS.txt"
    );
    let response = http
        .get(url)
        .send()
        .await
        .map_err(|_| ApiError::bad_request("服务端无法获取 GitHub 校验文件"))?
        .error_for_status()
        .map_err(|_| ApiError::bad_request("服务端无法获取 GitHub 校验文件"))?;
    if response
        .content_length()
        .is_some_and(|size| size > 256 * 1024)
    {
        return Err(ApiError::bad_request("GitHub 校验文件过大"));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| ApiError::bad_request("读取 GitHub 校验文件失败"))?;
    if bytes.len() > 256 * 1024 {
        return Err(ApiError::bad_request("GitHub 校验文件过大"));
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| ApiError::bad_request("GitHub 校验文件格式无效"))?;
    let matches: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let hash = fields.next()?;
            let file = fields.next()?;
            (file == name
                && fields.next().is_none()
                && hash.len() == 64
                && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
        })
        .collect();
    if matches.len() != 1 {
        return Err(ApiError::bad_request(
            "GitHub 校验文件缺少唯一的 Windows agnet 校验值",
        ));
    }
    Ok((version, matches[0].clone()))
}

fn release_tag(url: &reqwest::Url) -> Option<&str> {
    if url.scheme() != "https"
        || url.host_str()? != "github.com"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let tag = url
        .path()
        .strip_prefix("/chensnails/furnace-EE/releases/tag/v")?;
    if tag.split('.').count() != 3
        || tag
            .split('.')
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    Some(tag)
}

pub async fn check() -> Result<Json<ServerUpdateInfo>, ApiError> {
    let http = client().await?;
    let release = latest_release(&http).await?;
    let current = env!("CARGO_PKG_VERSION").to_string();
    let latest = release.tag_name.trim_start_matches(['v', 'V']).to_string();
    Ok(Json(ServerUpdateInfo {
        current_version: current,
        update_available: version_newer(&latest, env!("CARGO_PKG_VERSION")),
        latest_version: latest,
        published_at: release.published_at,
        notes: release.body,
        asset_name: None,
        asset_size: None,
        supported: false,
        method: "docker-compose".into(),
        command: COMPOSE_COMMAND.into(),
    }))
}

/// 兼容旧管理端调用；服务端已改为 Docker Compose 更新，不下载也不替换二进制。
pub async fn install() -> Result<Json<InstallResult>, ApiError> {
    let http = client().await?;
    let release = latest_release(&http).await?;
    let version = release.tag_name.trim_start_matches(['v', 'V']).to_string();
    Ok(Json(InstallResult {
        version,
        message: format!("收集端请通过 Docker Compose 更新：{COMPOSE_COMMAND}"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 版本号比较() {
        assert!(version_newer("v0.1.8", "0.1.7"));
        assert!(!version_newer("0.1.7", "v0.1.7"));
        assert!(!version_newer("v0.1.7", "0.1.8"));
        assert!(version_newer("0.2.0", "0.1.9"));
    }

    #[test]
    fn 版本号解析忽略非法片段() {
        use furnace_protocol::version_parts;
        assert_eq!(version_parts("v0.1.8+build"), vec![0, 1, 8]);
        assert_eq!(version_parts("0.1.8-rc1"), vec![0, 1, 8]);
    }

    #[test]
    fn 清单版本解析不依赖安装包() {
        assert_eq!(
            parse_manifest_version(
                br#"{"sha256":"e431ca558e20540b3d58d0b71922f75a35d166b001304419f93f07c601b185b1","version":"2.6.0"}"#
            ),
            Some("2.6.0".to_owned())
        );
        assert_eq!(
            parse_manifest_version(br#"{"version":"2.0.6"}"#),
            Some("2.0.6".to_owned())
        );
        assert_eq!(parse_manifest_version(br#"{"sha256":"abc"}"#), None);
        assert_eq!(parse_manifest_version(br#"{"version":"v2.6.0"}"#), None);
        assert_eq!(parse_manifest_version(b"not json"), None);
    }

    #[test]
    fn 仅清理旧版agnet缓存与临时文件() {
        let keep = "2.6.0";
        assert!(should_prune_cache_file(
            "furnace-agnet_2.0.6_x86_64-pc-windows-msvc.exe",
            keep
        ));
        assert!(should_prune_cache_file(
            "furnace-agnet_1.0.23_x86_64-pc-windows-msvc.exe",
            keep
        ));
        assert!(!should_prune_cache_file(
            "furnace-agnet_2.6.0_x86_64-pc-windows-msvc.exe",
            keep
        ));
        assert!(!should_prune_cache_file("manifest.json", keep));
        assert!(should_prune_cache_file("manifest.tmp", keep));
        assert!(should_prune_cache_file(
            "furnace-agnet_2.6.0_x86_64-pc-windows-msvc.exe.tmp",
            keep
        ));
        assert!(!should_prune_cache_file("nms.key", keep));
        assert!(!should_prune_cache_file("other-file.bin", keep));
    }

    #[test]
    fn 发布地址必须指向本仓库的正式版本() {
        assert_eq!(
            release_tag(
                &reqwest::Url::parse(
                    "https://github.com/chensnails/furnace-EE/releases/tag/v1.2.3"
                )
                .unwrap()
            ),
            Some("1.2.3")
        );
        for url in [
            "https://example.com/chensnails/furnace-EE/releases/tag/v1.2.3",
            "https://github.com/other/repo/releases/tag/v1.2.3",
            "https://github.com/chensnails/furnace-EE/releases/tag/v1.2.3-rc1",
        ] {
            assert_eq!(release_tag(&reqwest::Url::parse(url).unwrap()), None);
        }
    }
}
