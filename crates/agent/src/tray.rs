use windows::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, SetEvent};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, HICON, IDI_APPLICATION,
    LR_DEFAULTCOLOR, LoadIconW, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    SW_SHOWNORMAL, SetForegroundWindow, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
    WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};
use windows::core::PCWSTR;

const TRAY_CALLBACK: u32 = WM_APP + 1;
const MENU_APP: u32 = 1;
const MENU_EXIT: u32 = 2;
/// 与界面进程约定的退出事件：托盘置位，界面进程收到后停上报并正常退出。
const EXIT_EVENT: &str = "Local\\FurnaceAgentExit";
const ICON_BYTES: &[u8] = include_bytes!("../assets/icon.ico");

pub fn run() -> Result<(), String> {
    let Some(_mutex) = single_instance()? else {
        return Ok(());
    };
    let icon = load_icon()?;
    let instance =
        unsafe { GetModuleHandleW(None) }.map_err(|error| format!("获取模块句柄失败：{error}"))?;
    let class_name = wide("FurnaceAgentTrayWindow");
    let window_name = wide("炉大师遥测代理");
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("注册托盘窗口类失败".into());
    }
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(window_name.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
    .map_err(|error| format!("创建托盘窗口失败：{error}"))?;

    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: if std::env::args().any(|arg| arg == "--silent") {
            NIF_MESSAGE | NIF_ICON | NIF_TIP
        } else {
            NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_INFO
        },
        uCallbackMessage: TRAY_CALLBACK,
        hIcon: icon,
        dwInfoFlags: NIIF_INFO,
        ..Default::default()
    };
    copy_wide(&mut data.szTip, "炉大师 · 双击显示窗口");
    copy_wide(&mut data.szInfo, "炉大师正在运行，关闭窗口后从托盘打开");
    copy_wide(&mut data.szInfoTitle, "炉大师");
    if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
        return Err("添加托盘图标失败".into());
    }

    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(window);
    }
    Ok(())
}

fn single_instance() -> Result<Option<HANDLE>, String> {
    let name = wide("Local\\FurnaceAgentTray");
    // 成功路径的 LastError 未定义，先清零，避免读到之前调用遗留的 183 误判为已在运行
    unsafe { windows::Win32::Foundation::SetLastError(ERROR_SUCCESS) };
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }
        .map_err(|error| format!("创建托盘互斥量失败：{error}"))?;
    if std::io::Error::last_os_error().raw_os_error() == Some(183) {
        return Ok(None);
    }
    Ok(Some(handle))
}

fn load_icon() -> Result<HICON, String> {
    if let Some(icon) = unsafe { icon_from_embedded() } {
        return Ok(icon);
    }
    unsafe { LoadIconW(None, IDI_APPLICATION) }
        .map_err(|error| format!("加载托盘图标失败：{error}"))
}

unsafe fn icon_from_embedded() -> Option<HICON> {
    if ICON_BYTES.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([ICON_BYTES[4], ICON_BYTES[5]]) as usize;
    let mut candidates = Vec::new();
    for index in 0..count {
        let entry = 6 + index * 16;
        let Some(header) = ICON_BYTES.get(entry..entry + 16) else {
            break;
        };
        let width = header[0];
        let size = u32::from_le_bytes(header[8..12].try_into().ok()?) as usize;
        let start = u32::from_le_bytes(header[12..16].try_into().ok()?) as usize;
        if start
            .checked_add(size)
            .is_none_or(|end| end > ICON_BYTES.len())
        {
            continue;
        }
        let rank = if width == 32 {
            0
        } else if matches!(width, 16 | 24 | 48) {
            1
        } else {
            2
        };
        candidates.push((rank, width, start, size));
    }
    candidates.sort_by_key(|(rank, _, _, _)| *rank);
    for (_, width, start, size) in candidates {
        let side = if width == 0 { 256 } else { i32::from(width) };
        let image = &ICON_BYTES[start..start + size];
        let is_png = image.starts_with(&[0x89, b'P', b'N', b'G']);
        let (cx, cy) = if is_png { (0, 0) } else { (side, side) };
        if let Ok(icon) =
            unsafe { CreateIconFromResourceEx(image, true, 0x0003_0000, cx, cy, LR_DEFAULTCOLOR) }
        {
            return Some(icon);
        }
    }
    None
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_COMMAND => {
            match (wparam.0 & 0xffff) as u32 {
                MENU_APP => open_app(),
                MENU_EXIT => exit_app(),
                _ => {}
            }
            LRESULT(0)
        }
        message if message == TRAY_CALLBACK => {
            match (lparam.0 & 0xffff) as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => open_app(),
                WM_RBUTTONUP => show_menu(window),
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn show_menu(window: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let app = wide("打开炉大师");
        let exit = wide("退出");
        let _ = AppendMenuW(menu, MF_STRING, MENU_APP as usize, PCWSTR(app.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT as usize, PCWSTR(exit.as_ptr()));
        let mut point = Default::default();
        if GetCursorPos(&mut point).is_ok() {
            let _ = SetForegroundWindow(window);
            let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, point.x, point.y, None, window, None);
            let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        }
        let _ = DestroyMenu(menu);
    }
}

/// 托盘“退出”：通知界面进程停上报并正常退出，然后自己收尾（删图标、结束消息循环）。
/// 不直接 TerminateProcess，让窗口关闭、配置落盘、上传线程都有机会收尾。
fn exit_app() {
    signal_exit();
    // 等界面进程真正退出，最多 3 秒；超时也不强杀，避免丢数据
    for _ in 0..30 {
        if !crate::cli::gui_running() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // 结束消息循环：run() 末尾会 NIM_DELETE 删掉托盘图标
    unsafe { PostQuitMessage(0) };
}

fn signal_exit() {
    let name = wide(EXIT_EVENT);
    let Ok(event) = (unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) })
    else {
        return;
    };
    unsafe {
        let _ = SetEvent(event);
        let _ = CloseHandle(event);
    }
}

fn open_app() {
    // 窗口最小化到托盘后进程仍在，优先还原已有窗口，避免出现第二个实例
    if crate::cli::focus_existing_window() {
        return;
    }
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let operation = wide("open");
    let file = wide(&executable.to_string_lossy());
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(operation.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_wide(target: &mut [u16], value: &str) {
    let encoded: Vec<u16> = value
        .encode_utf16()
        .take(target.len().saturating_sub(1))
        .collect();
    target[..encoded.len()].copy_from_slice(&encoded);
}
