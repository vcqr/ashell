pub mod agent;
pub mod agent_jobs;
pub mod agent_sftp;
pub mod agent_token;
pub mod ai_provider;
pub mod ai_sidecar;
pub mod auth;
pub mod backup;
pub mod forward;
pub mod group;
pub mod host;
pub mod icons;
pub mod known_host;
pub mod local;
pub mod notify;
pub mod op_password;
pub mod phrase;
pub mod serial;
pub mod sftp;
pub mod sysinfo;
pub mod telnet;
pub mod template;
pub mod terminal;
pub mod tmux;
pub mod webapi;
pub mod weixin;

use axum::Json;
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
pub struct ApiResponse<T: Serialize> {
    pub code: u16,
    pub message: String,
    pub data: Option<T>,
}

impl<T: Serialize> ApiResponse<T> {
    pub fn ok(data: T) -> Json<ApiResponse<T>> {
        Json(ApiResponse {
            code: 0,
            message: "ok".into(),
            data: Some(data),
        })
    }
}

pub fn ok_msg(msg: &str) -> Json<ApiResponse<Value>> {
    Json(ApiResponse {
        code: 0,
        message: msg.into(),
        data: None,
    })
}
