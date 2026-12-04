//! AI 会话导入历史落盘。
//!
//! 前端导入会话时勾选"纳入 AI 上下文"，把导出 JSON 内容经此命令写到
//! `~/.ashell/ai/imports/`，再由 sidecar 读取（pi 引擎静默入上下文 /
//! claude 引擎惰性 Read），文件路径传输避免大历史塞单行 stdin。

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Context;

/// 把导入历史内容写入 ~/.ashell/ai/imports/import-{ssid}-{ts}.json，返回绝对路径。
#[tauri::command]
pub async fn write_import_history(ssid: String, content: String) -> Result<String, String> {
    // ssid 仅作为文件名片段：过滤非 [A-Za-z0-9_-] 字符，防路径拼接异常
    let safe_ssid: String = ssid
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir = crate::config::ai_dir()
        .map_err(|e| e.to_string())?
        .join("imports");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("create imports dir: {e}"))?;
    let path = dir.join(format!("import-{safe_ssid}-{ts}.json"));
    tokio::fs::write(&path, content.as_bytes())
        .await
        .with_context(|| format!("write import history: {:?}", path))
        .map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}
