//! 当前用户的 Windows 登录启动项；不会创建系统服务。

#[cfg(windows)]
fn reg(args: &[&std::ffi::OsStr]) -> Result<std::process::Output, String> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("reg.exe")
        .args(args)
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| format!("访问 Windows 启动项失败：{e}"))
}

#[tauri::command]
pub fn autostart_enabled() -> Result<bool, String> {
    if !cfg!(feature = "installed") {
        return Ok(false);
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
        use windows::core::w;
        let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let name = w!("FurnaceEE");
        let mut size = 0u32;
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut size),
            )
        };
        if result == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if result != ERROR_SUCCESS || size > 65536 || !size.is_multiple_of(2) {
            return Err("无法读取登录启动项".into());
        }
        let mut value = vec![0u16; size as usize / 2];
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                RRF_RT_REG_SZ,
                None,
                Some(value.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if result != ERROR_SUCCESS {
            return Err("无法读取登录启动项".into());
        }
        let value = String::from_utf16_lossy(&value)
            .trim_end_matches('\0')
            .to_lowercase();
        let path = std::env::current_exe().map_err(|e| format!("无法获取程序路径：{e}"))?;
        let expected = format!("\"{}\" --minimized", path.to_string_lossy()).to_lowercase();
        Ok(value == expected)
    }
    #[cfg(not(windows))]
    {
        Ok(false)
    }
}

#[tauri::command]
pub fn set_autostart(enabled: bool) -> Result<bool, String> {
    if !cfg!(feature = "installed") {
        return Err("便携版不支持登录启动，请使用安装版".into());
    }
    #[cfg(windows)]
    {
        use std::ffi::{OsStr, OsString};
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let mut args: Vec<OsString> = if enabled {
            let path = std::env::current_exe().map_err(|e| format!("无法获取程序路径：{e}"))?;
            let mut value = OsString::from("\"");
            value.push(path.as_os_str());
            value.push("\" --minimized");
            vec![
                "add".into(),
                key.into(),
                "/v".into(),
                "FurnaceEE".into(),
                "/t".into(),
                "REG_SZ".into(),
                "/d".into(),
                value,
                "/f".into(),
            ]
        } else {
            vec![
                "delete".into(),
                key.into(),
                "/v".into(),
                "FurnaceEE".into(),
                "/f".into(),
            ]
        };
        let refs: Vec<&OsStr> = args.iter_mut().map(|arg| arg.as_os_str()).collect();
        let output = reg(&refs)?;
        if !output.status.success() {
            if !enabled && !autostart_enabled()? {
                return Ok(false);
            }
            return Err("无法修改当前用户的登录启动项".into());
        }
        Ok(enabled)
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("当前平台不支持 Windows 登录启动".into())
    }
}
