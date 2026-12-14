//! Agent 令牌管理（管理员侧，走现有全局 token）。
//!
//! 与 `/api/agent/*` 的 Agent 侧接口完全隔离：这里只能由持有全局访问令牌的
//! 调用方使用，且**写操作一律要求操作密码**——否则浏览器登录态一旦泄露，
//! 攻击者就能签发任意范围的令牌。Agent 令牌自身无法调用本模块任何端点。

use axum::extract::{Path, Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::errors::{AppError, AppResult};
use crate::handlers::ApiResponse;
use crate::models::{AgentAuditLog, AgentScopes, AgentToken};
use crate::service::{agent as agent_svc, agent_token, op_password, AppState};

/// 创建响应：明文**只此一次**可见
#[derive(Debug, Serialize)]
pub struct CreateTokenResp {
    pub token: AgentToken,
    pub plain: String,
}

/// 写操作统一带的操作密码
#[derive(Debug, Deserialize)]
pub struct OpPasswordReq {
    pub op_password: String,
}

/// 创建入参：令牌字段 + 操作密码
#[derive(Debug, Deserialize)]
pub struct CreateTokenReq {
    pub name: String,
    pub scopes: AgentScopes,
    pub expires_at: Option<String>,
    pub op_password: String,
}

/// 修改入参：字段全部可选（缺省 = 不修改）+ 操作密码
#[derive(Debug, Deserialize)]
pub struct UpdateTokenReq {
    pub name: Option<String>,
    pub scopes: Option<AgentScopes>,
    /// 缺省 = 不修改；显式 null = 改为永不过期
    #[serde(
        default,
        deserialize_with = "crate::models::double_option::deserialize"
    )]
    pub expires_at: Option<Option<String>>,
    pub op_password: String,
}

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    pub token_id: Option<i64>,
    pub host_id: Option<i64>,
    /// keyset 分页：取 id 小于该值的更早记录（首页不传）
    pub before_id: Option<i64>,
    /// 每页条数，默认 50，上限 1000
    pub limit: Option<i64>,
}

/// 校验操作密码；未设置时给出可操作的提示（与 reveal 同一道门）
async fn require_op_password(state: &AppState, presented: &str) -> AppResult<()> {
    if !op_password::is_set(&state.db).await? {
        return Err(AppError::User(
            "尚未设置操作密码，请先到「设置 → 安全」中设置后再管理 Agent 令牌".into(),
        ));
    }
    if !op_password::verify(&state.db, &state.config.crypto_key, presented).await? {
        return Err(AppError::User("操作密码错误".into()));
    }
    Ok(())
}

/// `GET /api/agent-tokens` — 列出全部令牌（不含明文与摘要）
pub async fn list(State(state): State<AppState>) -> AppResult<Json<ApiResponse<Vec<AgentToken>>>> {
    Ok(ApiResponse::ok(agent_token::list(&state.db).await?))
}

/// `POST /api/agent-tokens` — 签发令牌，返回一次性明文
pub async fn create(
    State(state): State<AppState>,
    Json(req): Json<CreateTokenReq>,
) -> AppResult<Json<ApiResponse<CreateTokenResp>>> {
    require_op_password(&state, &req.op_password).await?;

    let (token, plain) = agent_token::create(
        &state.db,
        crate::models::AgentTokenCreate {
            name: req.name,
            scopes: req.scopes,
            expires_at: req.expires_at,
        },
    )
    .await?;

    log::info!("agent token {} issued (prefix {})", token.id, token.prefix);
    Ok(ApiResponse::ok(CreateTokenResp { token, plain }))
}

/// `PUT /api/agent-tokens/{id}` — 修改名称 / 范围 / 过期时间
pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateTokenReq>,
) -> AppResult<Json<ApiResponse<AgentToken>>> {
    require_op_password(&state, &req.op_password).await?;

    let token = agent_token::update(
        &state.db,
        id,
        crate::models::AgentTokenUpdate {
            name: req.name,
            scopes: req.scopes,
            expires_at: req.expires_at,
        },
    )
    .await?;

    log::info!("agent token {id} updated");
    Ok(ApiResponse::ok(token))
}

/// `POST /api/agent-tokens/{id}/revoke` — 撤销令牌，并立即断开它名下的会话
pub async fn revoke(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<OpPasswordReq>,
) -> AppResult<Json<ApiResponse<AgentToken>>> {
    require_op_password(&state, &req.op_password).await?;

    let token = agent_token::revoke(&state.db, id).await?;
    agent_svc::drop_token_sessions(id).await;

    log::info!("agent token {id} revoked");
    Ok(ApiResponse::ok(token))
}

/// `DELETE /api/agent-tokens/{id}` — 永久删除**已撤销**的令牌。
///
/// 不要求操作密码：令牌已失效，删除属清理操作；审计表保留 token_id/token_name
/// 快照，痕迹仍在。未撤销的令牌后端直接 409，必须先撤销。
pub async fn delete(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<ApiResponse<AgentToken>>> {
    let token = agent_token::delete(&state.db, id).await?;
    agent_svc::drop_token_sessions(id).await;

    log::info!("agent token {id} deleted");
    Ok(ApiResponse::ok(token))
}

/// `DELETE /api/agent-audit` — 一键清空全部审计记录（操作密码门禁）。
///
/// 清空动作本身不再写审计（表已空，无处可记），以服务端日志留痕；
/// 未设置操作密码时提示先到「安全」中设置。
#[derive(Debug, Serialize)]
pub struct ClearAuditResp {
    pub cleared: u64,
}

pub async fn clear_audit(
    State(state): State<AppState>,
    Json(req): Json<OpPasswordReq>,
) -> AppResult<Json<ApiResponse<ClearAuditResp>>> {
    require_op_password(&state, &req.op_password).await?;

    let cleared = agent_svc::clear_audit(&state.db).await?;
    log::info!("agent audit cleared: {cleared} rows removed via operation password");
    Ok(ApiResponse::ok(ClearAuditResp { cleared }))
}

/// `GET /api/agent-audit?token_id=&limit=` — 查询审计记录
pub async fn audit(
    State(state): State<AppState>,
    Query(q): Query<AuditQuery>,
) -> AppResult<Json<ApiResponse<Vec<AgentAuditLog>>>> {
    let limit = q.limit.unwrap_or(50);
    Ok(ApiResponse::ok(
        agent_svc::list_audit(&state.db, q.token_id, q.host_id, q.before_id, limit).await?,
    ))
}
