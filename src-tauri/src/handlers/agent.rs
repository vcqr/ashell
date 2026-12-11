//! Agent 侧接口（`/api/agent/*`）。
//!
//! 与管理员接口完全隔离：只认 Agent 令牌（见 `middleware::agent_auth`），
//! 只暴露「列主机 / 建连 / 执行命令 / 断连」，拿不到凭证、备份、本地文件等能力。
//!
//! 执行走 exec 通道（`Session::execute_with_timeout`）：一命令一通道、退出码确定、
//! stdout/stderr 分离。**不提供有状态 shell**——`cd`/`export` 不会跨调用保留，
//! 需要时在同一条命令里用 `cd /dir && cmd`。

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::errors::{AppError, AppResult};
use crate::handlers::ApiResponse;
use crate::middleware::agent_auth::AgentPrincipal;
use crate::service::{self, agent as agent_svc, agent_token, ssh as ssh_svc, AppState};

/// 默认执行超时（毫秒）
const DEFAULT_EXEC_TIMEOUT_MS: u64 = 30_000;
/// 执行超时上限（毫秒）
const MAX_EXEC_TIMEOUT_MS: u64 = 120_000;

// ── 主机列表 ──

/// 授权范围内的主机（脱敏：不含任何凭证字段）
#[derive(Debug, Serialize)]
pub struct AgentHost {
    pub id: i64,
    pub name: String,
    pub addr: String,
    pub port: String,
    pub protocol: String,
    pub username: String,
    pub gid: i64,
    pub group_name: Option<String>,
}

/// `GET /api/agent/hosts` — 列出令牌授权范围内的主机
pub async fn hosts(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
) -> AppResult<Json<ApiResponse<Vec<AgentHost>>>> {
    let all = service::host::list_with_group(&state.db, None).await?;
    let mut out = Vec::new();
    for h in all {
        if !agent_token::host_in_scope(&state.db, &principal.scopes, h.id, h.gid).await? {
            continue;
        }
        out.push(AgentHost {
            id: h.id,
            name: h.name,
            addr: h.addr,
            port: h.port,
            protocol: h.protocol,
            username: h.username,
            gid: h.gid,
            group_name: h.group_name,
        });
    }
    Ok(ApiResponse::ok(out))
}

// ── 会话 ──

#[derive(Debug, Deserialize)]
pub struct CreateSessionReq {
    pub host_id: i64,
    /// 复用该令牌在该主机上已有的会话（默认 true）。false = 强制新建一条。
    pub reuse: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct CreateSessionResp {
    pub sid: String,
    pub host_id: i64,
    pub host_name: String,
    /// true = 复用了已有会话（未新建 SSH 连接）
    pub reused: bool,
}

/// `POST /api/agent/sessions` — 无 UI 建立 SSH 会话
///
/// Agent 是多轮命令场景，默认**复用**该令牌在该主机上已有的会话：复用前先探活
/// （开通道立即关闭），连接已断就丢弃陈旧会话并重建，避免把死 sid 交给调用方。
/// 传 `reuse: false` 强制新建。
///
/// 主机密钥未信任时 `Session::connect` 返回 `HostKeyVerify`（409），**不做自动信任**：
/// Agent 侧没有人工确认环节，必须先在 UI 里信任该指纹。2FA / 密码过期同理直接失败。
pub async fn create_session(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Json(req): Json<CreateSessionReq>,
) -> AppResult<Json<ApiResponse<CreateSessionResp>>> {
    require_exec(&principal)?;
    agent_svc::reap_idle(&state.db).await;

    // 先按未解密的主机记录判范围，范围外的主机连凭证都不解密
    let host = service::host::get_by_id(&state.db, req.host_id).await?;
    if !agent_token::host_in_scope(&state.db, &principal.scopes, host.id, host.gid).await? {
        audit(
            &state,
            &principal,
            Some(&host),
            None,
            String::new(),
            None,
            "denied",
            Some("host out of scope"),
        )
        .await;
        return Err(AppError::Forbidden(format!(
            "host {} is not in this token's scope",
            host.id
        )));
    }

    if host.protocol != "ssh" {
        return Err(AppError::BadRequest(format!(
            "host {} uses protocol {}, only ssh is supported",
            host.id, host.protocol
        )));
    }
    if host.bastion {
        // 堡垒机会话落在网关的菜单 shell 上，exec 拿不到目标机 shell
        return Err(AppError::BadRequest(format!(
            "host {} is a bastion (interactive gateway) session, not supported",
            host.id
        )));
    }

    // 跳板机是跨主机引用：跳板机不在范围内时同样拒绝，否则会间接用范围外的凭证
    if let Some(jump_id) = host.jump_host_id {
        let jump = service::host::get_by_id(&state.db, jump_id).await?;
        if !agent_token::host_in_scope(&state.db, &principal.scopes, jump.id, jump.gid).await? {
            audit(
                &state,
                &principal,
                Some(&host),
                None,
                String::new(),
                None,
                "denied",
                Some(format!("jump host {jump_id} out of scope")),
            )
            .await;
            return Err(AppError::Forbidden(format!(
                "jump host {jump_id} is not in this token's scope"
            )));
        }
    }

    // 复用：校验全部通过后再查已有会话（范围收窄 / 主机变堡垒机等都要先拦下）。
    // 复用前探活，连接已断就丢弃陈旧会话并往下走正常建连。
    if req.reuse.unwrap_or(true) {
        if let Some((sid, _)) = agent_svc::find_for_host(principal.token_id, host.id).await {
            let alive = match ssh_svc::get_client(&sid).await {
                Ok(client) => client.probe().await.is_ok(),
                Err(_) => false,
            };
            if alive {
                // get_owned 顺带刷新 last_used，避免活跃会话被空闲回收
                let _ = agent_svc::get_owned(&sid, principal.token_id).await;
                log::info!("agent session {sid} reused for host {}", host.id);
                return Ok(ApiResponse::ok(CreateSessionResp {
                    sid,
                    host_id: host.id,
                    host_name: host.name,
                    reused: true,
                }));
            }
            agent_svc::drop_session(&state.db, &sid, principal.token_id, "stale on reuse").await;
        }
    }

    let with_creds =
        service::host::get_with_credentials(&state.db, &state.config.crypto_key, host.id).await?;

    let sid = Uuid::new_v4().to_string();
    let session =
        match ssh_svc::Session::connect(&state.db, &state.config.crypto_key, &with_creds).await {
            Ok(s) => s,
            Err(e) => {
                audit(
                    &state,
                    &principal,
                    Some(&host),
                    Some(&sid),
                    String::new(),
                    None,
                    "error",
                    Some(e.to_string()),
                )
                .await;
                return Err(e);
            }
        };

    let owner = ssh_svc::new_session_owner();
    ssh_svc::set_client(sid.clone(), Arc::new(session), owner).await;

    let now = Instant::now();
    agent_svc::register(
        sid.clone(),
        agent_svc::AgentSession {
            token_id: principal.token_id,
            token_name: principal.token_name.clone(),
            host_id: host.id,
            host_name: host.name.clone(),
            owner,
            created_at: now,
            last_used: now,
        },
    )
    .await;
    // 强制新建 / 失控循环可能堆连接：收敛到每令牌上限（刚建的这条不会被丢）
    agent_svc::enforce_session_cap(&state.db, principal.token_id).await;

    audit(
        &state,
        &principal,
        Some(&host),
        Some(&sid),
        String::new(),
        None,
        "ok",
        Some("connected"),
    )
    .await;

    Ok(ApiResponse::ok(CreateSessionResp {
        sid,
        host_id: host.id,
        host_name: host.name,
        reused: false,
    }))
}

#[derive(Debug, Serialize)]
pub struct SessionInfo {
    pub sid: String,
    pub host_id: i64,
    pub host_name: String,
    /// 空闲秒数（超过 30 分钟会被自动回收）
    pub idle_secs: u64,
    pub age_secs: u64,
}

/// `GET /api/agent/sessions` — 列出本令牌名下的会话
pub async fn list_sessions(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
) -> AppResult<Json<ApiResponse<Vec<SessionInfo>>>> {
    agent_svc::reap_idle(&state.db).await;

    let now = Instant::now();
    let out = agent_svc::list_for_token(principal.token_id)
        .await
        .into_iter()
        .map(|(sid, s)| SessionInfo {
            sid,
            host_id: s.host_id,
            host_name: s.host_name,
            idle_secs: now.duration_since(s.last_used).as_secs(),
            age_secs: now.duration_since(s.created_at).as_secs(),
        })
        .collect();
    Ok(ApiResponse::ok(out))
}

/// `DELETE /api/agent/sessions/{sid}` — 断开会话
pub async fn close_session(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Path(sid): Path<String>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    // 归属不匹配与不存在同样 404，不向外区分
    let sess = agent_svc::take_owned(&sid, principal.token_id)
        .await
        .ok_or_else(|| AppError::NotFound(format!("agent session {sid}")))?;

    ssh_svc::remove_owned(&sid, sess.owner).await;

    audit(
        &state,
        &principal,
        None,
        Some(&sid),
        String::new(),
        None,
        "ok",
        Some(format!("disconnected host {}", sess.host_id)),
    )
    .await;

    Ok(ApiResponse::ok(serde_json::json!({ "sid": sid })))
}

// ── 执行 ──

#[derive(Debug, Deserialize)]
pub struct ExecReq {
    pub cmd: String,
    /// 执行超时（毫秒），默认 30000，上限 120000
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct ExecResp {
    pub stdout: String,
    pub stderr: String,
    /// 超时未等到退出码时为 null
    pub exit_status: Option<u32>,
    /// true = 命令可能仍在远端运行，输出不完整、退出码不可信
    pub timed_out: bool,
    pub duration_ms: u64,
}

/// `POST /api/agent/sessions/{sid}/exec` — 在会话上执行一条命令
pub async fn exec(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Path(sid): Path<String>,
    Json(req): Json<ExecReq>,
) -> AppResult<Json<ApiResponse<ExecResp>>> {
    require_exec(&principal)?;

    let cmd = req.cmd.trim_end_matches('\n').to_string();
    if cmd.trim().is_empty() {
        return Err(AppError::BadRequest("cmd cannot be empty".into()));
    }

    agent_svc::reap_idle(&state.db).await;

    let sess = agent_svc::get_owned(&sid, principal.token_id)
        .await
        .ok_or_else(|| AppError::NotFound(format!("agent session {sid}")))?;

    // 范围可能在建连之后被收窄：每次执行都重新校验
    let host = service::host::get_by_id(&state.db, sess.host_id).await?;
    if !agent_token::host_in_scope(&state.db, &principal.scopes, host.id, host.gid).await? {
        audit(
            &state,
            &principal,
            Some(&host),
            Some(&sid),
            cmd.clone(),
            None,
            "denied",
            Some("host out of scope"),
        )
        .await;
        return Err(AppError::Forbidden(format!(
            "host {} is not in this token's scope",
            host.id
        )));
    }

    let verdict = agent_svc::detect_danger(&cmd);
    if verdict.dangerous && !principal.scopes.allow_dangerous {
        let reason = verdict.reason.unwrap_or_else(|| "dangerous command".into());
        audit(
            &state,
            &principal,
            Some(&host),
            Some(&sid),
            cmd.clone(),
            None,
            "denied",
            Some(format!("dangerous: {reason}")),
        )
        .await;
        return Err(AppError::Forbidden(format!(
            "command blocked by safety check: {reason}"
        )));
    }

    let timeout = Duration::from_millis(
        req.timeout_ms
            .unwrap_or(DEFAULT_EXEC_TIMEOUT_MS)
            .clamp(1, MAX_EXEC_TIMEOUT_MS),
    );

    let client = ssh_svc::get_client(&sid).await?;
    let started = Instant::now();
    let outcome = client.execute_with_timeout(&cmd, timeout).await;
    let duration_ms = started.elapsed().as_millis() as u64;

    match outcome {
        Ok(r) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&sid),
                cmd.clone(),
                r.exit_status.map(|s| s as i64),
                if r.timed_out { "timeout" } else { "ok" },
                r.timed_out
                    .then(|| "command did not finish within timeout".to_string()),
            )
            .await;
            Ok(ApiResponse::ok(ExecResp {
                stdout: r.stdout,
                stderr: r.stderr,
                exit_status: r.exit_status,
                timed_out: r.timed_out,
                duration_ms,
            }))
        }
        Err(e) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&sid),
                cmd.clone(),
                None,
                "error",
                Some(e.to_string()),
            )
            .await;
            Err(e)
        }
    }
}

// ── 辅助 ──

fn require_exec(principal: &AgentPrincipal) -> AppResult<()> {
    if principal.scopes.allows_exec() {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "this token does not grant the exec capability".into(),
        ))
    }
}

/// 写审计；失败只记日志——命令已经执行，不能因为审计写不进去就让调用方重跑
#[allow(clippy::too_many_arguments)]
async fn audit(
    state: &AppState,
    principal: &AgentPrincipal,
    host: Option<&crate::models::Host>,
    sid: Option<&str>,
    command: String,
    exit_status: Option<i64>,
    outcome: &'static str,
    detail: Option<impl Into<String>>,
) {
    let entry = agent_svc::AuditEntry {
        token_id: Some(principal.token_id),
        token_name: Some(principal.token_name.clone()),
        host_id: host.map(|h| h.id),
        host_name: host.map(|h| h.name.clone()),
        sid: sid.map(str::to_string),
        command,
        exit_status,
        outcome,
        detail: detail.map(Into::into),
    };
    if let Err(e) = agent_svc::write_audit(&state.db, entry).await {
        log::warn!("write agent audit failed: {e}");
    }
}
