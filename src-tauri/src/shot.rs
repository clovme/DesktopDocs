// DesktopDocs · 截图
//
// 设计取舍：**不做透明覆盖窗，做「冻结帧」**。
//   1. 先把主窗口藏起来，等一帧，再把每块屏幕整屏抓成 PNG（xcap，release 下 1080p 约 30–45ms）
//   2. 每块屏幕开一个无边框、置顶、跳过任务栏的窗口，把这张 PNG 铺满当背景
//   3. 框选、窗口感知、标注全在这个静止画面上做，底下的视频在播也不会抖
//
// 这样既躲开了 WebView2 透明窗口的渲染毛病，也让「鼠标下是哪个窗口」变成一道几何题。
//
// 窗口感知不用 xcap 的窗口列表：它是 EnumWindows 的原生顺序，实测不是严格 Z 序
//（豆包窗口压在 Edge 上面，却排在它后面）。这里自己按 Z 序枚举，取第一个把点包住的
// 顶层窗口，再用 DWM 的 EXTENDED_FRAME_BOUNDS 修正阴影多出来的那圈边框。

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder,
};

const SHOT_PREFIX: &str = "shot-";
/// 确认窗口真的从屏幕上消失后再多等一会儿。
/// Windows 隐藏窗口时 DWM 会做一次淡出，is_visible 已经是 false 了，
/// 合成器上还留着半透明的残影，所以还得把过渡动画关掉 + 多等两帧。
const HIDE_DELAY_MS: u64 = 150;

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

struct Session {
    dir: PathBuf,
    monitors: Vec<Monitor>,
    main_visible: bool,
    mode: String,
    preselect: Option<Rect>,
}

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

#[derive(Clone, Copy, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    /// region = 框选；full = 全屏（进页面就整屏选中）
    pub mode: String,
    pub monitor: usize,
    pub monitors: Vec<Monitor>,
    /// 预选区域，坐标是这块屏内的物理像素
    pub preselect: Option<Rect>,
    /// 截完默认干什么：copy / save / insert（设置里的偏好，覆盖层据此决定回车行为）
    pub default_action: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub title: String,
}

/* ------------------------------- 入口 ------------------------------- */

/// 截图总入口：快捷键、托盘、编辑器按钮都走这里。
/// 已经有一轮在拍的时候直接忽略，避免叠出一堆覆盖窗。
pub fn start(app: &AppHandle, mode: &str) -> Result<(), String> {
    if SESSION.lock().map(|s| s.is_some()).unwrap_or(false) {
        return Ok(());
    }

    let main_win = app.get_webview_window("main");
    let main_visible = main_win
        .as_ref()
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    if main_visible {
        if let Some(w) = &main_win {
            // 先关掉这个窗口的 DWM 过渡，hide 才不会留下淡出的残影
            set_transitions(w, false);
            let _ = w.hide();
            for _ in 0..30 {
                if !w.is_visible().unwrap_or(false) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    // 即便已经 hide 了，再给合成器留一帧，避免抓到残影
    std::thread::sleep(Duration::from_millis(HIDE_DELAY_MS));

    let captured = capture_all();
    let (monitors, dir) = match captured {
        Ok(v) => v,
        Err(e) => {
            if main_visible {
                restore_main(app);
            }
            return Err(e);
        }
    };

    // 抓完就把过渡动画还回去，后面 show 的观感不受影响
    if let Some(w) = &main_win {
        set_transitions(w, true);
    }
    // 全屏模式只给「光标所在那块屏」开窗，框选模式每块屏都开
    let (mode_monitors, preselect, page_mode) = if mode == "full" {
        let (cx, cy) = cursor_pos();
        let idx = monitors
            .iter()
            .position(|m| {
                cx >= m.x && cx < m.x + m.width as i32 && cy >= m.y && cy < m.y + m.height as i32
            })
            .unwrap_or(0);
        let m = monitors[idx].clone();
        (
            vec![m.clone()],
            Some(Rect {
                x: 0,
                y: 0,
                w: m.width,
                h: m.height,
            }),
            "full".to_string(),
        )
    } else {
        (monitors.clone(), None, "region".to_string())
    };

    if let Ok(mut guard) = SESSION.lock() {
        *guard = Some(Session {
            dir: dir.clone(),
            monitors: monitors.clone(),
            main_visible,
            mode: page_mode.clone(),
            preselect,
        });
    }

    let mut built = 0usize;
    for m in &mode_monitors {
        match build_overlay(app, m) {
            Ok(_) => built += 1,
            Err(e) => {
                // 一块都开不出来就整个回滚；部分成功就先留着，用户还能用
                if built == 0 {
                    finish(app, true);
                    return Err(e);
                }
            }
        }
    }

    // 兜底：前端迟迟不发 ready 也把窗口亮出来，不能让人对着黑屏等
    {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1200));
            for (label, win) in app.webview_windows() {
                if label.starts_with(SHOT_PREFIX) && !win.is_visible().unwrap_or(false) {
                    let _ = win.show();
                    focus_overlay(&app, &label);
                }
            }
        });
    }

    Ok(())
}

/// 前端 / 托盘触发的截图入口。抓屏是阻塞的，扔到阻塞线程池，别占住命令线程。
#[tauri::command]
pub async fn shot_start(app: AppHandle, mode: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || start(&app, &mode))
        .await
        .map_err(|e| format!("截图线程异常：{e}"))?
}

fn build_overlay(app: &AppHandle, m: &Monitor) -> Result<(), String> {
    let label = format!("{SHOT_PREFIX}{}", m.index);
    if app.get_webview_window(&label).is_some() {
        return Ok(());
    }
    let win = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("shot.html".into()))
        .title("截图")
        .inner_size(m.width as f64 / m.scale, m.height as f64 / m.scale)
        .decorations(false)
        .always_on_top(true)
        // 任务栏和 Alt+Tab 里都不该出现这一层
        .skip_taskbar(true)
        .shadow(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .visible(false)
        .focused(false)
        .build()
        .map_err(|e| format!("创建截图窗口失败：{e}"))?;
    // 用物理像素摆位，缩放换算交给我们自己，别让 Tauri 再猜一次
    let _ = win.set_position(PhysicalPosition::new(m.x, m.y));
    let _ = win.set_size(PhysicalSize::new(m.width, m.height));
    Ok(())
}

/* ------------------------------- 抓屏 ------------------------------- */

fn capture_all() -> Result<(Vec<Monitor>, PathBuf), String> {
    let list = xcap::Monitor::all().map_err(|e| format!("枚举显示器失败：{e}"))?;
    if list.is_empty() {
        return Err("没找到可截图的显示器".into());
    }
    let dir = session_dir();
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

fn session_dir() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    std::env::temp_dir()
        .join("DesktopDocs-shot")
        .join(format!("s{stamp}"))
}

/* ---------------------------- 冻结帧协议 ---------------------------- */

/// shot:// 只认当前会话目录里的 mon-<n>.png，别的一律 404，
/// 免得这个协议变成「读任意路径」的后门。
pub fn frame_bytes(name: &str) -> Option<Vec<u8>> {
    let ok = name
        .strip_prefix("mon-")
        .and_then(|s| s.strip_suffix(".png"))
        .map(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false);
    if !ok {
        return None;
    }
    let guard = SESSION.lock().ok()?;
    let s = guard.as_ref()?;
    fs::read(s.dir.join(name)).ok()
}

/// 覆盖层取自己那一页的数据；label 形如 shot-1
#[tauri::command]
pub fn shot_info(app: AppHandle, label: String) -> Result<Page, String> {
    let index = label
        .strip_prefix(SHOT_PREFIX)
        .and_then(|s| s.parse::<usize>().ok())
        .ok_or_else(|| format!("窗口标签不对：{label}"))?;
    let guard = SESSION.lock().map_err(|e| e.to_string())?;
    let s = guard.as_ref().ok_or("截图会话已经结束")?;
    Ok(Page {
        mode: s.mode.clone(),
        monitor: index,
        monitors: s.monitors.clone(),
        preselect: if s.mode == "full" { s.preselect } else { None },
        default_action: crate::read_settings(&app).shot_default_action,
    })
}

/// 页面把冻结帧画好了，再亮窗口——避免先闪一下白底
#[tauri::command]
pub fn shot_ready(app: AppHandle, label: String) {
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.show();
        focus_overlay(&app, &label);
    }
}

/// 让覆盖层马上能用键盘。
/// 只 set_focus 窗口不够：Win32 的前台窗口已经是它了，但 WebView2 里的文档
/// 还没拿到焦点，按键会被吞掉，非得先点一下鼠标才行。所以再让 webview
/// 转一次焦点；紧接着再来一次，防止刚 show 出来时那次 MoveFocus 被丢掉。
fn focus_overlay(app: &AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.set_focus();
    }
    if let Some(wv) = app.get_webview(label) {
        let _ = wv.set_focus();
    }
    let app2 = app.clone();
    let label2 = label.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        if let Some(wv) = app2.get_webview(&label2) {
            let _ = wv.set_focus();
        }
    });
}

/// 光标下的顶层窗口（物理像素，虚拟桌面坐标）
#[tauri::command]
pub fn shot_window_at(app: AppHandle, x: i32, y: i32) -> Option<Hit> {
    let _ = &app;
    window_at(x, y)
}

/* ------------------------------- 交付 ------------------------------- */

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    pub action: String,
    /// 插入文档时给主窗口用的临时文件路径
    pub path: Option<String>,
}

/// 覆盖层把合成好的 PNG（base64）交回来，这里负责落地：
/// copy = 进剪贴板；save = 写到指定文件；insert = 落临时文件并通知主窗口导入
#[tauri::command]
pub fn shot_commit(
    app: AppHandle,
    png: String,
    action: String,
    dest: Option<String>,
    name: Option<String>,
) -> Result<Done, String> {
    let bytes = STANDARD
        .decode(png.as_bytes())
        .map_err(|e| format!("图片数据解不开：{e}"))?;
    if bytes.is_empty() {
        return Err("截图是空的".into());
    }

    let mut inserted: Option<String> = None;
    match action.as_str() {
        "copy" => copy_image(&app, &bytes)?,
        "save" => {
            let path = dest.ok_or("没有选择保存位置")?;
            let p = PathBuf::from(&path);
            if let Some(dir) = p.parent() {
                if !dir.as_os_str().is_empty() {
                    fs::create_dir_all(dir).map_err(|e| format!("建目录失败：{e}"))?;
                }
            }
            fs::write(&p, &bytes).map_err(|e| format!("保存失败：{e}"))?;
        }
        "insert" => {
            let path = stage_for_insert(&bytes, name.as_deref())?;
            let _ = app.emit_to(
                "main",
                "shot-insert",
                serde_json::json!({ "path": path, "name": name }),
            );
            inserted = Some(path);
        }
        other => return Err(format!("不认识的去向：{other}")),
    }

    // 插入这一路要把主窗口叫回来，否则用户看不到「截完直接进正文」这一步
    let restore = action == "insert" || action == "copy" || action == "save";
    finish(&app, restore);
    Ok(Done {
        action,
        path: inserted,
    })
}

#[tauri::command]
pub fn shot_cancel(app: AppHandle) {
    finish(&app, true);
}

fn copy_image(app: &AppHandle, png: &[u8]) -> Result<(), String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    let img = image::load_from_memory(png)
        .map_err(|e| format!("图片解码失败：{e}"))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let image = tauri::image::Image::new_owned(img.into_raw(), w, h);
    app.clipboard()
        .write_image(&image)
        .map_err(|e| format!("写剪贴板失败：{e}"))
}

/// 插入文档走「临时文件 + 主窗口 import_attachments」，
/// 不把几 MB 的字节数组塞进 IPC，也不越过现有的加密附件管道。
fn stage_for_insert(png: &[u8], name: Option<&str>) -> Result<String, String> {
    let dir = std::env::temp_dir().join("DesktopDocs-shot-inbox");
    fs::create_dir_all(&dir).map_err(|e| format!("建临时目录失败：{e}"))?;
    prune_inbox(&dir);

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let base = sanitize_name(name.unwrap_or("截图"));
    let path = dir.join(format!("{base}-{stamp}.png"));
    fs::write(&path, png).map_err(|e| format!("写临时截图失败：{e}"))?;
    Ok(path.to_string_lossy().to_string())
}

/// 文件名里不能出现的字符换掉，别让 Windows 直接拒绝落盘
fn sanitize_name(raw: &str) -> String {
    let mut s: String = raw
        .trim()
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if (c as u32) < 0x20 => '-',
            c => c,
        })
        .collect();
    if s.chars().count() > 60 {
        s = s.chars().take(60).collect();
    }
    if s.trim().is_empty() {
        "截图".to_string()
    } else {
        s.trim().to_string()
    }
}

/// 只留最近一天：截图临时件，用完就该消失
fn prune_inbox(dir: &PathBuf) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let cutoff = SystemTime::now() - Duration::from_secs(24 * 3600);
    for e in entries.flatten() {
        let Ok(meta) = e.metadata() else { continue };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if modified < cutoff {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// 收尾：关掉所有覆盖窗，删掉这一轮的冻结帧，按需把主窗口叫回来
fn finish(app: &AppHandle, restore: bool) {
    let session = SESSION.lock().ok().and_then(|mut s| s.take());
    let labels: Vec<String> = app
        .webview_windows()
        .keys()
        .filter(|l| l.starts_with(SHOT_PREFIX))
        .cloned()
        .collect();
    for label in labels {
        if let Some(w) = app.get_webview_window(&label) {
            let _ = w.destroy();
        }
    }
    if let Some(s) = session {
        let _ = fs::remove_dir_all(&s.dir);
        if restore && s.main_visible {
            restore_main(app);
        }
    }
}

fn restore_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/* --------------------------- 光标下的窗口 --------------------------- */

#[cfg(windows)]
fn cursor_pos() -> (i32, i32) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut p) != 0 {
            (p.x, p.y)
        } else {
            (0, 0)
        }
    }
}

#[cfg(not(windows))]
fn cursor_pos() -> (i32, i32) {
    (0, 0)
}

/// 开关某个窗口的 DWM 过渡动画。隐藏主窗口前关掉，否则合成器会把它淡出
/// 描一帧，冻结帧里就留下半透明的自己。
#[cfg(windows)]
fn set_transitions(win: &tauri::WebviewWindow, enabled: bool) {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED,
    };
    let Ok(h) = win.hwnd() else { return };
    let value: i32 = if enabled { 0 } else { 1 };
    unsafe {
        DwmSetWindowAttribute(
            h.0 as *mut core::ffi::c_void,
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            &value as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(windows))]
fn set_transitions(_win: &tauri::WebviewWindow, _enabled: bool) {}

#[cfg(windows)]
fn window_at(px: i32, py: i32) -> Option<Hit> {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible,
    };

    struct Ctx {
        pid: u32,
        x: i32,
        y: i32,
        hit: Option<HWND>,
    }

    unsafe extern "system" fn callback(hwnd: HWND, lparam: isize) -> i32 {
        // edition 2024：unsafe fn 里也得显式开 unsafe 块
        unsafe {
            let ctx = &mut *(lparam as *mut Ctx);
        if ctx.hit.is_some() {
            return 0;
        }
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }

        // 自己家的窗口（主窗口、截图覆盖层）永远不算「目标窗口」
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == ctx.pid {
            return 1;
        }

        // 桌面、任务栏、开始菜单这些系统壳层不值得当成窗口高亮
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n > 0 {
            let class = String::from_utf16_lossy(&buf[..n as usize]);
            const SKIP: [&str; 6] = [
                "Progman",
                "WorkerW",
                "Shell_TrayWnd",
                "Shell_SecondaryTrayWnd",
                "Windows.UI.Core.CoreWindow",
                "ForegroundStaging",
            ];
            if SKIP.contains(&class.as_str()) {
                return 1;
            }
        }

        // UWP 的幽灵窗口：不可见但还挂在 Z 序里
        let mut cloaked: u32 = 0;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return 1;
        }

        // DWM 的真实边框：GetWindowRect 会把阴影多算一圈
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            &mut r as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );
        if ok != 0 {
            let mut raw = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &mut raw) == 0 {
                return 1;
            }
            r = raw;
        }

        let (w, h) = ((r.right - r.left) as i32, (r.bottom - r.top) as i32);
        if w < 24 || h < 24 {
            return 1;
        }
        if ctx.x < r.left || ctx.x >= r.right || ctx.y < r.top || ctx.y >= r.bottom {
            return 1;
        }
        ctx.hit = Some(hwnd);
        0
        }
    }

    let mut ctx = Ctx {
        pid: std::process::id(),
        x: px,
        y: py,
        hit: None,
    };
    unsafe {
        EnumWindows(Some(callback), &mut ctx as *mut Ctx as isize);
        let hwnd = ctx.hit?;

        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            &mut r as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );
        if ok != 0 {
            if GetWindowRect(hwnd, &mut r) == 0 {
                return None;
            }
        }

        let mut title_buf = [0u16; 512];
        let tn = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
        let title = if tn > 0 {
            String::from_utf16_lossy(&title_buf[..tn as usize])
        } else {
            String::new()
        };

        Some(Hit {
            x: r.left,
            y: r.top,
            w: (r.right - r.left).max(1) as u32,
            h: (r.bottom - r.top).max(1) as u32,
            title,
        })
    }
}

#[cfg(not(windows))]
fn window_at(_px: i32, _py: i32) -> Option<Hit> {
    None
}

/* ------------------------------- 自测 ------------------------------- */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_keeps_chinese_and_drops_illegal() {
        assert_eq!(sanitize_name("截图 2026/12/04 17:30"), "截图 2026-12-04 17-30");
        assert_eq!(sanitize_name("   "), "截图");
        assert_eq!(sanitize_name("a\"b<c>d|e"), "a-b-c-d-e");
    }

    #[test]
    fn sanitize_caps_length() {
        let long = "长".repeat(200);
        assert_eq!(sanitize_name(&long).chars().count(), 60);
    }

    #[test]
    fn point_in_rect_is_half_open() {
        let r = Rect {
            x: 100,
            y: 50,
            w: 200,
            h: 100,
        };
        let inside = |x: i32, y: i32| {
            x >= r.x && x < r.x + r.w as i32 && y >= r.y && y < r.y + r.h as i32
        };
        assert!(inside(100, 50));
        assert!(inside(299, 149));
        assert!(!inside(300, 149));
        assert!(!inside(299, 150));
        assert!(!inside(99, 50));
    }
}