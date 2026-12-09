#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub enum Entry {
    Exit(i32),
    Gui,
}

pub fn dispatch() -> Entry {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.first().map(String::as_str) {
        Some("--tray") => match crate::tray::run() {
            Ok(()) => Entry::Exit(0),
            Err(error) => {
                eprintln!("托盘启动失败：{error}");
                Entry::Exit(1)
            }
        },
        Some("version" | "--version" | "-V") => {
            println!("furnace-clinet {}", env!("CARGO_PKG_VERSION"));
            Entry::Exit(0)
        }
        Some("help" | "--help" | "-h") => {
            print_help();
            Entry::Exit(0)
        }
        None | Some("--elevated" | "--minimized" | "--skip-pending-update") => {
            // --elevated 是提升权限后重新拉起的自己，同样进界面
            // 已有窗口（包括收进托盘的）时直接还原并退出，避免重复实例
            let silent = arguments.iter().any(|arg| arg == "--minimized");
            if if silent {
                gui_running()
            } else {
                focus_existing_window()
            } {
                return Entry::Exit(0);
            }
            spawn_tray(silent);
            Entry::Gui
        }
        _ => {
            print_help();
            Entry::Exit(2)
        }
    }
}

fn print_help() {
    println!(
        "炉大师 {}\n\
         用法：\n\
         \x20 furnace-clinet            打开界面并在后台按配置上传（即开即用，无需安装）\n\
         \x20 furnace-clinet --tray     仅启动通知区域图标\n\
         \x20 furnace-clinet --elevated 以管理员权限运行时由提权流程自动追加\n\
         \x20 furnace-clinet version\n\
         关闭窗口只会收进托盘；从托盘菜单“退出”才会结束程序并停止上报。\n\
         绿色单文件，不需要安装或服务；可在关于页选择登录启动。",
        env!("CARGO_PKG_VERSION")
    );
}

#[cfg(windows)]
fn spawn_tray(silent: bool) {
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let mut command = Command::new(executable);
    command.arg("--tray");
    if silent {
        command.arg("--silent");
    }
    let _ = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

#[cfg(not(windows))]
fn spawn_tray(_silent: bool) {}

#[cfg(windows)]
struct WindowSearch {
    found: Option<windows::Win32::Foundation::HWND>,
}

#[cfg(windows)]
unsafe extern "system" fn find_window_proc(
    window: windows::Win32::Foundation::HWND,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::core::BOOL {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    use windows::core::BOOL;

    let search = unsafe { &mut *(lparam.0 as *mut WindowSearch) };
    let mut buffer = [0u16; 128];
    let length = unsafe { GetWindowTextW(window, &mut buffer) };
    if length > 0 && String::from_utf16_lossy(&buffer[..length as usize]) == "炉大师" {
        search.found = Some(window);
        return BOOL(0);
    }
    BOOL(1)
}

#[cfg(windows)]
fn find_main_window() -> Option<windows::Win32::Foundation::HWND> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;

    let mut search = WindowSearch { found: None };
    unsafe {
        let _ = EnumWindows(
            Some(find_window_proc),
            LPARAM(&mut search as *mut WindowSearch as isize),
        );
    }
    search.found
}

/// 找到并还原主窗口（包括已收进托盘、不可见的窗口）。
#[cfg(windows)]
pub fn focus_existing_window() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };

    let Some(window) = find_main_window() else {
        return false;
    };
    unsafe {
        // hide() 收进托盘的窗口不是最小化状态，先 SW_SHOW 保证重新可见，再还原窗口
        let _ = ShowWindow(window, SW_SHOW);
        let _ = ShowWindow(window, SW_RESTORE);
        let _ = SetForegroundWindow(window);
    }
    true
}

#[cfg(not(windows))]
pub fn focus_existing_window() -> bool {
    false
}

/// 界面进程是否还在运行（托盘“退出”时用来等它收尾）。
#[cfg(windows)]
pub fn gui_running() -> bool {
    find_main_window().is_some()
}

#[cfg(not(windows))]
pub fn gui_running() -> bool {
    false
}
