use crate::adaptive::{self, Metrics};
use crate::config::{self, AgentSettings, CLIENT_ID_FILE};
use crate::telemetry::Sampler;
use furnace_protocol::{
    SCHEMA_VERSION, TelemetryPayload, TelemetryResponse, UploadPayload, UploadResponse,
};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub fn log(message: &str) {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let _guard = LOCK.get_or_init(|| Mutex::new(())).lock().ok();
    let Ok(directory) = config::data_dir() else {
        return;
    };
    let path = directory.join("agent.log");
    if std::fs::metadata(&path)
        .map(|metadata| metadata.len() > 2 * 1024 * 1024)
        .unwrap_or(false)
    {
        let _ = std::fs::rename(&path, directory.join("agent.log.1"));
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(
            file,
            "{} [{}] {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            std::process::id(),
            message
        );
    }
}

pub fn client_id(data_dir: &Path) -> Result<String, String> {
    let path = data_dir.join(CLIENT_ID_FILE);
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let id = existing.trim();
        if valid_client_id(id) {
            return Ok(id.to_string());
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut file) => {
            file.write_all(id.as_bytes())
                .map_err(|error| format!("保存客户端编号失败：{error}"))?;
            Ok(id)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let value = std::fs::read_to_string(&path)
                .map_err(|error| format!("读取客户端编号失败：{error}"))?;
            let id = value.trim();
            if valid_client_id(id) {
                Ok(id.to_string())
            } else {
                Err("客户端编号文件内容无效".into())
            }
        }
        Err(error) => Err(format!("保存客户端编号失败：{error}")),
    }
}

fn valid_client_id(id: &str) -> bool {
    (16..=128).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// 客户端常驻循环：打开程序后立即上传库存与遥测，随后按配置间隔刷新。
/// 客户端关闭即停止，不安装任何后台服务。
pub async fn run_agent(settings: AgentSettings, stop: Arc<AtomicBool>) {
    if let Err(error) = run_loop(settings, stop).await {
        log(&format!("上传循环失败：{error}"));
    }
}

async fn run_loop(settings: AgentSettings, stop: Arc<AtomicBool>) -> Result<(), String> {
    let data_dir = config::data_dir()?;
    std::fs::create_dir_all(&data_dir).map_err(|error| format!("创建数据目录失败：{error}"))?;
    let client_id = client_id(&data_dir)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|error| format!("创建 HTTP 客户端失败：{error}"))?;
    let mut sampler = Sampler::new();

    // 第一次采样只建立 CPU / 网络速率基线
    let baseline = sampler.collect(&client_id, env!("CARGO_PKG_VERSION"));
    let mut previous_metrics = Some(Metrics::from_payload(&baseline));
    let mut score_ema = 0.0_f32;
    tokio::time::sleep(Duration::from_millis(500)).await;
    log(&format!("客户端已启动，客户端编号 {client_id}"));

    let mut inventory_due = Instant::now();
    let mut telemetry_due = Instant::now() + Duration::from_secs(1);
    // 上传失败不能等一整个间隔才重来:刚开机网络还没起来时失败一次,
    // 设备可能半小时都不出现在列表里。失败按 15s/60s/300s 退避重试。
    let mut inventory_failures = 0u32;

    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now >= inventory_due {
            match upload_inventory(&client, &settings, &client_id).await {
                Ok(()) => {
                    inventory_failures = 0;
                    inventory_due = now + Duration::from_secs(settings.inventory_interval_seconds);
                }
                Err(error) => {
                    inventory_failures = inventory_failures.saturating_add(1);
                    log(&format!("硬件配置上传失败：{error}"));
                    let backoff = match inventory_failures {
                        1 => 15,
                        2 => 60,
                        _ => 300,
                    };
                    inventory_due =
                        now + Duration::from_secs(backoff.min(settings.inventory_interval_seconds));
                }
            }
        }
        if now >= telemetry_due {
            let client_id_for_sample = client_id.clone();
            let (mut payload, returned) = tokio::task::spawn_blocking(move || {
                let payload = sampler.collect(&client_id_for_sample, env!("CARGO_PKG_VERSION"));
                (payload, sampler)
            })
            .await
            .map_err(|error| format!("遥测采集线程失败：{error}"))?;
            sampler = returned;

            let metrics = Metrics::from_payload(&payload);
            let score = adaptive::change_score(previous_metrics, metrics);
            previous_metrics = Some(metrics);
            score_ema = score_ema * 0.6 + score * 0.4;
            let interval = if settings.adaptive_sampling {
                adaptive::next_interval(
                    score_ema,
                    settings.telemetry_interval_seconds,
                    settings.telemetry_min_interval_seconds,
                    settings.telemetry_max_interval_seconds,
                )
            } else {
                Duration::from_secs(settings.telemetry_interval_seconds)
            };
            telemetry_due = Instant::now() + interval;
            payload.sampling_interval_seconds = Some(interval.as_secs() as u32);
            if let Err(error) = upload_telemetry(&client, &settings, &payload).await {
                log(&format!("遥测上传失败：{error}"));
            }
        }

        let wait = [inventory_due, telemetry_due]
            .into_iter()
            .min()
            .unwrap_or_else(Instant::now)
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(5));
        tokio::time::sleep(wait.max(Duration::from_millis(200))).await;
    }
    log("客户端上传循环已停止");
    Ok(())
}

async fn upload_inventory(
    client: &reqwest::Client,
    settings: &AgentSettings,
    client_id: &str,
) -> Result<(), String> {
    let hardware = tokio::task::spawn_blocking(hwinfo::collect)
        .await
        .map_err(|error| format!("硬件采集线程失败：{error}"))?;
    let serials = tokio::task::spawn_blocking(hwinfo::collect_serials)
        .await
        .map_err(|error| format!("序列号采集线程失败：{error}"))?;
    let payload = UploadPayload {
        schema_version: SCHEMA_VERSION,
        client_id: client_id.into(),
        app_version: env!("CARGO_PKG_VERSION").into(),
        client_kind: furnace_protocol::ClientKind::Desktop,
        hardware,
        serials,
    };
    let response = client
        .post(format!(
            "{}/api/upload",
            settings.server_url.trim_end_matches('/')
        ))
        .bearer_auth(&settings.token)
        .json(&payload)
        .send()
        .await
        .map_err(|error| format!("连接服务器失败：{error}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!("服务器返回 {status}：{}", truncate(&body, 300)));
    }
    let result: UploadResponse = response
        .json()
        .await
        .map_err(|error| format!("解析上传响应失败：{error}"))?;
    log(&format!(
        "硬件配置上传成功，版本 #{}，{} 项变化",
        result.snapshot_id,
        result.changes.len()
    ));
    Ok(())
}

async fn upload_telemetry(
    client: &reqwest::Client,
    settings: &AgentSettings,
    payload: &TelemetryPayload,
) -> Result<(), String> {
    let response = client
        .post(format!(
            "{}/api/telemetry",
            settings.server_url.trim_end_matches('/')
        ))
        .bearer_auth(&settings.token)
        .json(payload)
        .send()
        .await
        .map_err(|error| format!("连接服务器失败：{error}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!("服务器返回 {status}：{}", truncate(&body, 300)));
    }
    let _: TelemetryResponse = response
        .json()
        .await
        .map_err(|error| format!("解析遥测响应失败：{error}"))?;
    Ok(())
}

fn truncate(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 客户端编号格式有效() {
        assert!(valid_client_id("12345678-1234-1234-1234-123456789abc"));
        assert!(!valid_client_id("short"));
        assert!(!valid_client_id("1234567890123456 with space"));
    }

    #[test]
    fn 错误响应截断按字符() {
        assert_eq!(truncate("炉大师代理", 2), "炉大");
    }
}
