use crate::Config;
use std::path::Path;

fn command(program: &str, args: &[&std::ffi::OsStr]) -> Result<(), String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let status = cmd
        .status()
        .map_err(|e| format!("运行 {program} 失败：{e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} 执行失败（{status}）"))
    }
}

fn prepare_directory(dir: &Path, settings: &Config) -> Result<std::path::PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建agnet目录失败：{e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("保护agnet目录失败：{e}"))?;
    }
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        command(
            "icacls.exe",
            &[
                dir.as_os_str(),
                OsStr::new("/inheritance:r"),
                OsStr::new("/grant:r"),
                OsStr::new("*S-1-5-18:(OI)(CI)F"),
                OsStr::new("*S-1-5-32-544:(OI)(CI)F"),
            ],
        )?;
    }
    let config = dir.join("probe.json");
    if config.exists() {
        let existing: Config =
            serde_json::from_slice(&std::fs::read(&config).map_err(|_| "无法读取现有配置")?)
                .map_err(|_| "现有配置无效")?;
        if existing.server_url != settings.server_url || existing.token != settings.token {
            return Err("agnet配置已存在且不同；请先备份并手动调整配置".into());
        }
    } else {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&config)
            .map_err(|e| format!("创建配置失败：{e}"))?;
        use std::io::Write;
        file.write_all(&serde_json::to_vec(settings).map_err(|e| e.to_string())?)
            .map_err(|e| format!("保存配置失败：{e}"))?;
    }
    let binary = dir.join(if cfg!(windows) {
        "furnace-agnet.exe"
    } else {
        "furnace-probe"
    });
    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    if binary.exists() {
        let old = std::fs::read(&binary).map_err(|e| format!("读取已有agnet失败：{e}"))?;
        let new = std::fs::read(&current).map_err(|e| format!("读取当前agnet失败：{e}"))?;
        if old != new {
            return Err("已有agnet程序与当前版本不同；请先备份并移除旧程序".into());
        }
    } else {
        std::fs::copy(current, &binary).map_err(|e| format!("复制agnet失败：{e}"))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    Ok(binary)
}

#[cfg(target_os = "linux")]
pub fn install(settings: &Config) -> Result<(), String> {
    use std::ffi::OsStr;
    let service_path = Path::new("/etc/systemd/system/furnace-probe.service");
    if service_path.exists() {
        return Err("systemd 服务已存在；请先卸载现有服务".into());
    }
    let dir = crate::config_dir()?;
    let binary = prepare_directory(&dir, settings)?;
    let text = format!(
        "[Unit]\nDescription=Furnace EE Probe\nWants=network-online.target\nAfter=network-online.target\n[Service]\nType=simple\nExecStart=\"{}\" run\nRestart=always\nRestartSec=15\n[Install]\nWantedBy=multi-user.target\n",
        binary.display()
    );
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(service_path)
        .map_err(|e| format!("创建 systemd 服务失败：{e}"))?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    command("systemctl", &[OsStr::new("daemon-reload")])?;
    command(
        "systemctl",
        &[
            OsStr::new("enable"),
            OsStr::new("--now"),
            OsStr::new("furnace-probe.service"),
        ],
    )?;
    println!("agnet服务已安装并设置开机启动");
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn install(settings: &Config) -> Result<(), String> {
    use std::ffi::OsStr;
    let plist = Path::new("/Library/LaunchDaemons/dev.furnace.ee.probe.plist");
    if plist.exists() {
        return Err("launchd 服务已存在；请先卸载现有服务".into());
    }
    let dir = crate::config_dir()?;
    let binary = prepare_directory(&dir, settings)?;
    // 路径由程序固定生成，不包含用户输入。
    let binary = binary
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\"><plist version=\"1.0\"><dict><key>Label</key><string>dev.furnace.ee.probe</string><key>ProgramArguments</key><array><string>{binary}</string><string>run</string></array><key>RunAtLoad</key><true/><key>KeepAlive</key><true/><key>ThrottleInterval</key><integer>15</integer></dict></plist>"
    );
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(plist)
        .map_err(|e| format!("创建 launchd 配置失败：{e}"))?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    command(
        "/bin/launchctl",
        &[
            OsStr::new("bootstrap"),
            OsStr::new("system"),
            plist.as_os_str(),
        ],
    )?;
    println!("agnet服务已安装并设置开机启动");
    Ok(())
}

#[cfg(windows)]
pub fn install(settings: &Config) -> Result<(), String> {
    use std::ffi::{OsStr, OsString};
    let dir = crate::config_dir()?;
    let binary = prepare_directory(&dir, settings)?;
    let mut bin_path = OsString::from("\"");
    bin_path.push(binary.as_os_str());
    bin_path.push("\" --service");
    command(
        "sc.exe",
        &[
            OsStr::new("create"),
            OsStr::new("FurnaceEEAgnet"),
            OsStr::new("binPath="),
            bin_path.as_os_str(),
            OsStr::new("start="),
            OsStr::new("auto"),
            OsStr::new("DisplayName="),
            OsStr::new("Furnace EE Agnet"),
        ],
    )?;
    command(
        "sc.exe",
        &[OsStr::new("start"), OsStr::new("FurnaceEEAgnet")],
    )?;
    println!("agnet服务已安装并设置开机启动");
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn install(_settings: &Config) -> Result<(), String> {
    Err("当前系统不支持服务安装".into())
}

#[cfg(target_os = "linux")]
pub fn uninstall() -> Result<(), String> {
    use std::ffi::OsStr;
    command(
        "systemctl",
        &[
            OsStr::new("disable"),
            OsStr::new("--now"),
            OsStr::new("furnace-probe.service"),
        ],
    )?;
    std::fs::remove_file("/etc/systemd/system/furnace-probe.service").map_err(|e| e.to_string())?;
    command("systemctl", &[OsStr::new("daemon-reload")])?;
    println!("服务已移除；配置和agnet编号保留在 /var/lib/furnace-probe");
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn uninstall() -> Result<(), String> {
    use std::ffi::OsStr;
    let path = Path::new("/Library/LaunchDaemons/dev.furnace.ee.probe.plist");
    command(
        "/bin/launchctl",
        &[
            OsStr::new("bootout"),
            OsStr::new("system"),
            path.as_os_str(),
        ],
    )?;
    std::fs::remove_file(path).map_err(|e| e.to_string())?;
    println!("服务已移除；配置和agnet编号保留在系统数据目录");
    Ok(())
}

#[cfg(windows)]
pub fn uninstall() -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::process::CommandExt;
    let stop = std::process::Command::new("sc.exe")
        .args(["stop", "FurnaceEEAgnet"])
        .creation_flags(0x0800_0000)
        .status()
        .map_err(|e| format!("停止服务失败：{e}"))?;
    if !stop.success() && stop.code() != Some(1062) {
        return Err(format!("停止服务失败：{stop}"));
    }
    command(
        "sc.exe",
        &[OsStr::new("delete"), OsStr::new("FurnaceEEAgnet")],
    )?;
    println!("服务已移除；配置和agnet编号保留在agnet安装目录");
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn uninstall() -> Result<(), String> {
    Err("当前系统不支持服务卸载".into())
}

#[cfg(windows)]
pub fn windows_service() -> Result<(), String> {
    windows_service::service_dispatcher::start("FurnaceEEAgnet", ffi_service_main)
        .map_err(|e| format!("连接 Windows 服务管理器失败：{e}"))
}

#[cfg(windows)]
windows_service::define_windows_service!(ffi_service_main, service_main);

#[cfg(windows)]
fn service_main(_args: Vec<std::ffi::OsString>) {
    use std::sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::Duration;
    use windows_service::service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let handle = Arc::new(OnceLock::<
        windows_service::service_control_handler::ServiceStatusHandle,
    >::new());
    let event_handle = Arc::clone(&handle);
    let Ok(status) =
        service_control_handler::register("FurnaceEEAgnet", move |event| match event {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                flag.store(true, Ordering::Relaxed);
                if let Some(status) = event_handle.get() {
                    let _ = status.set_service_status(ServiceStatus {
                        service_type: ServiceType::OWN_PROCESS,
                        current_state: ServiceState::StopPending,
                        controls_accepted: ServiceControlAccept::empty(),
                        exit_code: ServiceExitCode::Win32(0),
                        checkpoint: 1,
                        wait_hint: Duration::from_secs(30),
                        process_id: None,
                    });
                }
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        })
    else {
        return;
    };
    let _ = handle.set(status);
    let state = |current_state, controls_accepted, code| ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state,
        controls_accepted,
        exit_code: ServiceExitCode::Win32(code),
        checkpoint: 0,
        wait_hint: Duration::ZERO,
        process_id: None,
    };
    if status
        .set_service_status(state(
            ServiceState::Running,
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
            0,
        ))
        .is_err()
    {
        return;
    }
    let result = crate::run(stop);
    if let Err(error) = &result {
        crate::log(&format!("服务运行失败：{error}"));
    }
    let _ = status.set_service_status(state(
        ServiceState::Stopped,
        ServiceControlAccept::empty(),
        if result.is_ok() { 0 } else { 1 },
    ));
}
