//! 打开程序后自动上传到收集端。配置与上传循环共用同一份客户端设置。

use furnace_agent::config::AgentSettings;
use furnace_protocol::{SCHEMA_VERSION, UploadPayload, UploadResponse};
use hwinfo::{HardwareInfo, SerialInfo};
use serde::Serialize;
use std::path::PathBuf;
use std::time::Duration;
use tauri::AppHandle;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum UploadState {
    Disabled,
    Idle,
    Success,
    Error,
}

#[derive(Serialize, Clone, Debug)]
pub struct UploadStatus {
    pub configured: bool,
    pub state: UploadState,
    pub message: String,
    pub config_path: Option<String>,
    pub server_url: Option<String>,
    pub client_id: Option<String>,
    pub last_upload_at: Option<String>,
    pub snapshot_id: Option<i64>,
    pub change_count: Option<usize>,
}

struct Settings {
    settings: AgentSettings,
    config_path: PathBuf,
    data_dir: PathBuf,
}

pub fn status(_app: &AppHandle) -> UploadStatus {
    match load_settings() {
        Ok(settings) => UploadStatus {
            configured: true,
            state: UploadState::Idle,
            message: "已配置收集端，打开程序自动上传".into(),
            config_path: Some(settings.config_path.to_string_lossy().into_owned()),
            server_url: Some(settings.settings.server_url),
            client_id: Some(
                furnace_agent::runtime::client_id(&settings.data_dir).unwrap_or_default(),
            ),
            last_upload_at: None,
            snapshot_id: None,
            change_count: None,
        },
        Err(message) => UploadStatus {
            configured: false,
            state: if message.starts_with("读取配置") {
                UploadState::Disabled
            } else {
                UploadState::Error
            },
            message,
            config_path: None,
            server_url: None,
            client_id: None,
            last_upload_at: None,
            snapshot_id: None,
            change_count: None,
        },
    }
}

pub async fn upload(_app: AppHandle, hardware: HardwareInfo, serials: SerialInfo) -> UploadStatus {
    let settings = match load_settings() {
        Ok(settings) => settings,
        Err(message) => return error_status(message),
    };
    let client_id = match furnace_agent::runtime::client_id(&settings.data_dir) {
        Ok(id) => id,
        Err(message) => return error_status(message),
    };
    let payload = UploadPayload {
        schema_version: SCHEMA_VERSION,
        client_id: client_id.clone(),
        app_version: env!("CARGO_PKG_VERSION").into(),
        client_kind: furnace_protocol::ClientKind::Desktop,
        hardware,
        serials,
    };
    let url = format!(
        "{}/api/upload",
        settings.settings.server_url.trim_end_matches('/')
    );
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            return configured_error(format!("创建上传客户端失败:{error}"), &settings, &client_id);
        }
    };
    let mut last_error = String::new();
    for attempt in 1..=3 {
        let response = client
            .post(&url)
            .bearer_auth(&settings.settings.token)
            .json(&payload)
            .send()
            .await;
        match response {
            Ok(response) if response.status().is_success() => {
                let uploaded_at = chrono_now();
                return match response.json::<UploadResponse>().await {
                    Ok(result) => UploadStatus {
                        configured: true,
                        state: UploadState::Success,
                        message: if result.duplicate {
                            "服务器已存在相同版本，无需重复记录".into()
                        } else {
                            format!(
                                "上传成功，版本 #{}，{} 项变化",
                                result.snapshot_id,
                                result.changes.len()
                            )
                        },
                        config_path: Some(settings.config_path.to_string_lossy().into_owned()),
                        server_url: Some(settings.settings.server_url),
                        client_id: Some(payload.client_id),
                        last_upload_at: Some(uploaded_at),
                        snapshot_id: Some(result.snapshot_id),
                        change_count: Some(result.changes.len()),
                    },
                    Err(error) => configured_error(
                        format!("服务器响应解析失败:{error}"),
                        &settings,
                        &payload.client_id,
                    ),
                };
            }
            Ok(response) => {
                let code = response.status();
                let body = response.text().await.unwrap_or_default();
                last_error = format!("服务器返回 {code}: {body}");
            }
            Err(error) => last_error = format!("连接服务器失败:{error}"),
        }
        if attempt < 3 {
            tokio::time::sleep(Duration::from_secs(attempt)).await;
        }
    }
    configured_error(
        format!("上传失败，已尝试 3 次:{last_error}"),
        &settings,
        &payload.client_id,
    )
}

fn configured_error(message: String, settings: &Settings, client_id: &str) -> UploadStatus {
    UploadStatus {
        configured: true,
        state: UploadState::Error,
        message,
        config_path: Some(settings.config_path.to_string_lossy().into_owned()),
        server_url: Some(settings.settings.server_url.clone()),
        client_id: Some(client_id.to_string()),
        last_upload_at: None,
        snapshot_id: None,
        change_count: None,
    }
}

fn error_status(message: String) -> UploadStatus {
    UploadStatus {
        configured: false,
        state: UploadState::Error,
        message,
        config_path: None,
        server_url: None,
        client_id: None,
        last_upload_at: None,
        snapshot_id: None,
        change_count: None,
    }
}

fn load_settings() -> Result<Settings, String> {
    let settings = furnace_agent::config::load_settings()?;
    let config_path = furnace_agent::config::config_path()?;
    let data_dir = furnace_agent::config::data_dir()?;
    std::fs::create_dir_all(&data_dir).map_err(|e| format!("创建数据目录失败:{e}"))?;
    Ok(Settings {
        settings,
        config_path,
        data_dir,
    })
}

fn chrono_now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}
