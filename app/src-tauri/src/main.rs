// 发布版不弹控制台窗口。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod elevate;
mod history;
mod webview2;

fn main() {
    if elevate::needed() {
        match elevate::relaunch() {
            elevate::Elevation::Started => return,
            elevate::Elevation::Cancelled => {}
            elevate::Elevation::Failed(reason) => elevate::log(&format!("提权未成功：{reason}")),
        }
    }
    let result = tauri::Builder::default()
        .manage(commands::BenchState::default())
        .invoke_handler(tauri::generate_handler![
            commands::get_hardware_info,
            commands::get_serial_info,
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
            commands::open_data_dir,
        ])
        .run(tauri::generate_context!());
    if let Err(error) = result {
        webview2::report_startup_error(&error.to_string());
    }
}
