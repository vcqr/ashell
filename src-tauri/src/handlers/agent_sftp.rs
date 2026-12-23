//! Agent 侧文件传输（`/api/agent/sftp/*`，需 `sftp` 能力位）。
//!
//! 与管理员侧 [`crate::handlers::sftp`] 物理隔离。那边的 handler 只认 `sid`、没有主体
//! 概念（任何持有全局令牌者拿到别人的 sid 就能操作），这里每个操作都重新校验
//! 「会话归属 + 主机范围」，并且**不提供**：
//! - `open`（按任意 `host_id` 解密凭证新建连接）
//! - `elevate`（sudo 提权 / 切换用户）
//! - 任何删除、改名、改属性、压缩解压操作
//!
//! 每次操作都写审计——SFTP 在管理员侧是完全无痕的。
//!
//! 两条路径：
//! - **流式**（`download` / `upload`）：字节在 agent 与远端之间流动，由 CLI 落盘到
//!   调用方自己的机器，AShell 所在机器的文件系统不参与。
//! - **本机路径**（`download-to-local` / `upload-from-local`）：直接读写 AShell 所在
//!   机器的绝对路径（等价管理员侧的双栏直传）。能力位是同一枚，但风险面更大——
//!   拿到 `sftp` 能力位的令牌等于能读写 AShell 机器上该用户可访问的文件。

use std::path::Path as StdPath;

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::{Extension, Json};
use axum_extra::extract::Multipart;
use futures_util::StreamExt;
use serde::Deserialize;
use tokio::io::AsyncWriteExt;

use crate::errors::{AppError, AppResult};
use crate::handlers::agent::{audit, require_sftp};
use crate::handlers::ApiResponse;
use crate::middleware::agent_auth::AgentPrincipal;
use crate::models::Host;
use crate::service::{
    self, agent as agent_svc, agent_token, local_fs, sftp as sftp_svc, ssh as ssh_svc, AppState,
};

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub sid: String,
    pub path: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DownloadQuery {
    pub sid: String,
    pub filename: String,
}

#[derive(Debug, Deserialize)]
pub struct UploadQuery {
    pub sid: String,
    pub filename: String,
    /// 目标已存在时是否覆盖（默认 false = 拒绝）
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Deserialize)]
pub struct DownloadToLocalReq {
    pub sid: String,
    pub remote_path: String,
    /// AShell 所在机器上的绝对路径目录；文件名为远端 basename
    pub local_dir: String,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Deserialize)]
pub struct UploadFromLocalReq {
    pub sid: String,
    /// AShell 所在机器上的绝对路径文件
    pub local_path: String,
    pub remote_path: String,
    #[serde(default)]
    pub force: bool,
}

/// 校验能力位 + 会话归属 + 主机范围，并惰性打开该会话的 SFTP 子通道。
///
/// Agent 建连只登记了 SSH client（`set_client`），SFTP 子通道首次用到时再开；
/// `owner` 代际一致，回收时随 `remove_owned` 一起清掉。
async fn prepare(state: &AppState, principal: &AgentPrincipal, sid: &str) -> AppResult<Host> {
    if let Err(e) = require_sftp(principal) {
        audit(
            state,
            principal,
            None,
            Some(sid),
            String::new(),
            None,
            "denied",
            Some("sftp capability required"),
        )
        .await;
        return Err(e);
    }

    agent_svc::reap_idle(&state.db).await;
    // 归属不匹配与不存在同样 404，不向外区分
    let sess = agent_svc::get_owned(sid, principal.token_id)
        .await
        .ok_or_else(|| AppError::NotFound(format!("agent session {sid}")))?;

    // 范围可能在建连之后被收窄：每次操作都重新校验（全局令牌范围全开）
    let host = service::host::get_by_id(&state.db, sess.host_id).await?;
    if !principal.is_global
        && !agent_token::host_in_scope(&state.db, &principal.scopes, host.id, host.gid).await?
    {
        audit(
            state,
            principal,
            Some(&host),
            Some(sid),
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

    if ssh_svc::get_sftp(sid).await.is_err() {
        let client = ssh_svc::get_client(sid).await?;
        client.open_sftp_owned(sid, sess.owner).await?;
    }
    Ok(host)
}

/// 远端路径必须是绝对路径：Agent 侧的路径没有 UI 上下文，相对路径的落点不可预期
fn require_absolute(path: &str) -> AppResult<()> {
    if !path.starts_with('/') {
        return Err(AppError::BadRequest(format!(
            "remote path must be absolute: {path}"
        )));
    }
    Ok(())
}

/// `GET /api/agent/sftp/list?sid=&path=` — 列远端目录
pub async fn list(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<ApiResponse<sftp_svc::SftpListResp>>> {
    let host = prepare(&state, &principal, &q.sid).await?;
    if let Some(p) = q.path.as_deref() {
        if !p.is_empty() {
            require_absolute(p)?;
        }
    }

    let command = format!("sftp ls {}", q.path.as_deref().unwrap_or("."));
    let result = sftp_svc::list(&q.sid, q.path).await;
    match &result {
        Ok(_) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&q.sid),
                command,
                None,
                "ok",
                None::<String>,
            )
            .await
        }
        Err(e) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&q.sid),
                command,
                None,
                "error",
                Some(e.to_string()),
            )
            .await
        }
    }
    Ok(ApiResponse::ok(result?))
}

/// `GET /api/agent/sftp/download?sid=&filename=` — 流式下载（响应体即文件字节）
pub async fn download(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Query(q): Query<DownloadQuery>,
) -> Result<axum::response::Response, AppError> {
    let host = prepare(&state, &principal, &q.sid).await?;
    require_absolute(&q.filename)?;

    let command = format!("sftp download {}", q.filename);
    let opened = sftp_svc::open_for_read(&q.sid, &q.filename).await;
    let (_meta, stream) = match opened {
        Ok(v) => v,
        Err(e) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&q.sid),
                command,
                None,
                "error",
                Some(e.to_string()),
            )
            .await;
            return Err(e);
        }
    };

    let basename = StdPath::new(&q.filename)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| AppError::BadRequest("invalid filename".into()))?;
    // 非 ASCII / 引号 / 反斜杠替换掉，避免构造 HeaderValue 失败或破坏 quoted-string
    let safe_name: String = basename
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() && c != '"' && c != '\\' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let disposition = format!("attachment; filename=\"{safe_name}\"");

    // 不写 Content-Length：/proc/cpuinfo 等伪文件 fstat 大小为 0（或未知），
    // 硬写 0 会让客户端按 0 字节读取；交给 hyper 走 chunked 流式编码。
    // 审计改为流真正结束后按实际写出字节落账（中途断流记 error 而不是提前记 ok）。
    let audited = futures_util::stream::unfold(
        (Box::pin(stream), false, 0u64),
        move |(mut body_stream, finished, mut written)| {
            let state = state.clone();
            let principal = principal.clone();
            let host = host.clone();
            let sid = q.sid.clone();
            let command = command.clone();
            async move {
                if finished {
                    return None;
                }
                match body_stream.next().await {
                    Some(Ok(chunk)) => {
                        written += chunk.len() as u64;
                        Some((Ok(chunk), (body_stream, false, written)))
                    }
                    Some(Err(e)) => {
                        audit(
                            &state,
                            &principal,
                            Some(&host),
                            Some(&sid),
                            command,
                            None,
                            "error",
                            Some(format!("{written} bytes then stream error: {e}")),
                        )
                        .await;
                        Some((
                            Err(std::io::Error::new(e.kind(), e.to_string())),
                            (body_stream, true, written),
                        ))
                    }
                    None => {
                        audit(
                            &state,
                            &principal,
                            Some(&host),
                            Some(&sid),
                            command,
                            None,
                            "ok",
                            Some(format!("{written} bytes")),
                        )
                        .await;
                        None
                    }
                }
            }
        },
    );

    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, disposition.as_str()),
        ],
        Body::from_stream(audited),
    )
        .into_response())
}

/// `POST /api/agent/sftp/upload?sid=&filename=&force=` — multipart 流式上传
pub async fn upload(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Query(q): Query<UploadQuery>,
    mut multipart: Multipart,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let host = prepare(&state, &principal, &q.sid).await?;
    require_absolute(&q.filename)?;

    let command = format!("sftp upload {}", q.filename);
    let result: AppResult<u64> = async {
        // open_for_write 是截断覆盖，先按策略拦一道
        if !q.force && sftp_svc::exists(&q.sid, &q.filename).await? {
            return Err(AppError::Conflict(format!(
                "{} already exists; retry with force=true to overwrite",
                q.filename
            )));
        }

        let mut file = sftp_svc::open_for_write(&q.sid, &q.filename).await?;
        let mut written: u64 = 0;
        while let Some(mut field) = multipart
            .next_field()
            .await
            .map_err(|e| AppError::BadRequest(format!("read multipart: {e}")))?
        {
            loop {
                match field.chunk().await {
                    Ok(Some(chunk)) => {
                        file.write_all(&chunk)
                            .await
                            .map_err(|e| sftp_svc::sftp_err("write", e))?;
                        written += chunk.len() as u64;
                    }
                    Ok(None) => break,
                    Err(e) => {
                        return Err(AppError::BadRequest(format!("read multipart: {e}")));
                    }
                }
            }
        }
        file.flush()
            .await
            .map_err(|e| sftp_svc::sftp_err("flush", e))?;
        file.shutdown()
            .await
            .map_err(|e| sftp_svc::sftp_err("close", e))?;
        Ok(written)
    }
    .await;

    match &result {
        Ok(bytes) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&q.sid),
                command,
                None,
                "ok",
                Some(format!("{bytes} bytes")),
            )
            .await
        }
        Err(e) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&q.sid),
                command,
                None,
                "error",
                Some(e.to_string()),
            )
            .await
        }
    }

    let bytes = result?;
    Ok(ApiResponse::ok(serde_json::json!({
        "path": q.filename,
        "bytes": bytes,
    })))
}

/// `POST /api/agent/sftp/download-to-local` — 远端文件直接落到 AShell 所在机器
pub async fn download_to_local(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Json(req): Json<DownloadToLocalReq>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let host = prepare(&state, &principal, &req.sid).await?;
    require_absolute(&req.remote_path)?;

    let command = format!("sftp download-to-local {}", req.remote_path);
    let result: AppResult<(u64, std::path::PathBuf)> = async {
        let dir = local_fs::validate_absolute(&req.local_dir)?;
        let basename = StdPath::new(&req.remote_path)
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| AppError::BadRequest("invalid remote filename".into()))?;
        let target = dir.join(basename);
        // local_fs 内部是无条件覆盖写，先按策略拦一道
        if !req.force && tokio::fs::metadata(&target).await.is_ok() {
            return Err(AppError::Conflict(format!(
                "{} already exists; retry with force=true to overwrite",
                target.to_string_lossy()
            )));
        }
        let bytes =
            local_fs::download_to_local(&req.sid, &req.remote_path, &req.local_dir, None).await?;
        Ok((bytes, target))
    }
    .await;

    match &result {
        Ok((bytes, target)) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&req.sid),
                command,
                None,
                "ok",
                Some(format!("{bytes} bytes -> {}", target.to_string_lossy())),
            )
            .await
        }
        Err(e) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&req.sid),
                command,
                None,
                "error",
                Some(e.to_string()),
            )
            .await
        }
    }

    let (bytes, target) = result?;
    Ok(ApiResponse::ok(serde_json::json!({
        "local_path": target.to_string_lossy(),
        "bytes": bytes,
    })))
}

/// `POST /api/agent/sftp/upload-from-local` — 读 AShell 所在机器的文件推到远端
pub async fn upload_from_local(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Json(req): Json<UploadFromLocalReq>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let host = prepare(&state, &principal, &req.sid).await?;
    require_absolute(&req.remote_path)?;

    let command = format!("sftp upload-from-local {}", req.remote_path);
    let result: AppResult<u64> = async {
        local_fs::validate_absolute(&req.local_path)?;
        if !req.force && sftp_svc::exists(&req.sid, &req.remote_path).await? {
            return Err(AppError::Conflict(format!(
                "{} already exists; retry with force=true to overwrite",
                req.remote_path
            )));
        }
        local_fs::upload_to_remote(&req.sid, &req.local_path, &req.remote_path, None).await
    }
    .await;

    match &result {
        Ok(bytes) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&req.sid),
                command,
                None,
                "ok",
                Some(format!("{bytes} bytes <- {}", req.local_path)),
            )
            .await
        }
        Err(e) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&req.sid),
                command,
                None,
                "error",
                Some(e.to_string()),
            )
            .await
        }
    }

    let bytes = result?;
    Ok(ApiResponse::ok(serde_json::json!({
        "path": req.remote_path,
        "bytes": bytes,
    })))
}
