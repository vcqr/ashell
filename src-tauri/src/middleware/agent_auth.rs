//! Agent 令牌鉴权中间件（只作用于 `/api/agent/*`）。
//!
//! 接受两类凭据：
//! - **Agent 令牌**（`agent_tokens` 表）：受作用域约束（目录子树 + 单台主机）。
//! - **全局访问令牌**（`config.token`）：范围全开——它本来就能调全部接口，
//!   走 Agent 接口只是多一条「无 UI + 带审计」的执行路径，**不构成提权**。
//!   危险命令护栏对全局令牌依然生效，需调用方显式放行。
//!
//! 与全局 token 的 `auth_middleware` 完全独立：
//! - 只接受 `Authorization: Bearer <token>`，**不收 query 参数**——
//!   query 会进访问日志 / Referer / 浏览器历史，不适合长期凭据。
//! - 校验通过后把主体注入 request extensions，handler 用 `Extension<AgentPrincipal>`
//!   提取，做范围判定与审计。
//! - 失败一律 401，不区分「不存在 / 已撤销 / 已过期」，避免探测令牌是否存在。

use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;
use subtle::ConstantTimeEq;

use crate::errors::AppError;
use crate::models::AgentScopes;
use crate::service::{agent_token, AppState};

/// 全局访问令牌在主体里的 `token_id` 哨兵值。
///
/// `agent_tokens.id` 是 SQLite AUTOINCREMENT（从 1 开始），不会与 0 冲突；
/// 会话归属、复用、上限收敛都按这个 id 归组。
pub const GLOBAL_TOKEN_ID: i64 = 0;
/// 全局访问令牌在审计与界面里的显示名
pub const GLOBAL_TOKEN_NAME: &str = "全局令牌";

/// 已通过鉴权的 Agent 主体
#[derive(Debug, Clone)]
pub struct AgentPrincipal {
    /// Agent 令牌 id；全局访问令牌为 [`GLOBAL_TOKEN_ID`]
    pub token_id: i64,
    pub token_name: String,
    /// 授权范围；全局令牌为「全范围」（handler 侧按 `is_global` 跳过判定）
    pub scopes: AgentScopes,
    /// true = 全局访问令牌：范围全开，但危险命令护栏仍生效
    pub is_global: bool,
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

    // 1) 全局访问令牌：常量时间比较，与 auth_middleware 同一口径
    if bool::from(presented.as_bytes().ct_eq(state.config.token.as_bytes())) {
        req.extensions_mut().insert(AgentPrincipal {
            token_id: GLOBAL_TOKEN_ID,
            token_name: GLOBAL_TOKEN_NAME.to_string(),
            scopes: AgentScopes {
                groups: Vec::new(),
                hosts: Vec::new(),
                caps: vec!["exec".to_string()],
                // 护栏不因换成全局令牌而消失：需调用方按请求显式放行
                allow_dangerous: false,
                // 终端复用对全局令牌始终开放（不做开关）
                allow_terminal: true,
            },
            is_global: true,
        });
        return Ok(next.run(req).await);
    }

    // 2) Agent 令牌
    let token = agent_token::verify(&state.db, &presented)
        .await?
        .ok_or(AppError::Unauthorized)?;

    req.extensions_mut().insert(AgentPrincipal {
        token_id: token.id,
        token_name: token.name,
        scopes: agent_token::parse_scopes(&token.scopes),
        is_global: false,
    });

    Ok(next.run(req).await)
}
