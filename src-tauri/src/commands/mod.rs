// 桌面专属命令（原生对话框）仅随 desktop feature 编译；
// ai_import / ai_session 前端只在 isTauri 下调用（无 Web HTTP 回退路由），
// server 目标（--no-default-features，musl 容器）不编译 tauri，须同样门控；
// fonts / wallpaper 为纯 Rust 实现，桌面命令与 Web HTTP 路由共用。
#[cfg(feature = "desktop")]
pub mod dialog;
#[cfg(feature = "desktop")]
pub mod ai_import;
#[cfg(feature = "desktop")]
pub mod ai_session;
pub mod fonts;
pub mod wallpaper;
