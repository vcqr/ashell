//! Agent 侧接口（`/api/agent/*`）。
//!
//! 与管理员接口完全隔离：只认 Agent 令牌或全局访问令牌（见 `middleware::agent_auth`），
//! 暴露「列主机 / 列目录 / 自省 / 建连 / 执行命令 / 断连 / 复用已激活的终端会话」，
//! 以及需能力位的主机写操作（`host_write` 新增 / 修改、`host_delete` 删除 / 恢复）；
//! SFTP 文件传输与后台长任务分别在 `agent_sftp` / `agent_jobs` 模块。拿不到凭证、备份等能力。
//!
//! 两条执行路径：
//! - **exec 通道**（`Session::execute_with_timeout`）：一命令一通道、退出码确定、
//!   stdout/stderr 分离。**无状态 shell**——`cd`/`export` 不跨调用保留。
//! - **复用终端通道**（`terminal_sessions`）：往用户已打开的 PTY 会话注入命令，
//!   shell 有状态、有 TTY，但退出码依赖提示符钩子，可能不可信。

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::errors::{AppError, AppResult, KbdPrompt};
use crate::handlers::terminal::{self, send_to_terminal};
use crate::handlers::ApiResponse;
use crate::middleware::agent_auth::AgentPrincipal;
use crate::models::{AgentScopes, Host, HostCreate, HostUpdate};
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
    /// 备注（供 add-host / update-host 写后读回确认；非凭证字段）
    pub desc: Option<String>,
    /// 跳板机主机 id（供写后读回确认；非凭证字段）
    pub jump_host_id: Option<i64>,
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
            desc: h.desc,
            jump_host_id: h.jump_host_id,
        });
    }
    Ok(ApiResponse::ok(out))
}

// ── 目录列表 / 令牌自省（只读自身范围，不需要能力位）──

/// 授权范围内的目录（不给 `path`：那是祖先链 id，会泄露范围外的目录结构）
#[derive(Debug, Serialize)]
pub struct AgentGroup {
    pub id: i64,
    pub parent_id: i64,
    pub name: String,
    pub level: i64,
}

/// `GET /api/agent/groups` — 列出令牌授权范围内的目录
///
/// `add-host --gid` / `update-host --gid` 需要目录 id，而主机列表里只有目录名、
/// 空目录完全看不见——这里是 agent 拿 gid 的唯一途径。全局令牌返回全部目录。
pub async fn groups(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
) -> AppResult<Json<ApiResponse<Vec<AgentGroup>>>> {
    let all = service::group::list_all(&state.db).await?;
    // Agent 令牌：授权目录自身 + 整棵子树（一次取全集，不逐个判范围）
    let allowed = if principal.is_global {
        None
    } else {
        Some(agent_token::authorized_group_ids(&state.db, &principal.scopes).await?)
    };
    let out = all
        .into_iter()
        .filter(|g| allowed.as_ref().is_none_or(|ids| ids.contains(&g.id)))
        .map(|g| AgentGroup {
            id: g.id,
            parent_id: g.parent_id,
            name: g.name,
            level: g.level,
        })
        .collect();
    Ok(ApiResponse::ok(out))
}

/// 令牌自省结果。**不含 `token_hash`，也不透原始 scopes 字符串**（解析成结构化范围）
#[derive(Debug, Serialize)]
pub struct WhoamiResp {
    /// true = 全局访问令牌：范围全开，没有 `agent_tokens` 行
    pub global: bool,
    pub token_id: Option<i64>,
    pub name: String,
    /// 令牌前缀（`ash_` + 8 位 hex），仅 Agent 令牌有
    pub prefix: Option<String>,
    /// 结构化授权范围；全局令牌为 null（不合成一份假的 caps）
    pub scopes: Option<AgentScopes>,
    pub expires_at: Option<String>,
    pub created_at: Option<String>,
    pub last_used_at: Option<String>,
}

/// `GET /api/agent/whoami` — 当前凭据是谁、能做什么
///
/// 让 agent 在被 403 挡住时能自己看清范围与能力位，而不是靠错误文案反推。
pub async fn whoami(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
) -> AppResult<Json<ApiResponse<WhoamiResp>>> {
    if principal.is_global {
        return Ok(ApiResponse::ok(WhoamiResp {
            global: true,
            token_id: None,
            name: principal.token_name.clone(),
            prefix: None,
            scopes: None,
            expires_at: None,
            created_at: None,
            last_used_at: None,
        }));
    }

    let token = agent_token::get(&state.db, principal.token_id).await?;
    Ok(ApiResponse::ok(WhoamiResp {
        global: false,
        token_id: Some(token.id),
        name: token.name,
        prefix: Some(token.prefix),
        scopes: Some(agent_token::parse_scopes(&token.scopes)),
        expires_at: token.expires_at,
        created_at: token.created_at,
        last_used_at: token.last_used_at,
    }))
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

/// 更新主机入参：**未传即不变**（与 UI 编辑表单「总是发送当前值」的口径相反）。
///
/// 凭证只进不出：`password` 明文入参、服务端加密落库，响应与审计都不回显。
#[derive(Debug, Default, Deserialize)]
pub struct UpdateHostReq {
    pub name: Option<String>,
    pub addr: Option<String>,
    pub username: Option<String>,
    pub port: Option<String>,
    pub password: Option<String>,
    /// 显式清除密码（与 `password` 互斥）
    #[serde(default)]
    pub clear_password: bool,
    pub private_key_path: Option<String>,
    pub gid: Option<i64>,
    pub desc: Option<String>,
    pub jump_host_id: Option<i64>,
    /// 显式清除跳板机（与 `jump_host_id` 互斥）
    #[serde(default)]
    pub clear_jump_host: bool,
}

/// `PUT /api/agent/hosts/{id}` — 修改主机（需 `host_write` 能力位）
///
/// 范围纪律与新增一致：原主机必须在范围内；改目录时新目录必须 `group_in_scope`；
/// 设跳板机时跳板机必须在范围内。**只允许 ssh 主机**——非 ssh 主机的串口 / Telnet
/// 参数不在本接口暴露，强行更新容易误清。
pub async fn update_host(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateHostReq>,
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
    if req.password.is_some() && req.clear_password {
        return Err(AppError::BadRequest(
            "password and clear_password are mutually exclusive".into(),
        ));
    }
    if req.jump_host_id.is_some() && req.clear_jump_host {
        return Err(AppError::BadRequest(
            "jump_host_id and clear_jump_host are mutually exclusive".into(),
        ));
    }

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
    if host.protocol != "ssh" {
        return Err(AppError::BadRequest(format!(
            "host {id} uses protocol {}; only ssh hosts can be updated through the agent API",
            host.protocol
        )));
    }

    // 换目录：新目录必须落在授权目录子树内（根目录对 Agent 令牌恒不可写）
    if let Some(gid) = req.gid {
        if gid != host.gid
            && !principal.is_global
            && !agent_token::group_in_scope(&state.db, &principal.scopes, gid).await?
        {
            audit(
                &state,
                &principal,
                Some(&host),
                None,
                String::new(),
                None,
                "denied",
                Some(format!("folder {gid} out of scope")),
            )
            .await;
            return Err(AppError::Forbidden(format!(
                "folder {gid} is not in this token's scope"
            )));
        }
    }

    if let Some(jump_id) = req.jump_host_id {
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

    let changed = changed_field_names(&req);
    let input = build_host_update(&host, req)?;
    let updated = match service::host::update(&state.db, &state.config.crypto_key, id, input).await
    {
        Ok(h) => h,
        Err(e) => {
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
    };

    audit(
        &state,
        &principal,
        Some(&updated),
        None,
        String::new(),
        None,
        "ok",
        Some(format!("host updated: {}", changed.join(","))),
    )
    .await;
    Ok(ApiResponse::ok(to_agent_host(&state, updated).await?))
}

/// 请求里实际要改的字段名（审计只记字段名，**绝不记值**——密码不能进审计）
fn changed_field_names(req: &UpdateHostReq) -> Vec<&'static str> {
    let mut out = Vec::new();
    if req.name.is_some() {
        out.push("name");
    }
    if req.addr.is_some() {
        out.push("addr");
    }
    if req.username.is_some() {
        out.push("username");
    }
    if req.port.is_some() {
        out.push("port");
    }
    if req.password.is_some() {
        out.push("password");
    }
    if req.clear_password {
        out.push("clear_password");
    }
    if req.private_key_path.is_some() {
        out.push("private_key_path");
    }
    if req.gid.is_some() {
        out.push("gid");
    }
    if req.desc.is_some() {
        out.push("desc");
    }
    if req.jump_host_id.is_some() {
        out.push("jump_host_id");
    }
    if req.clear_jump_host {
        out.push("clear_jump_host");
    }
    out
}

/// [`UpdateHostReq`] → [`HostUpdate`]，把「未传即不变」翻译成 service 层的语义。
///
/// 关键点：`HostUpdate` 里 `icon` / `color` / `desc` / `private_key_path` /
/// `keepalive_interval` / `inactivity_timeout` / `idle_send_interval` 是**缺省即清空**
/// （UI 编辑表单总是发送当前值），本接口不暴露的字段必须用当前值回填，
/// 暴露但未传的 `desc` / `private_key_path` 同样回填——否则 agent 改个端口就把备注清了。
fn build_host_update(cur: &Host, req: UpdateHostReq) -> AppResult<HostUpdate> {
    let port = req
        .port
        .as_deref()
        .map(|p| normalize_port(Some(p)))
        .transpose()?;
    Ok(HostUpdate {
        gid: req.gid,
        name: req.name,
        // 以下七个字段 service 层直接覆盖，缺省即清空 → 一律回填当前值
        // （HostUpdate 的字段本身是 Option：回填 cur 的值即可，cur 为 None 时传 None）
        icon: cur.icon.clone(),
        color: cur.color.clone(),
        desc: req.desc.or_else(|| cur.desc.clone()),
        private_key_path: req
            .private_key_path
            .or_else(|| cur.private_key_path.clone()),
        keepalive_interval: cur.keepalive_interval,
        inactivity_timeout: cur.inactivity_timeout,
        idle_send_interval: cur.idle_send_interval,
        addr: req.addr,
        port,
        username: req.username,
        // 凭证：None = 不修改；空串 = 清除
        password: if req.clear_password {
            Some(String::new())
        } else {
            req.password
        },
        // 私钥内容 / passphrase / 协议 / 串口参数 / tmux / bastion 不对外暴露，保持不变
        private_key: None,
        key_passphrase: None,
        protocol: None,
        baud_rate: None,
        data_bits: None,
        stop_bits: None,
        parity: None,
        flow_control: None,
        // 双层 Option：None = 不修改；Some(None) = 清除
        jump_host_id: if req.clear_jump_host {
            Some(None)
        } else {
            req.jump_host_id.map(Some)
        },
        connect_command: None,
        tmux_enabled: None,
        tmux_session: None,
        bastion: None,
    })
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
        desc: h.desc,
        jump_host_id: h.jump_host_id,
    })
}

// ── 会话 ──

#[derive(Debug, Deserialize)]
pub struct CreateSessionReq {
    pub host_id: i64,
    /// 复用该令牌在该主机上已有的会话（默认 true）。false = 强制新建一条。
    pub reuse: Option<bool>,
    /// keyboard-interactive（2FA/TOTP）应答：对应上一次 401 `keyboard_interactive`
    /// 响应里 `prompts` 中 `answered=false` 的提示（按出现顺序）。
    ///
    /// 安全约定：`answered=true` 的密码式提示由服务端本地用 `given` 补回对应位置，
    /// `given`（含已存密码明文）绝不下发给调用方；若直接传与 `prompts` 等长的完整
    /// 位置数组则按位置原样作为重放序列（供预置验证码首连使用）。
    #[serde(default)]
    pub kbd_answers: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
pub struct CreateSessionResp {
    pub sid: String,
    pub host_id: i64,
    pub host_name: String,
    /// true = 复用了已有会话（未新建 SSH 连接）
    pub reused: bool,
}

// ── 2FA / keyboard-interactive 待应答挑战缓存（仅服务端内存）──
//
// 目的：REST 调用方只回传「未答提示（answered=false）的答案」，由服务端把它和上一次
// 挑战里的 `given`（已自动应答项，含已存密码明文）按提示位置拼回完整重放序列——
// 既保证位置对齐（密码提示和验证码提示交错也不会错位），又绝不把密码明文发给 CLI/MCP。

/// 待应答挑战有效期（5 分钟，覆盖人找验证码 / agent 向用户要码的时间）
const KBD_PENDING_TTL: Duration = Duration::from_secs(5 * 60);
/// 全局待应答挑战条数上限（防恶意刷 401 撑内存）
const KBD_PENDING_MAX: usize = 64;

struct PendingKbd {
    prompts: Vec<KbdPrompt>,
    given: Vec<String>,
    /// 该机器最近一次拼好/确认过的完整位置答案（多跳场景跳板机先答完再答目标机时沿用）
    resolved: Vec<String>,
    updated_at: Instant,
}

/// key = `(token_id, 被挑战机器的 host_id)`（跳板机挑战的 host_id 是跳板机自己的 id）
static PENDING_KBD: LazyLock<tokio::sync::Mutex<HashMap<(i64, i64), PendingKbd>>> =
    LazyLock::new(|| tokio::sync::Mutex::new(HashMap::new()));

fn prune_kbd_pending(map: &mut HashMap<(i64, i64), PendingKbd>) {
    let now = Instant::now();
    map.retain(|_, v| now.duration_since(v.updated_at) <= KBD_PENDING_TTL);
}

async fn record_kbd_pending(
    token_id: i64,
    challenged_host_id: i64,
    prompts: Vec<KbdPrompt>,
    given: Vec<String>,
) {
    let mut map = PENDING_KBD.lock().await;
    prune_kbd_pending(&mut map);
    while map.len() >= KBD_PENDING_MAX {
        let oldest_key = map
            .iter()
            .min_by_key(|(_, v)| v.updated_at)
            .map(|(k, _)| *k);
        match oldest_key {
            Some(k) => {
                map.remove(&k);
            }
            None => break,
        }
    }
    map.insert(
        (token_id, challenged_host_id),
        PendingKbd {
            prompts,
            given,
            resolved: Vec::new(),
            updated_at: Instant::now(),
        },
    );
}

async fn clear_kbd_pending(token_id: i64, host_ids: &[i64]) {
    let mut map = PENDING_KBD.lock().await;
    for id in host_ids {
        map.remove(&(token_id, *id));
    }
}

/// 返回 `(jump_kbd, target_kbd)`。
///
/// 有缓存挑战时：把调用方给的「未答项答案」与缓存的 `given` 按 `prompts` 位置交错拼回
/// 完整重放序列（长度校验不符返回 400 并在消息里列出期望的未答提示，不浪费 SSH 认证次数）；
/// 无缓存挑战时（首次直接带 `--totp` / `kbd_answers` 预置码）：目标机直接使用给定数组按位置
/// 重放——单提示 TOTP 场景一次即通，多提示场景由对端再发 401 建立缓存后精确重试。
async fn plan_kbd_replay(
    token_id: i64,
    target_host_id: i64,
    jump_host_id: Option<i64>,
    target_password: Option<&str>,
    jump_password: Option<&str>,
    user_answers: &[String],
) -> AppResult<(Vec<String>, Vec<String>)> {
    let mut map = PENDING_KBD.lock().await;
    prune_kbd_pending(&mut map);

    let mut candidates: Vec<(i64, Instant)> = Vec::new();
    if let Some(e) = map.get(&(token_id, target_host_id)) {
        candidates.push((target_host_id, e.updated_at));
    }
    if let Some(jid) = jump_host_id {
        if let Some(e) = map.get(&(token_id, jid)) {
            candidates.push((jid, e.updated_at));
        }
    }
    candidates.sort_by_key(|(_, t)| *t);

    if let Some((challenged_id, _)) = candidates.last().copied() {
        let full = {
            let entry = map
                .get(&(token_id, challenged_id))
                .expect("candidate entry just read under lock");
            let pw = if challenged_id == target_host_id {
                target_password
            } else {
                jump_password
            };
            build_replay_for_challenge(&entry.prompts, &entry.given, pw, user_answers)?
        };
        if let Some(entry) = map.get_mut(&(token_id, challenged_id)) {
            entry.resolved = full.clone();
            entry.updated_at = Instant::now();
        }
        let jump_kbd = jump_host_id
            .and_then(|jid| map.get(&(token_id, jid)))
            .map(|e| e.resolved.clone())
            .unwrap_or_default();
        let target_kbd = map
            .get(&(token_id, target_host_id))
            .map(|e| e.resolved.clone())
            .unwrap_or_default();
        return Ok((jump_kbd, target_kbd));
    }

    Ok((Vec::new(), user_answers.to_vec()))
}

/// 把 `user_answers`（对应 `answered=false` 的提示）与服务端本地的 `stored_password`
/// 按 `prompts` 原始顺序交错拼回完整位置序列（`answered=true` 的密码位置）。
///
/// 为什么优先用 `stored_password` 而不是 `given`：首连盲发 `--totp` 时 `replay` 会把用户
/// 验证码填进密码位置并把该值也 push 进 `given`（真 PAM e2e 实测），导致 `given` 里的
/// 「已答值」是被错放的验证码而不是密码。因此只要本机有已存密码，所有 `answered=true`
/// 位置一律用本机真实密码回填；无已存密码时才兜底用 `given`（顺序仍保持一一对应）。
/// 调用方若传了与 `prompts` 等长的完整数组（且不同于未答数），视为显式全位置序列原样接受。
fn build_replay_for_challenge(
    prompts: &[KbdPrompt],
    given: &[String],
    stored_password: Option<&str>,
    user_answers: &[String],
) -> AppResult<Vec<String>> {
    let unanswered: Vec<&str> = prompts
        .iter()
        .filter(|p| !p.answered)
        .map(|p| p.prompt.as_str())
        .collect();
    let has_local_pw = stored_password.is_some_and(|s| !s.is_empty());

    if user_answers.len() == unanswered.len()
        && (has_local_pw || given.len() == prompts.len() - unanswered.len())
    {
        let mut out = Vec::with_capacity(prompts.len());
        let mut gi = given.iter();
        let mut ui = user_answers.iter();
        for p in prompts {
            if p.answered {
                let fallback = gi.next().cloned();
                let v = stored_password
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or(fallback)
                    .unwrap_or_default();
                out.push(v);
            } else {
                out.push(ui.next().cloned().unwrap_or_default());
            }
        }
        return Ok(out);
    }
    if user_answers.len() == prompts.len() && unanswered.len() != prompts.len() {
        return Ok(user_answers.to_vec());
    }

    let expected_list = unanswered
        .iter()
        .map(|s| format!("{s:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    Err(AppError::BadRequest(format!(
        "kbd_answers count mismatch: got {} answer(s), expected {} for unanswered prompts (answered=false): [{}] (or {} for a full positional sequence)",
        user_answers.len(),
        unanswered.len(),
        expected_list,
        prompts.len()
    )))
}

/// `POST /api/agent/sessions` — 无 UI 建立 SSH 会话
///
/// Agent 是多轮命令场景，默认**复用**该令牌在该主机上已有的会话：复用前先探活
/// （开通道立即关闭），连接已断就丢弃陈旧会话并重建，避免把死 sid 交给调用方。
/// 传 `reuse: false` 强制新建。
///
/// 主机密钥未信任时返回 `HostKeyVerify`（409），**不做自动信任**：必须先在 UI 里信任指纹。
/// 需要 2FA / keyboard-interactive 时返回 401 `kind: keyboard_interactive` + `prompts`
/// （不含已自动应答的密码），调用方带 `kbd_answers` 重试即可；一旦会话建立，后续复用不再要码。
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
                clear_kbd_pending(principal.token_id, &[host.id]).await;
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

    // connect_prepared 覆盖跳板机与目标机各自的 keyboard-interactive 应答序列；
    // jump_host 凭证仅在服务端内存解密使用，不下发给调用方
    let jump_host = match with_creds.jump_host_id {
        Some(jid) => Some(
            service::host::get_with_credentials(&state.db, &state.config.crypto_key, jid).await?,
        ),
        None => None,
    };
    let jump_ids: Vec<i64> = jump_host.as_ref().map(|j| vec![j.id]).unwrap_or_default();
    let mut watched_ids = vec![host.id];
    watched_ids.extend(jump_ids.iter().copied());

    let (jump_kbd, target_kbd) = match req.kbd_answers.as_deref() {
        Some(answers) if !answers.is_empty() => {
            plan_kbd_replay(
                principal.token_id,
                host.id,
                jump_host.as_ref().map(|j| j.id),
                with_creds.password.as_deref(),
                jump_host.as_ref().and_then(|j| j.password.as_deref()),
                answers,
            )
            .await?
        }
        _ => (Vec::new(), Vec::new()),
    };

    let sid = Uuid::new_v4().to_string();
    let session = match ssh_svc::Session::connect_prepared(
        &state.db,
        jump_host.as_ref(),
        &with_creds,
        &jump_kbd,
        &target_kbd,
        ssh_svc::noop_stage_reporter(),
    )
    .await
    {
        Ok(s) => {
            clear_kbd_pending(principal.token_id, &watched_ids).await;
            s
        }
        Err(e) => {
            if let AppError::KeyboardInteractiveRequired {
                host_id: challenged_id,
                prompts,
                given,
                ..
            } = &e
            {
                record_kbd_pending(
                    principal.token_id,
                    *challenged_id,
                    prompts.clone(),
                    given.clone(),
                )
                .await;
            }
            // 审计 command 固定为空、detail 只写 AppError 文案（不含任何密码或验证码答案）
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

pub(crate) fn require_exec(principal: &AgentPrincipal) -> AppResult<()> {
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

/// 文件传输门禁：全局令牌范围全开；Agent 令牌看 `sftp` 能力位
pub(crate) fn require_sftp(principal: &AgentPrincipal) -> AppResult<()> {
    if principal.is_global || principal.scopes.allows_sftp() {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "this token does not grant the sftp capability; the user needs to enable \
             「允许文件传输」 on the token in AShell settings"
                .into(),
        ))
    }
}

/// 护栏放行判定：Agent 令牌看令牌开关；全局令牌看本次请求是否显式放行
pub(crate) fn danger_allowed(principal: &AgentPrincipal, requested: Option<bool>) -> bool {
    principal.scopes.allow_dangerous || (principal.is_global && requested == Some(true))
}

/// 命中危险命令护栏时写审计并返回 403
pub(crate) async fn guard_dangerous(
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
pub(crate) async fn audit(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AgentToken;

    fn host_fixture() -> Host {
        Host {
            id: 7,
            gid: 3,
            name: "web-1".into(),
            icon: Some("server".into()),
            color: None,
            addr: "10.0.0.5".into(),
            port: "22".into(),
            username: "root".into(),
            password: Some("ciphertext".into()),
            desc: Some("生产 Web".into()),
            is_del: 0,
            private_key: Some("cipher-key".into()),
            private_key_path: Some("/home/me/.ssh/id_ed25519".into()),
            key_passphrase: Some("cipher-pass".into()),
            protocol: "ssh".into(),
            baud_rate: None,
            data_bits: None,
            stop_bits: None,
            parity: None,
            flow_control: None,
            keepalive_interval: Some(30),
            inactivity_timeout: Some(120),
            idle_send_interval: Some(0),
            jump_host_id: Some(9),
            connect_command: Some("tmux attach".into()),
            tmux_enabled: true,
            tmux_session: Some("work".into()),
            bastion: false,
            created_at: None,
            updated_at: None,
        }
    }

    /// 只改端口：未暴露字段与未传字段必须原样回填，
    /// 否则 service 层「缺省即清空」会把备注 / 图标 / 保活配置悄悄抹掉
    #[test]
    fn update_only_touches_provided_fields() {
        let cur = host_fixture();
        let input = build_host_update(
            &cur,
            UpdateHostReq {
                port: Some("2222".into()),
                ..Default::default()
            },
        )
        .unwrap();

        assert_eq!(input.port.as_deref(), Some("2222"));
        // 覆盖型字段回填当前值
        assert_eq!(input.icon, cur.icon);
        assert_eq!(input.color, cur.color);
        assert_eq!(input.desc, cur.desc);
        assert_eq!(input.private_key_path, cur.private_key_path);
        assert_eq!(input.keepalive_interval, cur.keepalive_interval);
        assert_eq!(input.inactivity_timeout, cur.inactivity_timeout);
        assert_eq!(input.idle_send_interval, cur.idle_send_interval);
        // 未暴露 / 未传 = 不修改
        assert!(input.name.is_none() && input.addr.is_none() && input.username.is_none());
        assert!(input.gid.is_none());
        assert!(input.password.is_none());
        assert!(input.private_key.is_none() && input.key_passphrase.is_none());
        assert!(input.protocol.is_none());
        assert!(input.tmux_enabled.is_none() && input.bastion.is_none());
        // 双层 Option：外层 None = 不修改（内层 Some 才是设置 / 清除）
        assert!(input.jump_host_id.is_none());
        assert!(input.connect_command.is_none());
        assert!(input.tmux_session.is_none());
    }

    /// 显式清除开关：密码传空串、跳板机传 Some(None)
    #[test]
    fn update_clear_switches_map_to_service_semantics() {
        let cur = host_fixture();
        let input = build_host_update(
            &cur,
            UpdateHostReq {
                clear_password: true,
                clear_jump_host: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(input.password.as_deref(), Some(""));
        assert_eq!(input.jump_host_id, Some(None));

        // 显式设置跳板机 / 密码
        let input = build_host_update(
            &cur,
            UpdateHostReq {
                password: Some("new-pass".into()),
                jump_host_id: Some(5),
                name: Some("web-2".into()),
                addr: Some("10.0.0.6".into()),
                username: Some("deploy".into()),
                gid: Some(4),
                desc: Some("新备注".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(input.password.as_deref(), Some("new-pass"));
        assert_eq!(input.jump_host_id, Some(Some(5)));
        assert_eq!(input.name.as_deref(), Some("web-2"));
        assert_eq!(input.gid, Some(4));
        assert_eq!(input.desc.as_deref(), Some("新备注"));
    }

    /// 端口走与新增同一套校验
    #[test]
    fn update_rejects_invalid_port() {
        let cur = host_fixture();
        for bad in ["0", "70000", "abc"] {
            assert!(
                build_host_update(
                    &cur,
                    UpdateHostReq {
                        port: Some(bad.into()),
                        ..Default::default()
                    },
                )
                .is_err(),
                "should reject port {bad}"
            );
        }
    }

    /// 审计只记字段名，不记值（密码不能进审计）
    #[test]
    fn changed_fields_list_names_only() {
        let names = changed_field_names(&UpdateHostReq {
            port: Some("2222".into()),
            password: Some("secret".into()),
            clear_jump_host: true,
            ..Default::default()
        });
        assert_eq!(names, vec!["port", "password", "clear_jump_host"]);
        assert!(changed_field_names(&UpdateHostReq::default()).is_empty());
    }

    /// whoami 的响应体里绝不能出现 token_hash 或原始 scopes 字符串
    #[test]
    fn whoami_response_never_leaks_token_hash() {
        let token = AgentToken {
            id: 1,
            name: "CI".into(),
            prefix: "ash_1234abcd".into(),
            token_hash: "deadbeef".into(),
            scopes: r#"{"groups":[3],"hosts":[],"caps":["exec","sftp"],"allow_dangerous":false,"allow_terminal":false}"#.into(),
            expires_at: None,
            last_used_at: None,
            revoked_at: None,
            created_at: None,
            updated_at: None,
        };
        let resp = WhoamiResp {
            global: false,
            token_id: Some(token.id),
            name: token.name.clone(),
            prefix: Some(token.prefix.clone()),
            scopes: Some(agent_token::parse_scopes(&token.scopes)),
            expires_at: token.expires_at.clone(),
            created_at: token.created_at.clone(),
            last_used_at: token.last_used_at.clone(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(!json.contains("deadbeef"), "token_hash leaked: {json}");
        assert!(!json.contains("token_hash"));
        // scopes 是结构化的，不是原始字符串
        assert!(json.contains("\"caps\":[\"exec\",\"sftp\"]"));
        assert!(json.contains("\"groups\":[3]"));
    }

    /// 位置拼接：answered=false 的答案填进各自提示位置，answered=true 用 given 原位回填，
    /// 密码提示在前或在后都不会错位；given 永不出现在 401 HTTP 响应体里
    #[test]
    fn kbd_replay_splices_positions_without_leaking_given() {
        let prompts = vec![
            KbdPrompt {
                prompt: "Password:".into(),
                echo: false,
                answered: true,
            },
            KbdPrompt {
                prompt: "Verification code:".into(),
                echo: true,
                answered: false,
            },
        ];
        let given = vec!["S3cretPassword".to_string()];
        let full = build_replay_for_challenge(
            &prompts,
            &given,
            Some("S3cretPassword"),
            &["123456".to_string()],
        )
        .unwrap();
        assert_eq!(
            full,
            vec!["S3cretPassword".to_string(), "123456".to_string()]
        );

        // 反向顺序（验证码在前、密码在后）也必须各归其位
        let rev_prompts = vec![
            KbdPrompt {
                prompt: "Verification code:".into(),
                echo: true,
                answered: false,
            },
            KbdPrompt {
                prompt: "Password:".into(),
                echo: false,
                answered: true,
            },
        ];
        let full2 = build_replay_for_challenge(
            &rev_prompts,
            &given,
            Some("S3cretPassword"),
            &["654321".to_string()],
        )
        .unwrap();
        assert_eq!(
            full2,
            vec!["654321".to_string(), "S3cretPassword".to_string()]
        );

        // 显式全位置数组原样接受
        let full3 = build_replay_for_challenge(
            &prompts,
            &given,
            Some("S3cretPassword"),
            &["pw-override".to_string(), "111111".to_string()],
        )
        .unwrap();
        assert_eq!(full3, vec!["pw-override".to_string(), "111111".to_string()]);

        // 污染回归：首连盲发 --totp 时 given 里混入的是用户验证码而非密码，
        // 有本机已存密码时密码位置必须回填真实密码，绝不使用被污染的 given
        let polluted_given = vec!["wrong-user-totp".to_string()];
        let healed = build_replay_for_challenge(
            &prompts,
            &polluted_given,
            Some("REAL_STORED_PASSWORD"),
            &["fresh-otp".to_string()],
        )
        .unwrap();
        assert_eq!(
            healed,
            vec!["REAL_STORED_PASSWORD".to_string(), "fresh-otp".to_string()]
        );

        // 无已存密码时兜底用 given（顺序一一对应）
        let fallback =
            build_replay_for_challenge(&prompts, &given, None, &["123456".to_string()]).unwrap();
        assert_eq!(
            fallback,
            vec!["S3cretPassword".to_string(), "123456".to_string()]
        );

        // 个数不符返回 400，并列出未答提示文本帮助调用方纠正
        let err =
            build_replay_for_challenge(&prompts, &given, Some("S3cretPassword"), &[]).unwrap_err();
        assert!(matches!(err, AppError::BadRequest(_)));
        assert!(err.to_string().contains("Verification code:"));
    }

    #[tokio::test]
    async fn keyboard_interactive_http_body_never_contains_given_password() {
        use axum::response::IntoResponse;
        let err = AppError::KeyboardInteractiveRequired {
            host_id: 9,
            name: "pam".into(),
            instructions: "enter otp".into(),
            prompts: vec![KbdPrompt {
                prompt: "Password:".into(),
                echo: false,
                answered: true,
            }],
            given: vec!["TOP_SECRET_STORED_PASSWORD".to_string()],
        };
        let resp = err.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::UNAUTHORIZED);
        let bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024)
            .await
            .unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(text.contains("keyboard_interactive"));
        assert!(
            !text.contains("TOP_SECRET_STORED_PASSWORD"),
            "given leaked: {text}"
        );
        assert!(!text.contains("given"), "given key present: {text}");
    }
}
