//! 无界面agnet。安装命令保存配置，服务进程只从受保护文件读取令牌。
mod backfill;
mod collect;
#[cfg(windows)]
mod connectivity;
mod service;
mod update;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

#[derive(Clone, Deserialize, Serialize)]
struct Config {
    server_url: String,
    token: String,
}

impl Config {
    fn validate(&self) -> Result<(), String> {
        let url = reqwest::Url::parse(&self.server_url).map_err(|_| "server_url 不是有效 URL")?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || url.username() != ""
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("server_url 必须是无凭据、查询或片段的 HTTP(S) 地址".into());
        }
        if self.token.len() < 16
            || self.token.len() > 256
            || self.token.chars().any(char::is_whitespace)
        {
            return Err("token 必须为 16–256 个非空白字符".into());
        }
        Ok(())
    }
}

fn main() {
    if let Err(error) = entry() {
        log(&format!("启动失败：{error}"));
        std::process::exit(1);
    }
}

fn log(message: &str) {
    use std::io::Write;
    eprintln!("furnace-probe: {message}");
    let Ok(dir) = config_dir() else { return };
    let path = dir.join("probe.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 2 * 1024 * 1024) {
        let _ = std::fs::rename(&path, dir.join("probe.log.1"));
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{} {message}", chrono::Utc::now().to_rfc3339());
    }
}

fn schedule_service_restart() -> Result<(), &'static str> {
    #[cfg(windows)]
    {
        std::process::Command::new("cmd.exe").args(["/C", "timeout /t 2 /nobreak >NUL & sc stop FurnaceEEAgnet >NUL & sc start FurnaceEEAgnet >NUL"]).spawn().map(|_|()).map_err(|_|"无法启动服务重启命令")
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("sh")
            .args(["-c", "sleep 2; systemctl restart furnace-probe.service"])
            .spawn()
            .map(|_| ())
            .map_err(|_| "无法启动服务重启命令")
    }
}

fn recent_errors() -> Vec<String> {
    let Ok(dir) = config_dir() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(dir.join("probe.log")) else {
        return Vec::new();
    };
    text.lines()
        .rev()
        .filter(|line| line.contains("失败") || line.contains("不可用") || line.contains("错误"))
        .take(10)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(str::to_owned)
        .collect()
}

fn diagnostic_report() -> String {
    let service = if cfg!(windows) {
        "FurnaceEEAgnet"
    } else {
        "furnace-probe.service"
    };
    let mut report = serde_json::json!({
        "agent_version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "service": service,
        "recent_errors": recent_errors(),
    });
    if let Some(object) = report.as_object_mut() {
        object.insert(
            "config_readable".into(),
            serde_json::json!(
                config_dir()
                    .ok()
                    .is_some_and(|d| d.join("probe.json").is_file())
            ),
        );
    }
    report.to_string()
}

fn entry() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("install") => {
            let mut url = None;
            let mut token = std::env::var("FURNACE_PROBE_TOKEN").ok();
            let mut iter = args[1..].iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--server-url" | "--server_url" => url = Some(iter.next().ok_or("缺少 server_url")?.clone()),
                    "--token" => token = Some(iter.next().ok_or("缺少 token")?.clone()),
                    _ => return Err("未知安装参数".into()),
                }
            }
            let settings = Config { server_url: url.ok_or("缺少 --server-url")?, token: token.ok_or("缺少 --token 或 FURNACE_PROBE_TOKEN")? };
            settings.validate()?;
            service::install(&settings)
        }
        Some("uninstall") if args.len() == 1 => service::uninstall(),
        Some("run") if args.len() == 1 => run(Arc::new(AtomicBool::new(false))),
        #[cfg(windows)]
        Some("--service") if args.len() == 1 => service::windows_service(),
        #[cfg(windows)]
        Some("--update-helper") if args.len() == 1 => update::windows_helper(),
        Some("version" | "--version") => { println!("furnace-agnet {}", env!("CARGO_PKG_VERSION")); Ok(()) }
        _ => Err("用法：furnace-agnet install --server-url URL --token TOKEN；或 run / uninstall / version".into()),
    }
}

fn config_dir() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        Ok(PathBuf::from(
            std::env::var_os("ProgramFiles(x86)")
                .or_else(|| std::env::var_os("ProgramFiles"))
                .ok_or("找不到 Program Files")?,
        )
        .join("FurnaceEE Agnet"))
    }
    #[cfg(target_os = "linux")]
    {
        Ok(PathBuf::from("/var/lib/furnace-probe"))
    }
    #[cfg(target_os = "macos")]
    {
        Ok(PathBuf::from(
            "/Library/Application Support/FurnaceEE/probe",
        ))
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        Err("不支持的系统".into())
    }
}

fn client_id(dir: &Path) -> Result<String, String> {
    let path = dir.join("client-id.txt");
    if let Ok(value) = std::fs::read_to_string(&path) {
        return uuid::Uuid::parse_str(value.trim())
            .map(|v| v.to_string())
            .map_err(|_| "agnet编号文件无效".into());
    }
    let id = uuid::Uuid::new_v4().to_string();
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut file) => {
            use std::io::Write;
            file.write_all(id.as_bytes())
                .map_err(|e| format!("保存agnet编号失败：{e}"))?;
            Ok(id)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let value = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            uuid::Uuid::parse_str(value.trim())
                .map(|v| v.to_string())
                .map_err(|_| "agnet编号文件无效".into())
        }
        Err(e) => Err(format!("创建agnet编号失败：{e}")),
    }
}

fn run(stop: Arc<AtomicBool>) -> Result<(), String> {
    let dir = config_dir()?;
    let settings: Config = serde_json::from_slice(
        &std::fs::read(dir.join("probe.json")).map_err(|e| format!("读取agnet配置失败：{e}"))?,
    )
    .map_err(|_| "agnet配置格式无效")?;
    settings.validate()?;
    let id = client_id(&dir)?;
    log("agnet服务已启动");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        let signal_stop = Arc::clone(&stop);
        runtime.spawn(async move {
            use tokio::signal::unix::{SignalKind, signal};
            if let (Ok(mut terminate), Ok(mut interrupt)) = (
                signal(SignalKind::terminate()),
                signal(SignalKind::interrupt()),
            ) {
                tokio::select! { _ = terminate.recv() => {}, _ = interrupt.recv() => {} }
                signal_stop.store(true, Ordering::Relaxed);
            }
        });
    }
    runtime.block_on(run_loop(settings, id, stop))
}

async fn run_loop(settings: Config, id: String, stop: Arc<AtomicBool>) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let mut sampler = collect::Sampler::new();
    let pending_dir = config_dir().ok();
    let (mut pending, persist_pending) = match pending_dir.as_deref().map(backfill::Pending::load) {
        Some(Ok(value)) => (value, true),
        Some(Err(error)) => {
            log(&format!("补传缓存不可用：{error}"));
            (backfill::Pending::default(), false)
        }
        None => (backfill::Pending::default(), false),
    };
    let mut inventory_due = std::time::Instant::now();
    let mut telemetry_due = std::time::Instant::now() + Duration::from_secs(1);
    let mut failures = 0u32;
    let mut telemetry_failures = 0u32;
    #[cfg(windows)]
    let mut update_due = std::time::Instant::now() + Duration::from_secs(30);
    #[cfg(not(windows))]
    let mut update_due = std::time::Instant::now() + Duration::from_secs(120);
    let mut task_due = std::time::Instant::now() + Duration::from_secs(20);
    while !stop.load(Ordering::Relaxed) {
        let now = std::time::Instant::now();
        if now >= inventory_due {
            let payload = collect::inventory(&id);
            match post(&client, &settings, "upload", &payload).await {
                Ok(()) => {
                    failures = 0;
                    inventory_due = now + Duration::from_secs(6 * 3600);
                }
                Err(error) => {
                    failures = failures.saturating_add(1);
                    log(&format!("配置上传失败：{error}"));
                    inventory_due = now
                        + Duration::from_secs(match failures {
                            1 => 15,
                            2 => 60,
                            _ => 300,
                        });
                }
            }
        }
        if now >= telemetry_due {
            #[allow(unused_mut)]
            if let Some(mut payload) = sampler.collect(&id) {
                payload.recent_errors = recent_errors();
                pending.prune();
                #[cfg(windows)]
                {
                    pending
                        .connectivity
                        .extend(connectivity::collect(&settings.server_url));
                    pending.prune();
                }
                payload.connectivity = pending.connectivity.clone();
                payload.backfill = pending.summaries.clone();
                match post_telemetry(&client, &settings, &payload).await {
                    Ok(response) => {
                        telemetry_failures = 0;
                        pending.connectivity.clear();
                        if response.backfill_accepted {
                            pending.summaries.clear();
                        }
                    }
                    Err(error) => {
                        telemetry_failures = telemetry_failures.saturating_add(1);
                        pending.summaries.push(furnace_protocol::TelemetrySummary {
                            collected_at: payload.collected_at.clone(),
                            cpu_percent: payload.cpu.usage_percent,
                            memory_percent: payload.memory.usage_percent,
                        });
                        pending.prune();
                        log(&format!(
                            "遥测心跳失败（第 {telemetry_failures} 次）：{error}"
                        ));
                    }
                }
                if persist_pending
                    && let Some(dir) = pending_dir.as_deref()
                    && let Err(error) = pending.save(dir)
                {
                    log(&format!("保存补传缓存失败：{error}"));
                }
            } else {
                log("CPU 或内存数据不可用，本次遥测未上报");
            }
            // Fast bounded retries retain buffered connectivity observations while avoiding a tight loop.
            telemetry_due = now
                + Duration::from_secs(match telemetry_failures {
                    0 => 30,
                    1 => 5,
                    2 => 15,
                    3 => 30,
                    _ => 60,
                });
        }
        if now >= update_due {
            #[cfg(windows)]
            {
                update_due = now + Duration::from_secs(5 * 60);
            }
            #[cfg(not(windows))]
            {
                update_due = now + Duration::from_secs(6 * 3600);
            }
            match update::check(&client, &settings, &id).await {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(error) => log(&format!("agnet更新检查失败：{error}")),
            }
        }
        if now >= task_due {
            task_due = now + Duration::from_secs(30);
            match update::tasks(&client, &settings, &id).await {
                Ok(tasks) => {
                    for task in tasks {
                        // Reserved for future, server-defined task metadata.  Do not execute
                        // it as a command: task kinds remain an explicit allow-list below.
                        let _task_context = &task.detail;
                        let outcome: Result<String, String> = match task.kind.as_str() {
                            "collect" => {
                                let payload = collect::inventory(&id);
                                match post(&client, &settings, "upload", &payload).await {
                                    Ok(()) => {
                                        inventory_due = std::time::Instant::now()
                                            + Duration::from_secs(6 * 3600);
                                        telemetry_due =
                                            std::time::Instant::now() + Duration::from_secs(1);
                                        Ok("已刷新软件与硬件清单".into())
                                    }
                                    Err(error) => Err(format!("刷新清单失败：{error}")),
                                }
                            }
                            "update" => {
                                update_due = now;
                                Ok("已安排更新检查".into())
                            }
                            "restart" => schedule_service_restart()
                                .map(|_| "已安排服务重启".into())
                                .map_err(str::to_owned),
                            "diagnostics" => Ok(diagnostic_report()),
                            "service_status" => Ok("服务入口运行中；详细状态请见下一次心跳".into()),
                            "network_test" => {
                                #[cfg(windows)]
                                {
                                    let observations = connectivity::collect(&settings.server_url);
                                    Ok(serde_json::to_string(&observations)
                                        .unwrap_or_else(|_| "[]".into()))
                                }
                                #[cfg(not(windows))]
                                {
                                    Err("当前平台尚未提供网络测试".into())
                                }
                            }
                            _ => Err("未知任务".into()),
                        };
                        let (status, result) = match outcome {
                            Ok(text) => ("done", text),
                            Err(text) => ("failed", text),
                        };
                        if let Err(error) =
                            update::task_result(&client, &settings, &id, &task, status, &result)
                                .await
                        {
                            log(&format!("任务结果上报失败：{error}"));
                        }
                    }
                }
                Err(error) => log(&format!("任务查询失败：{error}")),
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Ok(())
}

async fn post_telemetry(
    client: &reqwest::Client,
    settings: &Config,
    payload: &furnace_protocol::TelemetryPayload,
) -> Result<furnace_protocol::TelemetryResponse, String> {
    let url = format!(
        "{}/api/telemetry",
        settings.server_url.trim_end_matches('/')
    );
    let response = client
        .post(url)
        .bearer_auth(&settings.token)
        .json(payload)
        .send()
        .await
        .map_err(|error| format!("连接失败：{}", error.without_url()))?;
    if !response.status().is_success() {
        return Err(format!("服务器返回 {}", response.status()));
    }
    let result: furnace_protocol::TelemetryResponse = response
        .json()
        .await
        .map_err(|_| "服务器返回了无效遥测响应")?;
    if !result.accepted {
        return Err("服务器未确认遥测".into());
    }
    Ok(result)
}

async fn post(
    client: &reqwest::Client,
    settings: &Config,
    endpoint: &str,
    payload: &impl Serialize,
) -> Result<(), String> {
    let url = format!(
        "{}/api/{endpoint}",
        settings.server_url.trim_end_matches('/')
    );
    let response = client
        .post(url)
        .bearer_auth(&settings.token)
        .json(payload)
        .send()
        .await
        .map_err(|e| format!("连接失败：{}", e.without_url()))?;
    if !response.status().is_success() {
        return Err(format!("服务器返回 {}", response.status()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_validation_does_not_accept_embedded_credentials() {
        let mut c = Config {
            server_url: "https://example.test".into(),
            token: "1234567890123456".into(),
        };
        assert!(c.validate().is_ok());
        c.server_url = "https://user:password@example.test".into();
        assert!(c.validate().is_err());
        c.server_url = "http://example.test".into();
        c.token = "short".into();
        assert!(c.validate().is_err());
    }

    #[test]
    fn identity_is_stable_and_corruption_is_not_replaced() {
        let dir = std::env::temp_dir().join(format!("furnace-probe-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = client_id(&dir).unwrap();
        assert_eq!(client_id(&dir).unwrap(), first);
        std::fs::write(dir.join("client-id.txt"), "invalid").unwrap();
        assert!(client_id(&dir).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join("client-id.txt")).unwrap(),
            "invalid"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn upload_uses_bearer_auth_and_expected_endpoint() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            while !bytes.windows(4).any(|part| part == b"\r\n\r\n") {
                let mut chunk = [0u8; 1024];
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0 && bytes.len() < 8192);
                bytes.extend_from_slice(&chunk[..n]);
            }
            let request = String::from_utf8_lossy(&bytes).to_lowercase();
            assert!(request.starts_with("post /api/upload "));
            assert!(request.contains("authorization: bearer 1234567890123456"));
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .unwrap();
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let settings = Config {
            server_url: format!("http://{addr}"),
            token: "1234567890123456".into(),
        };
        runtime
            .block_on(post(
                &reqwest::Client::new(),
                &settings,
                "upload",
                &serde_json::json!({"test": true}),
            ))
            .unwrap();
        server.join().unwrap();
    }
}
