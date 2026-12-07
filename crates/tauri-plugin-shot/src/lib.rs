// tauri-plugin-shot · 截图插件
//
// 目标：把 DesktopDocs 里那套「冻结帧覆盖层」做成一个能整体拷走的 Tauri 2 插件。
// 宿主只需要三步：`plugin(init())` → 在 capability 里放一个窗口授权 → 调 `start()`。
//
// 设计取舍与宿主无关，所以照搬原实现：
//   1. 先把宿主主窗口藏起来，等一帧，再把每块屏幕整屏抓成 PNG（xcap）
//   2. 每块屏幕开一个无边框、置顶、跳过任务栏的窗口，把这张 PNG 铺满当背景
//   3. 框选、窗口感知、标注全在这个静止画面上做，底下的视频在播也不会抖
//
// 与宿主解耦的几个点（插件里都变成可配）：
//   · 藏谁/叫回谁 —— `set_main_window("main")`，不配就默认 main
//   · 截图前藏不藏主窗口 —— `set_hide_window(true)`，默认藏
//   · 回车默认去哪 —— `set_default_action("copy"|"save"|"insert")`
//   · 插入文档怎么通知 —— 统一 emit `shot:committed`，payload { path, name }
//   · 覆盖层页面从哪来 —— 插件内嵌单文件 HTML，走 shot:// 协议，不占宿主 dist/
//
// 平台：抓屏 xcap 跨平台，但「光标下是哪个窗口」是纯 Win32（EnumWindows + DWM），
// 非 Windows 上 window_at 返回 None（等于没有整窗吸附，框选照常）。

mod capture;
mod hit;
mod naming;

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use tauri::http::Response;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Url, WebviewUrl,
    WebviewWindowBuilder, Wry,
};

pub use capture::Monitor;
pub use hit::Hit;

/// 覆盖层窗口的标签前缀：shot-<屏幕序号>。宿主 capability 按这个通配授权。
const SHOT_PREFIX: &str = "shot-";
/// 确认窗口真的从屏幕上消失后再多等一会儿。
/// Windows 隐藏窗口时 DWM 会做一次淡出，is_visible 已经是 false 了，
/// 合成器上还留着半透明的残影，所以还得把过渡动画关掉 + 多等两帧。
const HIDE_DELAY_MS: u64 = 150;
/// 没配置时的宿主主窗口标签
const DEFAULT_MAIN: &str = "main";
/// 截图「插入」这一路的回传事件：payload { path, name }
pub const EVENT_COMMITTED: &str = "shot:committed";

/// 覆盖层页面。构建期由 scripts/build-shot-overlay.mjs 从 shot.html 内联产出。
const OVERLAY_HTML: &str = include_str!("../assets/overlay.html");

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static MAIN_WINDOW: Mutex<Option<String>> = Mutex::new(None);
static DEFAULT_ACTION: Mutex<Option<String>> = Mutex::new(None);
/// 截图前是否先把宿主主窗口藏起来；关掉就能把宿主自己也拍进去。默认藏。
static HIDE_MAIN: AtomicBool = AtomicBool::new(true);

struct Session {
    dir: std::path::PathBuf,
    monitors: Vec<Monitor>,
    /// 这一轮是否真的把主窗口藏起来了（决定收尾时要不要叫回来）
    hidden: bool,
    mode: String,
    preselect: Option<Rect>,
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
    /// 截完默认干什么：copy / save / insert（覆盖层据此决定回车行为）
    pub default_action: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    pub action: String,
    /// 插入文档时给宿主主窗口用的临时文件路径
    pub path: Option<String>,
}

/* ------------------------------- 插件入口 ------------------------------- */

/// 注册插件。宿主写 `.plugin(tauri_plugin_shot::init())` 即可。
pub fn init() -> TauriPlugin<Wry> {
    Builder::new("shot")
        .invoke_handler(tauri::generate_handler![
            commands::start,
            commands::info,
            commands::ready,
            commands::window_at,
            commands::commit,
            commands::cancel
        ])
        .register_uri_scheme_protocol("shot", |_ctx, req| serve(req))
        .build()
}

/// 告诉插件：截图时该藏/该叫回哪个窗口。默认 "main"。
pub fn set_main_window(label: &str) {
    if let Ok(mut g) = MAIN_WINDOW.lock() {
        *g = Some(label.to_string());
    }
}

/// 告诉插件：回车默认去哪（copy / save / insert）。默认 copy。
pub fn set_default_action(action: &str) {
    if let Ok(mut g) = DEFAULT_ACTION.lock() {
        *g = Some(action.to_string());
    }
}

/// 告诉插件：截图前要不要先藏起主窗口。默认 true。
/// 关掉之后，宿主窗口会留在画面里，适合截取宿主自己的界面。
pub fn set_hide_window(hide: bool) {
    HIDE_MAIN.store(hide, Ordering::Relaxed);
}

fn hide_window() -> bool {
    HIDE_MAIN.load(Ordering::Relaxed)
}

fn main_window() -> String {
    MAIN_WINDOW
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(|| DEFAULT_MAIN.to_string())
}

fn default_action() -> String {
    DEFAULT_ACTION
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(|| "copy".to_string())
}

/* ------------------------------- 流程 ------------------------------- */

/// 截图总入口：快捷键、托盘、工具栏都调这里。已有一轮在拍时直接忽略，
/// 免得叠出一堆覆盖窗。抓屏是阻塞的，调用方自己决定要不要 spawn_blocking。
pub fn start(app: &AppHandle, mode: &str) -> Result<(), String> {
    if SESSION.lock().map(|s| s.is_some()).unwrap_or(false) {
        return Ok(());
    }

    let host = main_window();
    let main_win = app.get_webview_window(&host);
    let main_visible = main_win
        .as_ref()
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    // 是否真的藏：既要窗口可见，也要设置里允许隐藏
    let hidden = main_visible && hide_window();
    if hidden {
        if let Some(w) = &main_win {
            // 先关掉这个窗口的 DWM 过渡，hide 才不会留下淡出的残影
            hit::set_transitions(w, false);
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

    let captured = capture::capture_all();
    trace(&format!(
        "capture done: {}",
        match &captured {
            Ok((m, _)) => format!("{} 块屏", m.len()),
            Err(e) => format!("失败 {e}"),
        }
    ));
    let (monitors, dir) = match captured {
        Ok(v) => v,
        Err(e) => {
            if hidden {
                restore_main(app);
            }
            return Err(e);
        }
    };

    // 抓完就把过渡动画还回去，后面 show 的观感不受影响
    if let Some(w) = &main_win {
        hit::set_transitions(w, true);
    }
    // 全屏模式只给「光标所在那块屏」开窗，框选模式每块屏都开
    let (mode_monitors, preselect, page_mode) = if mode == "full" {
        let (cx, cy) = hit::cursor_pos();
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
            hidden,
            mode: page_mode.clone(),
            preselect,
        });
    }

    let mut built = 0usize;
    for m in &mode_monitors {
        match build_overlay(app, m) {
            Ok(_) => {
                built += 1;
                trace(&format!("overlay {} 建好", m.index));
            }
            Err(e) => {
                trace(&format!("overlay {} 失败：{e}", m.index));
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
            let a = app.clone();
            let _ = app.run_on_main_thread(move || {
                for (label, win) in a.webview_windows() {
                    if label.starts_with(SHOT_PREFIX) && !win.is_visible().unwrap_or(false) {
                        let _ = win.show();
                        focus_now(&a, &label);
                    }
                }
            });
        });
    }

    Ok(())
}

/// 覆盖层页面地址：开发时用宿主 Vite dev server 上的 shot.html（保留 HMR），
/// 打包后吃插件内嵌的那份单文件 HTML。
///
/// 判据必须用 `is_dev()`，不能只看 dev_url 有没有配：
/// release 里 tauri.conf.json 的 devUrl 照样被编进二进制，照着它去连
/// localhost:1420 会连到别人的 dev server 上（端口谁先占谁赢）。
fn overlay_url(app: &AppHandle) -> String {
    if tauri::is_dev() {
        if let Some(dev) = &app.config().build.dev_url {
            return format!("{}/shot.html", dev.as_str().trim_end_matches('/'));
        }
    }
    "http://shot.localhost/overlay.html".to_string()
}

fn build_overlay(app: &AppHandle, m: &Monitor) -> Result<(), String> {
    let label = format!("{SHOT_PREFIX}{}", m.index);
    if app.get_webview_window(&label).is_some() {
        return Ok(());
    }
    let url = Url::parse(&overlay_url(app)).map_err(|e| format!("覆盖层地址不对：{e}"))?;
    let win = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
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

/* ---------------------------- shot:// 协议 ---------------------------- */

/// `shot://` 唯一入口：/overlay.html 给页面，/mon-<n>.png 给冻结帧，
/// 别的一律 404 —— 免得这个协议变成「读任意路径」的后门。
fn serve(req: tauri::http::Request<Vec<u8>>) -> Response<Vec<u8>> {
    let path = req.uri().path().trim_start_matches('/');
    trace(&format!("protocol {path}"));
    if path.is_empty() || path == "overlay.html" {
        return Response::builder()
            .header("Content-Type", "text/html; charset=utf-8")
            .header("Cache-Control", "no-store")
            .body(OVERLAY_HTML.as_bytes().to_vec())
            .unwrap();
    }
    match capture::frame_bytes(path) {
        Some(bytes) => Response::builder()
            .header("Content-Type", "image/png")
            // 覆盖层要把这张图读进 canvas 做马赛克和合成，跨源就得放行
            .header("Access-Control-Allow-Origin", "*")
            .header("Cache-Control", "no-store")
            .body(bytes)
            .unwrap(),
        None => Response::builder()
            .status(404)
            .header("Content-Type", "text/plain; charset=utf-8")
            .body(b"frame not found".to_vec())
            .unwrap(),
    }
}

fn session_dir() -> Option<std::path::PathBuf> {
    SESSION.lock().ok()?.as_ref().map(|s| s.dir.clone())
}

/* ------------------------------ 命令层 ------------------------------ */

mod commands {
    use super::*;
    // 命令名要和前端对齐：plugin:shot|start，所以这里叫 start，公开入口改个名用
    use crate::start as begin;

    /// 抓屏是阻塞的，扔到阻塞线程池，别占住命令线程。
    #[tauri::command]
    pub async fn start(app: AppHandle, mode: String) -> Result<(), String> {
        tauri::async_runtime::spawn_blocking(move || begin(&app, &mode))
            .await
            .map_err(|e| format!("截图线程异常：{e}"))?
    }

    /// 覆盖层取自己那一页的数据；label 形如 shot-1
    #[tauri::command]
    pub fn info(label: String) -> Result<Page, String> {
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
            default_action: default_action(),
        })
    }

    /// 页面把冻结帧画好了，再亮窗口——避免先闪一下白底。
    ///
    /// 这个命令绝不能同步碰 WebView2：它是渲染线程 invoke 进来的，渲染线程正等着
    /// 这次调用的回复，我们再去 ShowWindow / MoveFocus 就是自己等自己（实测直接把
    /// 全屏窗口卡成「未响应」）。所以先丢给一个 worker 线程，隔一拍再排到主线程，
    /// 保证命令已经返回、回复已经发出去了，才去动窗口。
    #[tauri::command]
    pub fn ready(app: AppHandle, label: String) {
        trace(&format!("ready {label}"));
        after_reply(&app, 0, move |a| {
            if let Some(w) = a.get_webview_window(&label) {
                let _ = w.show();
            }
            focus_overlay(a, &label);
            trace("ready applied");
        });
    }

    /// 光标下的顶层窗口（物理像素，虚拟桌面坐标）。
    /// 必须 async：同步命令跑在 UI 线程上，而 EnumWindows / DWM / 取窗口标题
    /// 都是跨进程调用，碰上别的程序卡死会把我们整个界面一起拖住。
    #[tauri::command]
    pub async fn window_at(x: i32, y: i32) -> Option<Hit> {
        tauri::async_runtime::spawn_blocking(move || hit::window_at(x, y))
            .await
            .ok()
            .flatten()
    }

    /// 覆盖层把合成好的 PNG（base64）交回来，这里负责落地：
    /// copy = 进剪贴板；save = 写到指定文件；insert = 落临时文件并通知宿主
    #[tauri::command]
    pub fn commit(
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
                save_png(&path, &bytes)?;
            }
            "insert" => {
                let path = naming::stage_for_insert(&bytes, name.as_deref())?;
                let _ = app.emit_to(
                    main_window(),
                    EVENT_COMMITTED,
                    serde_json::json!({ "path": path, "name": name }),
                );
                inserted = Some(path);
            }
            other => return Err(format!("不认识的去向：{other}")),
        }

        // 三条路都要把主窗口叫回来，否则用户看不到结果。
        // 收尾（关覆盖窗）同样要等命令返回之后再排给主线程，
        // 否则就是在自己的 IPC 回调里 destroy 自己。
        close_after_reply(&app);
        Ok(Done {
            action,
            path: inserted,
        })
    }

    #[tauri::command]
    pub fn cancel(app: AppHandle) {
        close_after_reply(&app);
    }
}

/* ------------------------------ 内部 ------------------------------ */

/// 排障开关：设了 SHOT_TRACE=1 就把关键步骤打到 stderr。
/// 覆盖层是全屏窗口，出问题看不见控制台，留一条能开的口子。
fn trace(msg: &str) {
    if std::env::var_os("SHOT_TRACE").is_some() {
        eprintln!("[shot] {msg}");
    }
}

/// 关覆盖窗、删冻结帧、恢复主窗口。
/// 同样不能在命令的 IPC 回调里做：那等于在自己的回调里 destroy 自己。
fn close_after_reply(app: &AppHandle) {
    after_reply(app, 40, |a| finish(a, true));
}

/// 「等命令先返回，再在主线程干活」的统一写法。
///
/// 为什么绕一圈：`run_on_main_thread` 在主线程里调用会直接内联执行（等于没排队），
/// 于是命令还没返回就先卡在窗口 API 上。从 worker 线程调用才是真正的「稍后执行」。
fn after_reply<F>(app: &AppHandle, delay_ms: u64, f: F)
where
    F: FnOnce(&AppHandle) + Send + 'static,
{
    let a = app.clone();
    std::thread::spawn(move || {
        if delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(delay_ms));
        }
        let a2 = a.clone();
        let _ = a.run_on_main_thread(move || f(&a2));
    });
}

/// 把解码好的 PNG 写到用户选的位置；父目录不存在就顺手建出来。
fn save_png(path: &str, bytes: &[u8]) -> Result<(), String> {
    let p = std::path::PathBuf::from(path);
    if let Some(dir) = p.parent() {
        if !dir.as_os_str().is_empty() {
            fs::create_dir_all(dir).map_err(|e| format!("建目录失败：{e}"))?;
        }
    }
    fs::write(&p, bytes).map_err(|e| format!("保存失败：{e}"))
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

/// 让覆盖层马上能用键盘。
/// 只 set_focus 窗口不够：Win32 的前台窗口已经是它了，但 WebView2 里的文档
/// 还没拿到焦点，按键会被吞掉，非得先点一下鼠标才行。所以再让 webview
/// 转一次焦点；紧接着再来一次，防止刚 show 出来时那次 MoveFocus 被丢掉。
///
/// 第二次必须回到主线程做：WebView2 的控制器是 STA，从 worker 线程直接调
/// 会卡在跨套间封送里，表现就是整窗「未响应」。
fn focus_overlay(app: &AppHandle, label: &str) {
    focus_now(app, label);
    let app2 = app.clone();
    let label2 = label.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        let a = app2.clone();
        let l = label2;
        let _ = app2.run_on_main_thread(move || focus_now(&a, &l));
    });
}

fn focus_now(app: &AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.set_focus();
    }
    if let Some(wv) = app.get_webview(label) {
        let _ = wv.set_focus();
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
        if restore && s.hidden {
            restore_main(app);
        }
    }
}

fn restore_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(&main_window()) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 「保存截图」这条去向：按用户给的路径落地，父目录不存在也要能建出来
    #[test]
    fn save_png_writes_bytes_and_creates_parent_dir() {
        let dir = std::env::temp_dir().join(format!(
            "shot-save-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ));
        let file = dir.join("子目录").join("截图.png");
        let bytes = [0x89u8, b'P', b'N', b'G', 0, 1, 2, 3];
        save_png(file.to_str().unwrap(), &bytes).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&dir);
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