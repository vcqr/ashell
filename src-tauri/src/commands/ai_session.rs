//! AI 会话历史自动归档。
//!
//! 每轮对话结束后前端把消息快照覆盖写入 ~/.ashell/ai/sessions/（一次会话
//! 化身固定一个文件名）；"历史会话"列表与回放（复用导入链路）都读该目录。
//! 归档全量保留不裁剪；列表元信息带 mtime+size 缓存，目录累积增大后
//! 打开抽屉只解析新增/变化的文件，不必全量重读。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use anyhow::Context;
use chrono::{DateTime, Local};
use serde::Serialize;

/// 单个历史会话的列表元信息
#[derive(Clone, Serialize)]
pub struct AiSessionMeta {
    /// 文件绝对路径（回放读取用）
    pub path: String,
    /// 归档时间（文件修改时间）
    pub archived_at: i64,
    /// 修改时间的展示字符串
    pub archived_at_text: String,
    /// 主机名（会话导出 JSON 的 host 字段，缺失为空）
    pub host: String,
    /// 终端会话 ssid（导出 JSON 的 ssid 字段，缺失为空）
    pub ssid: String,
    /// 首条用户提问摘要
    pub title: String,
    /// 最后一条用户提问摘要（与首条相同时空串，用于区分相似会话）
    pub last: String,
    /// 消息条数
    pub count: usize,
}

fn sessions_dir() -> Result<std::path::PathBuf, String> {
    let dir = crate::config::ai_dir()
        .map_err(|e| e.to_string())?
        .join("sessions");
    std::fs::create_dir_all(&dir).map_err(|e| format!("create sessions dir: {e}"))?;
    Ok(dir)
}

/// 校验前端传入的文件名：仅允许 [A-Za-z0-9._-]，且以 .json 结尾
fn validate_filename(name: &str) -> Result<(), String> {
    if name.is_empty() || !name.ends_with(".json") {
        return Err("invalid session filename".into());
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err("invalid characters in session filename".into());
    }
    Ok(())
}

/// 保存会话快照（同一次会话化身覆盖写），全量保留不裁剪
#[tauri::command]
pub async fn save_ai_session(filename: String, content: String) -> Result<String, String> {
    validate_filename(&filename)?;
    let dir = sessions_dir()?;
    let path = dir.join(&filename);
    tokio::fs::write(&path, content.as_bytes())
        .await
        .with_context(|| format!("write session: {:?}", path))
        .map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

/// 元信息缓存条目：mtime+size 未变即视为内容未变，直接复用解析结果
#[derive(Clone)]
struct MetaCacheEntry {
    mtime_millis: i64,
    size: u64,
    meta: AiSessionMeta,
}

fn meta_cache() -> &'static Mutex<HashMap<String, MetaCacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, MetaCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 从会话 JSON 内容解析列表元信息；结构非法返回 None（调用方跳过该文件）
fn parse_session_meta(path: &str, mtime_millis: i64, content: &str) -> Option<AiSessionMeta> {
    let value = serde_json::from_str::<serde_json::Value>(content).ok()?;
    let messages = value.get("messages")?.as_array()?;
    // 首条 / 最后一条真实用户提问（空内容与裸 y/n 为噪声，不算）
    let is_noise = |m: &serde_json::Value| -> bool {
        let c = m
            .get("content")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .trim();
        c.is_empty() || c == "y" || c == "n"
    };
    let users: Vec<&serde_json::Value> = messages
        .iter()
        .filter(|m| m.get("role").and_then(|r| r.as_str()) == Some("user") && !is_noise(m))
        .collect();
    let snippet = |m: &&serde_json::Value| -> String {
        m.get("content")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .chars()
            .take(60)
            .collect::<String>()
    };
    let title = users.first().map(snippet).unwrap_or_default();
    let last_msg = users.last().map(snippet).unwrap_or_default();
    let last = if users.len() > 1 && last_msg != title {
        last_msg
    } else {
        String::new()
    };
    let modified = UNIX_EPOCH
        .checked_add(std::time::Duration::from_millis(mtime_millis.max(0) as u64))
        .unwrap_or(UNIX_EPOCH);
    let dt: DateTime<Local> = modified.into();
    Some(AiSessionMeta {
        path: path.to_string(),
        archived_at: mtime_millis,
        archived_at_text: dt.format("%Y-%m-%d %H:%M").to_string(),
        host: value
            .get("host")
            .and_then(|h| h.as_str())
            .unwrap_or("")
            .to_string(),
        ssid: value
            .get("ssid")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string(),
        title,
        last,
        count: messages.len(),
    })
}

/// 列出历史会话元信息（按修改时间倒序，全量）。
/// 元信息带 mtime+size 缓存：目录累积增大后，打开抽屉只解析新增/变化的文件。
#[tauri::command]
pub async fn list_ai_sessions() -> Result<Vec<AiSessionMeta>, String> {
    let dir = sessions_dir()?;
    let mut entries: Vec<(std::path::PathBuf, i64, u64)> = Vec::new();
    let mut rd = tokio::fs::read_dir(&dir)
        .await
        .map_err(|e| format!("read sessions dir: {e}"))?;
    while let Some(entry) = rd
        .next_entry()
        .await
        .map_err(|e| format!("iterate sessions dir: {e}"))?
    {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let meta = entry
            .metadata()
            .await
            .map_err(|e| format!("stat {:?}: {e}", path))?;
        let mtime_millis = meta
            .modified()
            .unwrap_or(UNIX_EPOCH)
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        entries.push((path, mtime_millis, meta.len()));
    }
    entries.sort_by_key(|e| std::cmp::Reverse(e.1));

    // 缓存命中直接复用，未命中的槽位稍后解析（锁用块作用域收束，不跨 await）
    let cache = meta_cache();
    let mut slots: Vec<Option<AiSessionMeta>>;
    let miss: Vec<usize>;
    {
        let guard = cache.lock().map_err(|_| "meta cache poisoned")?;
        let mut s: Vec<Option<AiSessionMeta>> = Vec::with_capacity(entries.len());
        s.resize_with(entries.len(), || None);
        let mut m: Vec<usize> = Vec::new();
        for (i, (path, mtime_millis, size)) in entries.iter().enumerate() {
            let key = path.to_string_lossy().into_owned();
            if let Some(c) = guard.get(&key) {
                if c.mtime_millis == *mtime_millis && c.size == *size {
                    s[i] = Some(c.meta.clone());
                    continue;
                }
            }
            m.push(i);
        }
        slots = s;
        miss = m;
    }

    for &i in &miss {
        let (path, mtime_millis, _) = &entries[i];
        let path_str = path.to_string_lossy().into_owned();
        let Ok(content) = tokio::fs::read_to_string(path).await else {
            continue;
        };
        if let Some(meta) = parse_session_meta(&path_str, *mtime_millis, &content) {
            slots[i] = Some(meta);
        }
    }

    // 回写缓存：只保留本轮仍在目录里的文件
    {
        let mut guard = cache.lock().map_err(|_| "meta cache poisoned")?;
        let mut fresh: HashMap<String, MetaCacheEntry> = HashMap::with_capacity(entries.len());
        for (i, (path, mtime_millis, size)) in entries.iter().enumerate() {
            if let Some(meta) = &slots[i] {
                fresh.insert(
                    path.to_string_lossy().into_owned(),
                    MetaCacheEntry {
                        mtime_millis: *mtime_millis,
                        size: *size,
                        meta: meta.clone(),
                    },
                );
            }
        }
        *guard = fresh;
    }

    Ok(slots.into_iter().flatten().collect())
}

/// 读取一份历史会话 JSON 内容；路径必须在 sessions 目录内，防路径穿越
#[tauri::command]
pub async fn read_ai_session(path: String) -> Result<String, String> {
    let dir = sessions_dir()?;
    let target = std::path::Path::new(&path);
    let canonical = target
        .canonicalize()
        .with_context(|| format!("resolve {:?}", path))
        .map_err(|e| e.to_string())?;
    let dir_canonical = dir.canonicalize().map_err(|e| e.to_string())?;
    if !canonical.starts_with(&dir_canonical) {
        return Err("path outside sessions dir".into());
    }
    tokio::fs::read_to_string(&canonical)
        .await
        .with_context(|| format!("read {:?}", path))
        .map_err(|e| e.to_string())
}

/// 删除一份历史会话文件；路径必须在 sessions 目录内，防路径穿越
#[tauri::command]
pub async fn delete_ai_session(path: String) -> Result<(), String> {
    let dir = sessions_dir()?;
    let target = std::path::Path::new(&path);
    let canonical = target
        .canonicalize()
        .with_context(|| format!("resolve {:?}", path))
        .map_err(|e| e.to_string())?;
    let dir_canonical = dir.canonicalize().map_err(|e| e.to_string())?;
    if !canonical.starts_with(&dir_canonical) {
        return Err("path outside sessions dir".into());
    }
    tokio::fs::remove_file(&canonical)
        .await
        .with_context(|| format!("remove {:?}", path))
        .map_err(|e| e.to_string())
}
