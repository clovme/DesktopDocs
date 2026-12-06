use std::fs;

use tauri::AppHandle;

use crate::fonts::fonts_dir;
use crate::types::FontEntry;

#[tauri::command]
pub(crate) fn list_fonts(app: AppHandle) -> Result<Vec<FontEntry>, String> {
    let dir = fonts_dir(&app);
    let manifest = dir.join("fonts.json");
    let text = match fs::read_to_string(&manifest) {
        Ok(t) => t,
        // 没有字体库（比如自己编译的版本）不算错误：返回空列表，前端回落到系统字体
        Err(_) => return Ok(vec![]),
    };
    let parsed: Vec<FontEntry> =
        serde_json::from_str(&text).map_err(|e| format!("fonts.json 解析失败：{e}"))?;
    Ok(parsed
        .into_iter()
        .filter(|f| {
            if f.files.is_empty() {
                f.local.is_some()
            } else {
                f.files.iter().all(|x| dir.join(&x.file).is_file())
            }
        })
        .collect())
}

#[tauri::command]
pub(crate) fn fonts_dir_path(app: AppHandle) -> String {
    fonts_dir(&app).to_string_lossy().to_string()
}
