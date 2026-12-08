//! 桌面端更新检查：只查询 GitHub Releases 的最新版本并提示，
//! 不下载、不替换、不改动任何文件。
//!
//! 便携程序的实际更新由用户自己完成：退出程序 → 用新 exe 覆盖旧的 → 重新打开。
//! 这样客户端不需要写临时脚本、不需要结束进程，也不会出现「替换运行中的 exe 失败」。

use furnace_protocol::version_newer;
use serde::{Deserialize, Serialize};
use std::time::Duration;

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

fn client_asset(asset: &GitHubAsset) -> bool {
    asset.name.starts_with("furnace-clinet_")
        && asset.name.ends_with(".exe")
        && !asset.name.contains("-gl")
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
    let asset = release.assets.iter().find(|asset| client_asset(asset));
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
