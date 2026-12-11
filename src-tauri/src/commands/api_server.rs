use tauri::{AppHandle, State};

use crate::api;
use crate::db;
use crate::state::AppState;
use crate::types::ApiStatus;
use crate::util::{read_settings, with_lib};

#[tauri::command]
pub(crate) fn api_status(app: AppHandle) -> ApiStatus {
    let enabled = read_settings(&app).api_enabled;
    let port = api::port().unwrap_or(0);
    ApiStatus {
        enabled,
        running: enabled && port != 0,
        port,
        base: if port != 0 {
            format!("http://127.0.0.1:{port}")
        } else {
            String::new()
        },
    }
}

#[tauri::command]
pub(crate) fn api_clients(
    app: AppHandle,
    state: State<AppState>,
) -> Result<Vec<db::ApiClientRow>, String> {
    with_lib(&app, &state, |l| Ok(l.api_clients()))
}

/// 新建一条接口连接：返回整行（含令牌，前端负责展示与复制）
#[tauri::command]
pub(crate) fn api_client_new(
    app: AppHandle,
    state: State<AppState>,
    name: Option<String>,
) -> Result<db::ApiClientRow, String> {
    with_lib(&app, &state, |l| {
        l.api_client_new(name.as_deref().unwrap_or(""))
    })
}

#[tauri::command]
pub(crate) fn api_client_rename(
    app: AppHandle,
    state: State<AppState>,
    id: String,
    name: String,
) -> Result<(), String> {
    with_lib(&app, &state, |l| l.api_client_rename(&id, &name))
}

#[tauri::command]
pub(crate) fn api_client_delete(
    app: AppHandle,
    state: State<AppState>,
    id: String,
) -> Result<(), String> {
    with_lib(&app, &state, |l| l.api_client_delete(&id))
}
