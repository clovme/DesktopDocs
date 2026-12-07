use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::docfile;
use crate::util::documents_dir;

/* ------------------------------ 数据位置 ------------------------------ */

#[derive(Serialize, Deserialize, Default)]
pub(crate) struct WindowStateFile {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    #[serde(default)]
    pub(crate) maximized: bool,
}

/// 窗口状态是本机信息，放 %LOCALAPPDATA%\DesktopDocs，不进数据文件夹。
pub(crate) fn window_state_file(_app: &AppHandle) -> PathBuf {
    crate::util::local_app_dir().join("window-state.json")
}

/// 旧版本把窗口状态写在数据文件夹的 .desktopdocs/cache 里，读到就顺手搬走
fn legacy_window_state_file(app: &AppHandle) -> PathBuf {
    documents_dir(app)
        .join(".desktopdocs")
        .join("cache")
        .join("window-state.json")
}

pub(crate) fn read_window_state(app: &AppHandle) -> Option<WindowStateFile> {
    let file = window_state_file(app);
    if let Ok(bytes) = fs::read(&file) {
        if let Ok(st) = serde_json::from_slice(&bytes) {
            return Some(st);
        }
    }

    let legacy = legacy_window_state_file(app);
    let bytes = fs::read(&legacy).ok()?;
    let st: WindowStateFile = serde_json::from_slice(&bytes).ok()?;
    if let Some(parent) = file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(raw) = serde_json::to_vec(&st) {
        let _ = docfile::write_atomic(&file, &raw);
    }
    let _ = fs::remove_file(&legacy);
    Some(st)
}

pub(crate) fn save_window_state(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let size = win.inner_size().unwrap_or_default();
    if size.width == 0 || size.height == 0 {
        return;
    }
    let pos = win.outer_position().unwrap_or_default();
    let state = WindowStateFile {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
        maximized: win.is_maximized().unwrap_or(false),
    };
    let Ok(bytes) = serde_json::to_vec(&state) else {
        return;
    };
    let file = window_state_file(app);
    if let Some(parent) = file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(e) = docfile::write_atomic(&file, &bytes) {
        eprintln!("保存窗口状态失败：{e}");
    }
}

/* ------------------------------- 启动 ------------------------------- */

/// 主窗口显示并抬到最前（托盘单击、单例二次启动、快捷键都走这里）
pub(crate) fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub(crate) fn hide_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

/// 在「显示」和「隐藏」之间切换，给全局快捷键和托盘左键用
pub(crate) fn toggle_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let visible = w.is_visible().unwrap_or(false);
        let minimized = w.is_minimized().unwrap_or(false);
        if visible && !minimized {
            let _ = w.hide();
        } else {
            show_main(app);
        }
    }
}

/// 托盘图标显示 / 隐藏：图标仍然存在，只是从通知区域收起来
#[tauri::command]
pub(crate) fn set_tray_icon_visible(app: AppHandle, visible: bool) -> Result<(), String> {
    if let Some(tray) = app.tray_by_id("deskdocs-tray") {
        tray.set_visible(visible).map_err(|e| e.to_string())?;
    }
    Ok(())
}
