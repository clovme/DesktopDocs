use tauri::{AppHandle, State};

use crate::db::DraftRow;
use crate::state::AppState;
use crate::util::with_lib;

/* ------------------------------- 草稿缓存 ------------------------------- */

#[tauri::command]
pub(crate) fn draft_save(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    content: String,
) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        l.draft_put(&path, &content);
        Ok(())
    })
}

#[tauri::command]
pub(crate) fn draft_get(
    app: AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<Option<DraftRow>, String> {
    with_lib(&app, &state, |l| Ok(l.draft_get(&path)))
}

#[tauri::command]
pub(crate) fn draft_clear(
    app: AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        l.draft_clear(&path);
        Ok(())
    })
}
