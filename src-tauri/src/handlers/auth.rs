//! Web 版登录端点
//!
//! 单用户鉴权模型：访问令牌即登录密码。服务端以常量时间比较校验密码，
//! 成功后返回令牌本身，前端持久化到 localStorage 并以
//! `Authorization: Bearer <token>` 访问后续接口（与桌面端 get_api_info
//! 拿到的 token 同一体系，auth 中间件无需感知登录态）。
//!
//! 防爆破：按来源 IP 限次——窗口内连续失败达到上限触发指数锁定，
//! 每次 失败 / 锁定 / 成功 均写审计日志（含来源 IP）。

use std::net::SocketAddr;

use axum::extract::{ConnectInfo, State};
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use crate::errors::{AppError, AppResult};
use crate::handlers::ApiResponse;
use crate::middleware::login_guard;
use crate::service::{op_password, AppState};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct LoginResponse {
    pub token: String,
    pub version: String,
}

/// `POST /api/auth/login`（免鉴权）：校验访问令牌，成功返回令牌与服务端版本。
pub async fn login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(req): Json<LoginRequest>,
) -> Result<Json<ApiResponse<LoginResponse>>, (StatusCode, Json<ApiResponse<()>>)> {
    let ip = peer.ip();

    // 锁定中的 IP 直接拒绝，不再消耗比较与失败计数
    if let Some(wait) = login_guard::check_locked(ip) {
        log::warn!(
            "login blocked from {ip}: locked for another {}s",
            wait.as_secs()
        );
        return Err(err_json(
            StatusCode::TOO_MANY_REQUESTS,
            &format!(
                "尝试次数过多，已临时锁定，请 {} 秒后再试",
                wait.as_secs().max(1)
            ),
        ));
    }

    let expected = state.config.token.as_str();
    let ok: bool = req.password.as_bytes().ct_eq(expected.as_bytes()).into();
    if !ok {
        match login_guard::record_failure(ip) {
            Some(lockout) => {
                log::warn!(
                    "login failed from {ip}: reached failure limit, locked for {}s",
                    lockout.as_secs()
                );
                return Err(err_json(
                    StatusCode::TOO_MANY_REQUESTS,
                    &format!(
                        "失败次数过多，已临时锁定，请 {} 秒后再试",
                        lockout.as_secs().max(1)
                    ),
                ));
            }
            None => {
                log::warn!("login failed from {ip}");
                return Err(err_json(StatusCode::UNAUTHORIZED, "密码错误"));
            }
        }
    }

    login_guard::record_success(ip);
    log::info!("login ok from {ip}");
    Ok(ApiResponse::ok(LoginResponse {
        token: expected.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }))
}

fn err_json(status: StatusCode, message: &str) -> (StatusCode, Json<ApiResponse<()>>) {
    (
        status,
        Json(ApiResponse {
            code: status.as_u16(),
            message: message.into(),
            data: None,
        }),
    )
}

#[derive(Debug, Deserialize)]
pub struct RevealGlobalTokenRequest {
    pub op_password: String,
}

#[derive(Debug, Serialize)]
pub struct RevealGlobalTokenResponse {
    pub token: String,
    /// 本机可用的服务地址（CLI 的 `--server`）。桌面端每次启动随机端口，
    /// 不随令牌一起给出的话调用方无从得知该连哪里
    pub server: String,
}

/// 监听地址 → 本机可访问的 URL：未指定地址（0.0.0.0 / ::）换成回环
fn local_api_url(api_addr: &str) -> String {
    match api_addr.parse::<SocketAddr>() {
        Ok(addr) if addr.ip().is_unspecified() => format!("http://127.0.0.1:{}", addr.port()),
        Ok(addr) => format!("http://{addr}"),
        Err(_) => String::new(),
    }
}

/// `POST /api/global-token/reveal` — 操作密码校验通过后返回当前全局访问令牌。
///
/// 与主机凭证 reveal 同一道「第二道门」：仅持有访问令牌不够，还要操作密码。
/// 用途是把令牌复制进 CLI / MCP 配置（`--global-token` / `ASHELL_GLOBAL_TOKEN`）。
///
/// 注意：桌面形态的令牌每次启动随机生成，查看到的值重启后会变；
/// 服务器形态持久化在 `~/.ashell/web-token`。
pub async fn reveal_global_token(
    State(state): State<AppState>,
    Json(req): Json<RevealGlobalTokenRequest>,
) -> AppResult<Json<ApiResponse<RevealGlobalTokenResponse>>> {
    if !op_password::is_set(&state.db).await? {
        return Err(AppError::User(
            "尚未设置操作密码，请先到「设置 → 安全」中设置".into(),
        ));
    }
    if !op_password::verify(&state.db, &state.config.crypto_key, &req.op_password).await? {
        return Err(AppError::User("操作密码错误".into()));
    }
    log::info!("global access token revealed via operation password");
    Ok(ApiResponse::ok(RevealGlobalTokenResponse {
        token: state.config.token.clone(),
        server: local_api_url(&state.config.api_addr),
    }))
}

#[cfg(test)]
mod tests {
    use super::local_api_url;

    #[test]
    fn local_api_url_swaps_wildcard_for_loopback() {
        assert_eq!(local_api_url("0.0.0.0:8090"), "http://127.0.0.1:8090");
        assert_eq!(local_api_url("[::]:8090"), "http://127.0.0.1:8090");
        assert_eq!(local_api_url("127.0.0.1:52341"), "http://127.0.0.1:52341");
        assert_eq!(local_api_url("192.168.1.5:8090"), "http://192.168.1.5:8090");
        assert_eq!(local_api_url("[::1]:8090"), "http://[::1]:8090");
        assert_eq!(local_api_url(""), "");
    }
}
