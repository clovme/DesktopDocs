// tauri-plugin-shot · 原生 Rust 截图插件
//
// 覆盖层不再使用 WebView：抓屏后的 RGBA 位图直接交给 Win32 原生窗口，
// 框选、窗口感知、工具栏、九种标注和撤销重做都在 Rust 中完成。
// 宿主仍只需要 plugin(init())、capability 中的 start 权限，以及 start()。

mod capture;
mod hit;
mod naming;
#[cfg(windows)]
mod native;

use std::sync::Mutex;
use tauri::Wry;
use tauri::plugin::{Builder as PluginBuilder, TauriPlugin};
use tauri::{AppHandle, Manager};

/// 插入宿主文档时的事件：payload { path, name }。
pub const EVENT_COMMITTED: &str = "shot:committed";

static MAIN_WINDOW: Mutex<Option<String>> = Mutex::new(None);
static DEFAULT_ACTION: Mutex<Option<String>> = Mutex::new(None);
static HIDE_MAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// 注册原生截图插件。启动截图只需要 start 命令，不再创建 shot-* WebView。
pub fn init() -> TauriPlugin<Wry> {
    PluginBuilder::new("shot")
        .invoke_handler(tauri::generate_handler![commands::start, commands::cancel])
        .build()
}

/// 告诉插件截图时隐藏、完成后恢复哪个宿主窗口。
pub fn set_main_window(label: &str) {
    if let Ok(mut g) = MAIN_WINDOW.lock() {
        *g = Some(label.to_string());
    }
}

/// 设置 Enter / 双击的默认去向：copy / save / insert。
pub fn set_default_action(action: &str) {
    if let Ok(mut g) = DEFAULT_ACTION.lock() {
        *g = Some(action.to_string());
    }
}

/// 截图前是否隐藏宿主主窗口。
pub fn set_hide_window(hide: bool) {
    HIDE_MAIN.store(hide, std::sync::atomic::Ordering::Relaxed);
}

fn hide_window() -> bool {
    HIDE_MAIN.load(std::sync::atomic::Ordering::Relaxed)
}

fn main_window() -> String {
    MAIN_WINDOW
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(|| "main".into())
}

fn default_action() -> String {
    DEFAULT_ACTION
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(|| "copy".into())
}

/// 快捷键、托盘、工具栏共用入口。调用只负责投递请求，抓屏和原生窗口在专用 UI 线程执行。
pub fn start(app: &AppHandle, mode: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        native::start(app, mode)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, mode);
        Err("原生截图目前仅支持 Windows".into())
    }
}

/// 取消当前原生截图会话。
pub fn cancel() {
    #[cfg(windows)]
    native::cancel();
}

mod commands {
    use super::*;

    #[tauri::command]
    pub fn start(app: AppHandle, mode: String) -> Result<(), String> {
        crate::start(&app, &mode)
    }

    #[tauri::command]
    pub fn cancel() {
        crate::cancel();
    }
}

/// 恢复宿主主窗口。只在原生 UI 线程调用。
#[cfg(windows)]
fn restore_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(&main_window()) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}
