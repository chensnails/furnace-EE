//! Windows 采集实现。每一项一个线程并行跑,各自初始化 COM / 打开 WMI 连接,互不影响;
//! 总共最多等 [`TIMEOUT`],没回来的项记"读取超时"。

mod ata;
mod board;
mod cpu;
mod device;
pub(crate) mod devices;
pub(crate) mod disk;
mod display;
mod gpu;
mod memory;
pub(crate) mod netapi;
mod nvme;
mod os;
pub(crate) mod power;
mod serial;
mod software;
pub(crate) mod telemetry;
mod util;
mod wifi;

use crate::{CollectError, HardwareInfo};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) use serial::collect as collect_serial_info;
pub use util::local_time_text;

type SectionResult<T> = Result<T, String>;

/// 从开始采集算起最多等这么久;某项 WMI 查询卡住时其余项照常出结果。
/// 慢机器上 WMI 初始化本身就要 1~2 秒,2 秒会把网卡/补丁这类正常查询误判成超时。
const TIMEOUT: Duration = Duration::from_secs(5);

/// 一项采集线程发回来的结果(线程 panic 也会被接住发回来)
type Sent<T> = std::thread::Result<SectionResult<T>>;

pub fn collect() -> HardwareInfo {
    let start = Instant::now();
    let deadline = start + TIMEOUT;
    let mut info = HardwareInfo {
        collected_at: util::local_time_text(),
        ..Default::default()
    };
    let mut errors: Vec<CollectError> = Vec::new();

    let cpu = spawn(cpu::collect);
    let board = spawn(board::collect);
    let memory = spawn(memory::collect);
    let gpus = spawn(gpu::collect);
    let disks = spawn(disk::collect);
    let displays = spawn(display::collect);
    let os = spawn(os::collect);
    let battery = spawn(power::collect_battery);
    let computer = spawn(devices::collect_computer);
    let network = spawn(netapi::collect);
    let audio = spawn(devices::collect_audio);
    let installed_programs = spawn(software::collect_installed_programs);
    let appx_programs = spawn(software::collect_appx_programs);
    let hotfixes = spawn(software::collect_hotfixes);

    info.cpu = take("处理器", cpu, deadline, &mut errors);
    info.motherboard = take("主板", board, deadline, &mut errors);
    info.memory = take("内存", memory, deadline, &mut errors);
    info.gpus = take("显卡", gpus, deadline, &mut errors).unwrap_or_default();
    info.disks = take("硬盘", disks, deadline, &mut errors).unwrap_or_default();
    info.displays = take("显示器", displays, deadline, &mut errors).unwrap_or_default();
    info.os = take("系统", os, deadline, &mut errors);
    // 电池:Ok(None) 是台式机没电池,不算错误
    info.battery = take("电池", battery, deadline, &mut errors).flatten();
    // 组装机没有整机型号,Ok(None) 不算错误
    info.computer = take("整机", computer, deadline, &mut errors).flatten();
    info.network = take("网卡", network, deadline, &mut errors).unwrap_or_default();
    info.audio = take("声卡", audio, deadline, &mut errors).unwrap_or_default();
    let registry_programs =
        take("已安装程序", installed_programs, deadline, &mut errors).unwrap_or_default();
    let has_registry = !registry_programs.is_empty();
    let appx_programs = take("商店应用", appx_programs, deadline, &mut errors).unwrap_or_default();
    let has_appx = !appx_programs.is_empty();
    info.installed_programs = registry_programs;
    info.installed_programs.extend(appx_programs);
    info.hotfixes = take("系统更新", hotfixes, deadline, &mut errors).unwrap_or_default();

    info.collection_status = [
        ("处理器", info.cpu.is_some()),
        ("主板", info.motherboard.is_some()),
        ("内存", info.memory.is_some()),
        ("显卡", !info.gpus.is_empty()),
        ("硬盘", !info.disks.is_empty()),
        ("显示器", !info.displays.is_empty()),
        ("系统", info.os.is_some()),
        ("电池", info.battery.is_some()),
        ("整机", info.computer.is_some()),
        ("网卡", !info.network.is_empty()),
        ("声卡", !info.audio.is_empty()),
        ("已安装程序", has_registry),
        ("商店应用", has_appx),
        ("系统更新", !info.hotfixes.is_empty()),
    ]
    .into_iter()
    .map(|(section, has_data)| crate::model::collection_status(section, has_data, &errors))
    .collect();
    let disks_with_health = info
        .disks
        .iter()
        .filter(|disk| disk.health_detail.is_some())
        .count();
    let disk_health_state = if info.disks.is_empty() || disks_with_health == 0 {
        "empty"
    } else if disks_with_health < info.disks.len() {
        "partial"
    } else {
        "success"
    };
    info.collection_status.push(crate::CollectionStatus {
        section: "硬盘健康数据".into(),
        state: disk_health_state.into(),
        detail: Some(format!(
            "{disks_with_health}/{} 块磁盘提供健康计数；其余磁盘可能受控制器、固件或权限限制",
            info.disks.len()
        )),
    });
    info.errors = errors;
    info.elapsed_ms = start.elapsed().as_millis() as u64;
    info
}

/// 起一个独立线程跑一项采集。超时的线程不等也不杀,放着自己跑完(各自持有 COM,不共享状态)。
fn spawn<T: Send + 'static>(f: fn() -> SectionResult<T>) -> Receiver<Sent<T>> {
    let (tx, rx) = mpsc::channel();
    static ACTIVE: OnceLock<Mutex<std::collections::HashSet<usize>>> = OnceLock::new();
    let active = ACTIVE.get_or_init(|| Mutex::new(std::collections::HashSet::new()));
    let key = f as usize;
    let acquired = active
        .lock()
        .map(|mut running| running.insert(key))
        .unwrap_or(false);
    if !acquired {
        let _ = tx.send(Ok(Err("上次采集仍在执行，本次跳过".into())));
        return rx;
    }
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(f);
        if let Ok(mut running) = active.lock() {
            running.remove(&key);
        }
        let _ = tx.send(result);
    });
    rx
}

/// 收一项的结果:采集函数返回错误、线程 panic、超时都只记错误,这一项当作未知。
///
/// 先 `try_recv` 再看时间:并发采集时前面的项可能把总超时耗完,但后面的线程其实
/// 早就跑完、结果就躺在通道里。只看剩余时间会把已经拿到的数据白白丢掉,这正是
/// “网卡/补丁偶发读取失败”的来源之一。
fn take<T>(
    section: &str,
    rx: Receiver<Sent<T>>,
    deadline: Instant,
    errors: &mut Vec<CollectError>,
) -> Option<T> {
    let ready = match rx.try_recv() {
        Ok(value) => Some(value),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => {
            errors.push(CollectError {
                section: section.into(),
                message: "采集线程崩溃".into(),
            });
            return None;
        }
    };
    let message = match ready {
        Some(Ok(Ok(v))) => return Some(v),
        Some(Ok(Err(e))) => e,
        Some(Err(panic)) => panic_text(panic),
        None => match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Ok(Ok(v))) => return Some(v),
            Ok(Ok(Err(e))) => e,
            Ok(Err(panic)) => panic_text(panic),
            Err(RecvTimeoutError::Timeout) => "读取超时".into(),
            Err(RecvTimeoutError::Disconnected) => "采集线程崩溃".into(),
        },
    };
    errors.push(CollectError {
        section: section.into(),
        message,
    });
    None
}

fn panic_text(panic: Box<dyn std::any::Any + Send>) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "采集线程崩溃".into())
}
