//! 桌面上的 Markdown：另开一个临时窗口，直接当编辑器改这份文件。
//!
//! 这些窗口和主窗口是平级的独立窗口（label 形如 `md-1`），不是主窗口里的一个视图——
//! 打开 / 关掉 / 保存都不影响主窗口里正在编辑的文档，也不进库。
//!
//! 后端只管三件事：把原文件读成 markdown 原文、原子写回、把插图存到文件旁边
//! （`<文件名>.assets/`，md 里是相对路径，搬走整个文件夹也不散图）。
//!
//! 前端要哪份文件不是从 URL 里带的（路径里 `&`、`#`、中文都容易出事），
//! 而是按窗口 label 在下面这张表里反查。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

/// 单次最多读这么大。超过就当只读：截断的正文写回去会把原文件毁掉
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// 认作 Markdown 的扩展名
const EXTS: [&str; 5] = ["md", "markdown", "mdown", "mkdn", "mdwn"];

static NEXT_LABEL: AtomicUsize = AtomicUsize::new(1);

/// 窗口 label → 文件路径
fn registry() -> &'static Mutex<HashMap<String, PathBuf>> {
    static REG: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn is_md(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| EXTS.iter().any(|x| x.eq_ignore_ascii_case(e)))
        .unwrap_or(false)
}

/// 从命令行参数里挑出要打开的 md：
/// 双击关联文件、把文件拖到 exe / 快捷方式上，路径都在 argv 里。
pub(crate) fn path_from_args(args: &[String]) -> Option<PathBuf> {
    args.iter().skip(1).find_map(|a| {
        if a.starts_with('-') {
            return None;
        }
        let p = PathBuf::from(a.trim().trim_matches('"'));
        if p.is_file() && is_md(&p) {
            Some(p)
        } else {
            None
        }
    })
}

/// 绝对化 + 规范掉 `.` / `..`。
/// 不用 `fs::canonicalize` 的返回值：Windows 上它带 `\\?\` 前缀，
/// 前端拿这个拼图片地址、建 asset 链接都会失败。
fn normalize(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    match fs::canonicalize(&abs) {
        Ok(p) => {
            let s = p.to_string_lossy();
            match s.strip_prefix(r"\\?\") {
                Some(rest) => PathBuf::from(rest),
                None => p,
            }
        }
        Err(_) => abs,
    }
}

/* ------------------------------- 读文件 ------------------------------- */

#[derive(Serialize)]
pub(crate) struct MdDoc {
    path: String,
    /// 文件名（带扩展名）
    name: String,
    /// 所在目录，正文里的相对图片 / 相对链接按它拼绝对路径
    dir: String,
    /// 原文件的 markdown 原文（编辑器直接吃这个）
    text: String,
    bytes: u64,
    /// 修改时间（Unix 毫秒）
    modified: i64,
    missing: bool,
    truncated: bool,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn read_doc(path: &Path) -> MdDoc {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string());
    let dir = path
        .parent()
        .map(|d| d.to_string_lossy().to_string())
        .unwrap_or_default();

    let meta = fs::metadata(path);
    let missing = meta.is_err();
    let bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let modified = meta
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    let (text, truncated) = if missing {
        (String::new(), false)
    } else {
        match fs::read(path) {
            Ok(buf) => {
                let truncated = buf.len() as u64 > MAX_BYTES;
                let mut end = buf.len().min(MAX_BYTES as usize);
                // 别把多字节字符切成半个
                while end > 0 && !is_char_boundary(&buf, end) {
                    end -= 1;
                }
                let s = String::from_utf8_lossy(&buf[..end]);
                (s.trim_start_matches('\u{feff}').to_string(), truncated)
            }
            Err(_) => (String::new(), false),
        }
    };

    MdDoc {
        path: path.to_string_lossy().to_string(),
        name,
        dir,
        text,
        bytes,
        modified,
        missing,
        truncated,
    }
}

fn is_char_boundary(buf: &[u8], i: usize) -> bool {
    i == 0 || i >= buf.len() || (buf[i] & 0xC0) != 0x80
}

/* ------------------------------- 窗口 ------------------------------- */

/// 打开（或抬起已有的）临时编辑窗口
pub(crate) fn open_at(app: &AppHandle, path: &Path) -> Result<(), String> {
    let path = normalize(path);
    if !is_md(&path) && path.is_file() {
        return Err("只支持 Markdown 文件（.md / .markdown）".into());
    }

    // 同一个文件已经开着：把那个窗口抬到前面，别开一堆重复的
    {
        let reg = registry().lock().map_err(|_| "窗口表不可用".to_string())?;
        if let Some((label, _)) = reg.iter().find(|(_, p)| p.as_path() == path.as_path()) {
            if let Some(w) = app.get_webview_window(label) {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
                return Ok(());
            }
        }
    }

    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "Markdown".into());
    let label = format!("md-{}", NEXT_LABEL.fetch_add(1, Ordering::SeqCst));

    // 先登记再建窗口：页面一挂载就会调 read_md_window 反查这张表
    registry()
        .lock()
        .map_err(|_| "窗口表不可用".to_string())?
        .insert(label.clone(), path.clone());

    let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html?mdwin=1".into()))
        .title(&name)
        .inner_size(960.0, 780.0)
        .min_inner_size(420.0, 320.0)
        // 和主窗口一样自绘标题栏（TitleBar 那套观感），所以不要系统边框
        .decorations(false)
        .visible(false)
        .center()
        .build();

    match built {
        Ok(w) => {
            let _ = w.show();
            let _ = w.set_focus();
            Ok(())
        }
        Err(e) => {
            forget(&label);
            Err(format!("开不了窗口：{e}"))
        }
    }
}

/// 窗口销毁后把登记表里那一条清掉
pub(crate) fn forget(label: &str) {
    if let Ok(mut reg) = registry().lock() {
        reg.remove(label);
    }
}

/* ------------------------------- 命令 ------------------------------- */

fn path_of(label: &str) -> Result<PathBuf, String> {
    registry()
        .lock()
        .map_err(|_| "窗口表不可用".to_string())?
        .get(label)
        .cloned()
        .ok_or_else(|| "这个窗口没有对应的文件".to_string())
}

/// 当前窗口该编辑哪份文件
#[tauri::command]
pub(crate) fn read_md_window(window: tauri::Window) -> Result<MdDoc, String> {
    Ok(read_doc(&path_of(window.label())?))
}

#[derive(Serialize)]
pub(crate) struct MdSaved {
    bytes: u64,
    /// 写完之后的修改时间（Unix 毫秒），前端拿去刷状态条
    modified: i64,
}

/// 把编辑器里的正文写回原文件
#[tauri::command]
pub(crate) fn save_md_window(window: tauri::Window, text: String) -> Result<MdSaved, String> {
    let path = path_of(window.label())?;
    if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > MAX_BYTES {
        return Err("这个文件太大，为免写坏，窗口只做只读".into());
    }
    crate::docfile::write_atomic(&path, text.as_bytes())?;
    Ok(MdSaved {
        bytes: text.len() as u64,
        modified: now_ms(),
    })
}

/* ------------------------------ 插图落盘 ------------------------------ */

/// 插图放在 md 旁边的 `<文件名>.assets/` 里，正文写相对路径：
/// 整个文件夹搬走、同步到别处都不散图，也不往加密库里塞东西。
fn assets_dir(md: &Path) -> PathBuf {
    let stem = md
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "assets".into());
    let parent = md.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    parent.join(format!("{}.assets", sanitize(&stem)))
}

/// 文件名里只留不会破坏 markdown 链接的字符（中文、字母、数字、`-`、`_`、`.`）
fn sanitize(name: &str) -> String {
    let out: String = name
        .chars()
        .map(|c| match c {
            c if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' => c,
            _ => '-',
        })
        .collect();
    let trimmed = out.trim_matches(['-', '.']).to_string();
    if trimmed.is_empty() {
        "image".into()
    } else {
        trimmed
    }
}

/// 同名就加 -1、-2，别把用户原来的图覆盖掉
fn unique_in(dir: &Path, name: &str) -> String {
    if !dir.join(name).exists() {
        return name.to_string();
    }
    let p = Path::new(name);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "image".into());
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for i in 1..10_000 {
        let cand = format!("{stem}-{i}{ext}");
        if !dir.join(&cand).exists() {
            return cand;
        }
    }
    format!("{stem}-{}{ext}", now_ms())
}

fn write_asset(md: &Path, name: &str, data: &[u8]) -> Result<String, String> {
    if data.is_empty() {
        return Err("图片是空的".into());
    }
    let dir = assets_dir(md);
    fs::create_dir_all(&dir).map_err(|e| format!("建目录失败：{e}"))?;
    let file = unique_in(&dir, &sanitize(name));
    fs::write(dir.join(&file), data).map_err(|e| format!("写入失败：{e}"))?;
    let folder = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "assets".into());
    Ok(format!("./{folder}/{file}"))
}

/// 粘贴进来的图（前端拿到字节）：存到旁边，返回正文里该写的相对路径
#[tauri::command]
pub(crate) fn save_md_image(
    window: tauri::Window,
    name: String,
    data: Vec<u8>,
) -> Result<String, String> {
    let md = path_of(window.label())?;
    write_asset(&md, &name, &data)
}

/// 从资源管理器选中的图（后端直接读盘，不用把字节过一遍 IPC）
#[tauri::command]
pub(crate) fn import_md_images(
    window: tauri::Window,
    paths: Vec<String>,
) -> Result<Vec<String>, String> {
    let md = path_of(window.label())?;
    let mut out = Vec::new();
    for p in paths {
        let src = Path::new(&p);
        let data = fs::read(src).map_err(|e| format!("读不了 {}：{e}", src.display()))?;
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "image.png".into());
        out.push(write_asset(&md, &name, &data)?);
    }
    Ok(out)
}

/// 主窗口发起：另开一个临时窗口打开这个 md
///
/// 必须是 async：Tauri 的同步命令跑在主线程上，而建窗口要先回到主线程再等结果，
/// 同步写法会自己等自己（卡死）；async 命令在运行时线程上跑，投递回主线程才通。
#[tauri::command]
pub(crate) async fn open_md_window(app: AppHandle, path: String) -> Result<(), String> {
    let p = normalize(Path::new(&path));
    if !p.is_file() {
        return Err("找不到这个文件".into());
    }
    if !is_md(&p) {
        return Err("只支持 Markdown 文件（.md / .markdown）".into());
    }
    open_at(&app, &p)
}

/// 在资源管理器中定位文件（定位不到就退回到打开所在目录）
#[tauri::command]
pub(crate) fn reveal_md_file(path: String) -> Result<(), String> {
    let p = normalize(Path::new(&path));
    #[cfg(target_os = "windows")]
    {
        use std::process::Command;
        if p.exists() {
            // /select 要求把路径拼在同一个参数里
            let arg = format!("/select,{}", p.display());
            Command::new("explorer")
                .arg(arg)
                .spawn()
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or(p);
        if !dir.exists() {
            return Err("这个文件已经不在了".into());
        }
        Command::new("explorer")
            .arg(dir)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = p;
        Ok(())
    }
}
