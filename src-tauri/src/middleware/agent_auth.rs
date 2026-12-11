//! Agent 令牌鉴权中间件（只作用于 `/api/agent/*`）。
//!
//! 与全局 token 的 `auth_middleware` 完全独立：
//! - 只接受 `Authorization: Bearer <agent token>`，**不收 query 参数**——
//!   query 会进访问日志 / Referer / 浏览器历史，不适合长期凭据。
//! - 校验通过后把主体注入 request extensions，handler 用 `Extension<AgentPrincipal>`
//!   提取，做范围判定与审计。
//! - 失败一律 401，不区分「不存在 / 已撤销 / 已过期」，避免探测令牌是否存在。

use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;

use crate::errors::AppError;
use crate::models::AgentScopes;
use crate::service::{agent_token, AppState};

/// 已通过鉴权的 Agent 主体
#[derive(Debug, Clone)]
pub struct AgentPrincipal {
    pub token_id: i64,
    pub token_name: String,
    pub scopes: AgentScopes,
}

pub async fn agent_auth_middleware(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Result<Response, AppError> {
    let presented = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(AppError::Unauthorized)?
        .to_string();

    let token = agent_token::verify(&state.db, &presented)
        .await?
        .ok_or(AppError::Unauthorized)?;

    req.extensions_mut().insert(AgentPrincipal {
        token_id: token.id,
        token_name: token.name,
        scopes: agent_token::parse_scopes(&token.scopes),
    });

    Ok(next.run(req).await)
}
