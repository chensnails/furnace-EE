//! 前端能调用的命令。这里只做胶水:采集交给 hwinfo,跑分交给 bench,存取交给 history。
//!
//! 除了跑分这种本来就开线程的,读写文件的命令都标 `async`:Tauri 2 里同步命令跑在主线程上,
//! 历史记录多了会卡界面。

use crate::{history, upload};
use bench::{BenchOptions, BenchRecord, CancelToken, MachineSummary};
use hwinfo::{HardwareInfo, SerialInfo};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

/// 正在进行的跑分(同一时间只允许一个)
#[derive(Default)]
pub struct BenchState {
    running: Mutex<Option<CancelToken>>,
}

/// 跑分结束事件 `bench://done` 的内容
#[derive(Serialize, Clone)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum BenchDone {
    /// `save_error` 不为 None:跑完了但没存进历史,结果照样给界面显示
    Finished {
        record: Box<BenchRecord>,
        save_error: Option<String>,
    },
    Cancelled,
    Failed {
        message: String,
    },
}

/// 导出文件名的前缀;`reveal_path` 只认这些前缀的文件
const EXPORT_PREFIX: &str = "炉大师-跑分-";
const SERIAL_EXPORT_PREFIX: &str = "炉大师-序列码-";

#[tauri::command]
pub async fn get_hardware_info() -> Result<HardwareInfo, String> {
    tauri::async_runtime::spawn_blocking(hwinfo::collect)
        .await
        .map_err(|e| format!("采集线程出错:{e}"))
}

#[tauri::command]
pub async fn get_serial_info() -> Result<SerialInfo, String> {
    tauri::async_runtime::spawn_blocking(hwinfo::collect_serials)
        .await
        .map_err(|e| format!("序列号采集线程出错:{e}"))
}

#[tauri::command]
pub fn upload_status(app: AppHandle) -> upload::UploadStatus {
    upload::status(&app)
}

#[tauri::command]
pub async fn upload_inventory(
    app: AppHandle,
    hardware: HardwareInfo,
    serials: SerialInfo,
) -> upload::UploadStatus {
    upload::upload(app, hardware, serials).await
}

/// 一键复制用的纯文本配置单(和命令行输出同一份代码)
#[tauri::command]
pub fn hardware_text(info: HardwareInfo) -> String {
    hwinfo::to_text(&info)
}

#[tauri::command]
pub async fn list_disks_for_bench() -> Vec<bench::disk::Volume> {
    tauri::async_runtime::spawn_blocking(bench::disk::list_volumes)
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn list_gpus_for_bench() -> Vec<bench::gpu::Adapter> {
    tauri::async_runtime::spawn_blocking(bench::gpu::list_adapters)
        .await
        .unwrap_or_default()
}

/// 跑分前检测(没插电、后台占用高),约 0.5 秒
#[tauri::command]
pub async fn precheck() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(bench::precheck::run)
        .await
        .unwrap_or_default()
}

/// 开始跑分:立即返回,进度走 `bench://progress` 事件,结束走 `bench://done`
#[tauri::command]
pub fn start_benchmark(
    app: AppHandle,
    state: State<'_, BenchState>,
    options: BenchOptions,
) -> Result<(), String> {
    let cancel = {
        let mut running = state.running.lock().map_err(|_| "状态锁损坏")?;
        if running.is_some() {
            return Err("已经在跑分了".into());
        }
        let token = CancelToken::new();
        *running = Some(token.clone());
        token
    };

    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_benchmark(&app, &options, &cancel)
        }));
        let done = match outcome {
            Ok(done) => done,
            Err(panic) => BenchDone::Failed {
                message: format!("跑分过程中程序出错:{}", panic_text(panic.as_ref())),
            },
        };
        // 拿着锁发结束事件再清状态:免得清完状态、事件还没发出去的空当里又开了一轮,
        // 新一轮的界面把这次的结束事件当成自己的
        match app.try_state::<BenchState>() {
            Some(state) => {
                let mut running = state.running.lock().unwrap_or_else(|e| e.into_inner());
                let _ = app.emit("bench://done", done);
                *running = None;
            }
            None => {
                let _ = app.emit("bench://done", done);
            }
        }
    });
    Ok(())
}

/// panic 携带的说明文字
fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "未知错误".into())
}

/// 界面刷新后用来接回进行中的跑分
#[derive(Serialize)]
pub struct BenchStatus {
    pub running: bool,
}

#[tauri::command]
pub fn bench_status(state: State<'_, BenchState>) -> BenchStatus {
    BenchStatus {
        running: state.running.lock().is_ok_and(|r| r.is_some()),
    }
}

fn run_benchmark(app: &AppHandle, options: &BenchOptions, cancel: &CancelToken) -> BenchDone {
    let started_at = hwinfo::now_text();
    let info = hwinfo::collect();
    let warnings = bench::precheck::run();

    let result = bench::run(options, cancel, &mut |p| {
        let _ = app.emit("bench://progress", &p);
    });
    let categories = match result {
        Ok(c) => c,
        Err(_) => return BenchDone::Cancelled,
    };
    // 显卡项跳过时 detail 里照样有显卡名
    let gpu_detail = categories
        .iter()
        .find(|c| c.category == bench::Category::Gpu)
        .and_then(|c| c.detail.clone());
    let mut record = BenchRecord {
        id: record_id(&started_at),
        app_version: env!("CARGO_PKG_VERSION").into(),
        bench_version: bench::BENCH_VERSION,
        started_at,
        finished_at: hwinfo::now_text(),
        machine: summarize(&info, options, gpu_detail),
        categories,
        warnings,
    };
    // 存不上(磁盘满、没权限、被杀软拦)也不丢结果:照样交给界面,界面提示可以先导出
    let save_error = history::save(app, &mut record).err();
    BenchDone::Finished {
        record: Box::new(record),
        save_error,
    }
}

/// `2026-11-30 10:56:56` → `20261130-105656`
fn record_id(time: &str) -> String {
    let digits: String = time.chars().filter(char::is_ascii_digit).collect();
    if digits.len() >= 14 {
        format!("{}-{}", &digits[..8], &digits[8..14])
    } else {
        digits
    }
}

/// 配置摘要:分享图和历史记录里显示,不含任何序列号
fn summarize(info: &HardwareInfo, options: &BenchOptions, gpu: Option<String>) -> MachineSummary {
    use hwinfo::parse::{format_binary, format_decimal};
    let memory = info.memory.as_ref().map(|m| {
        let size = m.total_bytes.map(format_binary).unwrap_or_default();
        let first = m.modules.first();
        let kind = first.and_then(|x| x.kind.clone()).unwrap_or_default();
        let speed = first
            .and_then(|x| x.configured_mts.or(x.rated_mts))
            .map(|s| format!("-{s}"))
            .unwrap_or_default();
        format!("{size} {kind}{speed}").trim().to_string()
    });
    // 测的是哪个盘就写哪块硬盘;没指定就是系统盘
    let letter = options
        .disk_dir
        .as_ref()
        .and_then(|p| p.to_string_lossy().chars().next())
        .or_else(|| std::env::var("SystemDrive").ok()?.chars().next())
        .map(|c| format!("{}:", c.to_ascii_uppercase()));
    let disk = info
        .disks
        .iter()
        .find(|d| letter.as_ref().is_some_and(|l| d.letters.contains(l)))
        .or(info.disks.first())
        .map(|d| {
            let model = d.model.clone().unwrap_or_default();
            let size = d.size_bytes.map(format_decimal).unwrap_or_default();
            // 型号里已经带容量(如 "990 PRO 2TB")就不再重复写一遍
            let squash = |s: &str| s.replace(' ', "").to_ascii_uppercase();
            if !size.is_empty() && squash(&model).contains(&squash(&size)) {
                return model;
            }
            format!("{model} {size}").trim().to_string()
        });
    MachineSummary {
        cpu: info.cpu.as_ref().and_then(|c| c.name.clone()),
        gpu: gpu.or_else(|| info.gpus.first().and_then(|g| g.name.clone())),
        memory: memory.filter(|s| !s.is_empty()),
        disk: disk.filter(|s| !s.is_empty()),
        os: info.os.as_ref().and_then(|o| {
            o.name
                .clone()
                .map(|n| format!("{n} {}", o.display_version.clone().unwrap_or_default()))
                .map(|s| s.trim().to_string())
        }),
    }
}

#[tauri::command]
pub fn cancel_benchmark(state: State<'_, BenchState>) {
    if let Ok(running) = state.running.lock()
        && let Some(token) = running.as_ref()
    {
        token.cancel();
    }
}

#[tauri::command(async)]
pub fn list_history(app: AppHandle) -> Result<Vec<BenchRecord>, String> {
    history::list(&app)
}

#[tauri::command(async)]
pub fn delete_history(app: AppHandle, id: String) -> Result<(), String> {
    history::delete(&app, &id)
}

/// 导出文件放哪:"下载"文件夹,找不到就桌面
fn export_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .download_dir()
        .or_else(|_| app.path().desktop_dir())
        .map_err(|e| format!("找不到下载文件夹:{e}"))
}

/// 记录编号只留字母、数字和 `-`,拼文件名时跳不出目录
fn safe_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect()
}

/// 导出记录到"下载"文件夹,返回文件路径。直接用界面传来的记录,没存进历史的结果也能导出。
#[tauri::command(async)]
pub fn export_json(app: AppHandle, record: BenchRecord) -> Result<String, String> {
    let path = export_dir(&app)?.join(format!("{EXPORT_PREFIX}{}.json", safe_id(&record.id)));
    let json = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("写文件失败:{e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command(async)]
pub fn export_serial_json(app: AppHandle, info: SerialInfo) -> Result<String, String> {
    let time = if info.collected_at.is_empty() {
        hwinfo::now_text()
    } else {
        info.collected_at.clone()
    };
    let path = export_dir(&app)?.join(format!("{SERIAL_EXPORT_PREFIX}{}.json", safe_id(&time)));
    let json = serde_json::to_vec_pretty(&info).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("写文件失败:{e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// 把界面画好的分享图(base64,可带 data URL 前缀)写到"下载"文件夹,返回文件路径
#[tauri::command(async)]
pub fn export_png(app: AppHandle, id: String, png_base64: String) -> Result<String, String> {
    let data = png_base64
        .split_once(',')
        .map_or(png_base64.as_str(), |(_, b)| b);
    // 上限 20 MiB（base64 膨胀约 4/3，这里按解码前长度先挡一次），避免异常输入撑爆内存
    const MAX_BASE64: usize = 28 * 1024 * 1024;
    if data.len() > MAX_BASE64 {
        return Err("图片数据过大".into());
    }
    let bytes = decode_base64(data).ok_or("图片数据格式不对")?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("图片数据不是 PNG".into());
    }
    let path = export_dir(&app)?.join(format!("{EXPORT_PREFIX}{}.png", safe_id(&id)));
    std::fs::write(&path, bytes).map_err(|e| format!("写文件失败:{e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// 客户端上传状态
#[derive(Serialize)]
pub struct AgentStatus {
    pub installed: bool,
    pub running: bool,
}

/// 关于页的版本和项目地址
#[derive(Serialize)]
pub struct AppInfo {
    pub version: String,
    pub edition: &'static str,
    pub repository: String,
    /// 历史记录存放目录
    pub data_dir: Option<String>,
    /// 当前进程是否以管理员权限运行
    pub elevated: bool,
    pub agent: AgentStatus,
}

#[tauri::command(async)]
pub fn app_info(app: AppHandle) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        edition: if cfg!(feature = "installed") {
            "installed"
        } else {
            "portable"
        },
        repository: env!("CARGO_PKG_REPOSITORY").into(),
        elevated: crate::elevate::is_elevated(),
        data_dir: history::dir_path(&app).map(|p| p.to_string_lossy().into_owned()),
        agent: agent_status(),
    }
}

fn agent_status() -> AgentStatus {
    AgentStatus {
        installed: false,
        running: furnace_agent::config::load_settings().is_ok(),
    }
}

/// 用系统默认方式打开后端写死的地址或目录
fn open_with_explorer(target: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    std::process::Command::new("explorer")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 用浏览器打开项目主页。只开这一个固定地址,前端传不了别的网址进来。
#[tauri::command]
pub fn open_repository() -> Result<(), String> {
    open_with_explorer(env!("CARGO_PKG_REPOSITORY"))
}

/// 显卡厂商 → 官方驱动下载页(中国站)。地址写死在这里,前端只能传厂商名
fn driver_page(vendor: &str) -> Option<&'static str> {
    match vendor.to_ascii_uppercase().as_str() {
        "NVIDIA" => Some("https://www.nvidia.cn/drivers/"),
        "AMD" => Some("https://www.amd.com/zh-cn/support/download/drivers.html"),
        // 英特尔的驱动与支持助理页面,能自动识别要装哪个
        "INTEL" => Some("https://www.intel.cn/content/www/cn/zh/support/detect.html"),
        _ => None,
    }
}

/// 用浏览器打开显卡厂商的官方驱动下载页
#[tauri::command]
pub fn open_driver_page(vendor: String) -> Result<(), String> {
    let url = driver_page(&vendor).ok_or_else(|| format!("没有 {vendor} 的驱动下载页"))?;
    open_with_explorer(url)
}

/// 在资源管理器里打开历史记录目录
#[tauri::command(async)]
pub fn open_data_dir(app: AppHandle) -> Result<(), String> {
    let dir = history::dir_path(&app).ok_or("找不到数据目录")?;
    open_with_explorer(dir)
}

/// 在资源管理器里选中刚导出的文件。只认导出目录里、本程序导出的文件,别的路径一律拒绝
#[tauri::command(async)]
pub fn reveal_path(app: AppHandle, path: String) -> Result<(), String> {
    let file = std::fs::canonicalize(&path).map_err(|_| "文件不存在")?;
    let dir = std::fs::canonicalize(export_dir(&app)?).map_err(|e| e.to_string())?;
    if !is_exported_file(&file, &dir) {
        return Err("只能打开导出的文件".into());
    }
    reveal(&file)
}

/// 文件在导出目录下,名字是本程序导出的格式
fn is_exported_file(file: &Path, export_dir: &Path) -> bool {
    file.parent() == Some(export_dir)
        && file
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(EXPORT_PREFIX) || n.starts_with(SERIAL_EXPORT_PREFIX))
}

#[cfg(windows)]
fn reveal(file: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    // canonicalize 在 Windows 上带 `\\?\` 前缀,explorer 不认,去掉;
    // UNC 路径的形式是 `\\?\UNC\server\share`,要还原成 `\\server\share` 才能打开
    let text = file.to_string_lossy();
    let text = match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_string(),
    };
    // 自己拼引号:标准库会把整个参数连 /select 一起加引号,explorer 就认不出 /select 了;
    // 路径里的空格、逗号都包在引号里
    std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{text}\""))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn reveal(_file: &Path) -> Result<(), String> {
    Err("只支持 Windows".into())
}

/// 标准 base64 解码(只给导出图片用,不为这点功能加依赖)
fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    // 末尾的 = 只是补位;中间出现 = 或者长度除 4 余 1 都不是合法的 base64
    let trimmed = s.trim().trim_end_matches('=');
    let clean: Vec<u8> = trimmed
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        let bytes = n.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len()]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_解码() {
        assert_eq!(decode_base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(decode_base64("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert_eq!(decode_base64("YWJj").unwrap(), b"abc");
        assert_eq!(decode_base64("YQ==").unwrap(), b"a");
        assert!(decode_base64("@@@@").is_none());
        // 中间夹着 = 、长度不对
        assert!(decode_base64("YQ==YWJj").is_none());
        assert!(decode_base64("YWJjZ").is_none());
    }

    #[test]
    fn 记录编号() {
        assert_eq!(record_id("2026-11-30 10:56:56"), "20261130-105656");
        assert_eq!(safe_id(r"..\..\evil"), "evil");
    }

    #[test]
    fn 驱动页() {
        assert!(driver_page("NVIDIA").is_some());
        assert!(driver_page("amd").is_some());
        assert!(driver_page("Intel").is_some());
        assert_eq!(driver_page("Microsoft"), None);
    }

    #[test]
    fn 只认导出的文件() {
        let dir = Path::new(r"C:\Users\a\Downloads");
        assert!(is_exported_file(
            &dir.join("炉大师-跑分-20261130-114730.png"),
            dir
        ));
        assert!(!is_exported_file(&dir.join("别的.png"), dir));
        assert!(is_exported_file(
            &dir.join("炉大师-序列码-20261130-114730.json"),
            dir
        ));
        assert!(!is_exported_file(
            Path::new(r"C:\Windows\炉大师-跑分-x.png"),
            dir
        ));
        assert!(!is_exported_file(
            &dir.join("炉大师-序列码-x.json"),
            Path::new(r"C:\Other")
        ));
    }
}
