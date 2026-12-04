//! SFTP REST 接口（基于 sid 复用同一 SSH 连接）
//!
//! - POST /api/ssh/sftp/open                  显式打开 sftp 子通道（终端 WS 已自动打开，可省略）
//! - GET  /api/ssh/sftp                       列目录                ?sid=&path=
//! - POST /api/ssh/sftp/mkdir                 递归 mkdir            { sid, path }
//! - POST /api/ssh/sftp/touch                 创建文件              { sid, path }
//! - POST /api/ssh/sftp/remove_file           删除文件              { sid, path }
//! - POST /api/ssh/sftp/remove_dir            递归删除目录          { sid, path }
//! - POST /api/ssh/sftp/rename                重命名                { sid, old_path, new_path }
//! - POST /api/ssh/sftp/chmod                 修改属性/属主(setstat) { sid, path, mode?, user?, group? }
//! - POST /api/ssh/sftp/du                    目录大小(du -sk)      { sid, path } -> { bytes }
//! - POST /api/ssh/sftp/compress              压缩为 .tar.gz        { sid, dir, names, archive_name } -> { archive }
//! - POST /api/ssh/sftp/extract               解压(tar/zip)         { sid, path } -> { dest }
//! - GET  /api/ssh/sftp/download              下载文件流            ?sid=&filename=
//! - POST /api/ssh/sftp/upload                上传文件流(multipart) ?sid=&filename=
//! - POST /api/ssh/sftp/close                 释放 sid 关联会话     { sid }

use std::path::Path as StdPath;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::Json;
use axum_extra::extract::Multipart;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::errors::{AppError, AppResult};
use crate::handlers::{ok_msg, ApiResponse};
use crate::service::sftp as sftp_svc;
use crate::service::ssh as ssh_svc;
use crate::service::{self, AppState};

#[derive(Debug, Deserialize)]
pub struct OpenReq {
    pub host_id: i64,
    pub sid: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct OpenResp {
    pub sid: String,
}

/// 显式打开一个独立的 sftp 会话（不通过终端 WS 时使用）
pub async fn open(
    State(state): State<AppState>,
    Json(req): Json<OpenReq>,
) -> AppResult<Json<ApiResponse<OpenResp>>> {
    let sid = req.sid.unwrap_or_else(|| Uuid::new_v4().to_string());
    let host =
        service::host::get_with_credentials(&state.db, &state.config.crypto_key, req.host_id)
            .await?;
    let session = ssh_svc::Session::connect(&state.db, &state.config.crypto_key, &host).await?;
    let session_arc = Arc::new(session);
    let owner = ssh_svc::new_session_owner();
    ssh_svc::set_client(sid.clone(), session_arc.clone(), owner).await;
    if let Err(e) = session_arc.open_sftp_owned(&sid, owner).await {
        // 建连成功但 SFTP 子系统失败时不能把 Session 留在注册表里。
        ssh_svc::remove_owned(&sid, owner).await;
        return Err(e);
    }
    Ok(ApiResponse::ok(OpenResp { sid }))
}

#[derive(Debug, Deserialize)]
pub struct ElevateReq {
    pub sid: String,
    pub host_id: i64,
    /// true = 重建为 sudo 提权会话；false = 恢复普通会话
    pub elevated: bool,
    /// 手动输入的 sudo 密码；缺省回退主机密码（NOPASSWD 时两者都不需要）
    pub password: Option<String>,
    /// 会话目标用户（sudo -u）：root=提权，其他=切换用户；缺省/空 = root
    pub user: Option<String>,
    /// 手动指定的远端 sftp-server 路径；缺省走自动探测（探测失败时前端
    /// 弹窗让用户填写非标准路径）
    pub sftp_server_path: Option<String>,
}

/// 临时提权 / 还原：重建 sid 关联的 SFTP 会话。
/// 提权 = exec `sudo [-u 用户] <sftp-server>`，还原 = 普通 sftp 子系统。
/// 注意会中断该 sid 上进行中的传输。
pub async fn elevate(
    State(state): State<AppState>,
    Json(raw): Json<serde_json::Value>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    // 先记录原始请求体再手动解析：Json<T> 提取器的反序列化失败不会进入
    // handler，前端发了什么异常字段时在这里才能看到
    log::info!("elevate raw body: {raw}");
    let req: ElevateReq = serde_json::from_value(raw.clone()).map_err(|e| {
        log::warn!("elevate body parse failed: {e}");
        AppError::BadRequest(format!("elevate request invalid: {e}"))
    })?;
    let session = ssh_svc::get_client(&req.sid).await?;
    if !req.elevated {
        session.open_sftp(&req.sid).await?;
        return Ok(ok_msg("ok"));
    }
    let host =
        service::host::get_with_credentials(&state.db, &state.config.crypto_key, req.host_id)
            .await?;
    // 堡垒机（交互网关）会话：exec 落在网关的菜单 shell 上而非目标机，sudo
    // 无法作用到目标主机，提权/切换用户都必然失败——直接给明确错误，避免
    // 用户面对 "Timeout" 这类无法理解的表象
    if host.bastion {
        return Err(AppError::BadRequest(
            "堡垒机会话不支持 SFTP 提权与用户切换：sudo 无法经网关作用到目标主机".into(),
        ));
    }
    let sudo_password = match req.password.as_deref().filter(|p| !p.is_empty()) {
        Some(p) => Some(p.to_string()),
        None => host.password,
    };
    match session
        .open_sftp_elevated(
            &req.sid,
            sudo_password.as_deref(),
            req.user.as_deref(),
            req.sftp_server_path.as_deref(),
        )
        .await
    {
        // 需要密码且无可用的（主机密钥登录 / 未输入）：转 400 让前端弹输入框
        Err(AppError::BadRequest(m)) if m.contains("ELEVATE_PASSWORD_REQUIRED") => {
            Err(AppError::BadRequest("ELEVATE_PASSWORD_REQUIRED".into()))
        }
        // 提权失败原因透出：tower_http 只记 5xx 且不带消息，这里补一条带
        // 上下文（目标用户 / 是否手填路径）的 warn 便于排查
        Err(e) => {
            log::warn!(
                "[{}] sftp elevate failed (user={:?}, manual_path={}): {e}",
                req.sid,
                req.user,
                req.sftp_server_path.is_some()
            );
            Err(e)
        }
        Ok(_) => {
            log::info!(
                "[{}] sftp elevated (user={:?}, manual_path={})",
                req.sid,
                req.user,
                req.sftp_server_path.is_some()
            );
            Ok(ok_msg("ok"))
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub sid: String,
    pub path: Option<String>,
}

pub async fn list(
    Query(q): Query<ListQuery>,
) -> AppResult<Json<ApiResponse<sftp_svc::SftpListResp>>> {
    let resp = sftp_svc::list(&q.sid, q.path).await?;
    Ok(ApiResponse::ok(resp))
}

#[derive(Debug, Deserialize)]
pub struct PathReq {
    pub sid: String,
    pub path: String,
}

pub async fn mkdir(Json(req): Json<PathReq>) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    sftp_svc::mkdir(&req.sid, &req.path).await?;
    Ok(ok_msg("ok"))
}

pub async fn touch(Json(req): Json<PathReq>) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    sftp_svc::touch(&req.sid, &req.path).await?;
    Ok(ok_msg("ok"))
}

pub async fn remove_file(
    Json(req): Json<PathReq>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    sftp_svc::remove_file(&req.sid, &req.path).await?;
    Ok(ok_msg("ok"))
}

pub async fn remove_dir(
    Json(req): Json<PathReq>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    sftp_svc::remove_dir(&req.sid, &req.path).await?;
    Ok(ok_msg("ok"))
}

#[derive(Debug, Deserialize)]
pub struct RenameReq {
    pub sid: String,
    pub old_path: String,
    pub new_path: String,
}

pub async fn rename(Json(req): Json<RenameReq>) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    sftp_svc::rename(&req.sid, &req.old_path, &req.new_path).await?;
    Ok(ok_msg("ok"))
}

/// 移动（跨目录 rename；同文件系统内瞬时完成）
pub async fn move_path(
    Json(req): Json<RenameReq>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    sftp_svc::move_path(&req.sid, &req.old_path, &req.new_path).await?;
    Ok(ok_msg("ok"))
}

#[derive(Debug, Deserialize)]
pub struct DuplicateReq {
    pub sid: String,
    pub src_path: String,
    pub dst_dir: String,
}

/// 远程内部复制（目录递归，Rust 进程内流式中转）
pub async fn duplicate(
    Json(req): Json<DuplicateReq>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    sftp_svc::duplicate(&req.sid, &req.src_path, &req.dst_dir).await?;
    Ok(ok_msg("ok"))
}

#[derive(Debug, Deserialize)]
pub struct DownloadQuery {
    pub sid: String,
    pub filename: String,
}

/// 流式下载远程文件
pub async fn download(
    Query(q): Query<DownloadQuery>,
) -> Result<axum::response::Response, AppError> {
    let (meta, stream) = sftp_svc::open_for_read(&q.sid, &q.filename).await?;

    let basename = StdPath::new(&q.filename)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| AppError::BadRequest("invalid filename".into()))?;
    let disposition = format!("attachment; filename=\"{}\"", basename);
    let len = meta.size.unwrap_or(0).to_string();

    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_LENGTH, len.as_str()),
            (header::CONTENT_DISPOSITION, disposition.as_str()),
        ],
        Body::from_stream(stream),
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
pub struct UploadQuery {
    pub sid: String,
    pub filename: String,
}

/// multipart 流式上传
pub async fn upload(
    Query(q): Query<UploadQuery>,
    mut multipart: Multipart,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let mut file = sftp_svc::open_for_write(&q.sid, &q.filename).await?;

    while let Ok(Some(mut field)) = multipart.next_field().await {
        loop {
            match field.chunk().await {
                Ok(Some(chunk)) => {
                    file.write_all(&chunk)
                        .await
                        .map_err(|e| sftp_svc::sftp_err("write", e))?;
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

    Ok(ok_msg("ok"))
}

#[derive(Debug, Deserialize)]
pub struct SetAttrsReq {
    pub sid: String,
    pub path: String,
    /// 3-4 位八进制权限串，如 "755"
    pub mode: Option<String>,
    /// 用户名或数字 uid
    pub user: Option<String>,
    /// 组名或数字 gid
    pub group: Option<String>,
}

/// 修改远程文件属性（chmod / chown，走 SFTP setstat）
pub async fn chmod(
    Json(req): Json<SetAttrsReq>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    sftp_svc::set_attrs(&req.sid, &req.path, req.mode, req.user, req.group).await?;
    Ok(ok_msg("ok"))
}

#[derive(Debug, Deserialize)]
pub struct DuReq {
    pub sid: String,
    pub path: String,
    /// 提权会话且 sudo 非免密时由前端弹窗收集后重试带上
    pub password: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DuResp {
    pub bytes: u64,
}

/// 计算目录/文件占用大小（远端 du -sk）
pub async fn du(Json(req): Json<DuReq>) -> AppResult<Json<ApiResponse<DuResp>>> {
    let bytes = sftp_svc::du_size(&req.sid, &req.path, req.password.as_deref()).await?;
    Ok(ApiResponse::ok(DuResp { bytes }))
}

#[derive(Debug, Deserialize)]
pub struct CloseReq {
    pub sid: String,
}

#[derive(Debug, Deserialize)]
pub struct CompressReq {
    pub sid: String,
    /// 工作目录：既是打包条目所在目录，也是压缩包的落盘目录
    pub dir: String,
    /// 打包条目名（相对 dir）
    pub names: Vec<String>,
    /// 压缩包文件名（不含目录；前端保证不重名，tar 会静默覆盖）
    pub archive_name: String,
    /// 提权会话且 sudo 非免密时由前端弹窗收集后重试带上
    pub password: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CompressResp {
    /// 压缩包完整路径
    pub archive: String,
}

/// 远端压缩为 .tar.gz（cd dir && tar -czf，条目以相对名入包）
pub async fn compress(Json(req): Json<CompressReq>) -> AppResult<Json<ApiResponse<CompressResp>>> {
    let archive = sftp_svc::compress(
        &req.sid,
        &req.dir,
        &req.names,
        &req.archive_name,
        req.password.as_deref(),
    )
    .await?;
    Ok(ApiResponse::ok(CompressResp { archive }))
}

#[derive(Debug, Deserialize)]
pub struct ExtractReq {
    pub sid: String,
    /// 压缩包完整路径
    pub path: String,
    /// 提权会话且 sudo 非免密时由前端弹窗收集后重试带上
    pub password: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ExtractResp {
    /// 实际解压目录名（可能带 -2/-3 去重后缀）
    pub dest: String,
}

/// 远端解压（tar 家族 / zip），解到压缩包同目录下的子目录
pub async fn extract(Json(req): Json<ExtractReq>) -> AppResult<Json<ApiResponse<ExtractResp>>> {
    let dest = sftp_svc::extract(&req.sid, &req.path, req.password.as_deref()).await?;
    Ok(ApiResponse::ok(ExtractResp { dest }))
}

pub async fn close(Json(req): Json<CloseReq>) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    ssh_svc::remove(&req.sid).await;
    Ok(ok_msg("closed"))
}

// 兼容路径参数风格的 close
pub async fn close_by_path(
    Path(sid): Path<String>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    ssh_svc::remove(&sid).await;
    Ok(ok_msg("closed"))
}
