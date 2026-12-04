pub mod crypto;

use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use anyhow::{anyhow, Context, Result};
use rand::RngExt;
use serde::{Deserialize, Serialize};

/// 应用配置（启动后注入到全局状态）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// API 监听地址（实际绑定后回填，包含真实端口）
    pub api_addr: String,
    /// 鉴权 Token（随启动随机生成，前端需通过 invoke 获取）
    pub token: String,
    /// 数据库文件路径
    pub db_path: PathBuf,
    /// AES-GCM 加密密钥（32 字节，优先存 OS 钥匙串，降级存 ~/.ashell/secret.key）
    pub crypto_key: [u8; 32],
}

/// 钥匙串条目：service/user 定位唯一的加密密钥
const KEYRING_SERVICE: &str = "ashell";
const KEYRING_USER: &str = "crypto-key";

static GLOBAL_CONFIG: OnceLock<AppConfig> = OnceLock::new();

/// 返回 ~/.ashell 目录，若不存在则自动创建
pub fn app_dir() -> Result<PathBuf> {
    let home = dirs::home_dir().ok_or_else(|| anyhow!("无法获取用户家目录"))?;
    let dir = home.join(".ashell");
    if !dir.exists() {
        fs::create_dir_all(&dir).with_context(|| format!("创建目录失败: {:?}", dir))?;
    }
    Ok(dir)
}

/// 返回 ~/.ashell/icons 目录（用户自定义主机图标），若不存在则自动创建
pub fn icons_dir() -> Result<PathBuf> {
    let dir = app_dir()?.join("icons");
    if !dir.exists() {
        fs::create_dir_all(&dir).with_context(|| format!("创建图标目录失败: {:?}", dir))?;
    }
    Ok(dir)
}

/// 返回 ~/.ashell/ai 目录（AI sidecar 工作目录），若不存在则自动创建
pub fn ai_dir() -> Result<PathBuf> {
    let dir = app_dir()?.join("ai");
    if !dir.exists() {
        fs::create_dir_all(&dir).with_context(|| format!("创建 AI 工作目录失败: {:?}", dir))?;
    }
    Ok(dir)
}

/// 返回 ~/.ashell/wallpaper 目录（窗口背景壁纸），若不存在则自动创建
pub fn wallpaper_dir() -> Result<PathBuf> {
    let dir = app_dir()?.join("wallpaper");
    if !dir.exists() {
        fs::create_dir_all(&dir).with_context(|| format!("创建壁纸目录失败: {:?}", dir))?;
    }
    Ok(dir)
}

/// 钥匙串条目；平台无可用凭据存储（或初始化失败）时返回 None，走文件降级
fn keyring_entry() -> Option<keyring::Entry> {
    // ashell-server 无头部署（容器/CI/免钥匙串授权弹窗）可设置此环境变量
    // 强制走文件密钥；桌面端请勿设置，否则与已有钥匙串密钥产生两套体系
    if std::env::var_os("ASHHELL_FORCE_KEY_FILE").is_some() {
        log::info!("ASHHELL_FORCE_KEY_FILE 已设置，跳过 OS 钥匙串，使用文件密钥");
        return None;
    }
    match keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) {
        Ok(entry) => Some(entry),
        Err(e) => {
            log::warn!("OS 钥匙串不可用（{e}），加密密钥将存储于文件");
            None
        }
    }
}

fn key_to_keyring(entry: &keyring::Entry, key: &[u8; 32]) -> bool {
    if let Err(e) = entry.set_password(&hex::encode(key)) {
        log::warn!("写入 OS 钥匙串失败（{e}）");
        return false;
    }
    true
}

/// 在工作线程中读取钥匙串密码并强制超时。
///
/// 无头环境（容器 / CI / 无法连接 GUI 会话的 shell）里 securityd 授权弹框
/// 无法显示，`get_password` 会静默阻塞——超时把它变成显式错误，避免启动
/// 无输出挂死。工作线程在超时后可能仍阻塞在 securityd 上，随进程生命周期
/// 结束，无资源泄漏影响。
///
/// 返回：
/// - `Ok(Some(password))` 读取成功
/// - `Ok(None)` 条目不存在（NoEntry）
/// - `Err(msg)` 读取错误或超时
fn keyring_read_password(timeout: std::time::Duration) -> Result<Option<String>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("keyring-read".into())
        .spawn(move || {
            let result = match keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) {
                Ok(entry) => entry.get_password(),
                Err(e) => Err(e),
            };
            let _ = tx.send(result);
        });
    if spawned.is_err() {
        return Err("spawn keyring reader thread failed".into());
    }
    match rx.recv_timeout(timeout) {
        Ok(Ok(password)) => Ok(Some(password)),
        Ok(Err(keyring::Error::NoEntry)) => Ok(None),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("timeout: 授权弹框无法显示或长时间未响应".into()),
    }
}

/// 加载或生成本机加密密钥。
///
/// 存储优先级：OS 钥匙串（Windows 凭据管理器 / macOS Keychain / Linux Secret Service）
/// → 旧版 ~/.ashell/secret.key（读到后自动迁入钥匙串并删除文件）
/// → 文件降级（钥匙串不可用时新生成的密钥仍落盘）
fn load_or_generate_crypto_key() -> Result<[u8; 32]> {
    let path = app_dir()?.join("secret.key");
    let entry = keyring_entry();

    // 1) 钥匙串已有密钥（带超时保护，避免无头环境静默挂死）
    let keyring_password = if entry.is_some() {
        match keyring_read_password(std::time::Duration::from_secs(15)) {
            Ok(r) => r,
            Err(e) => {
                if e.contains("timeout") {
                    anyhow::bail!(
                        "OS 钥匙串访问超时：当前环境（无头/CI/远端 shell）无法显示授权弹框。\
                         请在 GUI 会话中运行一次并点击「始终允许」，\
                         或使用 --force-key-file（环境变量 ASHELL_FORCE_KEY_FILE）强制文件密钥"
                    );
                }
                log::warn!("读取 OS 钥匙串失败（{e}），尝试文件密钥");
                None
            }
        }
    } else {
        None
    };

    if let Some(hexed) = keyring_password {
        let bytes = hex::decode(hexed.trim()).ok();
        if let Some(bytes) = bytes {
            if bytes.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                return Ok(key);
            }
        }
        // 钥匙串内容损坏：重新生成并覆盖
        log::error!("钥匙串中的加密密钥已损坏，重新生成。此前加密的凭证将无法解密");
        let mut key = [0u8; 32];
        rand::rng().fill(&mut key);
        if entry.as_ref().is_some_and(|e| key_to_keyring(e, &key)) {
            return Ok(key);
        }
        // 覆盖写入失败则继续走文件路径
    }

    // 2) 旧版文件密钥：迁移进钥匙串（成功后删除明文文件）
    if path.exists() {
        let raw = fs::read(&path).with_context(|| format!("读取 {:?} 失败", path))?;
        if raw.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&raw);
            match &entry {
                Some(entry) if key_to_keyring(entry, &key) => {
                    if let Err(e) = fs::remove_file(&path) {
                        log::warn!(
                            "删除旧密钥文件 {:?} 失败（{e}），钥匙串与文件可能并存",
                            path
                        );
                    } else {
                        log::info!("加密密钥已迁移至 OS 钥匙串，旧 secret.key 已删除");
                    }
                }
                _ => log::info!("钥匙串不可用，继续使用文件存储加密密钥"),
            }
            return Ok(key);
        }
        // 密钥文件损坏：备份旧文件后重新生成，避免已有密文永久不可恢复时至少保留原始数据
        log::error!(
            "secret.key 长度异常（{} 字节，期望 32），已备份为 secret.key.bak 并重新生成。 \
             此前加密的凭证将无法解密，如需恢复请手动还原 secret.key.bak",
            raw.len()
        );
        let bak = app_dir()?.join("secret.key.bak");
        let _ = fs::rename(&path, &bak);
    }

    // 3) 全新生成：优先写钥匙串，否则落盘
    let mut key = [0u8; 32];
    rand::rng().fill(&mut key);
    let in_keyring = entry.as_ref().is_some_and(|e| key_to_keyring(e, &key));
    if !in_keyring {
        fs::write(&path, key).with_context(|| format!("写入 {:?} 失败", path))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
    }
    Ok(key)
}

/// 生成随机 Token
fn generate_token() -> String {
    let mut buf = [0u8; 32];
    rand::rng().fill(&mut buf);
    hex::encode(buf)
}

/// 初始化配置（暂未绑定端口，绑定后再回填 api_addr）
pub fn init() -> Result<AppConfig> {
    let dir = app_dir()?;
    let db_path = dir.join("ashell.db");
    let crypto_key = load_or_generate_crypto_key()?;
    let token = generate_token();
    // 主动确保 icons 目录存在
    let _ = icons_dir()?;

    Ok(AppConfig {
        api_addr: String::new(),
        token,
        db_path,
        crypto_key,
    })
}

/// 设置全局配置（仅允许设置一次）
pub fn set_global(cfg: AppConfig) {
    let _ = GLOBAL_CONFIG.set(cfg);
}

/// 获取全局配置
#[allow(dead_code)]
pub fn global() -> Option<&'static AppConfig> {
    GLOBAL_CONFIG.get()
}
