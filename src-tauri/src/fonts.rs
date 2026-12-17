use std::path::PathBuf;

use tauri::{AppHandle, Manager};

/// 字体库目录
///
/// 资源在源码里堆在 `src-tauri/resources/`，装机后平铺到安装目录（`<安装目录>/fonts`），
/// 所以运行时优先找 exe 同级的 `fonts/`；开发时 exe 在 `target/debug`，往上一级落到
/// `src-tauri/resources/fonts`。
pub(crate) fn fonts_dir(app: &AppHandle) -> PathBuf {
    let mut candidates: Vec<PathBuf> = vec![];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // 打包后：<安装目录>/fonts
            candidates.push(dir.join("fonts"));
            // dev: target/debug/DesktopDocs.exe -> src-tauri/resources/fonts
            if let Some(up2) = dir.parent().and_then(|d| d.parent()) {
                candidates.push(up2.join("resources").join("fonts"));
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
