mod api;
mod assets;
mod config;
mod db;
mod db_pool;
mod error;
mod identity;
mod ipam;
mod linkage;
mod maintenance;
mod monitor;
mod nms;
mod subsystems;
mod update;

use api::{AppState, router};
use config::LoadedConfig;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("炉大师收集端启动失败：{error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let mut arguments = std::env::args_os().skip(1);
    let config_path = arguments.next().map(PathBuf::from);
    if arguments.next().is_some() {
        return Err("用法：furnace-server [配置文件路径]".into());
    }
    serve(config_path.as_deref()).await
}

async fn serve(config_path: Option<&Path>) -> Result<(), String> {
    let overrides = config::Overrides {
        token: env_value("FURNACE_SERVER_TOKEN")?,
        admin_user: env_value("FURNACE_ADMIN_USER")?,
        admin_password: env_value("FURNACE_ADMIN_PASSWORD")?,
        epandian_app_id: env_value("FURNACE_EPANDIAN_APP_ID")?,
        epandian_app_secret: env_value("FURNACE_EPANDIAN_APP_SECRET")?,
        it_root_category_code: env_value("FURNACE_IT_ROOT_CATEGORY_CODE")?,
        person_lookup_url: env_value("FURNACE_PERSON_LOOKUP_URL")?,
    };
    let loaded = config::load(config_path, overrides)?;
    let bind: SocketAddr = loaded
        .config
        .bind
        .parse()
        .map_err(|_| "配置文件 bind 无效".to_string())?;
    let database_path = PathBuf::from(&loaded.config.database);
    if let Some(parent) = database_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("无法创建数据库目录 {}：{error}", parent.display()))?;
    }
    let connection = db::open(&database_path).map_err(|error| {
        format!(
            "无法打开数据库 {}：{}",
            database_path.display(),
            error.message
        )
    })?;
    let it_assets = assets::ItAssetsConfig::from_config(&loaded.config);
    let nms_runtime = nms::NmsRuntime::init(&nms::key_path_for(&database_path))?;
    let state = AppState::new(
        connection,
        loaded.token_hash(),
        loaded.admin_hash(),
        it_assets,
        nms_runtime,
    );
    ipam::start_scheduler(state.clone());
    nms::start_scheduler(state.clone());
    assets::start_scheduler(state.clone());
    linkage::start_scheduler(state.clone());
    maintenance::start_scheduler(state.clone());
    monitor::start(state.clone());
    // 旧设备级匹配保留为历史；新的部件关联由管理员核对确认。
    let app = router(state);
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|error| format!("无法监听 {bind}：{error}"))?;
    let address = listener.local_addr().map_err(|error| error.to_string())?;
    print_startup(&loaded, address);

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|error| format!("HTTP 服务运行失败：{error}"))
}

fn env_value(name: &str) -> Result<Option<String>, String> {
    std::env::var_os(name)
        .map(|value| {
            value
                .into_string()
                .map_err(|_| format!("{name} 必须是有效 UTF-8"))
        })
        .transpose()
        .map(|value| value.filter(|text| !text.is_empty()))
}

fn print_startup(loaded: &LoadedConfig, address: SocketAddr) {
    println!("炉大师收集端已启动：http://{address}");
    println!("管理端登录用户名：{}", loaded.config.admin_user);
    if loaded.admin_password_generated {
        if let Some(password) = &loaded.config.admin_password {
            println!("管理端登录密码：{password}");
        }
        println!("请妥善保管密码；密码已写入服务端配置文件。");
    } else {
        println!("管理端登录密码已保存在服务端配置文件。");
    }
    if loaded.generated {
        if loaded.token_overridden {
            println!("客户端上传令牌来自 FURNACE_SERVER_TOKEN 环境变量。");
        } else {
            println!("客户端上传令牌：{}", loaded.config.token);
        }
    }
    println!("请在管理界面的 agnet 管理中创建密钥和安装命令。");
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            eprintln!("无法注册 Ctrl+C 监听：{error}");
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => eprintln!("无法注册 SIGTERM 监听：{error}"),
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    println!("\n正在停止炉大师收集端…");
}
