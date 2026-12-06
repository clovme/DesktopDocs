use std::path::PathBuf;

use tauri::{AppHandle, Manager};

/// 字体库目录：打包后在 exe 同级的 fonts/；开发时回落到 src-tauri/fonts
pub(crate) fn fonts_dir(app: &AppHandle) -> PathBuf {
    let mut candidates: Vec<PathBuf> = vec![];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("fonts"));
            // dev: target/debug/desktop-docs.exe -> src-tauri/fonts
            if let Some(up2) = dir.parent().and_then(|d| d.parent()) {
                candidates.push(up2.join("fonts"));
            }
        }
    }
    if let Ok(res) = app.path().resource_dir() {
        candidates.push(res.join("fonts"));
    }
    for c in &candidates {
        if c.is_dir() {
            return c.clone();
        }
    }
    candidates
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("fonts"))
}
