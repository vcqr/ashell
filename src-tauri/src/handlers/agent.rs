//! Agent 侧接口（`/api/agent/*`）。
//!
//! 与管理员接口完全隔离：只认 Agent 令牌或全局访问令牌（见 `middleware::agent_auth`），
//! 只暴露「列主机 / 建连 / 执行命令 / 断连 / 复用已激活的终端会话」，
//! 以及需能力位的主机写操作（`host_write` 新增、`host_delete` 删除 / 恢复），
//! 拿不到凭证、备份、本地文件等能力。
//!
//! 两条执行路径：
//! - **exec 通道**（`Session::execute_with_timeout`）：一命令一通道、退出码确定、
//!   stdout/stderr 分离。**无状态 shell**——`cd`/`export` 不跨调用保留。
//! - **复用终端通道**（`terminal_sessions`）：往用户已打开的 PTY 会话注入命令，
//!   shell 有状态、有 TTY，但退出码依赖提示符钩子，可能不可信。

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::errors::{AppError, AppResult};
use crate::handlers::terminal::{self, send_to_terminal};
use crate::handlers::ApiResponse;
use crate::middleware::agent_auth::AgentPrincipal;
use crate::models::HostCreate;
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
        // 全局令牌范围全开；Agent 令牌按授权目录子树 + 单台白名单过滤
        if !principal.is_global
            && !agent_token::host_in_scope(&state.db, &principal.scopes, h.id, h.gid).await?
        {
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

// ── 主机写操作（host_write / host_delete 能力位）──

/// 新增主机入参：只开放 SSH 常用字段，协议固定 ssh。
///
/// 凭证只进不出：`password` 明文入参、服务端加密落库，**响应与审计都不回显**。
#[derive(Debug, Deserialize)]
pub struct CreateHostReq {
    pub name: String,
    pub addr: String,
    pub username: String,
    /// 缺省 22
    pub port: Option<String>,
    pub password: Option<String>,
    /// 私钥文件路径（建连时由服务端读取文件内容）
    pub private_key_path: Option<String>,
    /// 目标目录 id；Agent 令牌必须落在授权目录子树内（缺省 / 0 = 根目录，仅全局令牌可写）
    pub gid: Option<i64>,
    pub desc: Option<String>,
    pub jump_host_id: Option<i64>,
}

/// `POST /api/agent/hosts` — 新增主机
///
/// Agent 令牌需 `host_write` 能力位，且只能落在授权目录子树内（`gid = 0` 的根目录
/// 不属于任何子树，恒不可写）；跳板机同样必须在范围内，否则会间接用到范围外的凭证。
/// 全局访问令牌范围全开。主机密钥**不自动信任**：建连仍需先在 UI 里信任指纹。
pub async fn create_host(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Json(req): Json<CreateHostReq>,
) -> AppResult<Json<ApiResponse<AgentHost>>> {
    if let Err(e) = require_host_write(&principal) {
        audit(
            &state,
            &principal,
            None,
            None,
            String::new(),
            None,
            "denied",
            Some("host_write capability required"),
        )
        .await;
        return Err(e);
    }

    let gid = req.gid.unwrap_or(0);
    if !principal.is_global
        && !agent_token::group_in_scope(&state.db, &principal.scopes, gid).await?
    {
        audit(
            &state,
            &principal,
            None,
            None,
            String::new(),
            None,
            "denied",
            Some(format!("folder {gid} out of scope")),
        )
        .await;
        return Err(AppError::Forbidden(format!(
            "folder {gid} is not in this token's scope; pass the id of a folder inside the \
             token's authorized folders (the root folder 0 is never writable by an agent token)"
        )));
    }

    if let Some(jump_id) = req.jump_host_id {
        let jump = service::host::get_by_id(&state.db, jump_id).await?;
        if !principal.is_global
            && !agent_token::host_in_scope(&state.db, &principal.scopes, jump.id, jump.gid).await?
        {
            audit(
                &state,
                &principal,
                None,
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

    let port = normalize_port(req.port.as_deref())?;
    let input = HostCreate {
        gid,
        name: req.name,
        icon: None,
        color: None,
        addr: req.addr,
        port,
        username: req.username,
        password: req.password,
        desc: req.desc,
        private_key: None,
        private_key_path: req.private_key_path,
        key_passphrase: None,
        protocol: Some("ssh".to_string()),
        baud_rate: None,
        data_bits: None,
        stop_bits: None,
        parity: None,
        flow_control: None,
        keepalive_interval: None,
        inactivity_timeout: None,
        idle_send_interval: None,
        jump_host_id: req.jump_host_id,
        connect_command: None,
        tmux_enabled: false,
        tmux_session: None,
        bastion: false,
    };

    let created = match service::host::create(&state.db, &state.config.crypto_key, input).await {
        Ok(h) => h,
        Err(e) => {
            audit(
                &state,
                &principal,
                None,
                None,
                String::new(),
                None,
                "error",
                Some(e.to_string()),
            )
            .await;
            return Err(e);
        }
    };

    audit(
        &state,
        &principal,
        Some(&created),
        None,
        String::new(),
        None,
        "ok",
        Some("host created"),
    )
    .await;
    Ok(ApiResponse::ok(to_agent_host(&state, created).await?))
}

/// `DELETE /api/agent/hosts/{id}` — 软删除主机（`is_del = 1`，凭证原样保留）
///
/// Agent 令牌需 `host_delete` 能力位，且主机必须在授权范围内。被其他主机当作跳板机
/// 引用时拒绝（400）——先解除引用再删。删除后本令牌在该主机上的会话立即断开；
/// 其他令牌的会话下次执行时因主机记录消失而 404。
pub async fn delete_host(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Path(id): Path<i64>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    if let Err(e) = require_host_delete(&principal) {
        audit(
            &state,
            &principal,
            None,
            None,
            String::new(),
            None,
            "denied",
            Some("host_delete capability required"),
        )
        .await;
        return Err(e);
    }

    // 软删态主机对删除返回 404（幂等：删过的不再重复处理）
    let host = service::host::get_by_id(&state.db, id).await?;
    if !principal.is_global
        && !agent_token::host_in_scope(&state.db, &principal.scopes, host.id, host.gid).await?
    {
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
            "host {id} is not in this token's scope"
        )));
    }

    if let Err(e) = service::host::delete(&state.db, id).await {
        audit(
            &state,
            &principal,
            Some(&host),
            None,
            String::new(),
            None,
            "error",
            Some(e.to_string()),
        )
        .await;
        return Err(e);
    }

    // 主机已不可见：把本令牌在它上面开着的会话一并收掉，不留悬空连接
    for (sid, _) in agent_svc::list_for_token(principal.token_id)
        .await
        .into_iter()
        .filter(|(_, s)| s.host_id == id)
    {
        agent_svc::drop_session(&state.db, &sid, principal.token_id, "host deleted").await;
    }

    audit(
        &state,
        &principal,
        Some(&host),
        None,
        String::new(),
        None,
        "ok",
        Some("host deleted"),
    )
    .await;
    Ok(ApiResponse::ok(serde_json::json!({
        "id": host.id,
        "name": host.name,
        "deleted": true,
    })))
}

/// `POST /api/agent/hosts/{id}/restore` — 恢复软删主机（删除的逆操作，同属 `host_delete`）
///
/// 范围判定按被删主机的 `gid` 走（软删只翻转 `is_del`，目录归属不变）。父目录已删
/// （孤儿）或跳板机目标仍是删除态时无法恢复，返回 409 并带原因。
pub async fn restore_host(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Path(id): Path<i64>,
) -> AppResult<Json<ApiResponse<AgentHost>>> {
    if let Err(e) = require_host_delete(&principal) {
        audit(
            &state,
            &principal,
            None,
            None,
            String::new(),
            None,
            "denied",
            Some("host_delete capability required"),
        )
        .await;
        return Err(e);
    }

    let host = service::host::get_including_deleted(&state.db, id).await?;
    if host.is_del == 0 {
        return Err(AppError::BadRequest(format!("host {id} is not deleted")));
    }
    if !principal.is_global
        && !agent_token::host_in_scope(&state.db, &principal.scopes, host.id, host.gid).await?
    {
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
            "host {id} is not in this token's scope"
        )));
    }

    let r = service::host::restore_many(&state.db, &[id]).await?;
    if r.restored == 0 {
        let reason = r
            .skipped
            .first()
            .map(|s| s.reason.clone())
            .unwrap_or_else(|| "not deleted".to_string());
        audit(
            &state,
            &principal,
            Some(&host),
            None,
            String::new(),
            None,
            "error",
            Some(format!("restore skipped: {reason}")),
        )
        .await;
        return Err(AppError::Conflict(format!(
            "host {id} cannot be restored: {reason}"
        )));
    }

    audit(
        &state,
        &principal,
        Some(&host),
        None,
        String::new(),
        None,
        "ok",
        Some("host restored"),
    )
    .await;
    let restored = service::host::get_by_id(&state.db, id).await?;
    Ok(ApiResponse::ok(to_agent_host(&state, restored).await?))
}

/// 端口归一化：缺省 22；必须是 1-65535 的整数（Agent 侧输入不可信，与前端表单同口径）
fn normalize_port(port: Option<&str>) -> AppResult<String> {
    let p = port
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("22");
    match p.parse::<u16>() {
        Ok(v) if v > 0 => Ok(v.to_string()),
        _ => Err(AppError::BadRequest(format!("invalid port: {p}"))),
    }
}

/// `Host` → 脱敏的 [`AgentHost`]（带目录名）；凭证字段一律不带
async fn to_agent_host(state: &AppState, h: crate::models::Host) -> AppResult<AgentHost> {
    let group_name = service::host::list_with_group(&state.db, Some(h.gid))
        .await?
        .into_iter()
        .find(|x| x.id == h.id)
        .and_then(|x| x.group_name);
    Ok(AgentHost {
        id: h.id,
        name: h.name,
        addr: h.addr,
        port: h.port,
        protocol: h.protocol,
        username: h.username,
        gid: h.gid,
        group_name,
    })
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
    if !principal.is_global
        && !agent_token::host_in_scope(&state.db, &principal.scopes, host.id, host.gid).await?
    {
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
        if !principal.is_global
            && !agent_token::host_in_scope(&state.db, &principal.scopes, jump.id, jump.gid).await?
        {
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
    /// 放行危险命令护栏。**仅全局访问令牌生效**——Agent 令牌以令牌自身的
    /// `allow_dangerous` 为准，不接受按请求覆盖（否则拿到受限令牌就能自提权）。
    pub allow_dangerous: Option<bool>,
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

    // 范围可能在建连之后被收窄：每次执行都重新校验（全局令牌范围全开）
    let host = service::host::get_by_id(&state.db, sess.host_id).await?;
    if !principal.is_global
        && !agent_token::host_in_scope(&state.db, &principal.scopes, host.id, host.gid).await?
    {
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

    // 护栏：Agent 令牌看令牌开关；全局令牌看本次请求是否显式放行
    let allow_dangerous = danger_allowed(&principal, req.allow_dangerous);
    guard_dangerous(&state, &principal, Some(&host), &sid, &cmd, allow_dangerous).await?;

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

// ── 复用已激活的终端会话 ──

/// 可复用的终端会话（用户在 UI 里打开的 SSH / Telnet / 串口 / 本地终端）
#[derive(Debug, Serialize)]
pub struct TerminalSessionInfo {
    pub sid: String,
    /// `ssh` / `telnet` / `serial` / `local`
    pub kind: &'static str,
    /// 关联主机 id；本地终端为 null
    pub host_id: Option<i64>,
    /// 主机名；主机已从列表删除时为 null
    pub host_name: Option<String>,
    /// 完成信号：`hooked`（bash/zsh 钩子，退出码可信）/ `marker`（POSIX sh 标记）/
    /// `none`（无完成信号，只能靠输出静默判断，退出码为 null）
    pub completion: &'static str,
}

/// 终端会话对当前主体的可见性判定结果：`hidden` 有值即不可见
struct TerminalAccess {
    /// 不可见的原因，只写审计，不返回给调用方
    hidden: Option<&'static str>,
    /// 可见的远程会话带出主机记录；本地终端或主机已被删除时为 `None`
    host: Option<crate::models::Host>,
}

/// 终端会话是否对当前主体可见。
///
/// - Agent 令牌需显式开启 `allow_terminal`（默认关）才能复用已激活的终端：
///   无人值守场景只走 exec 通道，终端复用留给临时协作场景。
/// - 本地 PTY 跑在 ashell 自己所在的机器上，不属于任何主机范围：**只对全局令牌开放**。
/// - 远程会话按主机范围判定（全局令牌全开）；主机已从列表删除的会话对 Agent 令牌不可见。
async fn check_terminal(
    state: &AppState,
    principal: &AgentPrincipal,
    meta: ssh_svc::TerminalMeta,
) -> AppResult<TerminalAccess> {
    // Agent 令牌的能力开关：未开启时终端一律不可见（列表为空、注入 404）
    if !principal.is_global && !principal.scopes.allow_terminal {
        return Ok(TerminalAccess {
            hidden: Some("terminal reuse requires the allow_terminal capability"),
            host: None,
        });
    }

    let Some(host_id) = meta.host_id else {
        return Ok(TerminalAccess {
            hidden: (!principal.is_global).then_some("local terminal requires the global token"),
            host: None,
        });
    };

    let host = match service::host::get_by_id(&state.db, host_id).await {
        Ok(h) => Some(h),
        Err(AppError::NotFound(_)) => None,
        Err(e) => return Err(e),
    };
    let mut hidden = None;
    if !principal.is_global {
        let in_scope = match &host {
            Some(h) => {
                agent_token::host_in_scope(&state.db, &principal.scopes, h.id, h.gid).await?
            }
            None => false,
        };
        if !in_scope {
            hidden = Some("terminal session out of scope");
        }
    }
    Ok(TerminalAccess { hidden, host })
}

fn completion_label(mode: ssh_svc::CompletionMode) -> &'static str {
    match mode {
        ssh_svc::CompletionMode::Hooked => "hooked",
        ssh_svc::CompletionMode::Marker => "marker",
        ssh_svc::CompletionMode::None => "none",
    }
}

/// `GET /api/agent/terminal-sessions` — 列出可复用的已激活终端会话
///
/// 这些是用户在 UI 里打开的终端。复用它们执行命令走真实 PTY：shell 有状态
/// （`cd` / `export` / `sudo -s` 的效果都保留）、有 TTY，代价是命令会原样出现在
/// 用户的屏幕上，退出码也只在 `completion` 不是 `none` 时可靠。
pub async fn terminal_sessions(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
) -> AppResult<Json<ApiResponse<Vec<TerminalSessionInfo>>>> {
    let mut out = Vec::new();
    for (sid, meta, completion) in ssh_svc::list_terminal_sessions().await {
        let access = check_terminal(&state, &principal, meta).await?;
        if access.hidden.is_some() {
            continue;
        }
        out.push(TerminalSessionInfo {
            sid,
            kind: meta.kind,
            host_id: meta.host_id,
            host_name: access.host.map(|h| h.name),
            completion: completion_label(completion),
        });
    }
    out.sort_by(|a, b| {
        (a.kind, a.host_name.as_deref(), a.sid.as_str()).cmp(&(
            b.kind,
            b.host_name.as_deref(),
            b.sid.as_str(),
        ))
    });
    Ok(ApiResponse::ok(out))
}

#[derive(Debug, Deserialize)]
pub struct TerminalExecReq {
    pub cmd: String,
    /// 等待输出的硬上限（毫秒），默认 30000，上限 120000
    pub wait_ms: Option<u64>,
    /// 放行危险命令护栏，语义同 [`ExecReq::allow_dangerous`]（仅全局访问令牌生效）
    pub allow_dangerous: Option<bool>,
}

/// `POST /api/agent/terminal-sessions/{sid}/exec` 的结果：各字段语义同
/// `POST /api/ssh/send/{sid}`，另带会话标识
#[derive(Debug, Serialize)]
pub struct TerminalExecResp {
    pub sid: String,
    pub kind: &'static str,
    pub host_id: Option<i64>,
    pub host_name: Option<String>,
    /// 会话的完成信号（同 [`TerminalSessionInfo::completion`]）；`none` 时
    /// `exit_code` 恒为 null，调用方据此区分「拿不到」与「丢了」
    pub completion: &'static str,
    #[serde(flatten)]
    pub result: terminal::SendResult,
}

/// `POST /api/agent/terminal-sessions/{sid}/exec` — 往已激活的终端会话注入命令
///
/// 与 [`exec`] 的区别：`exec` 自己开无状态通道，这里借用用户屏幕上的那条 shell。
/// 调用方应假设用户正看着这个终端——不要注入密码、不要跑全屏程序。
pub async fn terminal_exec(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Path(sid): Path<String>,
    Json(req): Json<TerminalExecReq>,
) -> AppResult<Json<ApiResponse<TerminalExecResp>>> {
    require_exec(&principal)?;

    let cmd = req.cmd.trim_end_matches('\n').to_string();
    if cmd.trim().is_empty() {
        return Err(AppError::BadRequest("cmd cannot be empty".into()));
    }

    // 不可见与不存在同样 404，不向外区分
    let (meta, completion) = ssh_svc::get_terminal_state(&sid)
        .await
        .ok_or_else(|| AppError::NotFound(format!("terminal session {sid}")))?;
    let access = check_terminal(&state, &principal, meta).await?;
    if let Some(reason) = access.hidden {
        audit(
            &state,
            &principal,
            None,
            Some(&sid),
            cmd,
            None,
            "denied",
            Some(reason),
        )
        .await;
        return Err(AppError::NotFound(format!("terminal session {sid}")));
    }
    let host = access.host;

    let allow_dangerous = danger_allowed(&principal, req.allow_dangerous);
    guard_dangerous(
        &state,
        &principal,
        host.as_ref(),
        &sid,
        &cmd,
        allow_dangerous,
    )
    .await?;

    // 以换行结尾才算完整命令：才会追加完成标记并等到退出码
    let wait_ms = req.wait_ms.unwrap_or_else(terminal::default_wait_ms);
    let outcome = send_to_terminal(&sid, &format!("{cmd}\n"), wait_ms).await;

    match outcome {
        Ok(r) => {
            // 没完成信号的会话（本地 / Telnet / 串口、csh/fish）靠输出静默收尾是
            // 常态；有钩子却没等到事件才说明命令可能还在跑。两者都如实写进审计
            let detail = if r.session_closed {
                "terminal reuse, session closed while collecting"
            } else if completion == ssh_svc::CompletionMode::None {
                "terminal reuse, no completion signal on this session"
            } else if r.quiesced {
                "terminal reuse, completion signal not observed (command may still be running)"
            } else if !r.completed {
                "terminal reuse, no completion signal on this session"
            } else {
                "terminal reuse"
            };
            audit(
                &state,
                &principal,
                host.as_ref(),
                Some(&sid),
                cmd,
                r.exit_code.map(i64::from),
                if r.timed_out { "timeout" } else { "ok" },
                Some(detail),
            )
            .await;
            Ok(ApiResponse::ok(TerminalExecResp {
                sid,
                kind: meta.kind,
                host_id: meta.host_id,
                host_name: host.map(|h| h.name),
                completion: completion_label(completion),
                result: r,
            }))
        }
        Err(e) => {
            audit(
                &state,
                &principal,
                host.as_ref(),
                Some(&sid),
                cmd,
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

/// 新增主机门禁：全局令牌范围全开；Agent 令牌看 `host_write` 能力位
fn require_host_write(principal: &AgentPrincipal) -> AppResult<()> {
    if principal.is_global || principal.scopes.allows_host_write() {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "this token does not grant the host_write capability; the user needs to enable \
             「允许添加主机」 on the token in AShell settings"
                .into(),
        ))
    }
}

/// 删除 / 恢复主机门禁：全局令牌范围全开；Agent 令牌看 `host_delete` 能力位
fn require_host_delete(principal: &AgentPrincipal) -> AppResult<()> {
    if principal.is_global || principal.scopes.allows_host_delete() {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "this token does not grant the host_delete capability; the user needs to enable \
             「允许删除主机」 on the token in AShell settings"
                .into(),
        ))
    }
}

/// 护栏放行判定：Agent 令牌看令牌开关；全局令牌看本次请求是否显式放行
fn danger_allowed(principal: &AgentPrincipal, requested: Option<bool>) -> bool {
    principal.scopes.allow_dangerous || (principal.is_global && requested == Some(true))
}

/// 命中危险命令护栏时写审计并返回 403
async fn guard_dangerous(
    state: &AppState,
    principal: &AgentPrincipal,
    host: Option<&crate::models::Host>,
    sid: &str,
    cmd: &str,
    allow_dangerous: bool,
) -> AppResult<()> {
    let verdict = agent_svc::detect_danger(cmd);
    if !verdict.dangerous || allow_dangerous {
        return Ok(());
    }
    let reason = verdict.reason.unwrap_or_else(|| "dangerous command".into());
    audit(
        state,
        principal,
        host,
        Some(sid),
        cmd.to_string(),
        None,
        "denied",
        Some(format!("dangerous: {reason}")),
    )
    .await;
    // 403 里就地写明审批流程：这是 agent 一定会读到的时刻。
    // 全局令牌可经用户同意后按次放行；Agent 令牌需用户调整令牌设置
    let hint = if principal.is_global {
        "if the user explicitly approves THIS command, retry once with allow_dangerous=true; \
         otherwise do not try to bypass the guard"
    } else {
        "this token cannot lift the guard; if the user approves, they need to enable \
         allow_dangerous on the token in AShell settings"
    };
    Err(AppError::Forbidden(format!(
        "command blocked by safety check: {reason}. {hint}"
    )))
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
        // 全局令牌没有 agent_tokens 行：token_id 留空，靠 token_name 区分
        token_id: (!principal.is_global).then_some(principal.token_id),
        token_name: Some(principal.token_name.clone()),
        host_id: host.map(|h| h.id),
        host_name: host.map(|h| h.name.clone()),
        host_addr: host.map(|h| h.addr.clone()),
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
