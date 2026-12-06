use tauri::AppHandle;

use crate::api;
use crate::types::Settings;
use crate::util::{read_settings, write_settings};

/* ------------------------------- 设置 ------------------------------- */

#[tauri::command]
pub(crate) fn load_settings(app: AppHandle) -> Settings {
    read_settings(&app)
}

#[tauri::command]
pub(crate) fn save_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    write_settings(&app, &settings)?;
    // 截图默认去向跟着走，覆盖层回车行为才和设置页一致
    tauri_plugin_shot::set_default_action(&settings.shot_default_action);
    // 截图前是否隐藏主窗口也跟着设置走
    tauri_plugin_shot::set_hide_window(settings.shot_hide_window);
    // 接口开关变了就同步 api.json（开了写、关了删）
    api::sync_state(&app);
    Ok(())
}
