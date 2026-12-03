/// 弹出系统"另存为"对话框，让用户选择路径，再把文本内容写入选中的文件。
///
/// 用于前端"导出会话内容"等场景。返回值：
/// - `Ok(Some(path))`：用户选择了路径并写入成功，返回保存的绝对路径
/// - `Ok(None)`：用户取消了对话框
/// - `Err(msg)`：选了路径但写入时报错
#[tauri::command]
pub async fn save_text_file(
    app: tauri::AppHandle,
    default_filename: Option<String>,
    content: String,
    extensions: Option<Vec<String>>,
) -> Result<Option<String>, String> {
    use std::sync::mpsc;
    use tauri_plugin_dialog::DialogExt;

    let (tx, rx) = mpsc::channel::<Option<std::path::PathBuf>>();
    let exts: Vec<String> = extensions.unwrap_or_else(|| ["txt", "log"].iter().map(|s| s.to_string()).collect());
    let mut builder = app
        .dialog()
        .file()
        .add_filter("Text", &exts.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    if let Some(name) = default_filename.as_deref() {
        builder = builder.set_file_name(name);
    }
    builder.save_file(move |path| {
        let pb = path.and_then(|p| p.into_path().ok());
        let _ = tx.send(pb);
    });
    let chosen = rx
        .recv()
        .map_err(|e| format!("dialog channel closed: {e}"))?;
    let Some(path) = chosen else {
        return Ok(None);
    };
    std::fs::write(&path, content.as_bytes())
        .map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// 弹出系统"打开文件"对话框让用户选择一张图片，返回选中文件的绝对路径。
/// 用户取消时返回 None。
#[tauri::command]
pub async fn pick_image_file(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use std::sync::mpsc;
    use tauri_plugin_dialog::DialogExt;

    let (tx, rx) = mpsc::channel::<Option<std::path::PathBuf>>();
    app.dialog()
        .file()
        .add_filter("图片", &["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"])
        .pick_file(move |path| {
            let pb = path.and_then(|p| p.into_path().ok());
            let _ = tx.send(pb);
        });
    let chosen = rx
        .recv()
        .map_err(|e| format!("dialog channel closed: {e}"))?;
    Ok(chosen.map(|p| p.to_string_lossy().into_owned()))
}

/// 弹出系统"打开文件"对话框让用户选择一个私钥文件，返回选中文件的绝对路径。
/// 用户取消时返回 None。
#[tauri::command]
pub async fn pick_private_key_file(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use std::sync::mpsc;
    use tauri_plugin_dialog::DialogExt;

    let (tx, rx) = mpsc::channel::<Option<std::path::PathBuf>>();
    app.dialog()
        .file()
        .pick_file(move |path| {
            let pb = path.and_then(|p| p.into_path().ok());
            let _ = tx.send(pb);
        });
    let chosen = rx
        .recv()
        .map_err(|e| format!("dialog channel closed: {e}"))?;
    Ok(chosen.map(|p| p.to_string_lossy().into_owned()))
}

/// 弹出系统"打开文件"对话框选择 JSON 文件，读取内容并返回。
/// 用户取消时返回 None。
#[tauri::command]
pub async fn open_text_file(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use std::sync::mpsc;
    use tauri_plugin_dialog::DialogExt;

    let (tx, rx) = mpsc::channel::<Option<std::path::PathBuf>>();
    app.dialog()
        .file()
        .add_filter("JSON", &["json"])
        .pick_file(move |path| {
            let pb = path.and_then(|p| p.into_path().ok());
            let _ = tx.send(pb);
        });
    let chosen = rx
        .recv()
        .map_err(|e| format!("dialog channel closed: {e}"))?;
    let Some(path) = chosen else {
        return Ok(None);
    };
    let content = std::fs::read_to_string(&path)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    Ok(Some(content))
}

/// 弹出系统"打开文件"对话框多选任意文件（ZMODEM rz 上传），返回路径列表。
/// 用户取消返回 None。
#[tauri::command]
pub async fn pick_transfer_files(app: tauri::AppHandle) -> Result<Option<Vec<String>>, String> {
    use std::sync::mpsc;
    use tauri_plugin_dialog::DialogExt;

    let (tx, rx) = mpsc::channel::<Option<Vec<std::path::PathBuf>>>();
    app.dialog().file().pick_files(move |paths| {
        let list = paths.map(|ps| {
            ps.into_iter()
                .filter_map(|p| p.into_path().ok())
                .collect::<Vec<_>>()
        });
        let _ = tx.send(list);
    });
    let chosen = rx
        .recv()
        .map_err(|e| format!("dialog channel closed: {e}"))?;
    Ok(chosen.map(|list| {
        list.iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }))
}

/// 弹出系统"选择目录"对话框（ZMODEM sz 下载保存目录），返回绝对路径。
/// 用户取消返回 None。
#[tauri::command]
pub async fn pick_transfer_dir(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use std::sync::mpsc;
    use tauri_plugin_dialog::DialogExt;

    let (tx, rx) = mpsc::channel::<Option<std::path::PathBuf>>();
    app.dialog().file().pick_folder(move |path| {
        let pb = path.and_then(|p| p.into_path().ok());
        let _ = tx.send(pb);
    });
    let chosen = rx
        .recv()
        .map_err(|e| format!("dialog channel closed: {e}"))?;
    Ok(chosen.map(|p| p.to_string_lossy().into_owned()))
}

/// 读取系统剪贴板中的会话文件内容（仅 .json）。
/// macOS 下 WKWebView 不把 Finder 复制的文件暴露给网页 paste 事件，
/// 导入会话文件需在 Rust 侧直读 NSPasteboard 的 file-url flavor。
/// 剪贴板无文件 / 非 json / 读取失败均返回 None。
#[cfg(target_os = "macos")]
#[tauri::command]
pub async fn read_pasteboard_session_file() -> Result<Option<String>, String> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL};
    use objc2_foundation::{NSString, NSURL};

    let pb = NSPasteboard::generalPasteboard();
    let ty = unsafe { NSPasteboardTypeFileURL };
    let data = pb.dataForType(&ty);
    let Some(data) = data else {
        return Ok(None);
    };
    let url_str = String::from_utf8_lossy(&data.to_vec()).into_owned();
    let ns_url_str = NSString::from_str(&url_str);
    let url = NSURL::URLWithString(&ns_url_str);
    let Some(url) = url else {
        return Ok(None);
    };
    let path_ns = url.path();
    let Some(path_ns) = path_ns else {
        return Ok(None);
    };
    let path = path_ns.to_string();
    if !path.ends_with(".json") {
        return Ok(None);
    }
    match std::fs::read_to_string(&path) {
        Ok(content) => Ok(Some(content)),
        // 文件可能已被移动/删除，按无会话文件处理
        Err(_) => Ok(None),
    }
}

/// 非 macOS 平台暂不支持读取剪贴板文件，恒返回 None（前端走 webview paste 事件）。
#[cfg(not(target_os = "macos"))]
#[tauri::command]
pub async fn read_pasteboard_session_file() -> Result<Option<String>, String> {
    Ok(None)
}