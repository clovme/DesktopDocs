// 抓屏与冻结帧：这一层只认屏幕和 PNG，不知道宿主是谁。

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    pub index: usize,
    /// 这块屏在虚拟桌面里的左上角（物理像素）
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    /// 冻结帧地址：http://shot.localhost/mon-<i>.png
    pub url: String,
}

/// 抓每一块屏，顺手把 PNG 落到这一轮的临时目录。
/// 返回的 Monitor 顺序就是 xcap 的枚举顺序，index 与 mon-<i>.png 一一对应。
pub fn capture_all() -> Result<(Vec<Monitor>, PathBuf), String> {
    let list = xcap::Monitor::all().map_err(|e| format!("枚举显示器失败：{e}"))?;
    if list.is_empty() {
        return Err("没找到可截图的显示器".into());
    }
    let dir = new_session_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("建临时目录失败：{e}"))?;

    let mut out = Vec::new();
    for (i, m) in list.iter().enumerate() {
        let img = m
            .capture_image()
            .map_err(|e| format!("抓取屏幕 {} 失败：{e}", i + 1))?;
        let (w, h) = (img.width(), img.height());
        if w == 0 || h == 0 {
            return Err("抓到的画面是空的".into());
        }
        let path = dir.join(format!("mon-{i}.png"));
        img.save(&path)
            .map_err(|e| format!("保存冻结帧失败：{e}"))?;
        out.push(Monitor {
            index: i,
            x: m.x().unwrap_or(0),
            y: m.y().unwrap_or(0),
            width: w,
            height: h,
            scale: m.scale_factor().map(|v| v as f64).unwrap_or(1.0),
            url: format!("http://shot.localhost/mon-{i}.png"),
        });
    }
    Ok((out, dir))
}

/// 每一轮一个目录，收尾时整目录删掉，不留垃圾。
fn new_session_dir() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    std::env::temp_dir()
        .join("tauri-plugin-shot")
        .join(format!("s{stamp}"))
}

/// shot:// 只认当前会话目录里的 mon-<n>.png，别的一律不给。
pub fn frame_bytes(name: &str) -> Option<Vec<u8>> {
    let ok = name
        .strip_prefix("mon-")
        .and_then(|s| s.strip_suffix(".png"))
        .map(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false);
    if !ok {
        return None;
    }
    let dir = crate::session_dir()?;
    fs::read(dir.join(name)).ok()
}