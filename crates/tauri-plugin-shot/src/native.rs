//! Windows 原生截图覆盖层。
//!
//! 一个专用 Win32 UI 线程负责所有窗口和绘制；Tauri 只负责入口、主窗口显隐、
//! 剪贴板和把「插入文档」事件交回宿主。冻结帧始终留在内存里。

#![allow(unused_imports)] // 顶层负责把 windows-sys 和兄弟模块的名字统一预导入

use crate::capture::{CapturedMonitor, capture_all};
use crate::hit::{self, Hit};
use crate::{EVENT_COMMITTED, default_action, hide_window, main_window, naming, restore_main};
use image::{ImageFormat, RgbaImage};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::Cursor;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use windows_sys::Win32::Foundation::{
    COLORREF, GlobalFree, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus as gdip;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_DIB;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// 原生截图按主题拆成子模块，这里只留常量、全局状态和线程生命周期：
//
//   session       会话状态、工具枚举、撤销栈、线宽记忆
//   input         窗口过程与鼠标 / 键盘输入
//   geom          坐标换算、控制点命中、Shift 约束
//   paint         底图、选区蒙层、控制点、取色放大镜
//   ops           矩形 / 椭圆 / 箭头 / 画笔 / 高亮 / 马赛克的绘制
//   toolbar       工具条数据与布局、动作分发
//   toolbar_view  工具条绘制
//   icons         图标描边笔与图标路径
//   gfx           GDI / GDI+ 基础设施
//   pin           置顶贴图小窗
//   deliver       合成与复制 / 另存 / 插入
//
// 各子模块开头都 `use super::*` 再逐个引入兄弟模块，所以常量、静态量和窗口
// 句柄在本层是共享的；跨模块可见性统一用 `pub(crate)`。

mod deliver;
mod geom;
mod gfx;
mod icons;
mod input;
mod ops;
mod paint;
mod pin;
mod session;
mod toolbar;
mod toolbar_view;

pub(crate) use self::deliver::*;
pub(crate) use self::geom::*;
pub(crate) use self::gfx::*;
pub(crate) use self::icons::*;
pub(crate) use self::input::*;
pub(crate) use self::ops::*;
pub(crate) use self::paint::*;
pub(crate) use self::pin::*;
pub(crate) use self::session::*;
pub(crate) use self::toolbar::*;
pub(crate) use self::toolbar_view::*;

const WM_SHOT_START: u32 = WM_APP + 71;
const WM_SHOT_CANCEL: u32 = WM_APP + 72;
/// windows-sys 没导出 WM_MOUSELEAVE，自己补一个（0x02A3）
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const CLASS_NAME: &[u16] = &[
    b'D' as u16,
    b'e' as u16,
    b's' as u16,
    b'k' as u16,
    b't' as u16,
    b'o' as u16,
    b'p' as u16,
    b'D' as u16,
    b'o' as u16,
    b'c' as u16,
    b's' as u16,
    b'N' as u16,
    b'a' as u16,
    b't' as u16,
    b'i' as u16,
    b'v' as u16,
    b'e' as u16,
    b'S' as u16,
    b'h' as u16,
    b'o' as u16,
    b't' as u16,
    0,
];
const EDIT_CLASS: &[u16] = &[b'E' as u16, b'D' as u16, b'I' as u16, b'T' as u16, 0];
const EMPTY: &[u16] = &[0];
const ACCENT: COLORREF = rgb(108, 92, 231);
const ACCENT_DEEP: COLORREF = rgb(91, 75, 214);
const ACCENT_TOOL: COLORREF = rgb(91, 75, 214);
const DANGER: COLORREF = rgb(229, 72, 77);
const ICON_IDLE: COLORREF = rgb(74, 69, 96);
const HOVER_BG: COLORREF = rgb(240, 240, 244);
const ON_BG: COLORREF = rgb(235, 232, 252);
const ON_RING: COLORREF = rgb(206, 198, 243);
const WHITE: COLORREF = rgb(255, 255, 255);
const COLORS: [COLORREF; 7] = [
    rgb(229, 72, 77),
    rgb(247, 107, 21),
    rgb(242, 200, 31),
    rgb(47, 163, 107),
    rgb(59, 130, 246),
    rgb(255, 255, 255),
    rgb(22, 22, 28),
];
const WIDTHS: [i32; 4] = [2, 3, 5, 8];
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// 上一轮用过的线宽。进程内存里跟着截图线程活到程序退出，
/// 同时把档位写进 %TEMP% 里，下次开程序也还是这档。
static LAST_WIDTH: AtomicI32 = AtomicI32::new(WIDTHS[0]);
static WIDTH_LOADED: AtomicBool = AtomicBool::new(false);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);
static SPAWN_LOCK: Mutex<()> = Mutex::new(());
static START_QUEUE: OnceLock<Mutex<VecDeque<StartRequest>>> = OnceLock::new();

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    /// 贴在桌面上的置顶小窗，独立于截图会话，会话结束后继续存在
    static PINS: RefCell<Vec<Pin>> = const { RefCell::new(Vec::new()) };
}
struct StartRequest {
    app: AppHandle,
    mode: String,
}
fn queue() -> &'static Mutex<VecDeque<StartRequest>> {
    START_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}
pub fn start(app: &AppHandle, mode: &str) -> Result<(), String> {
    if ACTIVE.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    if let Err(e) = ensure_thread() {
        ACTIVE.store(false, Ordering::Release);
        return Err(e);
    }
    queue()
        .lock()
        .map_err(|e| e.to_string())?
        .push_back(StartRequest {
            app: app.clone(),
            mode: mode.to_string(),
        });
    let tid = THREAD_ID.load(Ordering::Acquire);
    let ok = unsafe { PostThreadMessageW(tid, WM_SHOT_START, 0, 0) };
    if ok == 0 {
        ACTIVE.store(false, Ordering::Release);
        return Err("原生截图消息投递失败".into());
    }
    Ok(())
}
pub fn cancel() {
    let tid = THREAD_ID.load(Ordering::Acquire);
    if tid != 0 {
        unsafe {
            PostThreadMessageW(tid, WM_SHOT_CANCEL, 0, 0);
        }
    }
}
fn ensure_thread() -> Result<u32, String> {
    let existing = THREAD_ID.load(Ordering::Acquire);
    if existing != 0 {
        return Ok(existing);
    }
    let _guard = SPAWN_LOCK.lock().map_err(|e| e.to_string())?;
    let existing = THREAD_ID.load(Ordering::Acquire);
    if existing != 0 {
        return Ok(existing);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    thread::Builder::new()
        .name("desktopdocs-native-shot".into())
        .spawn(move || {
            unsafe {
                // GetMessage 之前先主动创建线程消息队列，避免宿主立刻 PostThreadMessage 时丢消息。
                let mut msg: MSG = zeroed();
                PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
                let tid = GetCurrentThreadId();
                THREAD_ID.store(tid, Ordering::Release);
                let _ = tx.send(tid);
                register_window_class();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    match msg.message {
                        WM_SHOT_START => {
                            let req = queue().lock().ok().and_then(|mut q| q.pop_front());
                            if let Some(req) = req {
                                begin_session(req);
                            }
                        }
                        WM_SHOT_CANCEL => finish_session(true),
                        _ => {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                }
                THREAD_ID.store(0, Ordering::Release);
            }
        })
        .map_err(|e| format!("原生截图线程创建失败：{e}"))?;
    rx.recv()
        .map_err(|e| format!("原生截图线程初始化失败：{e}"))
}
fn begin_session(req: StartRequest) {
    // 已在桌面上的贴图先收起来，免得挡住框选、也免得被截进新图里
    set_pins_visible(false);
    let main_win = req.app.get_webview_window(&main_window());
    let visible = main_win
        .as_ref()
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    let hidden = visible && hide_window();
    if hidden {
        if let Some(w) = &main_win {
            hit::set_transitions(w, false);
            let _ = w.hide();
            for _ in 0..30 {
                if !w.is_visible().unwrap_or(false) {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            // Tauri 的 hide 还要转交主 UI 线程，DwmFlush 只能等已经提交的合成帧。
            // 虚拟显示 / 远程桌面下，隐藏窗口后桌面不一定会自己重绘，会残留旧像素，
            // 所以这里主动让桌面重绘一次，再等它提交。
            for _ in 0..12 {
                unsafe {
                    DwmFlush();
                    let desktop = GetDesktopWindow();
                    InvalidateRect(desktop, null(), 1);
                    UpdateWindow(desktop);
                    DwmFlush();
                }
                thread::sleep(Duration::from_millis(12));
            }
        }
    }

    let captured = capture_all();
    if let Some(w) = &main_win {
        hit::set_transitions(w, true);
    }
    let frames = match captured {
        Ok(v) => v,
        Err(e) => {
            if hidden {
                restore_main(&req.app);
            }
            ACTIVE.store(false, Ordering::Release);
            show_error(null_mut(), &e);
            return;
        }
    };

    match Session::new(req.app.clone(), hidden, &req.mode, frames) {
        Ok(session) => {
            SESSION.with(|s| *s.borrow_mut() = Some(session));
            SESSION.with(|s| {
                if let Some(session) = s.borrow().as_ref() {
                    session.show();
                }
            });
        }
        Err(e) => {
            if hidden {
                restore_main(&req.app);
            }
            ACTIVE.store(false, Ordering::Release);
            show_error(null_mut(), &e);
        }
    }
}
fn finish_session(restore: bool) {
    let app = SESSION.with(|s| {
        s.borrow_mut().take().map(|session| {
            let app = session.app.clone();
            let hidden = session.hidden;
            drop(session);
            (app, hidden)
        })
    });
    if let Some((app, hidden)) = app {
        if restore && hidden {
            restore_main(&app);
        }
    }
    ACTIVE.store(false, Ordering::Release);
    // 会话收尾时把之前钉在桌面上的贴图放回来
    set_pins_visible(true);
}
fn invalidate_all() {
    SESSION.with(|s| {
        if let Some(session) = s.borrow().as_ref() {
            for m in &session.monitors {
                unsafe {
                    InvalidateRect(m.hwnd, null(), 0);
                }
            }
        }
    });
}
fn register_window_class() {
    unsafe {
        let hinstance = GetModuleHandleW(null());
        let mut class: WNDCLASSW = zeroed();
        class.style = CS_DBLCLKS;
        class.lpfnWndProc = Some(overlay_wndproc);
        class.hInstance = hinstance;
        class.hCursor = LoadCursorW(null_mut(), IDC_CROSS);
        class.lpszClassName = CLASS_NAME.as_ptr();
        RegisterClassW(&class);

        // 置顶贴图窗口：普通箭头光标，需要双击消息
        let pin_class = wide("DesktopDocsNativeShotPin");
        let mut pin: WNDCLASSW = zeroed();
        pin.style = CS_DBLCLKS;
        pin.lpfnWndProc = Some(pin_wndproc);
        pin.hInstance = hinstance;
        pin.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        pin.lpszClassName = pin_class.as_ptr();
        RegisterClassW(&pin);
    }
}
fn create_overlay(m: &NativeMonitor) -> Result<HWND, String> {
    unsafe {
        let title = wide("截图");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            CLASS_NAME.as_ptr(),
            title.as_ptr(),
            WS_POPUP as u32,
            m.x,
            m.y,
            m.width,
            m.height,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if hwnd.is_null() {
            Err(format!("创建原生截图窗口 {} 失败", m.index + 1))
        } else {
            Ok(hwnd)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized_area_handles_reverse_drag() {
        let r = norm_area(POINT { x: 90, y: 80 }, POINT { x: 20, y: 30 });
        assert_eq!((r.x, r.y, r.w, r.h), (20, 30, 70, 50));
    }

    #[test]
    fn area_edges_are_inclusive_for_selection() {
        let r = Area {
            x: 10,
            y: 20,
            w: 100,
            h: 80,
        };
        assert!(r.contains(POINT { x: 110, y: 100 }));
        assert!(!r.contains(POINT { x: 111, y: 100 }));
    }

    #[test]
    fn width_is_remembered_across_sessions() {
        // 先把磁盘上可能残留的档位读进来，再压回默认档，测完也压回默认档
        load_width_once();
        LAST_WIDTH.store(WIDTHS[0], Ordering::Relaxed);
        assert_eq!(last_width(), WIDTHS[0]);
        remember_width(WIDTHS[2]);
        assert_eq!(last_width(), WIDTHS[2]);
        // 不认识的档位不记，保留上一次的
        remember_width(WIDTHS[2] + 1);
        assert_eq!(last_width(), WIDTHS[2]);
        remember_width(WIDTHS[0]);
    }

    #[test]
    fn shift_makes_square_selection() {
        let m = NativeMonitor {
            index: 0,
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
            hwnd: null_mut(),
            bg: Dib::new(8, 8, None).unwrap(),
            back: Dib::new(8, 8, None).unwrap(),
        };
        // 往右下拉：边长取较长的一边
        let a = square_selection(POINT { x: 100, y: 100 }, POINT { x: 220, y: 160 }, &m);
        assert_eq!((a.x, a.y, a.w, a.h), (100, 100, 120, 120));
        // 往左上拉：方向跟着鼠标走
        let b = square_selection(POINT { x: 300, y: 300 }, POINT { x: 160, y: 240 }, &m);
        assert_eq!((b.x, b.y, b.w, b.h), (160, 160, 140, 140));
        // 贴到屏幕边：边长收到放得下的那一侧
        let c = square_selection(POINT { x: 1900, y: 1070 }, POINT { x: 1920, y: 1080 }, &m);
        assert_eq!((c.x, c.y, c.w, c.h), (1900, 1070, 10, 10));
    }

    #[test]
    fn shift_locks_square_and_axis() {
        let sel = Area {
            x: 0,
            y: 0,
            w: 400,
            h: 300,
        };
        let start = POINT { x: 100, y: 100 };
        // 矩形锁成正方形：边长取较长的一边
        let sq = constrain_point(Tool::Rect, start, POINT { x: 220, y: 160 }, sel);
        assert_eq!((sq.x, sq.y), (220, 220));
        // 椭圆同理
        let ci = constrain_point(Tool::Ellipse, start, POINT { x: 40, y: 180 }, sel);
        assert_eq!((ci.x, ci.y), (20, 180));
        // 箭头 / 画笔锁成水平或垂直：哪边位移大就跟哪边
        let ar = constrain_point(Tool::Arrow, start, POINT { x: 220, y: 160 }, sel);
        assert_eq!((ar.x, ar.y), (220, 100));
        let pen = constrain_point(Tool::Pen, start, POINT { x: 130, y: 260 }, sel);
        assert_eq!((pen.x, pen.y), (100, 260));
        // 正方形不会越出选区
        let edge = constrain_point(Tool::Rect, start, POINT { x: 380, y: 120 }, sel);
        assert_eq!((edge.x, edge.y), (300, 300));
    }
}
