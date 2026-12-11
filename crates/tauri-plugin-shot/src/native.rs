//! Windows 原生截图覆盖层。
//!
//! 一个专用 Win32 UI 线程负责所有窗口和绘制；Tauri 只负责入口、主窗口显隐、
//! 剪贴板和把「插入文档」事件交回宿主。冻结帧始终留在内存里。

use crate::capture::{CapturedMonitor, capture_all};
use crate::hit::{self, Hit};
use crate::{EVENT_COMMITTED, default_action, hide_window, main_window, naming, restore_main};
use image::{ImageFormat, RgbaImage};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::Cursor;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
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

#[derive(Clone, Copy, Default, PartialEq)]
struct Area {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Area {
    fn right(self) -> i32 {
        self.x + self.w
    }
    fn bottom(self) -> i32 {
        self.y + self.h
    }
    fn valid(self) -> bool {
        self.w >= 8 && self.h >= 8
    }
    fn contains(self, p: POINT) -> bool {
        p.x >= self.x && p.x <= self.right() && p.y >= self.y && p.y <= self.bottom()
    }
    fn to_rect(self) -> RECT {
        RECT {
            left: self.x,
            top: self.y,
            right: self.right(),
            bottom: self.bottom(),
        }
    }
}

fn norm_area(a: POINT, b: POINT) -> Area {
    Area {
        x: a.x.min(b.x),
        y: a.y.min(b.y),
        w: (a.x - b.x).abs(),
        h: (a.y - b.y).abs(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Select,
    Annotate,
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Rect,
    Ellipse,
    Arrow,
    Pen,
    Highlight,
    Mosaic,
    Text,
    Number,
    Note,
}

impl Tool {
    fn label(self) -> &'static str {
        match self {
            Tool::Rect => "矩形",
            Tool::Ellipse => "椭圆",
            Tool::Arrow => "箭头",
            Tool::Pen => "画笔",
            Tool::Highlight => "高亮",
            Tool::Mosaic => "马赛克",
            Tool::Text => "文字",
            Tool::Number => "编号",
            Tool::Note => "便签",
        }
    }
    fn digit(index: usize) -> Option<Self> {
        const ALL: [Tool; 9] = [
            Tool::Rect,
            Tool::Ellipse,
            Tool::Arrow,
            Tool::Pen,
            Tool::Highlight,
            Tool::Mosaic,
            Tool::Text,
            Tool::Number,
            Tool::Note,
        ];
        ALL.get(index).copied()
    }
}

#[derive(Clone)]
enum OpKind {
    Shape { end: POINT },
    Stroke { points: Vec<POINT> },
    Text { text: String },
    Note { text: String },
    Number { n: usize },
}

#[derive(Clone)]
struct Op {
    tool: Tool,
    start: POINT,
    kind: OpKind,
    color: COLORREF,
    width: i32,
}

struct Drag {
    kind: &'static str,
    start: POINT,
    origin: Area,
}

struct NativeEditor {
    hwnd: HWND,
    font: HFONT,
    point: POINT,
    kind: Tool,
}

struct Dib {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Dib {
    fn new(width: i32, height: i32, bgra: Option<&[u8]>) -> Result<Self, String> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err("创建截图内存画布失败".into());
            }
            let mut bmi: BITMAPINFO = zeroed();
            bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = width;
            bmi.bmiHeader.biHeight = -height; // 顶向下，直接对应鼠标坐标
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() || bits.is_null() {
                DeleteDC(dc);
                return Err("创建截图位图失败".into());
            }
            let old = SelectObject(dc, bmp);
            let len = width as usize * height as usize * 4;
            if let Some(src) = bgra {
                std::ptr::copy_nonoverlapping(src.as_ptr(), bits as *mut u8, len.min(src.len()));
            } else {
                std::ptr::write_bytes(bits, 0, len);
            }
            Ok(Self {
                dc,
                bmp,
                old,
                bits: bits as *mut u8,
                width,
                height,
            })
        }
    }

    fn bytes(&self) -> &[u8] {
        unsafe {
            std::slice::from_raw_parts(self.bits, self.width as usize * self.height as usize * 4)
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            if !self.dc.is_null() {
                SelectObject(self.dc, self.old);
            }
            if !self.bmp.is_null() {
                DeleteObject(self.bmp);
            }
            if !self.dc.is_null() {
                DeleteDC(self.dc);
            }
        }
    }
}

struct NativeMonitor {
    index: usize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    scale: f64,
    hwnd: HWND,
    bg: Dib,
    back: Dib,
}

impl NativeMonitor {
    fn new(frame: CapturedMonitor) -> Result<Self, String> {
        let mut bgra = frame.image.into_raw();
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        let bg = Dib::new(frame.width as i32, frame.height as i32, Some(&bgra))?;
        let back = Dib::new(frame.width as i32, frame.height as i32, None)?;
        Ok(Self {
            index: frame.index,
            x: frame.x,
            y: frame.y,
            width: frame.width as i32,
            height: frame.height as i32,
            scale: if frame.scale.is_finite() && frame.scale > 0.2 {
                frame.scale
            } else {
                1.0
            },
            hwnd: null_mut(),
            bg,
            back,
        })
    }
}

struct Session {
    app: AppHandle,
    hidden: bool,
    monitors: Vec<NativeMonitor>,
    stage: Stage,
    selection: Option<Area>,
    selection_monitor: usize,
    default_action: String,
    hover: Option<Hit>,
    hover_at_down: Option<Hit>,
    last_probe: Option<Instant>,
    drag: Option<Drag>,
    tool: Option<Tool>,
    /// 形状族 / 线条族上次选中的工具，用来决定下拉按钮上显示哪个图标
    shape_tool: Tool,
    line_tool: Tool,
    /// 展开中的下拉组下标
    menu: Option<usize>,
    color: COLORREF,
    line_width: i32,
    ops: Vec<Op>,
    redo: Vec<Op>,
    draft: Option<Op>,
    editor: Option<NativeEditor>,
    busy: bool,
    /// 鼠标当前悬停的工具条按钮（屏幕坐标）
    ui_hover: Option<Area>,
}

impl Session {
    fn new(
        app: AppHandle,
        hidden: bool,
        mode: &str,
        frames: Vec<CapturedMonitor>,
    ) -> Result<Self, String> {
        let full = mode == "full";
        let cursor = cursor_pos();
        let mut monitors = Vec::new();
        for frame in frames {
            let under_cursor = cursor.x >= frame.x
                && cursor.x < frame.x + frame.width as i32
                && cursor.y >= frame.y
                && cursor.y < frame.y + frame.height as i32;
            if full && !under_cursor {
                continue;
            }
            monitors.push(NativeMonitor::new(frame)?);
        }
        if monitors.is_empty() {
            return Err("没有可显示的截图画面".into());
        }
        let selection_monitor = monitors[0].index;
        let selection = if full {
            let m = &monitors[0];
            Some(Area {
                x: m.x,
                y: m.y,
                w: m.width,
                h: m.height,
            })
        } else {
            None
        };
        let mut session = Self {
            app,
            hidden,
            monitors,
            stage: if full { Stage::Annotate } else { Stage::Select },
            selection,
            selection_monitor,
            default_action: match default_action().as_str() {
                "save" => "save".into(),
                "insert" => "insert".into(),
                _ => "copy".into(),
            },
            hover: None,
            hover_at_down: None,
            last_probe: None,
            drag: None,
            tool: None,
            shape_tool: Tool::Rect,
            line_tool: Tool::Arrow,
            menu: None,
            color: COLORS[0],
            // 默认选最细那一档
            line_width: WIDTHS[0],
            ops: Vec::new(),
            redo: Vec::new(),
            draft: None,
            editor: None,
            busy: false,
            ui_hover: None,
        };
        for m in &mut session.monitors {
            m.hwnd = create_overlay(m)?;
        }
        Ok(session)
    }

    fn show(&self) {
        for m in &self.monitors {
            unsafe {
                ShowWindow(m.hwnd, SW_SHOW);
                InvalidateRect(m.hwnd, null(), 0);
            }
        }
        if let Some(m) = self.monitors.first() {
            unsafe {
                SetForegroundWindow(m.hwnd);
                SetFocus(m.hwnd);
                UpdateWindow(m.hwnd);
            }
        }
    }

    fn monitor(&self, index: usize) -> Option<&NativeMonitor> {
        self.monitors.iter().find(|m| m.index == index)
    }
    fn can_adjust(&self) -> bool {
        self.stage == Stage::Annotate
            && self.ops.is_empty()
            && self.draft.is_none()
            && self.editor.is_none()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            if let Some(editor) = self.editor.take() {
                DestroyWindow(editor.hwnd);
                DeleteObject(editor.font);
            }
            for m in &self.monitors {
                if !m.hwnd.is_null() {
                    DestroyWindow(m.hwnd);
                }
            }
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

fn cursor_pos() -> POINT {
    let mut p = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut p);
    }
    p
}

fn sc(v: i32, scale: f64) -> i32 {
    (v as f64 * scale).round().max(1.0) as i32
}

fn clamp(v: i32, lo: i32, hi: i32) -> i32 {
    v.max(lo).min(hi.max(lo))
}

fn monitor_at(session: &Session, hwnd: HWND) -> Option<usize> {
    session.monitors.iter().position(|m| m.hwnd == hwnd)
}

fn point_in_monitor(m: &NativeMonitor, p: POINT) -> POINT {
    POINT {
        x: clamp(p.x, m.x, m.x + m.width),
        y: clamp(p.y, m.y, m.y + m.height),
    }
}

fn hit_handle(sel: Area, p: POINT, scale: f64) -> Option<&'static str> {
    if !sel.valid() {
        return None;
    }
    let h = sc(8, scale);
    let cx = sel.x + sel.w / 2;
    let cy = sel.y + sel.h / 2;
    let handles = [
        ("nw", sel.x, sel.y),
        ("n", cx, sel.y),
        ("ne", sel.right(), sel.y),
        ("e", sel.right(), cy),
        ("se", sel.right(), sel.bottom()),
        ("s", cx, sel.bottom()),
        ("sw", sel.x, sel.bottom()),
        ("w", sel.x, cy),
    ];
    for (name, x, y) in handles {
        if (p.x - x).abs() <= h && (p.y - y).abs() <= h {
            return Some(name);
        }
    }
    None
}

/// 拖拽 / 控制点对应的指针：四角给斜向缩放，四边给单向缩放，整体移动给四向箭头。
fn handle_cursor(name: &str) -> windows_sys::core::PCWSTR {
    match name {
        "nw" | "se" => IDC_SIZENWSE,
        "ne" | "sw" => IDC_SIZENESW,
        "n" | "s" => IDC_SIZENS,
        "e" | "w" => IDC_SIZEWE,
        "move" => IDC_SIZEALL,
        _ => IDC_CROSS,
    }
}

/// 按照光标下压着的东西给指针形状：浮条给箭头，控制点给对应的缩放指针，
/// 选区内部 / 框线上给“可拖动”的四向指针，其余按当前工具给十字或 I 形。
fn cursor_for(session: &Session, mi: usize, raw: POINT) -> windows_sys::core::PCWSTR {
    // 按下之后指针跟着这次拖拽走，不要在手移出控制点时来回跳
    if let Some(drag) = session.drag.as_ref() {
        return handle_cursor(drag.kind);
    }
    if let Some(layout) = toolbar_layout(session, mi) {
        if layout.bar.contains(raw)
            || layout.menu_panel.is_some_and(|a| a.contains(raw))
            || layout.props.is_some_and(|a| a.contains(raw))
            || layout
                .buttons
                .iter()
                .chain(layout.menu_items.iter())
                .any(|b| b.rect.contains(raw))
        {
            return IDC_ARROW;
        }
    }
    let Some(m) = session.monitor(mi) else {
        return IDC_CROSS;
    };
    if let Some(sel) = session.selection.filter(|v| v.valid()) {
        if let Some(name) = hit_handle(sel, raw, m.scale) {
            return handle_cursor(name);
        }
        // 选框内部和框线一带都能整体拖动：选择阶段、或者工具被取消选择且还没有标注时可挪
        let movable =
            session.stage == Stage::Select || (session.tool.is_none() && session.can_adjust());
        if movable && inflated(sel, sc(4, m.scale)).contains(raw) {
            return IDC_SIZEALL;
        }
    }
    // 没有工具时画不出东西，就别拿十字去暗示能画
    if session.tool.is_none() && session.stage == Stage::Annotate {
        IDC_ARROW
    } else if matches!(session.tool, Some(Tool::Text | Tool::Note))
        && session.stage == Stage::Annotate
    {
        IDC_IBEAM
    } else {
        IDC_CROSS
    }
}

fn on_mouse_down(hwnd: HWND) {
    commit_editor(false);
    let p = cursor_pos();
    let action = SESSION.with(|s| {
        let session = s.borrow();
        let session = session.as_ref()?;
        let mi = monitor_at(session, hwnd)?;
        let layout = toolbar_layout(session, mi)?;
        layout
            .menu_items
            .into_iter()
            .chain(layout.buttons)
            .find(|b| b.rect.contains(p))
            .map(|b| b.action)
    });
    if let Some(action) = action {
        perform_action(action);
        return;
    }

    // 下拉面板开着时，点到面板外面先把它收起来，这一下不算别的操作
    let closed = SESSION.with(|s| {
        let mut b = s.borrow_mut();
        let Some(session) = b.as_mut() else {
            return false;
        };
        if session.menu.take().is_some() {
            invalidate_all();
            true
        } else {
            false
        }
    });
    if closed {
        return;
    }

    SESSION.with(|s| {
        let mut borrow = s.borrow_mut();
        let Some(session) = borrow.as_mut() else {
            return;
        };
        let Some(mi) = monitor_at(session, hwnd) else {
            return;
        };
        let Some(m) = session.monitor(mi) else { return };
        let p = point_in_monitor(m, p);
        let scale = m.scale;
        unsafe {
            SetFocus(hwnd);
            SetCapture(hwnd);
        }

        if session.stage == Stage::Annotate && session.editor.is_none() {
            if let Some(sel) = session.selection {
                if sel.contains(p) {
                    let local = POINT {
                        x: clamp(p.x - sel.x, 0, sel.w),
                        y: clamp(p.y - sel.y, 0, sel.h),
                    };
                    match session.tool {
                        Some(Tool::Text) | Some(Tool::Note) => {
                            let kind = session.tool.unwrap();
                            drop(borrow);
                            open_editor(hwnd, mi, local, kind);
                            return;
                        }
                        Some(Tool::Number) => {
                            let n = session
                                .ops
                                .iter()
                                .filter_map(|op| match op.kind {
                                    OpKind::Number { n } => Some(n),
                                    _ => None,
                                })
                                .max()
                                .unwrap_or(0)
                                + 1;
                            session.ops.push(Op {
                                tool: Tool::Number,
                                start: local,
                                kind: OpKind::Number { n },
                                color: session.color,
                                width: session.line_width,
                            });
                            session.redo.clear();
                            return;
                        }
                        Some(tool) => {
                            let kind = if matches!(tool, Tool::Pen | Tool::Highlight) {
                                OpKind::Stroke {
                                    points: vec![local],
                                }
                            } else {
                                OpKind::Shape { end: local }
                            };
                            session.draft = Some(Op {
                                tool,
                                start: local,
                                kind,
                                color: session.color,
                                width: session.line_width,
                            });
                            return;
                        }
                        None if session.can_adjust() => {
                            session.drag = Some(Drag {
                                kind: "move",
                                start: p,
                                origin: sel,
                            });
                            return;
                        }
                        None => {}
                    }
                }
            }
        }

        if session.stage != Stage::Select && !session.can_adjust() {
            return;
        }
        if let Some(sel) = session.selection {
            if let Some(handle) = hit_handle(sel, p, scale) {
                session.drag = Some(Drag {
                    kind: handle,
                    start: p,
                    origin: sel,
                });
                return;
            }
            if session.stage == Stage::Select && sel.contains(p) {
                session.drag = Some(Drag {
                    kind: "move",
                    start: p,
                    origin: sel,
                });
                return;
            }
        }
        session.stage = Stage::Select;
        session.ops.clear();
        session.redo.clear();
        session.draft = None;
        session.selection = Some(Area {
            x: p.x,
            y: p.y,
            w: 0,
            h: 0,
        });
        session.selection_monitor = mi;
        session.hover_at_down = session.hover.clone();
        session.hover = None;
        session.drag = Some(Drag {
            kind: "new",
            start: p,
            origin: Area::default(),
        });
    });
    invalidate_all();
}

fn shift_held() -> bool {
    unsafe { GetKeyState(VK_SHIFT as i32) < 0 }
}

/// 按住 Shift 时的约束：矩形 / 椭圆锁成正方形 / 正圆，箭头、画笔、高亮锁成水平或垂直。
/// 结果始终夹在选区里，正方形边长按较短的一边收。
fn constrain_point(tool: Tool, start: POINT, p: POINT, sel: Area) -> POINT {
    let dx = p.x - start.x;
    let dy = p.y - start.y;
    match tool {
        Tool::Rect | Tool::Ellipse => {
            let sx = if dx < 0 { -1 } else { 1 };
            let sy = if dy < 0 { -1 } else { 1 };
            let room_x = if sx > 0 { sel.w - start.x } else { start.x };
            let room_y = if sy > 0 { sel.h - start.y } else { start.y };
            let side = dx.abs().max(dy.abs()).min(room_x.max(0)).min(room_y.max(0));
            POINT {
                x: start.x + sx * side,
                y: start.y + sy * side,
            }
        }
        _ => {
            if dx.abs() >= dy.abs() {
                POINT { x: p.x, y: start.y }
            } else {
                POINT { x: start.x, y: p.y }
            }
        }
    }
}

fn on_mouse_move(hwnd: HWND) {
    let raw = cursor_pos();
    SESSION.with(|s| {
        let mut borrow = s.borrow_mut();
        let Some(session) = borrow.as_mut() else {
            return;
        };
        let Some(mi) = monitor_at(session, hwnd) else {
            return;
        };
        let hover = toolbar_layout(session, mi).and_then(|layout| {
            layout
                .menu_items
                .into_iter()
                .chain(layout.buttons)
                .find(|b| b.rect.contains(raw))
                .map(|b| b.rect)
        });
        session.ui_hover = hover;
        let Some(m) = session.monitor(mi) else { return };
        let p = point_in_monitor(m, raw);
        if let Some(drag) = session.drag.as_ref() {
            let o = drag.origin;
            let next = match drag.kind {
                "new" => norm_area(drag.start, p),
                "move" => Area {
                    x: clamp(o.x + p.x - drag.start.x, m.x, m.x + m.width - o.w),
                    y: clamp(o.y + p.y - drag.start.y, m.y, m.y + m.height - o.h),
                    w: o.w,
                    h: o.h,
                },
                handle => {
                    let mut left = o.x;
                    let mut top = o.y;
                    let mut right = o.right();
                    let mut bottom = o.bottom();
                    if handle.contains('w') {
                        left = p.x;
                    }
                    if handle.contains('e') {
                        right = p.x;
                    }
                    if handle.contains('n') {
                        top = p.y;
                    }
                    if handle.contains('s') {
                        bottom = p.y;
                    }
                    Area {
                        x: left.min(right),
                        y: top.min(bottom),
                        w: (right - left).abs(),
                        h: (bottom - top).abs(),
                    }
                }
            };
            session.selection = Some(next);
            return;
        }
        if let Some(op) = session.draft.as_mut() {
            if let Some(sel) = session.selection {
                let local = POINT {
                    x: clamp(p.x - sel.x, 0, sel.w),
                    y: clamp(p.y - sel.y, 0, sel.h),
                };
                let shift = shift_held();
                let tool = op.tool;
                let start = op.start;
                let point = if shift {
                    constrain_point(tool, start, local, sel)
                } else {
                    local
                };
                match &mut op.kind {
                    OpKind::Shape { end } => *end = point,
                    OpKind::Stroke { points } => {
                        if shift {
                            // 按住 Shift 时笔迹拉直：只留起点和一个受约束的终点
                            points.truncate(1);
                            if points.is_empty() {
                                points.push(start);
                            }
                            let dup = points
                                .last()
                                .map(|v| v.x == point.x && v.y == point.y)
                                .unwrap_or(false);
                            if !dup {
                                points.push(point);
                            }
                        } else {
                            let last = points.last().copied().unwrap_or(local);
                            if (local.x - last.x).abs() + (local.y - last.y).abs() >= 2 {
                                points.push(local);
                            }
                        }
                    }
                    _ => {}
                }
            }
            return;
        }
        if session.stage == Stage::Select {
            let due = session
                .last_probe
                .map(|t| t.elapsed() >= Duration::from_millis(45))
                .unwrap_or(true);
            if due {
                session.last_probe = Some(Instant::now());
                session.hover = hit::window_at(p.x, p.y);
            }
        }
    });
    invalidate_all();
}

fn on_mouse_up() {
    unsafe {
        ReleaseCapture();
    }
    SESSION.with(|s| {
        let mut borrow = s.borrow_mut();
        let Some(session) = borrow.as_mut() else {
            return;
        };
        if let Some(drag) = session.drag.take() {
            if drag.kind == "new" {
                let tiny = session.selection.map(|v| !v.valid()).unwrap_or(true);
                if tiny {
                    session.selection = session.hover_at_down.take().map(|h| Area {
                        x: h.x,
                        y: h.y,
                        w: h.w as i32,
                        h: h.h as i32,
                    });
                    if let Some(sel) = session.selection {
                        if let Some(m) = session.monitor(session.selection_monitor) {
                            let left = sel.x.max(m.x);
                            let top = sel.y.max(m.y);
                            let right = sel.right().min(m.x + m.width);
                            let bottom = sel.bottom().min(m.y + m.height);
                            session.selection = Some(Area {
                                x: left,
                                y: top,
                                w: (right - left).max(0),
                                h: (bottom - top).max(0),
                            });
                        }
                    }
                }
            }
        }
        if let Some(op) = session.draft.take() {
            let keep = match &op.kind {
                OpKind::Shape { end } => {
                    (end.x - op.start.x).abs() + (end.y - op.start.y).abs() >= 6
                }
                OpKind::Stroke { points } => points.len() > 1,
                _ => false,
            };
            if keep {
                session.ops.push(op);
                session.redo.clear();
            }
        }
        session.hover_at_down = None;
    });
    invalidate_all();
}

fn on_double_click() {
    let p = cursor_pos();
    let deliver = SESSION.with(|s| {
        let session = s.borrow();
        let Some(session) = session.as_ref() else {
            return false;
        };
        session
            .selection
            .map(|v| v.valid() && v.contains(p))
            .unwrap_or(false)
            && session.tool != Some(Tool::Number)
            && !session.busy
    });
    if deliver {
        deliver_default();
    }
}

fn on_key(hwnd: HWND, key: u32) {
    let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) < 0 };
    let shift = unsafe { GetKeyState(VK_SHIFT as i32) < 0 };
    match key as i32 {
        x if x == VK_ESCAPE as i32 => {
            // 下拉面板开着时 Esc 先收面板
            if SESSION.with(|s| {
                let mut b = s.borrow_mut();
                b.as_mut().and_then(|session| session.menu.take()).is_some()
            }) {
                invalidate_all();
            } else if SESSION.with(|s| {
                s.borrow()
                    .as_ref()
                    .and_then(|v| v.editor.as_ref())
                    .is_some()
            }) {
                commit_editor(true);
            } else {
                finish_session(true);
            }
        }
        x if x == VK_RETURN as i32 => {
            let annotate = SESSION.with(|s| {
                let mut b = s.borrow_mut();
                let Some(session) = b.as_mut() else {
                    return false;
                };
                if session.stage == Stage::Select
                    && session.selection.map(|v| v.valid()).unwrap_or(false)
                {
                    begin_annotate(session);
                    true
                } else {
                    false
                }
            });
            if annotate {
                invalidate_all();
            } else {
                deliver_default();
            }
        }
        k if ctrl && k == 'Z' as i32 => {
            if shift {
                redo()
            } else {
                undo()
            }
        }
        k if ctrl && k == 'Y' as i32 => redo(),
        k if ctrl && k == 'C' as i32 => deliver("copy"),
        k if ctrl && k == 'S' as i32 => deliver("save"),
        k if !ctrl && k >= '1' as i32 && k <= '9' as i32 => {
            set_tool(Tool::digit((k - '1' as i32) as usize));
        }
        _ => {
            let _ = hwnd;
        }
    }
}

fn begin_annotate(session: &mut Session) {
    session.stage = Stage::Annotate;
    session.hover = None;
    session.ops.clear();
    session.redo.clear();
    session.draft = None;
}

fn set_tool(tool: Option<Tool>) {
    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut() {
            if session.selection.map(|v| v.valid()).unwrap_or(false) {
                if session.stage == Stage::Select {
                    begin_annotate(session);
                }
                session.tool = tool;
                // 记下这一族最后用的工具，下拉按钮上就显示它
                match tool {
                    Some(t @ (Tool::Rect | Tool::Ellipse)) => session.shape_tool = t,
                    Some(t @ (Tool::Arrow | Tool::Pen | Tool::Highlight)) => session.line_tool = t,
                    _ => {}
                }
                session.menu = None;
            }
        }
    });
    invalidate_all();
}

fn undo() {
    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut() {
            if let Some(op) = session.ops.pop() {
                session.redo.push(op);
            }
        }
    });
    invalidate_all();
}

fn redo() {
    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut() {
            if let Some(op) = session.redo.pop() {
                session.ops.push(op);
            }
        }
    });
    invalidate_all();
}

#[derive(Clone)]
enum UiAction {
    Tool(Tool),
    Undo,
    Redo,
    Color(usize),
    Width(i32),
    /// 展开 / 收起某个下拉按钮组
    Toggle(usize),
    /// 从下拉组里挑一个工具
    Pick(Tool),
    Save,
    /// 把选中的画面贴成置顶小窗，留在桌面上继续看/对照
    Pin,
    Done,
    Cancel,
}

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Rect,
    Ellipse,
    Arrow,
    Pen,
    Highlight,
    Mosaic,
    Text,
    Number,
    Note,
    Undo,
    Redo,
    /// 下拉按钮组右边的小三角
    Caret,
    Save,
    /// 截图后贴在屏幕上的「置顶」
    Pin,
    Close,
    Check,
}

struct UiButton {
    rect: Area,
    action: UiAction,
    icon: Option<Icon>,
    /// 粗细按钮里那个示意圆点的直径
    dot: i32,
    selected: bool,
    enabled: bool,
    /// 0 普通按钮；1 下拉按钮组的左半；2 右侧小三角那一半（相邻两半拼成一颗药丸）
    split: u8,
}

/// 下拉按钮组的两半：底色由整颗药丸一次画好，两半只负责图标。
struct SplitPill {
    main: Area,
    caret: Area,
    selected: bool,
}

/// 工具条布局：白色浮条上放工具与动作，被选中工具的属性另起一条挂在下面。
struct ToolbarLayout {
    bar: Area,
    props: Option<Area>,
    seps: Vec<Area>,
    /// 展开中的下拉面板底板
    menu_panel: Option<Area>,
    /// 下拉面板里的选项，命中判定要排在浮条按钮前面
    menu_items: Vec<UiButton>,
    splits: Vec<SplitPill>,
    buttons: Vec<UiButton>,
}

const TB_PAD: i32 = 7;
const TB_BTN: i32 = 36;
const TB_GAP: i32 = 3;
const TB_SEP: i32 = 12;
const TB_RADIUS: i32 = 13;
const TB_ICON: i32 = 24;
const TB_PROPS_H: i32 = 46;
/// 属性条内部的格子与左右留白，浮条和属性条共用一套尺度
const TB_CELL: i32 = 30;
const TB_DOT: i32 = 28;
const TB_PROPS_PAD: i32 = 10;
/// 下拉按钮组右侧那条带小三角的窄按钮，以及展开面板的尺寸
const TB_CARET: i32 = 22;
const TB_MENU_W: i32 = 128;
const TB_MENU_ITEM: i32 = 34;
const TB_MENU_PAD: i32 = 6;

/// 下拉按钮组：左边的主按钮显示族里当前这个工具，右边小三角展开同族备选。
struct ToolFamily {
    tools: &'static [Tool],
}

const TOOL_FAMILIES: [ToolFamily; 2] = [
    ToolFamily {
        tools: &[Tool::Rect, Tool::Ellipse],
    },
    ToolFamily {
        tools: &[Tool::Arrow, Tool::Pen, Tool::Highlight],
    },
];

/// 某族现在该显示哪个工具：正用着族里的工具就是它，否则回落到上次用的那个。
fn family_current(session: &Session, index: usize) -> Tool {
    let fallback = match index {
        0 => session.shape_tool,
        _ => session.line_tool,
    };
    match session.tool {
        Some(tool) if TOOL_FAMILIES[index].tools.contains(&tool) => tool,
        _ => fallback,
    }
}

fn tool_icon(tool: Tool) -> Icon {
    match tool {
        Tool::Rect => Icon::Rect,
        Tool::Ellipse => Icon::Ellipse,
        Tool::Arrow => Icon::Arrow,
        Tool::Pen => Icon::Pen,
        Tool::Highlight => Icon::Highlight,
        Tool::Mosaic => Icon::Mosaic,
        Tool::Text => Icon::Text,
        Tool::Number => Icon::Number,
        Tool::Note => Icon::Note,
    }
}

fn toolbar_layout(session: &Session, monitor_index: usize) -> Option<ToolbarLayout> {
    let sel = session.selection.filter(|v| v.valid())?;
    if session.selection_monitor != monitor_index {
        return None;
    }
    let m = session.monitor(monitor_index)?;
    let scale = m.scale;

    let show_width = matches!(
        session.tool,
        Some(Tool::Rect | Tool::Ellipse | Tool::Arrow | Tool::Pen | Tool::Highlight)
    );
    let show_color = matches!(session.tool, Some(t) if t != Tool::Mosaic);
    let has_props = show_width || show_color;

    let pad = sc(TB_PAD, scale);
    let btn = sc(TB_BTN, scale);
    let gap = sc(TB_GAP, scale);
    let sep = sc(TB_SEP, scale);
    let bar_h = pad * 2 + btn;
    // 形状 / 线条各是一个「主按钮 + 小三角」的下拉按钮组，再加上其他 4 个工具、
    // 撤销/重做、另存/置顶/取消/完成，组间四条竖线
    let caret_w = sc(TB_CARET, scale);
    let bar_w = pad * 2
        + (btn + caret_w) * 2
        + (btn * 4 + gap * 3)
        + (btn * 2 + gap)
        + (btn * 4 + gap * 3)
        + (gap + sep + gap) * 4;
    let props_w = sc(TB_PROPS_PAD, scale) * 2
        + sc(TB_DOT, scale) * 7
        + gap * 6
        + if show_width {
            sc(TB_CELL, scale) * 4 + gap * 3 + if show_color { sep } else { 0 }
        } else {
            0
        };
    let props_h = sc(TB_PROPS_H, scale);

    let margin = sc(8, scale);
    // 右边缘和选区对齐，左边自然往左伸
    let mut x = sel.right() - bar_w;
    x = clamp(
        x,
        m.x + margin,
        (m.x + m.width - bar_w - margin).max(m.x + margin),
    );
    // 属性条和浮条左边对齐，两条一起从选区右边往左排
    let props_x = x;

    // 优先挂在选区下方；下面放不下就翻到上方，属性条再往外让一层。
    let gap_sel = sc(10, scale);
    let stack = sc(8, scale);
    let below = sel.bottom() + gap_sel;
    let need = bar_h + if has_props { stack + props_h } else { 0 };
    let (bar_y, props_y) = if below + need <= m.y + m.height - sc(6, scale) {
        (below, Some(below + bar_h + stack))
    } else {
        let bar_y = (sel.y - gap_sel - bar_h).max(m.y + sc(6, scale));
        (
            bar_y,
            Some(bar_y - stack - props_h).filter(|v| *v >= m.y + sc(4, scale)),
        )
    };

    let mut out = Vec::new();
    let mut seps = Vec::new();
    let by = bar_y + pad;
    let sep_h = sc(20, scale);
    let sep_y = bar_y + (bar_h - sep_h) / 2;
    let mut bx = x + pad;

    // 竖线两侧各让一个 gap：返回下一组的起点
    let divider = |seps: &mut Vec<Area>, group_end: i32| -> i32 {
        seps.push(Area {
            x: group_end + gap + sep / 2,
            y: sep_y,
            w: sc(1, scale).max(1),
            h: sep_h,
        });
        group_end + gap + sep + gap
    };

    // 形状 / 线条各做成一个「下拉按钮组」：左边大按钮是当前工具，点一下直接用；
    // 右边窄条带小三角，点开才在同族里换工具。
    let caret_w = sc(TB_CARET, scale);
    let mut anchors = [Area::default(); 2];
    let mut splits = Vec::new();
    for index in 0..TOOL_FAMILIES.len() {
        let current = family_current(session, index);
        let main = Area {
            x: bx,
            y: by,
            w: btn,
            h: btn,
        };
        anchors[index] = main;
        let caret = Area {
            x: bx + btn,
            y: by,
            w: caret_w,
            h: btn,
        };
        splits.push(SplitPill {
            main,
            caret,
            selected: session.tool == Some(current) || session.menu == Some(index),
        });
        out.push(UiButton {
            rect: main,
            action: UiAction::Tool(current),
            icon: Some(tool_icon(current)),
            dot: 0,
            selected: session.tool == Some(current),
            enabled: true,
            split: 1,
        });
        out.push(UiButton {
            rect: caret,
            action: UiAction::Toggle(index),
            icon: Some(Icon::Caret),
            dot: 0,
            selected: session.menu == Some(index),
            enabled: true,
            split: 2,
        });
        bx += btn + caret_w;
        if index + 1 < TOOL_FAMILIES.len() {
            bx = divider(&mut seps, bx);
        }
    }
    bx = divider(&mut seps, bx);

    for tool in [Tool::Mosaic, Tool::Text, Tool::Number, Tool::Note] {
        out.push(UiButton {
            rect: Area {
                x: bx,
                y: by,
                w: btn,
                h: btn,
            },
            action: UiAction::Tool(tool),
            icon: Some(tool_icon(tool)),
            dot: 0,
            selected: session.tool == Some(tool),
            enabled: true,
            split: 0,
        });
        bx += btn + gap;
    }

    bx = divider(&mut seps, bx - gap);

    for (action, icon, enabled) in [
        (UiAction::Undo, Icon::Undo, !session.ops.is_empty()),
        (UiAction::Redo, Icon::Redo, !session.redo.is_empty()),
    ] {
        out.push(UiButton {
            rect: Area {
                x: bx,
                y: by,
                w: btn,
                h: btn,
            },
            action,
            icon: Some(icon),
            dot: 0,
            selected: false,
            enabled,
            split: 0,
        });
        bx += btn + gap;
    }
    bx = divider(&mut seps, bx - gap);

    for (action, icon) in [
        (UiAction::Save, Icon::Save),
        (UiAction::Pin, Icon::Pin),
        (UiAction::Cancel, Icon::Close),
        (UiAction::Done, Icon::Check),
    ] {
        out.push(UiButton {
            rect: Area {
                x: bx,
                y: by,
                w: btn,
                h: btn,
            },
            action,
            icon: Some(icon),
            dot: 0,
            selected: false,
            enabled: true,
            split: 0,
        });
        bx += btn + gap;
    }

    // 下拉面板：贴着展开的那一组往下挂，下面放不下就翻到浮条上面
    let mut menu_panel: Option<Area> = None;
    let mut menu_items: Vec<UiButton> = Vec::new();
    if let Some(index) = session.menu {
        let family = TOOL_FAMILIES.get(index)?;
        let panel_pad = sc(TB_MENU_PAD, scale);
        let item_h = sc(TB_MENU_ITEM, scale);
        let panel_w = sc(TB_MENU_W, scale);
        let panel_h = panel_pad * 2 + item_h * family.tools.len() as i32;
        let anchor = anchors[index];
        let panel_x = clamp(
            anchor.x,
            m.x + margin,
            (m.x + m.width - panel_w - margin).max(m.x + margin),
        );
        let below = bar_y + bar_h + sc(6, scale);
        let panel_y = if below + panel_h <= m.y + m.height - margin {
            below
        } else {
            (bar_y - sc(6, scale) - panel_h).max(m.y + margin)
        };
        menu_panel = Some(Area {
            x: panel_x,
            y: panel_y,
            w: panel_w,
            h: panel_h,
        });
        for (i, tool) in family.tools.iter().enumerate() {
            menu_items.push(UiButton {
                rect: Area {
                    x: panel_x + panel_pad,
                    y: panel_y + panel_pad + item_h * i as i32,
                    w: panel_w - panel_pad * 2,
                    h: item_h,
                },
                action: UiAction::Pick(*tool),
                icon: Some(tool_icon(*tool)),
                dot: 0,
                selected: session.tool == Some(*tool),
                enabled: true,
                split: 0,
            });
        }
    }

    if let Some(py) = props_y.filter(|_| has_props) {
        let inner = sc(TB_CELL, scale);
        let iy = py + (props_h - inner) / 2;
        let mut px = props_x + sc(TB_PROPS_PAD, scale);
        if show_width {
            for width in WIDTHS {
                out.push(UiButton {
                    rect: Area {
                        x: px,
                        y: iy,
                        w: inner,
                        h: inner,
                    },
                    action: UiAction::Width(width),
                    icon: None,
                    dot: sc(
                        match width {
                            2 => 6,
                            3 => 8,
                            5 => 11,
                            _ => 15,
                        },
                        scale,
                    ),
                    selected: session.line_width == width,
                    enabled: true,
                    split: 0,
                });
                px += inner + gap;
            }
            px -= gap;
            if show_color {
                seps.push(Area {
                    x: px + sep / 2,
                    y: py + (props_h - sep_h) / 2,
                    w: sc(1, scale).max(1),
                    h: sep_h,
                });
                px += sep;
            }
        }
        if show_color {
            let cell = sc(TB_DOT, scale);
            for (i, color) in COLORS.iter().enumerate() {
                out.push(UiButton {
                    rect: Area {
                        x: px,
                        y: iy,
                        w: cell,
                        h: inner,
                    },
                    action: UiAction::Color(i),
                    icon: None,
                    dot: 0,
                    selected: session.color == *color,
                    enabled: true,
                    split: 0,
                });
                px += cell + if i + 1 == COLORS.len() { 0 } else { gap };
            }
        }
    }

    Some(ToolbarLayout {
        bar: Area {
            x,
            y: bar_y,
            w: bar_w,
            h: bar_h,
        },
        props: props_y.filter(|_| has_props).map(|py| Area {
            x: props_x,
            y: py,
            w: props_w,
            h: props_h,
        }),
        seps,
        menu_panel,
        menu_items,
        splits,
        buttons: out,
    })
}

/// 点工具按钮：正用着的再点一下就取消选择（回到"没有工具"，此时拖选区内部是移动选区），
/// 没在用的直接切过去。
fn toggle_tool(tool: Tool) {
    let active = SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map(|session| session.tool == Some(tool))
            .unwrap_or(false)
    });
    set_tool(if active { None } else { Some(tool) });
}

fn perform_action(action: UiAction) {
    match action {
        UiAction::Tool(tool) => toggle_tool(tool),
        UiAction::Pick(tool) => toggle_tool(tool),
        UiAction::Toggle(index) => {
            SESSION.with(|s| {
                if let Some(session) = s.borrow_mut().as_mut() {
                    session.menu = if session.menu == Some(index) {
                        None
                    } else {
                        Some(index)
                    };
                    session.ui_hover = None;
                }
            });
            invalidate_all();
        }
        UiAction::Undo => undo(),
        UiAction::Redo => redo(),
        UiAction::Color(i) => {
            SESSION.with(|s| {
                if let Some(session) = s.borrow_mut().as_mut() {
                    session.color = COLORS[i];
                }
            });
            invalidate_all();
        }
        UiAction::Width(width) => {
            SESSION.with(|s| {
                if let Some(session) = s.borrow_mut().as_mut() {
                    session.line_width = width;
                }
            });
            invalidate_all();
        }
        UiAction::Save => deliver("save"),
        UiAction::Pin => pin_selection(),
        UiAction::Done => deliver_default(),
        UiAction::Cancel => finish_session(true),
    }
}

fn deliver_default() {
    let action = SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map(|session| session.default_action.clone())
    });
    if let Some(action) = action {
        deliver(&action);
    }
}

fn compose() -> Result<RgbaImage, String> {
    SESSION.with(|s| {
        let b = s.borrow();
        let session = b.as_ref().ok_or("截图会话已经结束")?;
        let sel = session
            .selection
            .filter(|v| v.valid())
            .ok_or("请先框选截图区域")?;
        let m = session
            .monitor(session.selection_monitor)
            .ok_or("截图画面不存在")?;
        let out = Dib::new(sel.w, sel.h, None)?;
        unsafe {
            BitBlt(
                out.dc,
                0,
                0,
                sel.w,
                sel.h,
                m.bg.dc,
                sel.x - m.x,
                sel.y - m.y,
                SRCCOPY,
            );
        }
        for op in &session.ops {
            draw_op(out.dc, &m.bg, op, 0, 0, m.scale);
        }
        let mut rgba = Vec::with_capacity((sel.w * sel.h * 4) as usize);
        for px in out.bytes().chunks_exact(4) {
            rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
        RgbaImage::from_raw(sel.w as u32, sel.h as u32, rgba).ok_or("合成截图失败".into())
    })
}

fn set_overlay_visibility(visible: bool) {
    SESSION.with(|s| {
        if let Some(session) = s.borrow().as_ref() {
            for m in &session.monitors {
                unsafe {
                    ShowWindow(m.hwnd, if visible { SW_SHOW } else { SW_HIDE });
                }
            }
        }
    });
}

fn deliver(action: &str) {
    let owner = SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .and_then(|session| session.monitor(session.selection_monitor).map(|m| m.hwnd))
    });
    let image = match compose() {
        Ok(v) => v,
        Err(e) => {
            show_error(owner.unwrap_or(null_mut()), &e);
            return;
        }
    };
    let name = suggested_name();
    let save_path = if action == "save" {
        // 顶层全屏覆盖窗会挡住非 Topmost 的系统对话框；选择路径时先隐藏它们。
        set_overlay_visibility(false);
        let picked = save_dialog(null_mut(), &name);
        if picked.is_none() {
            set_overlay_visibility(true);
            return;
        }
        picked
    } else {
        None
    };
    let app = SESSION.with(|s| s.borrow().as_ref().map(|session| session.app.clone()));
    let Some(app) = app else { return };
    finish_session(true);

    let result = match action {
        "copy" => copy_image_to_clipboard(&image),
        "save" => {
            let path = save_path.unwrap();
            image
                .save_with_format(&path, ImageFormat::Png)
                .map_err(|e| format!("保存截图失败：{e}"))
        }
        "insert" => match encode_png(image) {
            Ok(bytes) => naming::stage_for_insert(&bytes, Some(name.trim_end_matches(".png")))
                .map_err(|e| format!("暂存截图失败：{e}"))
                .map(|path| {
                    let _ = app.emit_to(
                        main_window(),
                        EVENT_COMMITTED,
                        serde_json::json!({ "path": path, "name": name.trim_end_matches(".png") }),
                    );
                }),
            Err(e) => Err(e),
        },
        _ => Err("不认识的截图去向".into()),
    };
    if let Err(e) = result {
        show_error(null_mut(), &e);
    }
}

/// 直接写 CF_DIB。相比把 RGBA 交给插件再转一次格式，这里少一层转换，
/// 也不依赖宿主是否注册了剪贴板插件；Windows 上的画图、Office、浏览器都认这个格式。
fn copy_image_to_clipboard(image: &RgbaImage) -> Result<(), String> {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return Err("截图是空的".into());
    }
    let stride = ((width * 3 + 3) / 4) * 4;
    let pixel_bytes = (stride * height) as usize;
    let header_bytes = size_of::<BITMAPINFOHEADER>();
    let total = header_bytes + pixel_bytes;

    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, total);
        if handle.is_null() {
            return Err("为剪贴板分配内存失败".into());
        }
        let mem = GlobalLock(handle) as *mut u8;
        if mem.is_null() {
            GlobalFree(handle);
            return Err("锁定剪贴板内存失败".into());
        }
        std::ptr::write_bytes(mem, 0, total);

        let header = mem as *mut BITMAPINFOHEADER;
        (*header).biSize = header_bytes as u32;
        (*header).biWidth = width as i32;
        (*header).biHeight = height as i32; // CF_DIB 是底向上
        (*header).biPlanes = 1;
        (*header).biBitCount = 24;
        (*header).biCompression = BI_RGB;
        (*header).biSizeImage = pixel_bytes as u32;

        let pixels = mem.add(header_bytes);
        let raw = image.as_raw();
        for y in 0..height as usize {
            let src_row = (height as usize - 1 - y) * width as usize * 4;
            let dst_row = pixels.add(y * stride as usize);
            for x in 0..width as usize {
                let src = &raw[src_row + x * 4..src_row + x * 4 + 4];
                // DIB 是 BGR，不是 RGBA
                *dst_row.add(x * 3) = src[2];
                *dst_row.add(x * 3 + 1) = src[1];
                *dst_row.add(x * 3 + 2) = src[0];
            }
        }
        GlobalUnlock(handle);

        let mut opened = false;
        for _ in 0..10 {
            if OpenClipboard(null_mut()) != 0 {
                opened = true;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        if !opened {
            GlobalFree(handle);
            return Err("剪贴板正被其他程序占用，稍后再试".into());
        }
        EmptyClipboard();
        if SetClipboardData(CF_DIB as u32, handle).is_null() {
            CloseClipboard();
            GlobalFree(handle);
            return Err("写入剪贴板失败".into());
        }
        // 交给系统后所有权归剪贴板，不能再 GlobalFree。
        CloseClipboard();
    }
    Ok(())
}

fn encode_png(image: RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| format!("截图编码失败：{e}"))?;
    Ok(out.into_inner())
}

fn suggested_name() -> String {
    unsafe {
        let mut st = zeroed();
        GetLocalTime(&mut st);
        format!(
            "截图 {:04}-{:02}-{:02} {:02}-{:02}-{:02}.png",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
        )
    }
}

fn save_dialog(owner: HWND, suggested: &str) -> Option<String> {
    unsafe {
        let mut file = [0u16; 32768];
        let initial = wide(suggested);
        file[..initial.len()].copy_from_slice(&initial);
        let title = wide("保存截图");
        let filter = wide("PNG 图片\0*.png\0所有文件\0*.*\0\0");
        let ext = wide("png");
        let mut ofn: OPENFILENAMEW = zeroed();
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = file.as_mut_ptr();
        ofn.nMaxFile = file.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.lpstrDefExt = ext.as_ptr();
        ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        if GetSaveFileNameW(&mut ofn) == 0 {
            let code = CommDlgExtendedError();
            if code != 0 {
                show_error(owner, &format!("保存对话框失败：{code}"));
            }
            return None;
        }
        let len = file.iter().position(|c| *c == 0).unwrap_or(file.len());
        Some(String::from_utf16_lossy(&file[..len]))
    }
}

fn open_editor(parent: HWND, monitor_index: usize, point: POINT, kind: Tool) {
    SESSION.with(|s| {
        let mut b = s.borrow_mut();
        let Some(session) = b.as_mut() else { return };
        let Some(sel) = session.selection else { return };
        let Some(m) = session.monitor(monitor_index) else {
            return;
        };
        let scale = m.scale;
        let width = sc(if kind == Tool::Note { 270 } else { 230 }, scale)
            .min(m.x + m.width - (sel.x + point.x) - sc(8, scale));
        let height = sc(if kind == Tool::Note { 100 } else { 42 }, scale);
        let x = sel.x + point.x - m.x;
        let y = sel.y + point.y - m.y;
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_CLIENTEDGE,
                EDIT_CLASS.as_ptr(),
                EMPTY.as_ptr(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_BORDER
                    | ES_MULTILINE as u32
                    | ES_AUTOVSCROLL as u32
                    | ES_WANTRETURN as u32,
                x,
                y,
                width.max(sc(120, scale)),
                height,
                parent,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if hwnd.is_null() {
                return;
            }
            let font = create_font(sc(16, scale), 400);
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
            SetWindowSubclass(hwnd, Some(edit_subclass), 71, 0);
            session.editor = Some(NativeEditor {
                hwnd,
                font,
                point,
                kind,
            });
            SetFocus(hwnd);
        }
    });
}

unsafe extern "system" fn edit_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_KEYDOWN if wparam as u32 == VK_RETURN as u32 => {
            if unsafe { GetKeyState(VK_SHIFT as i32) >= 0 } {
                commit_editor(false);
                return 0;
            }
        }
        WM_KEYDOWN if wparam as u32 == VK_ESCAPE as u32 => {
            commit_editor(true);
            return 0;
        }
        WM_KILLFOCUS => {
            commit_editor(false);
            return 0;
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

fn commit_editor(cancelled: bool) {
    let editor = SESSION.with(|s| s.borrow_mut().as_mut().and_then(|v| v.editor.take()));
    let Some(editor) = editor else { return };
    let text = unsafe {
        let len = GetWindowTextLengthW(editor.hwnd);
        let mut buf = vec![0u16; len as usize + 1];
        let got = GetWindowTextW(editor.hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..got.max(0) as usize])
            .replace("\r\n", "\n")
            .trim()
            .to_string()
    };
    unsafe {
        DestroyWindow(editor.hwnd);
        DeleteObject(editor.font);
    }
    if !cancelled && !text.is_empty() {
        SESSION.with(|s| {
            if let Some(session) = s.borrow_mut().as_mut() {
                let kind = if editor.kind == Tool::Note {
                    OpKind::Note { text }
                } else {
                    OpKind::Text { text }
                };
                session.ops.push(Op {
                    tool: editor.kind,
                    start: editor.point,
                    kind,
                    color: session.color,
                    width: session.line_width,
                });
                session.redo.clear();
            }
        });
    }
    invalidate_all();
}

// ---------------------------------------------------------------------------
// 置顶贴图：截图完成后把画面钉在桌面上，可以拖动、滚轮缩放、右键关掉。
// 它属于独立的窗口组，不跟截图会话一起销毁，方便一边看一边干活。
// ---------------------------------------------------------------------------

struct Pin {
    hwnd: HWND,
    /// 原始像素，双击复制 / 重新缩放都用它
    image: RgbaImage,
    src: Dib,
    zoom: f64,
    hover: bool,
    /// 拖动中：(按下时的屏幕光标, 窗口左上角)
    press: Option<(POINT, i32, i32)>,
}

const PIN_BORDER: COLORREF = rgb(148, 146, 160);
const PIN_CLOSE_BG: COLORREF = rgb(28, 27, 36);
const PIN_MIN_ZOOM: f64 = 0.15;
const PIN_MAX_ZOOM: f64 = 4.0;

fn virtual_screen() -> Area {
    unsafe {
        Area {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

fn pin_size(image: &RgbaImage, zoom: f64) -> (i32, i32) {
    let w = (image.width() as f64 * zoom).round().max(24.0);
    let h = (image.height() as f64 * zoom).round().max(24.0);
    (w as i32, h as i32)
}

/// 把窗口左上角限制在虚拟桌面里，别让贴图跑到屏幕外面找不回来。
fn pin_position(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    let vs = virtual_screen();
    let min_x = vs.x + 4;
    let min_y = vs.y + 4;
    let max_x = vs.right() - w - 4;
    let max_y = vs.bottom() - h - 4;
    (clamp(x, min_x, max_x), clamp(y, min_y, max_y))
}

fn pin_with<R>(hwnd: HWND, f: impl FnOnce(&mut Pin) -> R) -> Option<R> {
    PINS.with(|p| p.borrow_mut().iter_mut().find(|v| v.hwnd == hwnd).map(f))
}

fn set_pins_visible(visible: bool) {
    PINS.with(|p| {
        for pin in p.borrow().iter() {
            unsafe {
                ShowWindow(pin.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    });
}

fn close_pin(hwnd: HWND) {
    let removed = PINS.with(|p| {
        let mut list = p.borrow_mut();
        match list.iter().position(|v| v.hwnd == hwnd) {
            Some(i) => {
                list.remove(i);
                true
            }
            None => false,
        }
    });
    if removed {
        unsafe {
            DestroyWindow(hwnd);
        }
    }
}

fn pin_selection() {
    let sel = SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .and_then(|session| session.selection.filter(|v| v.valid()))
    });
    let image = match compose() {
        Ok(v) => v,
        Err(e) => {
            show_error(null_mut(), &e);
            return;
        }
    };
    let Some(sel) = sel else { return };
    // 覆盖层先收掉，再把画面钉回桌面上的原位置
    finish_session(true);
    if let Err(e) = create_pin(image, POINT { x: sel.x, y: sel.y }) {
        show_error(null_mut(), &e);
    }
    // 覆盖层没了，光标从十字回到普通箭头
    unsafe {
        SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
    }
}

fn create_pin(image: RgbaImage, at: POINT) -> Result<(), String> {
    let (iw, ih) = image.dimensions();
    if iw == 0 || ih == 0 {
        return Err("截图是空的".into());
    }
    let mut bgra = image.clone().into_raw();
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let src = Dib::new(iw as i32, ih as i32, Some(&bgra))?;

    // 比屏幕还大的截图先缩到能放下
    let vs = virtual_screen();
    let fit = ((vs.w - 32) as f64 / iw as f64)
        .min((vs.h - 32) as f64 / ih as f64)
        .min(1.0);
    let zoom = fit.max(PIN_MIN_ZOOM);
    let (w, h) = pin_size(&image, zoom);
    let (x, y) = pin_position(at.x, at.y, w, h);

    unsafe {
        let title = wide("截图置顶");
        let class = wide("DesktopDocsNativeShotPin");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP as u32,
            x,
            y,
            w,
            h,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if hwnd.is_null() {
            return Err("创建置顶窗口失败".into());
        }
        PINS.with(|p| {
            p.borrow_mut().push(Pin {
                hwnd,
                image,
                src,
                zoom,
                hover: false,
                press: None,
            });
        });
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        InvalidateRect(hwnd, null(), 0);
    }
    Ok(())
}

fn pin_close_area(w: i32, _h: i32) -> Area {
    let s = 20;
    Area {
        x: w - s - 7,
        y: 7,
        w: s,
        h: s,
    }
}

fn paint_pin(hwnd: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_null() {
            return;
        }
        let mut rc: RECT = zeroed();
        GetClientRect(hwnd, &mut rc);
        let (w, h) = (rc.right.max(1), rc.bottom.max(1));

        let mem = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old = SelectObject(mem, bmp);

        PINS.with(|p| {
            let b = p.borrow();
            let Some(pin) = b.iter().find(|v| v.hwnd == hwnd) else {
                return;
            };
            if pin.zoom < 0.999 || pin.zoom > 1.001 {
                SetStretchBltMode(mem, HALFTONE);
                SetBrushOrgEx(mem, 0, 0, null_mut());
            }
            StretchBlt(
                mem, 0, 0, w, h, pin.src.dc, 0, 0, pin.src.width, pin.src.height, SRCCOPY,
            );

            // 一圈细边，浅色和深色背景上都能看出贴图边界
            let pen = CreatePen(PS_SOLID, 1, PIN_BORDER);
            let old_pen = SelectObject(mem, pen);
            let null_brush = GetStockObject(NULL_BRUSH);
            let old_brush = SelectObject(mem, null_brush);
            Rectangle(mem, 0, 0, w, h);
            SelectObject(mem, old_brush);
            SelectObject(mem, old_pen);
            DeleteObject(pen);

            if pin.hover {
                let btn = pin_close_area(w, h);
                // 圆底 + 白叉都走 GDI+，跟浮条上的按钮一样没有锯齿
                fill_ellipse(mem, btn, PIN_CLOSE_BG);
                if let Some(gfx) = Gfx::new(mem) {
                    if let Some(pen) = gfx.pen(WHITE, 1.5) {
                        let pad = 6;
                        let (x1, y1) = ((btn.x + pad) as f32, (btn.y + pad) as f32);
                        let (x2, y2) = ((btn.right() - pad) as f32, (btn.bottom() - pad) as f32);
                        gdip::GdipDrawLine(gfx.0, pen.0, x1, y1, x2, y2);
                        gdip::GdipDrawLine(gfx.0, pen.0, x2, y1, x1, y2);
                    }
                }
            }
        });

        BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bmp);
        DeleteDC(mem);
        EndPaint(hwnd, &mut ps);
    }
}

fn pin_zoom(hwnd: HWND, delta: i32) {
    let mut target: Option<(i32, i32, i32, i32)> = None;
    pin_with(hwnd, |pin| {
        let vs = virtual_screen();
        let step = if delta > 0 { 1.12 } else { 1.0 / 1.12 };
        let mut zoom = (pin.zoom * step).clamp(PIN_MIN_ZOOM, PIN_MAX_ZOOM);
        // 再大的图也要能整张放进虚拟桌面
        let limit = ((vs.w - 32) as f64 / pin.image.width() as f64)
            .min((vs.h - 32) as f64 / pin.image.height() as f64);
        if limit > 0.0 {
            zoom = zoom.min(limit);
        }
        if (zoom - pin.zoom).abs() < 0.001 {
            return;
        }
        let (w, h) = pin_size(&pin.image, zoom);
        let mut wr: RECT = unsafe { zeroed() };
        unsafe {
            GetWindowRect(hwnd, &mut wr);
        }
        let cx = (wr.left + wr.right) / 2;
        let cy = (wr.top + wr.bottom) / 2;
        let (x, y) = pin_position(cx - w / 2, cy - h / 2, w, h);
        pin.zoom = zoom;
        target = Some((x, y, w, h));
    });
    if let Some((x, y, w, h)) = target {
        unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

fn pin_mouse_move(hwnd: HWND) {
    let mut start_track = false;
    let mut moving: Option<(i32, i32)> = None;
    let mut need_repaint = false;
    pin_with(hwnd, |pin| {
        if !pin.hover {
            pin.hover = true;
            start_track = true;
            need_repaint = true;
        }
        if let Some((cursor0, wx, wy)) = pin.press {
            let mut now = POINT { x: 0, y: 0 };
            let mut wr: RECT = unsafe { zeroed() };
            unsafe {
                GetCursorPos(&mut now);
                GetWindowRect(hwnd, &mut wr);
            }
            let w = wr.right - wr.left;
            let h = wr.bottom - wr.top;
            let (x, y) = pin_position(wx + now.x - cursor0.x, wy + now.y - cursor0.y, w, h);
            moving = Some((x, y));
        }
    });
    if let Some((x, y)) = moving {
        unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    if start_track {
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe {
            TrackMouseEvent(&mut track);
        }
    }
    if need_repaint {
        unsafe {
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

unsafe extern "system" fn pin_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_pin(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            pin_mouse_move(hwnd);
            0
        }
        WM_MOUSELEAVE_MSG => {
            pin_with(hwnd, |pin| {
                pin.hover = false;
            });
            unsafe {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let local = POINT {
                x: (lparam & 0xFFFF) as u16 as i16 as i32,
                y: ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32,
            };
            let mut rc: RECT = unsafe { zeroed() };
            unsafe {
                GetClientRect(hwnd, &mut rc);
            }
            let btn = pin_close_area(rc.right, rc.bottom);
            if btn.contains(POINT { x: local.x, y: local.y }) {
                close_pin(hwnd);
                return 0;
            }
            unsafe {
                let mut now = POINT { x: 0, y: 0 };
                GetCursorPos(&mut now);
                let mut wr: RECT = zeroed();
                GetWindowRect(hwnd, &mut wr);
                pin_with(hwnd, |pin| {
                    pin.press = Some((now, wr.left, wr.top));
                });
                SetCapture(hwnd);
            }
            0
        }
        WM_LBUTTONUP => {
            pin_with(hwnd, |pin| pin.press = None);
            unsafe {
                ReleaseCapture();
            }
            0
        }
        // 双击关掉贴图（单点拖动移动位置，右键或右上角叉也能关）
        WM_LBUTTONDBLCLK => {
            close_pin(hwnd);
            0
        }
        WM_RBUTTONUP => {
            close_pin(hwnd);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32;
            pin_zoom(hwnd, delta);
            0
        }
        WM_KEYDOWN => {
            let key = wparam as u32;
            if key == VK_ESCAPE as u32 {
                close_pin(hwnd);
            } else if key == b'C' as u32 {
                let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } as u16 & 0x8000 != 0;
                if ctrl {
                    let image = pin_with(hwnd, |pin| pin.image.clone());
                    if let Some(image) = image {
                        if let Err(e) = copy_image_to_clipboard(&image) {
                            show_error(hwnd, &e);
                        }
                    }
                }
            }
            0
        }
        // 贴图上保持普通箭头光标（不跟着变成移动十字）
        WM_SETCURSOR => {
            unsafe {
                SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
            }
            1
        }
        WM_CLOSE => {
            close_pin(hwnd);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe extern "system" fn overlay_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_window(hwnd);
            0
        }
        WM_LBUTTONDOWN => {
            on_mouse_down(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            on_mouse_move(hwnd);
            0
        }
        WM_LBUTTONUP => {
            on_mouse_up();
            0
        }
        WM_LBUTTONDBLCLK => {
            on_double_click();
            0
        }
        WM_KEYDOWN => {
            on_key(hwnd, wparam as u32);
            0
        }
        WM_SETCURSOR => {
            let raw = cursor_pos();
            let cursor = SESSION.with(|s| {
                let borrow = s.borrow();
                let Some(session) = borrow.as_ref() else {
                    return IDC_CROSS;
                };
                match monitor_at(session, hwnd) {
                    Some(mi) => cursor_for(session, mi, raw),
                    None => IDC_CROSS,
                }
            });
            unsafe {
                SetCursor(LoadCursorW(null_mut(), cursor));
            }
            1
        }
        WM_CLOSE => {
            finish_session(true);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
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

fn paint_window(hwnd: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_null() {
            return;
        }
        SESSION.with(|s| {
            let b = s.borrow();
            let Some(session) = b.as_ref() else { return };
            let Some(mi) = monitor_at(session, hwnd) else {
                return;
            };
            let Some(m) = session.monitor(mi) else { return };
            BitBlt(m.back.dc, 0, 0, m.width, m.height, m.bg.dc, 0, 0, SRCCOPY);
            let target = m.back.dc;
            let origin = POINT { x: m.x, y: m.y };

            if let Some(sel) = session
                .selection
                .filter(|_| session.selection_monitor == mi)
            {
                let local = Area {
                    x: sel.x - origin.x,
                    y: sel.y - origin.y,
                    w: sel.w,
                    h: sel.h,
                };
                // 四块半透明蒙层，选区本身保持原始亮度。
                if local.x > 0 {
                    alpha_rect(
                        target,
                        Area {
                            x: 0,
                            y: 0,
                            w: local.x,
                            h: m.height,
                        },
                        0,
                        118,
                    );
                }
                let right = local.right();
                if right < m.width {
                    alpha_rect(
                        target,
                        Area {
                            x: right,
                            y: 0,
                            w: m.width - right,
                            h: m.height,
                        },
                        0,
                        118,
                    );
                }
                if local.y > 0 {
                    alpha_rect(
                        target,
                        Area {
                            x: local.x,
                            y: 0,
                            w: local.w,
                            h: local.y,
                        },
                        0,
                        118,
                    );
                }
                let bottom = local.bottom();
                if bottom < m.height {
                    alpha_rect(
                        target,
                        Area {
                            x: local.x,
                            y: bottom,
                            w: local.w,
                            h: m.height - bottom,
                        },
                        0,
                        118,
                    );
                }
            }
            // 还没框选时桌面保持原样，不压暗；只有圈定之后才压暗选区外

            // 已经有选区就安心调选区，不再跟着鼠标给别的窗口描边挂标签
            // （单击选整窗仍可取：鼠标抬起时用按下瞬间命中的窗口兜底）
            let has_selection = session.selection.filter(|v| v.valid()).is_some();
            if session.stage == Stage::Select && session.drag.is_none() && !has_selection {
                if let Some(hover) = &session.hover {
                    let r = Area {
                        x: hover.x - origin.x,
                        y: hover.y - origin.y,
                        w: hover.w as i32,
                        h: hover.h as i32,
                    };
                    alpha_rect(target, r, ACCENT, 40);
                    stroke_rect(target, r, ACCENT, sc(2, m.scale));
                    let title = if hover.title.is_empty() {
                        "未命名窗口"
                    } else {
                        &hover.title
                    };
                    let ty = if r.y > sc(30, m.scale) {
                        r.y - sc(25, m.scale)
                    } else {
                        r.y + sc(4, m.scale)
                    };
                    fill_rect(
                        target,
                        Area {
                            x: r.x,
                            y: ty,
                            w: sc(260, m.scale),
                            h: sc(23, m.scale),
                        },
                        rgb(28, 27, 36),
                    );
                    draw_text(
                        target,
                        title,
                        &mut Area {
                            x: r.x + sc(6, m.scale),
                            y: ty,
                            w: sc(248, m.scale),
                            h: sc(23, m.scale),
                        }
                        .to_rect(),
                        WHITE,
                        sc(12, m.scale),
                        400,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
            }

            if let Some(sel) = session
                .selection
                .filter(|v| v.valid() && session.selection_monitor == mi)
            {
                let local = Area {
                    x: sel.x - origin.x,
                    y: sel.y - origin.y,
                    w: sel.w,
                    h: sel.h,
                };
                if session.stage == Stage::Annotate && session.selection_monitor == mi {
                    for op in &session.ops {
                        draw_op(target, &m.bg, op, local.x, local.y, m.scale);
                    }
                    if let Some(op) = &session.draft {
                        draw_op(target, &m.bg, op, local.x, local.y, m.scale);
                    }
                }
                if session.stage == Stage::Select || session.can_adjust() {
                    stroke_rect(target, local, ACCENT, sc(2, m.scale));
                    draw_handles(target, local, m.scale);
                }
                let badge = format!("{} × {}", sel.w, sel.h);
                let by = if local.y > sc(30, m.scale) {
                    local.y - sc(25, m.scale)
                } else {
                    local.y + sc(5, m.scale)
                };
                let br = Area {
                    x: local.x,
                    y: by,
                    w: sc(105, m.scale),
                    h: sc(22, m.scale),
                };
                fill_round_rect(target, br, sc(5, m.scale), rgb(28, 27, 36));
                draw_text(
                    target,
                    &badge,
                    &mut Area {
                        x: br.x + sc(5, m.scale),
                        y: br.y,
                        w: br.w - sc(10, m.scale),
                        h: br.h,
                    }
                    .to_rect(),
                    WHITE,
                    sc(11, m.scale),
                    400,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            } else if session.stage == Stage::Select && session.selection.is_none() {
                let hint = Area {
                    x: m.width / 2 - sc(250, m.scale),
                    y: m.height - sc(130, m.scale),
                    w: sc(500, m.scale),
                    h: sc(64, m.scale),
                };
                fill_round_rect(target, hint, sc(10, m.scale), rgb(28, 27, 36));
                draw_text(
                    target,
                    "拖动框选 · 单击选中窗口 · 双击直接完成 · Esc 退出",
                    &mut hint.to_rect(),
                    WHITE,
                    sc(14, m.scale),
                    500,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }

            // 取色放大镜：只在「还没圈定选区」或「正在拉选区」时跟着光标走
            let picking = session.stage == Stage::Select
                && session.ui_hover.is_none()
                && match session.drag.as_ref() {
                    Some(drag) => drag.kind == "new",
                    None => session.selection.filter(|v| v.valid()).is_none(),
                };
            if picking {
                let cur = cursor_pos();
                if cur.x >= m.x && cur.x < m.x + m.width && cur.y >= m.y && cur.y < m.y + m.height {
                    draw_loupe(
                        target,
                        &m.bg,
                        POINT {
                            x: cur.x - m.x,
                            y: cur.y - m.y,
                        },
                        cur,
                        m.scale,
                    );
                }
            }

            if let Some(layout) = toolbar_layout(session, mi) {
                paint_toolbar(target, &layout, origin, m.scale, session.ui_hover);
            }
            BitBlt(hdc, 0, 0, m.width, m.height, m.back.dc, 0, 0, SRCCOPY);
        });
        EndPaint(hwnd, &ps);
    }
}

fn draw_handles(hdc: HDC, sel: Area, scale: f64) {
    let cx = sel.x + sel.w / 2;
    let cy = sel.y + sel.h / 2;
    let points = [
        (sel.x, sel.y),
        (cx, sel.y),
        (sel.right(), sel.y),
        (sel.right(), cy),
        (sel.right(), sel.bottom()),
        (cx, sel.bottom()),
        (sel.x, sel.bottom()),
        (sel.x, cy),
    ];
    let h = sc(5, scale);
    for (x, y) in points {
        let r = Area {
            x: x - h,
            y: y - h,
            w: h * 2,
            h: h * 2,
        };
        fill_rect(hdc, r, WHITE);
        stroke_rect(hdc, r, ACCENT, sc(1, scale));
    }
}

/// 跟随鼠标的取色放大镜：放大光标附近的像素，并列出坐标与色值。
fn draw_loupe(hdc: HDC, bg: &Dib, local: POINT, screen: POINT, scale: f64) {
    let lw = sc(148, scale);
    let mag_h = sc(108, scale);
    let info_h = sc(54, scale);
    let radius = sc(6, scale);
    let zoom = sc(6, scale).max(2);
    let total_h = mag_h + info_h;
    let sw = (lw / zoom).max(3).min(bg.width);
    let sh = (mag_h / zoom).max(3).min(bg.height);
    if bg.width < lw || bg.height < total_h {
        return;
    }

    // 默认贴在光标右下，出屏就翻到另一侧
    let gap = sc(16, scale);
    let mut x = local.x + gap;
    let mut y = local.y + gap;
    if x + lw > bg.width {
        x = local.x - gap - lw;
    }
    if y + total_h > bg.height {
        y = local.y - gap - total_h;
    }
    let px = clamp(x, 0, bg.width - lw);
    let py = clamp(y, 0, bg.height - total_h);

    // 采样窗口跟着光标，贴边时收进画面里
    let sx = clamp(local.x - sw / 2, 0, bg.width - sw);
    let sy = clamp(local.y - sh / 2, 0, bg.height - sh);

    let panel = Area {
        x: px,
        y: py,
        w: lw,
        h: total_h,
    };
    fill_round_rect(hdc, panel, radius, rgb(247, 247, 250));

    // 最近邻拉伸，放大后每个像素都是方块；裁进圆角里
    unsafe {
        let rgn = CreateRoundRectRgn(px, py, px + lw + 1, py + mag_h + 1, radius * 2, radius * 2);
        if !rgn.is_null() {
            SelectClipRgn(hdc, rgn);
        }
        let old = SetStretchBltMode(hdc, COLORONCOLOR);
        StretchBlt(hdc, px, py, lw, mag_h, bg.dc, sx, sy, sw, sh, SRCCOPY);
        SetStretchBltMode(hdc, old);
        if !rgn.is_null() {
            SelectClipRgn(hdc, null_mut());
            DeleteObject(rgn);
        }
    }

    // 十字线压在光标所在的那个像素上
    let line = sc(1, scale).max(1);
    let cx = px + (local.x - sx) * zoom + zoom / 2;
    let cy = py + (local.y - sy) * zoom + zoom / 2;
    let green = rgb(0, 176, 110);
    fill_rect(
        hdc,
        Area {
            x: px,
            y: cy - line / 2,
            w: lw,
            h: line,
        },
        green,
    );
    fill_rect(
        hdc,
        Area {
            x: cx - line / 2,
            y: py,
            w: line,
            h: mag_h,
        },
        green,
    );
    fill_rect(
        hdc,
        Area {
            x: px,
            y: py + mag_h,
            w: lw,
            h: line,
        },
        rgb(226, 226, 234),
    );

    // 坐标 + 色值
    let hex = {
        let bytes = bg.bytes();
        let idx = ((local.y * bg.width + local.x) * 4) as usize;
        if idx + 3 < bytes.len() {
            format!(
                "#{:02X}{:02X}{:02X}",
                bytes[idx + 2],
                bytes[idx + 1],
                bytes[idx]
            )
        } else {
            "#------".to_string()
        }
    };
    let fs = sc(11, scale);
    let row_h = info_h / 2;
    let pad = sc(11, scale);
    let label_w = sc(34, scale);
    let value_x = px + pad + label_w + sc(8, scale);
    for (i, text) in [format!("{}, {}", screen.x, screen.y), hex]
        .iter()
        .enumerate()
    {
        let ry = py + mag_h + i as i32 * row_h;
        let mut lr = Area {
            x: px + pad,
            y: ry,
            w: label_w,
            h: row_h,
        }
        .to_rect();
        draw_text(
            hdc,
            if i == 0 { "坐标" } else { "色值" },
            &mut lr,
            rgb(124, 120, 138),
            fs,
            400,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let mut vr = Area {
            x: value_x,
            y: ry,
            w: (px + lw - pad - value_x).max(0),
            h: row_h,
        }
        .to_rect();
        draw_text(
            hdc,
            text,
            &mut vr,
            rgb(38, 36, 50),
            fs,
            400,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }

    if let Some(gfx) = Gfx::new(hdc) {
        if let Some(path) = gfx.round_path(panel, radius as f32) {
            gfx.stroke_path(path, rgb(212, 210, 222), sc(1, scale) as f32);
            unsafe { gdip::GdipDeletePath(path) };
        }
    }
}

fn icon_box(r: Area, scale: f64) -> Area {
    let s = sc(TB_ICON, scale);
    Area {
        x: r.x + (r.w - s) / 2,
        y: r.y + (r.h - s) / 2,
        w: s,
        h: s,
    }
}

fn paint_toolbar(hdc: HDC, layout: &ToolbarLayout, origin: POINT, scale: f64, hover: Option<Area>) {
    let bar = Area {
        x: layout.bar.x - origin.x,
        y: layout.bar.y - origin.y,
        w: layout.bar.w,
        h: layout.bar.h,
    };
    soft_shadow(hdc, bar, sc(TB_RADIUS, scale), sc(16, scale), 62);
    fill_round_rect(hdc, bar, sc(TB_RADIUS, scale), WHITE);
    stroke_round_rect(hdc, bar, sc(TB_RADIUS, scale), rgb(226, 226, 234), 1);

    if let Some(props) = layout.props {
        let p = Area {
            x: props.x - origin.x,
            y: props.y - origin.y,
            w: props.w,
            h: props.h,
        };
        soft_shadow(hdc, p, sc(10, scale), sc(14, scale), 44);
        fill_round_rect(hdc, p, sc(10, scale), WHITE);
        stroke_round_rect(hdc, p, sc(10, scale), rgb(226, 226, 234), 1);
    }

    for sep in &layout.seps {
        fill_rect(
            hdc,
            Area {
                x: sep.x - origin.x,
                y: sep.y - origin.y,
                w: sep.w,
                h: sep.h,
            },
            rgb(226, 226, 234),
        );
    }

    for split in &layout.splits {
        let union = Area {
            x: split.main.x - origin.x,
            y: split.main.y - origin.y,
            w: split.main.w + split.caret.w,
            h: split.main.h,
        };
        let hot = hover == Some(split.main) || hover == Some(split.caret);
        if !split.selected && !hot {
            continue;
        }
        let radius = sc(9, scale);
        fill_round_rect(
            hdc,
            union,
            radius,
            if split.selected { ON_BG } else { HOVER_BG },
        );
        if split.selected {
            stroke_round_rect(hdc, union, radius, ON_RING, 1);
        }
        // 两半之间那条细线，看起来才像一颗拆开的按钮
        let edge = split.main.x - origin.x + split.main.w;
        fill_rect(
            hdc,
            Area {
                x: edge,
                y: union.y + sc(9, scale),
                w: sc(1, scale).max(1),
                h: union.h - sc(18, scale),
            },
            if split.selected {
                ON_RING
            } else {
                rgb(226, 226, 234)
            },
        );
    }

    for button in &layout.buttons {
        draw_toolbar_button(hdc, button, origin, scale, hover);
    }

    // 下拉面板画在浮条之上，选项的悬停与选中跟浮条按钮一套规则
    if let Some(panel) = layout.menu_panel {
        let p = Area {
            x: panel.x - origin.x,
            y: panel.y - origin.y,
            w: panel.w,
            h: panel.h,
        };
        soft_shadow(hdc, p, sc(10, scale), sc(18, scale), 70);
        fill_round_rect(hdc, p, sc(10, scale), WHITE);
        stroke_round_rect(hdc, p, sc(10, scale), rgb(226, 226, 234), 1);
        for item in &layout.menu_items {
            draw_menu_item(hdc, item, origin, scale, hover);
        }
    }

    // 悬停时在工具条外侧浮一个名字，图标不用猜（面板开着时不弹，免得压住选项）
    if let Some(hover) = hover.filter(|_| layout.menu_panel.is_none()) {
        if let Some(name) = layout
            .buttons
            .iter()
            .find(|b| b.rect == hover)
            .and_then(|b| action_name(&b.action))
        {
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            measure_text(
                hdc,
                &name,
                &mut rc,
                sc(12, scale),
                500,
                DT_SINGLELINE | DT_NOPREFIX,
            );
            let w = rc.right - rc.left + sc(20, scale);
            let h = sc(24, scale);
            let cx = hover.x - origin.x + hover.w / 2;
            let y = if bar.y - sc(8, scale) - h >= 0 {
                bar.y - sc(8, scale) - h
            } else {
                bar.bottom() + sc(8, scale)
            };
            let tip = Area {
                x: cx - w / 2,
                y,
                w,
                h,
            };
            fill_round_rect(hdc, tip, sc(6, scale), rgb(28, 27, 36));
            draw_text(
                hdc,
                &name,
                &mut tip.to_rect(),
                WHITE,
                sc(12, scale),
                500,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }
}

fn action_name(action: &UiAction) -> Option<String> {
    Some(match action {
        UiAction::Tool(tool) => tool.label().to_string(),
        UiAction::Pick(tool) => tool.label().to_string(),
        UiAction::Toggle(index) => match index {
            0 => "形状".into(),
            _ => "线条".into(),
        },
        UiAction::Undo => "撤销".into(),
        UiAction::Redo => "重做".into(),
        UiAction::Save => "另存为".into(),
        UiAction::Pin => "置顶".into(),
        UiAction::Done => "完成".into(),
        UiAction::Cancel => "取消".into(),
        UiAction::Width(width) => format!("线条 {width}px"),
        UiAction::Color(_) => return None,
    })
}

/// 下拉面板里的一条：左边图标，右边名字，当前生效的那条用强调色。
fn draw_menu_item(hdc: HDC, item: &UiButton, origin: POINT, scale: f64, hover: Option<Area>) {
    let r = Area {
        x: item.rect.x - origin.x,
        y: item.rect.y - origin.y,
        w: item.rect.w,
        h: item.rect.h,
    };
    if hover == Some(item.rect) {
        fill_round_rect(hdc, r, sc(7, scale), HOVER_BG);
    }
    let fg = if item.selected {
        ACCENT_TOOL
    } else {
        ICON_IDLE
    };
    let icon_side = sc(18, scale);
    if let Some(icon) = item.icon {
        draw_icon(
            hdc,
            icon,
            Area {
                x: r.x + sc(10, scale),
                y: r.y + (r.h - icon_side) / 2,
                w: icon_side,
                h: icon_side,
            },
            fg,
            1.7,
            scale,
        );
    }
    if let Some(label) = action_name(&item.action) {
        let mut text = RECT {
            left: r.x + sc(38, scale),
            top: r.y,
            right: r.right() - sc(8, scale),
            bottom: r.bottom(),
        };
        draw_text(
            hdc,
            &label,
            &mut text,
            fg,
            sc(13, scale),
            if item.selected { 600 } else { 500 },
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
}

fn draw_toolbar_button(
    hdc: HDC,
    button: &UiButton,
    origin: POINT,
    scale: f64,
    hover: Option<Area>,
) {
    let r = Area {
        x: button.rect.x - origin.x,
        y: button.rect.y - origin.y,
        w: button.rect.w,
        h: button.rect.h,
    };
    let radius = sc(9, scale);
    let hot = button.enabled && hover == Some(button.rect);

    match button.action {
        UiAction::Color(i) => {
            let d = sc(20, scale);
            let dot = Area {
                x: r.x + (r.w - d) / 2,
                y: r.y + (r.h - d) / 2,
                w: d,
                h: d,
            };
            fill_ellipse(hdc, dot, COLORS[i]);
            if button.selected {
                stroke_ellipse(hdc, inflated(dot, sc(2, scale)), ON_RING, sc(2, scale));
            } else {
                stroke_ellipse(hdc, dot, rgb(196, 194, 204), sc(1, scale));
            }
            return;
        }
        UiAction::Width(_) => {
            if button.selected {
                fill_round_rect(hdc, r, radius, ON_BG);
                stroke_round_rect(hdc, r, radius, ON_RING, 1);
            } else if hot {
                fill_round_rect(hdc, r, radius, HOVER_BG);
            }
            let d = button.dot.max(sc(2, scale));
            fill_ellipse(
                hdc,
                Area {
                    x: r.x + (r.w - d) / 2,
                    y: r.y + (r.h - d) / 2,
                    w: d,
                    h: d,
                },
                if button.selected {
                    ACCENT_TOOL
                } else {
                    ICON_IDLE
                },
            );
            return;
        }
        _ => {}
    }

    if matches!(button.action, UiAction::Done) {
        fill_round_rect(hdc, r, radius, if hot { ACCENT_DEEP } else { ACCENT });
        draw_icon(hdc, Icon::Check, icon_box(r, scale), WHITE, 2.1, scale);
        return;
    }
    if matches!(button.action, UiAction::Cancel) {
        if hot {
            fill_round_rect(hdc, r, radius, DANGER);
        }
        draw_icon(
            hdc,
            Icon::Close,
            icon_box(r, scale),
            if hot { WHITE } else { DANGER },
            2.1,
            scale,
        );
        return;
    }

    // 下拉按钮组的两半：底色已经整颗画好了，这里只上图标
    if button.split == 0 {
        if button.selected {
            fill_round_rect(hdc, r, radius, ON_BG);
            stroke_round_rect(hdc, r, radius, ON_RING, 1);
        } else if hot {
            fill_round_rect(hdc, r, radius, HOVER_BG);
        }
    }
    let fg = if !button.enabled {
        rgb(178, 175, 190)
    } else if button.selected {
        ACCENT_TOOL
    } else if hot {
        rgb(22, 22, 28)
    } else {
        ICON_IDLE
    };
    if let Some(icon) = button.icon {
        draw_icon(hdc, icon, icon_box(r, scale), fg, 1.7, scale);
    }
}

/// 24×24 视图框里的描边图标；走 GDI+，线条才有抗锯齿，不会出现毛边。
struct IconPen {
    gfx: Gfx,
    pen: GpPen,
    color: COLORREF,
    ox: f32,
    oy: f32,
    k: f32,
}

impl IconPen {
    fn new(hdc: HDC, area: Area, color: COLORREF, width: f64, scale: f64) -> Option<Self> {
        let gfx = Gfx::new(hdc)?;
        let k = area.w as f32 / 24.0;
        let stroke = ((width as f32) * k).max(sc(1, scale) as f32 * 1.1);
        let pen = gfx.pen(color, stroke)?;
        Some(Self {
            gfx,
            pen,
            color,
            ox: area.x as f32,
            oy: area.y as f32,
            k,
        })
    }

    fn color(&self) -> COLORREF {
        self.color
    }

    fn p(&self, x: f64, y: f64) -> (f32, f32) {
        (self.ox + x as f32 * self.k, self.oy + y as f32 * self.k)
    }

    fn line(&self, a: (f64, f64), b: (f64, f64)) {
        let (x1, y1) = self.p(a.0, a.1);
        let (x2, y2) = self.p(b.0, b.1);
        unsafe {
            gdip::GdipDrawLine(self.gfx.0, self.pen.0, x1, y1, x2, y2);
        }
    }

    fn poly(&self, pts: &[(f64, f64)]) {
        let v: Vec<gdip::PointF> = pts
            .iter()
            .map(|(x, y)| {
                let (px, py) = self.p(*x, *y);
                gdip::PointF { X: px, Y: py }
            })
            .collect();
        if v.len() >= 2 {
            unsafe {
                gdip::GdipDrawLines(self.gfx.0, self.pen.0, v.as_ptr(), v.len() as i32);
            }
        }
    }

    /// 两段三次贝塞尔连成的曲线（7 个点）。
    fn bezier(&self, pts: &[(f64, f64)]) {
        if pts.len() < 7 {
            return;
        }
        let q: Vec<(f32, f32)> = pts.iter().map(|(x, y)| self.p(*x, *y)).collect();
        for seg in 0..2 {
            let a = q[seg * 3];
            let b = q[seg * 3 + 1];
            let c = q[seg * 3 + 2];
            let d = q[seg * 3 + 3];
            unsafe {
                gdip::GdipDrawBezier(
                    self.gfx.0, self.pen.0, a.0, a.1, b.0, b.1, c.0, c.1, d.0, d.1,
                );
            }
        }
    }

    fn round_rect(&self, x: f64, y: f64, w: f64, h: f64, radius: f64) {
        let area = self.area_of(x, y, w, h);
        if let Some(path) = self.gfx.round_path(area, radius as f32 * self.k) {
            unsafe {
                gdip::GdipDrawPath(self.gfx.0, self.pen.0, path);
                gdip::GdipDeletePath(path);
            }
        }
    }

    fn ellipse(&self, cx: f64, cy: f64, rx: f64, ry: f64) {
        let (x, y) = self.p(cx - rx, cy - ry);
        unsafe {
            gdip::GdipDrawEllipse(
                self.gfx.0,
                self.pen.0,
                x,
                y,
                (rx * 2.0) as f32 * self.k,
                (ry * 2.0) as f32 * self.k,
            );
        }
    }

    fn fill_poly(&self, pts: &[(f64, f64)], color: COLORREF) {
        let v: Vec<gdip::PointF> = pts
            .iter()
            .map(|(x, y)| {
                let (px, py) = self.p(*x, *y);
                gdip::PointF { X: px, Y: py }
            })
            .collect();
        if v.len() < 3 {
            return;
        }
        let mut brush: *mut gdip::GpSolidFill = null_mut();
        unsafe {
            if gdip::GdipCreateSolidFill(argb(color), &mut brush) != 0 {
                return;
            }
            gdip::GdipFillPolygon(
                self.gfx.0,
                brush as *mut gdip::GpBrush,
                v.as_ptr(),
                v.len() as i32,
                gdip::FillModeAlternate,
            );
            gdip::GdipDeleteBrush(brush as *mut gdip::GpBrush);
        }
    }

    fn fill_round_rect(&self, x: f64, y: f64, w: f64, h: f64, radius: f64, color: COLORREF) {
        let area = self.area_of(x, y, w, h);
        if let Some(path) = self.gfx.round_path(area, radius as f32 * self.k) {
            self.gfx.fill_path(path, color);
            unsafe {
                gdip::GdipDeletePath(path);
            }
        }
    }

    fn area_of(&self, x: f64, y: f64, w: f64, h: f64) -> Area {
        let (px, py) = self.p(x, y);
        Area {
            x: px.round() as i32,
            y: py.round() as i32,
            w: (w as f32 * self.k).round() as i32,
            h: (h as f32 * self.k).round() as i32,
        }
    }
}

fn arc_points(cx: f64, cy: f64, r: f64, from: f64, to: f64, steps: usize) -> Vec<(f64, f64)> {
    (0..=steps)
        .map(|i| {
            let a = (from + (to - from) * i as f64 / steps as f64).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// t 为 0 时返回 a，为 1 时返回 b。
fn mix(a: COLORREF, b: COLORREF, t: f64) -> COLORREF {
    let channel = |shift: u32| {
        let av = ((a >> shift) & 0xff) as f64;
        let bv = ((b >> shift) & 0xff) as f64;
        (((av + (bv - av) * t).round().clamp(0.0, 255.0)) as u32) << shift
    };
    channel(0) | channel(8) | channel(16)
}

fn draw_icon(hdc: HDC, icon: Icon, area: Area, color: COLORREF, width: f64, scale: f64) {
    let Some(p) = IconPen::new(hdc, area, color, width, scale) else {
        return;
    };
    match icon {
        Icon::Rect => p.round_rect(4.2, 5.6, 15.6, 12.8, 2.2),
        Icon::Ellipse => p.ellipse(12.0, 12.0, 8.0, 6.4),
        Icon::Arrow => {
            // 和画出来的箭头一个样式：细杆 + 根部内凹的燕尾头
            p.line((4.3, 19.4), (16.0, 8.7));
            p.fill_poly(
                &[(21.0, 4.2), (17.1, 12.7), (16.5, 8.3), (12.3, 7.4)],
                p.color(),
            );
        }
        Icon::Pen => {
            p.bezier(&[
                (4.0, 19.6),
                (7.6, 19.0),
                (8.6, 13.4),
                (11.6, 10.6),
                (14.6, 7.8),
                (17.0, 6.0),
                (20.0, 5.2),
            ]);
        }
        Icon::Highlight => {
            p.line((4.4, 20.0), (10.6, 20.0));
            let quad = [(9.2, 16.2), (16.6, 5.4), (20.6, 8.6), (13.2, 19.4)];
            p.fill_poly(&quad, mix(color, WHITE, 0.28));
            p.poly(&[
                (9.2, 16.2),
                (16.6, 5.4),
                (20.6, 8.6),
                (13.2, 19.4),
                (9.2, 16.2),
            ]);
        }
        Icon::Mosaic => {
            for row in 0..3 {
                for col in 0..3 {
                    let x = 4.0 + col as f64 * 5.7;
                    let y = 4.0 + row as f64 * 5.7;
                    let strong = (row + col) % 2 == 0;
                    let c = if strong {
                        color
                    } else {
                        mix(color, WHITE, 0.62)
                    };
                    p.fill_round_rect(x, y, 4.6, 4.6, 1.0, c);
                }
            }
        }
        Icon::Text => {
            p.line((5.0, 6.4), (19.0, 6.4));
            p.line((12.0, 6.4), (12.0, 19.6));
        }
        Icon::Number => {
            p.ellipse(12.0, 12.0, 7.6, 7.6);
            p.poly(&[(10.4, 10.2), (12.0, 9.0), (12.0, 15.4)]);
        }
        Icon::Note => {
            p.poly(&[
                (5.0, 4.6),
                (19.0, 4.6),
                (19.0, 15.2),
                (14.6, 19.6),
                (5.0, 19.6),
                (5.0, 4.6),
            ]);
            p.poly(&[(14.6, 19.6), (14.6, 15.2), (19.0, 15.2)]);
        }
        Icon::Undo => {
            let mut pts = vec![(4.5, 11.5), (14.0, 11.5)];
            pts.extend(arc_points(14.0, 16.5, 5.0, 270.0, 450.0, 12));
            pts.push((11.0, 21.5));
            p.poly(&pts);
            p.poly(&[(9.0, 7.0), (4.5, 11.5), (9.0, 16.0)]);
        }
        Icon::Redo => {
            let mut pts = vec![(19.5, 11.5), (10.0, 11.5)];
            pts.extend(arc_points(10.0, 16.5, 5.0, 270.0, 90.0, 12));
            pts.push((13.0, 21.5));
            p.poly(&pts);
            p.poly(&[(15.0, 7.0), (19.5, 11.5), (15.0, 16.0)]);
        }
        Icon::Caret => p.poly(&[(9.0, 10.0), (12.0, 13.4), (15.0, 10.0)]),
        Icon::Save => {
            // 纯描边：下箭头 + 托盘，跟其他图标一样粗细，不再有实心块
            p.line((12.0, 3.8), (12.0, 12.6));
            p.poly(&[(8.4, 9.4), (12.0, 13.0), (15.6, 9.4)]);
            p.poly(&[
                (4.9, 15.2),
                (4.9, 18.2),
                (5.4, 19.6),
                (6.8, 20.1),
                (17.2, 20.1),
                (18.6, 19.6),
                (19.1, 18.2),
                (19.1, 15.2),
            ]);
        }
        Icon::Pin => {
            // 照 design/svg/置顶.svg 的比例，但跟其它图标一样走 1.7 描边：
            // 帽 → 收身 → 宽肩板 → 针
            p.round_rect(6.6, 3.0, 10.8, 2.9, 1.4);
            p.poly(&[(9.0, 5.9), (9.0, 9.6), (5.9, 12.0)]);
            p.poly(&[(15.0, 5.9), (15.0, 9.6), (18.1, 12.0)]);
            p.poly(&[(5.9, 12.0), (5.9, 14.0), (18.1, 14.0), (18.1, 12.0)]);
            p.line((12.0, 14.0), (12.0, 20.9));
        }
        Icon::Close => {
            p.line((6.5, 6.5), (17.5, 17.5));
            p.line((17.5, 6.5), (6.5, 17.5));
        }
        Icon::Check => p.poly(&[(5.5, 12.5), (9.8, 16.8), (18.6, 7.6)]),
    }
}

fn draw_op(hdc: HDC, bg: &Dib, op: &Op, ox: i32, oy: i32, scale: f64) {
    let p = POINT {
        x: ox + op.start.x,
        y: oy + op.start.y,
    };
    let width = sc(op.width, scale);
    match &op.kind {
        OpKind::Shape { end } => {
            let q = POINT {
                x: ox + end.x,
                y: oy + end.y,
            };
            match op.tool {
                Tool::Rect => {
                    let r = norm_area(p, q);
                    if let Some(gfx) = Gfx::new(hdc) {
                        gfx.stroke_rect(r, op.color, width as f32);
                    }
                }
                Tool::Ellipse => {
                    let r = norm_area(p, q);
                    if let Some(gfx) = Gfx::new(hdc) {
                        // 内缩半个线宽，描边整体落在拖动框里
                        let half = (width / 2).max(0);
                        gfx.stroke_ellipse(
                            Area {
                                x: r.x + half,
                                y: r.y + half,
                                w: (r.w - width).max(2),
                                h: (r.h - width).max(2),
                            },
                            op.color,
                            width as f32,
                        );
                    }
                }
                Tool::Arrow => draw_arrow(hdc, p, q, op.color, width, scale),
                Tool::Mosaic => draw_mosaic(hdc, bg, op.start, *end, ox, oy, scale),
                _ => {}
            }
        }
        OpKind::Stroke { points } => {
            let translated: Vec<POINT> = points
                .iter()
                .map(|v| POINT {
                    x: ox + v.x,
                    y: oy + v.y,
                })
                .collect();
            if op.tool == Tool::Highlight {
                draw_highlight(hdc, &translated, op.color, sc(op.width * 4, scale));
            } else {
                draw_polyline_aa(hdc, &translated, op.color, width);
            }
        }
        OpKind::Text { text } => {
            let size = sc(17, scale);
            let base = Area {
                x: p.x,
                y: p.y,
                w: sc(520, scale),
                h: sc(300, scale),
            };
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let mut r = Area {
                    x: base.x + dx,
                    y: base.y + dy,
                    ..base
                }
                .to_rect();
                draw_text(
                    hdc,
                    text,
                    &mut r,
                    rgb(0, 0, 0),
                    size,
                    600,
                    DT_LEFT | DT_TOP | DT_WORDBREAK | DT_NOPREFIX,
                );
            }
            draw_text(
                hdc,
                text,
                &mut base.to_rect(),
                op.color,
                size,
                600,
                DT_LEFT | DT_TOP | DT_WORDBREAK | DT_NOPREFIX,
            );
        }
        OpKind::Note { text } => {
            let size = sc(14, scale);
            let pad = sc(9, scale);
            let mut measure = RECT {
                left: 0,
                top: 0,
                right: sc(230, scale),
                bottom: 0,
            };
            measure_text(
                hdc,
                text,
                &mut measure,
                size,
                500,
                DT_WORDBREAK | DT_NOPREFIX,
            );
            let h = (measure.bottom - measure.top).max(sc(22, scale)) + pad * 2;
            let r = Area {
                x: p.x,
                y: p.y,
                w: sc(250, scale),
                h,
            };
            fill_round_rect(hdc, r, sc(6, scale), rgb(25, 24, 32));
            let mut tr = RECT {
                left: p.x + pad,
                top: p.y + pad,
                right: p.x + r.w - pad,
                bottom: p.y + h - pad,
            };
            draw_text(
                hdc,
                text,
                &mut tr,
                WHITE,
                size,
                500,
                DT_LEFT | DT_TOP | DT_WORDBREAK | DT_NOPREFIX,
            );
        }
        OpKind::Number { n } => {
            let r = sc(13, scale);
            // 圆形走 GDI+ 填充，边缘才是平滑的（GDI 的 Ellipse 全是台阶）
            let circle = Area {
                x: p.x - r,
                y: p.y - r,
                w: r * 2,
                h: r * 2,
            };
            fill_ellipse(hdc, circle, op.color);
            stroke_ellipse(hdc, circle, WHITE, sc(1, scale));
            let mut tr = RECT {
                left: p.x - r,
                top: p.y - r,
                right: p.x + r,
                bottom: p.y + r,
            };
            draw_text_aa(
                hdc,
                &n.to_string(),
                &mut tr,
                WHITE,
                sc(13, scale),
                700,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }
}

/// 箭头：杆是一根粗细均匀的直线，头部是根部内凹（燕尾）的实心三角。
/// 全部走 GDI+ 填充，斜边才有抗锯齿。
fn draw_arrow(hdc: HDC, p: POINT, q: POINT, color: COLORREF, width: i32, scale: f64) {
    let dx = (q.x - p.x) as f64;
    let dy = (q.y - p.y) as f64;
    let len = dx.hypot(dy);
    if len < 1.0 {
        return;
    }
    let Some(gfx) = Gfx::new(hdc) else {
        return;
    };
    let ux = dx / len;
    let uy = dy / len;
    let nx = -uy;
    let ny = ux;
    let w = width as f64;

    // 头部：长度跟线宽走，短箭头时最多占一半，别把杆吃掉
    let head = (sc(18, scale) as f64)
        .max(w * 5.2)
        .min(len * 0.55)
        .max(w * 2.0);
    let half = head * 0.42;
    let notch = head * 0.28;
    let tip_x = q.x as f64;
    let tip_y = q.y as f64;
    let base_x = tip_x - ux * head;
    let base_y = tip_y - uy * head;
    let notch_x = tip_x - ux * (head - notch);
    let notch_y = tip_y - uy * (head - notch);

    // 杆：像马克笔一样，从尾端的一个尖点起笔、往头部逐渐变粗；
    // 前端伸进头部里面一段，把凹口填死，接缝处不会留白
    let tail = 0.0;
    let root = (w * 1.02).max(0.9);
    let overlap = (head * 0.12).max(2.0);
    let end_x = notch_x + ux * overlap;
    let end_y = notch_y + uy * overlap;
    gfx.fill_poly(
        &[
            (p.x as f64 + nx * tail, p.y as f64 + ny * tail),
            (end_x + nx * root, end_y + ny * root),
            (end_x - nx * root, end_y - ny * root),
            (p.x as f64 - nx * tail, p.y as f64 - ny * tail),
        ],
        color,
    );
    gfx.fill_poly(
        &[
            (tip_x, tip_y),
            (base_x + nx * half, base_y + ny * half),
            (notch_x, notch_y),
            (base_x - nx * half, base_y - ny * half),
        ],
        color,
    );
}

/// 抗锯齿折线：画笔笔迹用它，斜线不再是台阶
fn draw_polyline_aa(hdc: HDC, points: &[POINT], color: COLORREF, width: i32) {
    let Some(gfx) = Gfx::new(hdc) else { return };
    let pts: Vec<(f64, f64)> = points.iter().map(|p| (p.x as f64, p.y as f64)).collect();
    gfx.stroke_lines(&pts, color, width as f32);
}

fn draw_highlight(hdc: HDC, points: &[POINT], color: COLORREF, width: i32) {
    if points.len() < 2 {
        return;
    }
    let pad = width / 2 + 2;
    let min_x = points.iter().map(|p| p.x).min().unwrap() - pad;
    let min_y = points.iter().map(|p| p.y).min().unwrap() - pad;
    let max_x = points.iter().map(|p| p.x).max().unwrap() + pad;
    let max_y = points.iter().map(|p| p.y).max().unwrap() + pad;
    let w = (max_x - min_x).max(1);
    let h = (max_y - min_y).max(1);
    let Ok(layer) = Dib::new(w, h, None) else {
        return;
    };
    // 用哨兵色区分透明底和纯黑高亮笔迹。
    unsafe {
        std::ptr::write_bytes(layer.bits, 0, (w * h * 4) as usize);
        for i in 0..(w * h) as usize {
            let px = layer.bits.add(i * 4);
            *px = 3;
            *px.add(1) = 2;
            *px.add(2) = 1;
            *px.add(3) = 0;
        }
    }
    let local: Vec<POINT> = points
        .iter()
        .map(|p| POINT {
            x: p.x - min_x,
            y: p.y - min_y,
        })
        .collect();
    draw_polyline_aa(layer.dc, &local, color, width);
    // 抗锯齿后边缘是「哨兵色和笔色」的混合，按偏离哨兵的程度还原每个像素的覆盖率，
    // 否则边缘会被当成满覆盖的笔色，留下一圈脏边。
    let c_r = (color & 0xFF) as f32;
    let c_g = ((color >> 8) & 0xFF) as f32;
    let c_b = ((color >> 16) & 0xFF) as f32;
    let target = [c_b - 3.0, c_g - 2.0, c_r - 1.0];
    for i in 0..(w * h) as usize {
        unsafe {
            let px = layer.bits.add(i * 4);
            let d = [
                *px as f32 - 3.0,
                *px.add(1) as f32 - 2.0,
                *px.add(2) as f32 - 1.0,
            ];
            if d[0] == 0.0 && d[1] == 0.0 && d[2] == 0.0 {
                *px = 0;
                *px.add(1) = 0;
                *px.add(2) = 0;
                *px.add(3) = 0;
                continue;
            }
            let mut cover = 0.0f32;
            for k in 0..3 {
                if target[k].abs() > 0.5 {
                    cover = cover.max((d[k] / target[k]).clamp(0.0, 1.0));
                }
            }
            if cover <= 0.0 {
                cover = 1.0;
            }
            // AlphaBlend 的 AC_SRC_ALPHA 要求预乘 Alpha，颜色和 Alpha 一起乘
            let a = (86.0 * cover) as u8;
            *px = ((*px as u16 * 86) / 255) as u8;
            *px.add(1) = ((*px.add(1) as u16 * 86) / 255) as u8;
            *px.add(2) = ((*px.add(2) as u16 * 86) / 255) as u8;
            *px.add(3) = a;
        }
    }
    unsafe {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        AlphaBlend(hdc, min_x, min_y, w, h, layer.dc, 0, 0, w, h, blend);
    }
}

fn draw_mosaic(hdc: HDC, bg: &Dib, a: POINT, b: POINT, ox: i32, oy: i32, scale: f64) {
    let r = norm_area(a, b);
    if r.w < 2 || r.h < 2 {
        return;
    }
    let block = sc(9, scale);
    let tw = (r.w / block).max(1);
    let th = (r.h / block).max(1);
    let Ok(small) = Dib::new(tw, th, None) else {
        return;
    };
    unsafe {
        SetStretchBltMode(small.dc, HALFTONE);
        StretchBlt(small.dc, 0, 0, tw, th, bg.dc, r.x, r.y, r.w, r.h, SRCCOPY);
        SetStretchBltMode(hdc, COLORONCOLOR);
        StretchBlt(
            hdc,
            ox + r.x,
            oy + r.y,
            r.w,
            r.h,
            small.dc,
            0,
            0,
            tw,
            th,
            SRCCOPY,
        );
    }
}

fn alpha_rect(hdc: HDC, area: Area, color: COLORREF, alpha: u8) {
    if area.w <= 0 || area.h <= 0 {
        return;
    }
    let Ok(pixel) = Dib::new(1, 1, None) else {
        return;
    };
    unsafe {
        *pixel.bits = (((color & 0xff) as u16 * alpha as u16) / 255) as u8;
        *pixel.bits.add(1) = ((((color >> 8) & 0xff) as u16 * alpha as u16) / 255) as u8;
        *pixel.bits.add(2) = ((((color >> 16) & 0xff) as u16 * alpha as u16) / 255) as u8;
        *pixel.bits.add(3) = alpha;
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        AlphaBlend(
            hdc, area.x, area.y, area.w, area.h, pixel.dc, 0, 0, 1, 1, blend,
        );
    }
}

fn fill_rect(hdc: HDC, area: Area, color: COLORREF) {
    if area.w <= 0 || area.h <= 0 {
        return;
    }
    unsafe {
        let brush = CreateSolidBrush(color);
        let mut r = area.to_rect();
        FillRect(hdc, &mut r, brush);
        DeleteObject(brush);
    }
}

fn fill_round_rect(hdc: HDC, area: Area, radius: i32, color: COLORREF) {
    let Some(gfx) = Gfx::new(hdc) else { return };
    let Some(path) = gfx.round_path(area, radius as f32) else {
        return;
    };
    gfx.fill_path(path, color);
    unsafe { gdip::GdipDeletePath(path) };
}

fn stroke_round_rect(hdc: HDC, area: Area, radius: i32, color: COLORREF, width: i32) {
    let Some(gfx) = Gfx::new(hdc) else { return };
    let Some(path) = gfx.round_path(area, radius as f32) else {
        return;
    };
    gfx.stroke_path(path, color, width as f32);
    unsafe { gdip::GdipDeletePath(path) };
}

fn fill_ellipse(hdc: HDC, area: Area, color: COLORREF) {
    let Some(gfx) = Gfx::new(hdc) else { return };
    gfx.fill_ellipse(area, color);
}

fn stroke_ellipse(hdc: HDC, area: Area, color: COLORREF, width: i32) {
    let Some(gfx) = Gfx::new(hdc) else { return };
    gfx.stroke_ellipse(area, color, width as f32);
}

static GDIPLUS_TOKEN: OnceLock<usize> = OnceLock::new();

/// GDI+ 只需要在进程里启动一次；失败也不致命，绘制函数会自动退回 GDI。
fn gdiplus_start() {
    GDIPLUS_TOKEN.get_or_init(|| unsafe {
        let input = gdip::GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let mut token: usize = 0;
        if gdip::GdiplusStartup(&mut token, &input, null_mut()) == 0 {
            token
        } else {
            0
        }
    });
}

/// COLORREF（0x00BBGGRR）转 GDI+ 的 ARGB。
fn argb(color: COLORREF) -> u32 {
    let r = color & 0xff;
    let g = (color >> 8) & 0xff;
    let b = (color >> 16) & 0xff;
    0xff00_0000 | (r << 16) | (g << 8) | b
}

/// 一次绘制用的 GDI+ 画布：抗锯齿、半像素对齐，用完自动释放。
struct Gfx(*mut gdip::GpGraphics);

impl Gfx {
    fn new(hdc: HDC) -> Option<Self> {
        gdiplus_start();
        if GDIPLUS_TOKEN.get().copied().unwrap_or(0) == 0 {
            return None;
        }
        let mut g: *mut gdip::GpGraphics = null_mut();
        unsafe {
            if gdip::GdipCreateFromHDC(hdc, &mut g) != 0 || g.is_null() {
                return None;
            }
            gdip::GdipSetSmoothingMode(g, gdip::SmoothingModeAntiAlias);
            gdip::GdipSetPixelOffsetMode(g, gdip::PixelOffsetModeHalf);
        }
        Some(Self(g))
    }

    fn pen(&self, color: COLORREF, width: f32) -> Option<GpPen> {
        let mut pen: *mut gdip::GpPen = null_mut();
        unsafe {
            if gdip::GdipCreatePen1(argb(color), width.max(0.6), gdip::UnitPixel, &mut pen) != 0
                || pen.is_null()
            {
                return None;
            }
            gdip::GdipSetPenLineCap197819(
                pen,
                gdip::LineCapRound,
                gdip::LineCapRound,
                gdip::DashCapFlat,
            );
            gdip::GdipSetPenLineJoin(pen, gdip::LineJoinRound);
        }
        Some(GpPen(pen))
    }

    fn round_path(&self, area: Area, radius: f32) -> Option<*mut gdip::GpPath> {
        let x = area.x as f32;
        let y = area.y as f32;
        let w = area.w as f32;
        let h = area.h as f32;
        let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
        let mut path: *mut gdip::GpPath = null_mut();
        unsafe {
            if gdip::GdipCreatePath(gdip::FillModeAlternate, &mut path) != 0 || path.is_null() {
                return None;
            }
            let d = r * 2.0;
            gdip::GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            gdip::GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            gdip::GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            gdip::GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            gdip::GdipClosePathFigure(path);
        }
        Some(path)
    }

    fn fill_path(&self, path: *mut gdip::GpPath, color: COLORREF) {
        let mut brush: *mut gdip::GpSolidFill = null_mut();
        unsafe {
            if gdip::GdipCreateSolidFill(argb(color), &mut brush) != 0 {
                return;
            }
            gdip::GdipFillPath(self.0, brush as *mut gdip::GpBrush, path);
            gdip::GdipDeleteBrush(brush as *mut gdip::GpBrush);
        }
    }

    fn stroke_path(&self, path: *mut gdip::GpPath, color: COLORREF, width: f32) {
        let Some(pen) = self.pen(color, width) else {
            return;
        };
        unsafe {
            gdip::GdipDrawPath(self.0, pen.0, path);
        }
    }

    fn fill_ellipse(&self, area: Area, color: COLORREF) {
        let mut brush: *mut gdip::GpSolidFill = null_mut();
        unsafe {
            if gdip::GdipCreateSolidFill(argb(color), &mut brush) != 0 {
                return;
            }
            gdip::GdipFillEllipse(
                self.0,
                brush as *mut gdip::GpBrush,
                area.x as f32,
                area.y as f32,
                area.w as f32,
                area.h as f32,
            );
            gdip::GdipDeleteBrush(brush as *mut gdip::GpBrush);
        }
    }

    fn stroke_ellipse(&self, area: Area, color: COLORREF, width: f32) {
        let Some(pen) = self.pen(color, width) else {
            return;
        };
        unsafe {
            gdip::GdipDrawEllipse(
                self.0,
                pen.0,
                area.x as f32,
                area.y as f32,
                area.w as f32,
                area.h as f32,
            );
        }
    }

    /// 描边矩形（抗锯齿）。GDI+ 的笔压在路径中心，所以内缩半个线宽，和原来 GDI 的效果对齐。
    fn stroke_rect(&self, area: Area, color: COLORREF, width: f32) {
        let Some(pen) = self.pen(color, width) else {
            return;
        };
        unsafe {
            // 直角保持直角，别被圆角接头啃掉
            gdip::GdipSetPenLineJoin(pen.0, gdip::LineJoinMiter);
        }
        let half = width / 2.0;
        unsafe {
            gdip::GdipDrawRectangle(
                self.0,
                pen.0,
                area.x as f32 + half,
                area.y as f32 + half,
                (area.w as f32 - width).max(0.0),
                (area.h as f32 - width).max(0.0),
            );
        }
    }

    /// 折线（抗锯齿），画笔和箭头杆都走这里
    fn stroke_lines(&self, points: &[(f64, f64)], color: COLORREF, width: f32) {
        if points.len() < 2 {
            if let Some(&(x, y)) = points.first() {
                self.fill_ellipse(
                    Area {
                        x: x.round() as i32 - (width / 2.0).ceil() as i32,
                        y: y.round() as i32 - (width / 2.0).ceil() as i32,
                        w: width.ceil() as i32,
                        h: width.ceil() as i32,
                    },
                    color,
                );
            }
            return;
        }
        let Some(pen) = self.pen(color, width) else {
            return;
        };
        let v: Vec<gdip::PointF> = points
            .iter()
            .map(|(x, y)| gdip::PointF {
                X: *x as f32,
                Y: *y as f32,
            })
            .collect();
        unsafe {
            gdip::GdipDrawLines(self.0, pen.0, v.as_ptr(), v.len() as i32);
        }
    }

    fn fill_poly(&self, pts: &[(f64, f64)], color: COLORREF) {
        if pts.len() < 3 {
            return;
        }
        let v: Vec<gdip::PointF> = pts
            .iter()
            .map(|(x, y)| gdip::PointF {
                X: *x as f32,
                Y: *y as f32,
            })
            .collect();
        let mut brush: *mut gdip::GpSolidFill = null_mut();
        unsafe {
            if gdip::GdipCreateSolidFill(argb(color), &mut brush) != 0 {
                return;
            }
            gdip::GdipFillPolygon(
                self.0,
                brush as *mut gdip::GpBrush,
                v.as_ptr(),
                v.len() as i32,
                gdip::FillModeAlternate,
            );
            gdip::GdipDeleteBrush(brush as *mut gdip::GpBrush);
        }
    }
}

impl Drop for Gfx {
    fn drop(&mut self) {
        unsafe {
            gdip::GdipDeleteGraphics(self.0);
        }
    }
}

struct GpPen(*mut gdip::GpPen);

impl Drop for GpPen {
    fn drop(&mut self) {
        unsafe {
            gdip::GdipDeletePen(self.0);
        }
    }
}

fn inflated(area: Area, by: i32) -> Area {
    Area {
        x: area.x - by,
        y: area.y - by,
        w: area.w + by * 2,
        h: area.h + by * 2,
    }
}

/// 圆角矩形的软投影：按距离场逐像素算 Alpha，再一次性 AlphaBlend 贴回去。
fn soft_shadow(hdc: HDC, area: Area, radius: i32, blur: i32, alpha: u8) {
    if area.w <= 0 || area.h <= 0 || blur <= 0 {
        return;
    }
    let w = area.w + blur * 2;
    let h = area.h + blur * 2;
    let Ok(dib) = Dib::new(w, h, None) else {
        return;
    };
    let half_w = area.w as f32 / 2.0;
    let half_h = area.h as f32 / 2.0;
    let r = radius as f32;
    let falloff = blur as f32;
    for y in 0..h {
        for x in 0..w {
            let px = x as f32 - blur as f32 - half_w;
            let py = y as f32 - blur as f32 - half_h;
            let qx = px.abs() - (half_w - r);
            let qy = py.abs() - (half_h - r);
            let outside = (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt();
            let distance = outside + qx.max(qy).min(0.0) - r;
            let t = (-distance / falloff).clamp(0.0, 1.0);
            if t <= 0.0 {
                continue;
            }
            let a = (t * t * alpha as f32) as u32;
            if a == 0 {
                continue;
            }
            let idx = (y as usize * w as usize + x as usize) * 4;
            unsafe {
                *dib.bits.add(idx) = ((12 * a) / 255) as u8;
                *dib.bits.add(idx + 1) = ((12 * a) / 255) as u8;
                *dib.bits.add(idx + 2) = ((20 * a) / 255) as u8;
                *dib.bits.add(idx + 3) = a as u8;
            }
        }
    }
    unsafe {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        AlphaBlend(
            hdc,
            area.x - blur,
            area.y - blur,
            w,
            h,
            dib.dc,
            0,
            0,
            w,
            h,
            blend,
        );
    }
}

fn stroke_rect(hdc: HDC, area: Area, color: COLORREF, width: i32) {
    unsafe {
        let pen = CreatePen(PS_SOLID, width, color);
        let old_pen = SelectObject(hdc, pen);
        let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
        Rectangle(hdc, area.x, area.y, area.right(), area.bottom());
        SelectObject(hdc, old_pen);
        SelectObject(hdc, old_brush);
        DeleteObject(pen);
    }
}

fn create_font(height: i32, weight: i32) -> HFONT {
    let face = wide("Microsoft YaHei UI");
    unsafe {
        CreateFontW(
            -height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_SWISS) as u32,
            face.as_ptr(),
        )
    }
}

fn draw_text(
    hdc: HDC,
    text: &str,
    rect: &mut RECT,
    color: COLORREF,
    height: i32,
    weight: i32,
    flags: u32,
) {
    unsafe {
        let font = create_font(height, weight);
        if font.is_null() {
            return;
        }
        let old = SelectObject(hdc, font);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, color);
        let text = wide(text);
        DrawTextW(hdc, text.as_ptr(), -1, rect, flags);
        SelectObject(hdc, old);
        DeleteObject(font);
    }
}

/// 小尺寸白字压深色底时改用灰度抗锯齿，避免 ClearType 的彩色描边。
fn draw_text_aa(
    hdc: HDC,
    text: &str,
    rect: &mut RECT,
    color: COLORREF,
    height: i32,
    weight: i32,
    flags: u32,
) {
    let face = wide("Microsoft YaHei UI");
    unsafe {
        let font = CreateFontW(
            -height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            ANTIALIASED_QUALITY as u32,
            (DEFAULT_PITCH | FF_SWISS) as u32,
            face.as_ptr(),
        );
        if font.is_null() {
            return;
        }
        let old = SelectObject(hdc, font);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, color);
        let text = wide(text);
        DrawTextW(hdc, text.as_ptr(), -1, rect, flags);
        SelectObject(hdc, old);
        DeleteObject(font);
    }
}

fn measure_text(hdc: HDC, text: &str, rect: &mut RECT, height: i32, weight: i32, flags: u32) {
    draw_text(hdc, text, rect, 0, height, weight, flags | DT_CALCRECT);
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as COLORREF) | ((g as COLORREF) << 8) | ((b as COLORREF) << 16)
}

fn show_error(owner: HWND, message: &str) {
    unsafe {
        let text = wide(message);
        let title = wide("原生截图");
        MessageBoxW(owner, text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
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

