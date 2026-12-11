pub mod agent;
pub mod agent_token;
pub mod ai_provider;
pub mod backup;
pub mod forward;
pub mod group;
pub mod host;
pub mod icons;
pub mod known_host;
pub mod local_fs;
pub mod local_pty;
pub mod local_pty_winpty;
pub mod notify;
pub mod op_password;
pub mod phrase;
pub mod serial;
pub mod sftp;
pub mod sftp_backup;
pub mod ssh;
pub mod ssh_config;
pub mod sysinfo;
pub mod telnet;
pub mod template;
pub mod tmux;
pub mod webdav;
pub mod weixin;

use std::sync::Arc;

use crate::config::AppConfig;
use crate::models::DbPool;

/// 注入到 axum 中的全局状态
#[derive(Clone)]
pub struct AppState {
    pub db: DbPool,
    pub config: Arc<AppConfig>,
}
