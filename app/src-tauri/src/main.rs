// 发布版不弹控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod commands;
mod elevate;
mod history;
mod update;
mod upload;
mod webview2;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// 托盘「退出」用的命名事件：托盘进程置位，界面进程收到后正常退出。
const EXIT_EVENT: &str = "Local\\FurnaceAgentExit";

fn main() {
    if update::handle_update_helper() {
        return;
    }
    elevate::log(&format!(
        "启动 args={:?} 管理员={}",
        std::env::args().skip(1).collect::<Vec<_>>(),
        elevate::is_elevated()
    ));
    match furnace_agent::cli::dispatch() {
        furnace_agent::cli::Entry::Exit(0) => {
            elevate::log("dispatch 返回 0，当前进程不进入界面");
            return;
        }
        furnace_agent::cli::Entry::Exit(code) => {
            elevate::log(&format!("dispatch 返回 {code}，退出"));
            std::process::exit(code);
        }
        furnace_agent::cli::Entry::Gui => {}
    }
    // 先按需提权，再抢单实例：提权会重新拉起一个进程，
    // 如果这时已经持有互斥体，新进程会误判“已在运行”而直接退出。
    let minimized = std::env::args().any(|arg| arg == "--minimized");
    if !minimized && elevate::needed() {
        match elevate::relaunch() {
            // 管理员进程已经起来了，这一份立刻让位
            elevate::Elevation::Started => return,
            // 用户拒绝授权或提权被拦截：按普通权限继续，功能降级
            elevate::Elevation::Cancelled => {}
            elevate::Elevation::Failed(reason) => {
                elevate::log(&format!("提权未成功，按普通权限继续：{reason}"));
            }
        }
    }
    // 关窗口只是收进托盘,程序还在跑;用户再双击一次就会开出第二个实例。
    // 多开会重复采集/上传,还会互相锁住 exe,这里直接拦掉。
    if already_running() {
        notify_already_running();
        return;
    }
    let stop = start_uploader();
    run_gui(stop);
}

/// 用命名互斥体判断是否已有实例。先用 OpenMutex 探测,没有再创建并一直持有,
/// 进程退出时由系统回收。不用 GetLastError 判断,避免不同封装层清空 last error 的差异。
fn already_running() -> bool {
    #[cfg(windows)]
    {
        use std::time::Duration;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE,
        };
        use windows::core::HSTRING;

        // Local\ 作用域是当前登录会话,不需要额外权限;Global\ 会要求管理员特权。
        let name = HSTRING::from("Local\\furnace-clinet-single-instance");
        // 提权后的新进程可能比旧进程退出得更早，多等几次避免把自己判成重复实例
        let attempts =
            if std::env::args().any(|arg| arg.eq_ignore_ascii_case(elevate::ELEVATED_FLAG)) {
                5
            } else {
                1
            };
        for attempt in 0..attempts {
            if let Ok(handle) = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name) } {
                // 只用来探测,拿到就关掉,真正的持有者是第一个实例。
                unsafe { CloseHandle(handle) }.ok();
                return true;
            }
            if attempt + 1 < attempts {
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        if let Ok(handle) = unsafe { CreateMutexW(None, false, &name) } {
            // HANDLE 是 Copy,离开作用域不会 CloseHandle,互斥体自然活到进程退出。
            let _ = handle;
        }
        false
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn notify_already_running() {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MessageBoxW,
        };
        use windows::core::HSTRING;
        let text = HSTRING::from("炉大师已经在运行，请在任务栏右下角的系统托盘中打开。");
        let title = HSTRING::from("炉大师");
        unsafe {
            MessageBoxW(
                None,
                &text,
                &title,
                MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
            );
        }
    }
}

/// 绿色客户端:打开程序就在后台按配置上传,关闭程序即停止。
/// 返回的停止标志供托盘“退出”时优雅收尾。
fn start_uploader() -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let Ok(settings) = furnace_agent::config::load_settings() else {
        return stop;
    };
    let flag = Arc::clone(&stop);
    std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(furnace_agent::runtime::run_agent(settings, flag));
    });
    stop
}

/// 收进托盘：先走 Tauri 的 hide 同步内部状态，再补一次原生隐藏。
/// 托盘进程用 ShowWindow 还原窗口后 tao 仍记为“已隐藏”，此时 hide() 会判定无差异直接跳过，
/// 导致从托盘再次打开后关闭按钮失效。
fn hide_to_tray(window: &tauri::Window) {
    let _ = window.hide();
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// 等托盘“退出”的信号：收到后先停上报，再让 Tauri 走正常退出流程。
#[cfg(windows)]
fn spawn_exit_watcher(app: tauri::AppHandle, stop: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
        use windows::core::PCWSTR;

        let name: Vec<u16> = EXIT_EVENT
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let Ok(event) = (unsafe { CreateEventW(None, true, false, PCWSTR(name.as_ptr())) }) else {
            return;
        };
        unsafe { WaitForSingleObject(event, INFINITE) };
        unsafe {
            let _ = CloseHandle(event);
        }
        stop.store(true, Ordering::Relaxed);
        // 给上报线程一点收尾时间，再退出
        std::thread::sleep(std::time::Duration::from_millis(300));
        app.exit(0);
    });
}

#[cfg(not(windows))]
fn spawn_exit_watcher(_app: tauri::AppHandle, _stop: Arc<AtomicBool>) {}

fn run_gui(stop: Arc<AtomicBool>) {
    use tauri::Manager;
    let result = tauri::Builder::default()
        .manage(commands::BenchState::default())
        .setup(move |app| {
            if !std::env::args().any(|arg| arg == "--minimized")
                && let Some(window) = app.get_webview_window("main")
            {
                let _ = window.show();
            }
            spawn_exit_watcher(app.handle().clone(), Arc::clone(&stop));
            Ok(())
        })
        // 最小化或点关闭都收进托盘；只有托盘菜单的“退出”才结束程序
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                hide_to_tray(window);
            }
            tauri::WindowEvent::Resized(size) => {
                // 最小化时客户区变为 0×0；用 is_minimized 区分启动/还原时的尺寸事件
                if (size.width == 0 || size.height == 0) && window.is_minimized().unwrap_or(false) {
                    hide_to_tray(window);
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_hardware_info,
            commands::get_serial_info,
            commands::upload_status,
            commands::upload_inventory,
            commands::hardware_text,
            commands::list_disks_for_bench,
            commands::list_gpus_for_bench,
            commands::precheck,
            commands::start_benchmark,
            commands::cancel_benchmark,
            commands::bench_status,
            commands::list_history,
            commands::delete_history,
            commands::export_json,
            commands::export_serial_json,
            commands::export_png,
            commands::reveal_path,
            commands::app_info,
            commands::open_repository,
            commands::open_driver_page,
            commands::open_data_dir,
            update::check_update,
            update::prepare_update,
            update::install_update,
            update::open_release_page,
            autostart::autostart_enabled,
            autostart::set_autostart,
        ])
        .run(tauri::generate_context!());
    // 没有控制台,出错不能无声闪退:弹窗说明。缺 WebView2 是最常见的原因,单独提示去装
    if let Err(e) = result {
        webview2::report_startup_error(&e.to_string());
    }
}
