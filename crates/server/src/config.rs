use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::Write;
use std::net::SocketAddr;
use std::path::Path;

const DEFAULT_CONFIG: &str = "furnace-server.json";
const MIN_TOKEN_CHARS: usize = 16;
const MAX_TOKEN_CHARS: usize = 256;
const MIN_PASSWORD_CHARS: usize = 8;

#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub bind: String,
    pub database: String,
    /// 服务端 API 令牌。
    pub token: String,
    /// Dashboard 登录用户名。
    #[serde(default = "default_admin_user")]
    pub admin_user: String,
    /// Dashboard 登录密码；留空时首次启动自动生成。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin_password: Option<String>,
    /// 易盘点开放平台应用凭据；仅服务端使用，不写入前端或日志。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epandian_app_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epandian_app_secret: Option<String>,
    /// 易盘点 IT 资产根分类编码，只同步该分类及其子分类。
    #[serde(default = "default_it_root_category")]
    pub it_root_category_code: String,
    /// 可选企业人员服务地址：按邮箱、工号、姓名查询 open_id。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person_lookup_url: Option<String>,
}

fn default_it_root_category() -> String {
    "C0100".into()
}

fn default_admin_user() -> String {
    "admin".into()
}

#[derive(Default)]
pub struct Overrides {
    pub token: Option<String>,
    pub admin_user: Option<String>,
    pub admin_password: Option<String>,
    pub epandian_app_id: Option<String>,
    pub epandian_app_secret: Option<String>,
    pub it_root_category_code: Option<String>,
    pub person_lookup_url: Option<String>,
}

pub struct LoadedConfig {
    pub config: Config,
    pub generated: bool,
    pub token_overridden: bool,
    pub admin_password_generated: bool,
}

impl std::fmt::Debug for LoadedConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LoadedConfig")
            .field("bind", &self.config.bind)
            .field("database", &self.config.database)
            .field("token", &"[redacted]")
            .field("admin_user", &self.config.admin_user)
            .field("admin_password", &"[redacted]")
            .field("generated", &self.generated)
            .field("token_overridden", &self.token_overridden)
            .field("admin_password_generated", &self.admin_password_generated)
            .finish()
    }
}

impl LoadedConfig {
    pub fn token_hash(&self) -> [u8; 32] {
        sha256(self.config.token.as_bytes())
    }

    /// 用户名 + 密码的摘要，用于常数时间校验 Dashboard 登录。
    pub fn admin_hash(&self) -> [u8; 32] {
        admin_hash_for(
            &self.config.admin_user,
            self.config.admin_password.as_deref().unwrap_or_default(),
        )
    }
}

/// 与 `LoadedConfig::admin_hash` 保持一致的登录凭据摘要。
pub fn admin_hash_for(user: &str, password: &str) -> [u8; 32] {
    let mut input = Vec::with_capacity(user.len() + password.len() + 1);
    input.extend_from_slice(user.as_bytes());
    input.push(0);
    input.extend_from_slice(password.as_bytes());
    sha256(&input)
}

pub fn load(path: Option<&Path>, overrides: Overrides) -> Result<LoadedConfig, String> {
    let path = path.unwrap_or_else(|| Path::new(DEFAULT_CONFIG));
    let token_overridden = overrides.token.is_some();
    let generated = !path.exists();
    let mut stored = if generated {
        let config = Config {
            bind: "0.0.0.0:8787".into(),
            database: "furnace-server.db".into(),
            token: generate_secret(),
            admin_user: default_admin_user(),
            admin_password: None,
            epandian_app_id: None,
            epandian_app_secret: None,
            it_root_category_code: default_it_root_category(),
            person_lookup_url: None,
        };
        validate(&config)?;
        config
    } else {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("无法读取配置 {}：{error}", path.display()))?;
        let config: Config = serde_json::from_str(&text)
            .map_err(|error| format!("配置 {} 不是有效 JSON：{error}", path.display()))?;
        validate(&config).map_err(|error| format!("配置 {}：{error}", path.display()))?;
        config
    };
    let mut config = override_config(stored.clone(), overrides)?;
    let admin_password_generated = if config.admin_password.is_none() {
        let password = generate_password();
        config.admin_password = Some(password.clone());
        stored.admin_password = Some(password);
        true
    } else {
        false
    };
    if generated {
        write_new_config(path, &stored)?;
    } else if admin_password_generated {
        // 保存不了就不要启动：否则每次重启都会换密码，管理端永远登录不上
        save_config(path, &stored).map_err(|error| {
            format!("无法保存自动生成的管理密码（{error}），请检查配置目录是否可写")
        })?;
    }
    Ok(LoadedConfig {
        config,
        generated,
        token_overridden,
        admin_password_generated,
    })
}

fn override_config(mut config: Config, overrides: Overrides) -> Result<Config, String> {
    if let Some(token) = overrides.token {
        validate_token(&token)?;
        config.token = token;
    }
    if let Some(user) = overrides.admin_user {
        validate_admin_user(&user)?;
        config.admin_user = user;
    }
    if let Some(password) = overrides.admin_password {
        validate_password(&password)?;
        config.admin_password = Some(password);
    }
    if let Some(value) = overrides.epandian_app_id {
        config.epandian_app_id = Some(value.trim().to_string());
    }
    if let Some(value) = overrides.epandian_app_secret {
        config.epandian_app_secret = Some(value.trim().to_string());
    }
    if let Some(value) = overrides.it_root_category_code {
        config.it_root_category_code = value.trim().to_string();
    }
    if let Some(value) = overrides.person_lookup_url {
        config.person_lookup_url = Some(validate_http_url("person_lookup_url", &value)?);
    }
    validate(&config)?;
    Ok(config)
}

fn validate(config: &Config) -> Result<(), String> {
    config
        .bind
        .parse::<SocketAddr>()
        .map_err(|_| "bind 必须是 IP:端口格式，例如 0.0.0.0:8787".to_string())?;
    if config.database.trim().is_empty() {
        return Err("database 不能为空".into());
    }
    if Path::new(&config.database).is_dir() {
        return Err("database 指向了目录".into());
    }
    validate_token(&config.token)?;
    validate_admin_user(&config.admin_user)?;
    if let Some(password) = &config.admin_password {
        validate_password(password)?;
    }
    let app_id = config
        .epandian_app_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let app_secret = config
        .epandian_app_secret
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if app_id.is_some() != app_secret.is_some() {
        return Err("epandian_app_id 与 epandian_app_secret 必须同时配置".into());
    }
    for (name, value) in [
        ("epandian_app_id", app_id),
        ("epandian_app_secret", app_secret),
    ] {
        if let Some(value) = value
            && (value.chars().count() > 256 || value.chars().any(char::is_whitespace))
        {
            return Err(format!("{name} 必须为 1–256 个非空白字符"));
        }
    }
    let root = config.it_root_category_code.trim();
    if root.is_empty() || root.chars().count() > 64 {
        return Err("it_root_category_code 长度必须为 1–64 个字符".into());
    }
    if let Some(url) = &config.person_lookup_url
        && !url.trim().is_empty()
    {
        validate_http_url("person_lookup_url", url)?;
    }
    Ok(())
}

fn validate_http_url(name: &str, value: &str) -> Result<String, String> {
    let value = value.trim().trim_end_matches('/');
    if value.is_empty() {
        return Ok(String::new());
    }
    let url = reqwest::Url::parse(value).map_err(|_| format!("{name} 必须是 HTTP(S) 地址"))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(format!("{name} 必须是无账号密码的 HTTP(S) 服务地址"));
    }
    Ok(value.to_string())
}

fn validate_token(token: &str) -> Result<(), String> {
    let length = token.chars().count();
    if !(MIN_TOKEN_CHARS..=MAX_TOKEN_CHARS).contains(&length) {
        return Err(format!(
            "token 长度必须为 {MIN_TOKEN_CHARS}–{MAX_TOKEN_CHARS} 个字符"
        ));
    }
    if token.chars().any(char::is_whitespace) {
        return Err("token 不能包含空白字符".into());
    }
    Ok(())
}

fn validate_admin_user(user: &str) -> Result<(), String> {
    let user = user.trim();
    if user.is_empty() || user.chars().count() > 64 {
        return Err("admin_user 长度必须为 1–64 个字符".into());
    }
    if user
        .chars()
        .any(|character| character.is_whitespace() || character == ':')
    {
        return Err("admin_user 不能包含空白字符或冒号".into());
    }
    Ok(())
}

fn validate_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(format!(
            "admin_password 至少需要 {MIN_PASSWORD_CHARS} 个字符"
        ));
    }
    Ok(())
}

fn generate_secret() -> String {
    let mut bytes = [0_u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn generate_password() -> String {
    let mut bytes = [0_u8; 12];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn write_new_config(path: &Path, config: &Config) -> Result<(), String> {
    let text =
        serde_json::to_string_pretty(config).map_err(|error| format!("无法序列化配置：{error}"))?;
    write_file(path, &text, true)
}

/// 覆盖已有配置文件（首次启动后补写自动生成的管理密码）。
fn save_config(path: &Path, config: &Config) -> Result<(), String> {
    let text =
        serde_json::to_string_pretty(config).map_err(|error| format!("无法序列化配置：{error}"))?;
    let temporary = path.with_extension("json.tmp");
    write_file(&temporary, &text, false)?;
    // Unix 上 rename 可直接覆盖，是原子的；Windows 需要先删旧文件
    #[cfg(windows)]
    if path.exists() {
        std::fs::remove_file(path).map_err(|error| format!("无法替换配置文件：{error}"))?;
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("无法保存配置文件：{error}"));
    }
    Ok(())
}

fn write_file(path: &Path, text: &str, create_new: bool) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true);
    if create_new {
        options.create_new(true);
    } else {
        options.create(true).truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| format!("无法创建文件 {}：{error}", path.display()))?;
    file.write_all(text.as_bytes())
        .and_then(|_| file.write_all(b"\n"))
        .map_err(|error| format!("无法写入文件 {}：{error}", path.display()))?;
    Ok(())
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_config(token: &str) -> Config {
        Config {
            bind: "127.0.0.1:8787".into(),
            database: "test.db".into(),
            token: token.into(),
            admin_user: "admin".into(),
            admin_password: Some("password-123".into()),
            epandian_app_id: None,
            epandian_app_secret: None,
            it_root_category_code: default_it_root_category(),
            person_lookup_url: None,
        }
    }

    #[test]
    fn 配置缺少字段时给出错误() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("server.json");
        std::fs::write(&path, r#"{"bind":"0.0.0.0:8787"}"#).unwrap();
        let error = load(Some(&path), Overrides::default()).unwrap_err();
        assert!(error.contains("database"), "{error}");
    }

    #[test]
    fn 自动生成配置且环境令牌覆盖生效() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("server.json");
        let loaded = load(
            Some(&path),
            Overrides {
                token: Some("override-token-123456".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(loaded.generated);
        assert!(loaded.token_overridden);
        assert_eq!(loaded.config.token, "override-token-123456");
        let saved: Config = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.token.len(), 64);
        assert_ne!(saved.token, loaded.config.token);
        assert!(saved.admin_password.is_some());
        assert_ne!(
            saved.admin_password.as_deref(),
            Some(loaded.config.token.as_str())
        );
        assert!(validate(&saved).is_ok());
    }

    #[test]
    fn 短令牌即使被覆盖也拒绝() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("server.json");
        std::fs::write(
            &path,
            serde_json::to_string(&valid_config("short")).unwrap(),
        )
        .unwrap();
        assert!(
            load(
                Some(&path),
                Overrides {
                    token: Some("override-token-123456".into()),
                    ..Default::default()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn 拒绝无效监听地址() {
        assert!(
            validate(&Config {
                bind: "not-an-address".into(),
                ..valid_config("1234567890123456")
            })
            .is_err()
        );
    }

    #[test]
    fn 自动生成管理密码且不生成桌面上传配置() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("server.json");
        let loaded = load(Some(&path), Overrides::default()).unwrap();
        assert!(loaded.admin_password_generated);
        assert!(!directory.path().join("furnace-upload.json").exists());

        let reloaded = load(Some(&path), Overrides::default()).unwrap();
        assert!(!reloaded.admin_password_generated);
        assert_eq!(reloaded.config.admin_password, loaded.config.admin_password);
    }

    #[test]
    fn 已有配置缺少管理密码时自动补写() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("server.json");
        let mut config = valid_config("1234567890123456");
        config.admin_password = None;
        std::fs::write(&path, serde_json::to_string(&config).unwrap()).unwrap();
        let loaded = load(Some(&path), Overrides::default()).unwrap();
        assert!(!loaded.generated);
        assert!(loaded.admin_password_generated);
        assert!(loaded.config.admin_password.is_some());
        let saved: Config = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.admin_password, loaded.config.admin_password);
        let reloaded = load(Some(&path), Overrides::default()).unwrap();
        assert!(!reloaded.admin_password_generated);
        assert_eq!(reloaded.config.admin_password, loaded.config.admin_password);
    }
}
