//! 会话状态：`Session` / `NativeMonitor` / `Tool` / 操作栈，工具切换、撤销重做、线宽记忆。

#![allow(unused_imports)] // 兄弟模块统一预导入，个别文件用不到

use super::*;
use super::deliver::*;
use super::geom::*;
use super::gfx::*;
use super::icons::*;
use super::input::*;
use super::ops::*;
use super::paint::*;
use super::pin::*;
use super::toolbar::*;
use super::toolbar_view::*;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Stage {
    Select,
    Annotate,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Tool {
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
    pub(crate) fn label(self) -> &'static str {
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
    pub(crate) fn digit(index: usize) -> Option<Self> {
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
pub(crate) enum OpKind {
    Shape { end: POINT },
    Stroke { points: Vec<POINT> },
    Text { text: String },
    Note { text: String },
    Number { n: usize },
}
#[derive(Clone)]
pub(crate) struct Op {
    pub(crate) tool: Tool,
    pub(crate) start: POINT,
    pub(crate) kind: OpKind,
    pub(crate) color: COLORREF,
    pub(crate) width: i32,
}
pub(crate) struct Drag {
    pub(crate) kind: &'static str,
    pub(crate) start: POINT,
    pub(crate) origin: Area,
}
pub(crate) struct NativeEditor {
    pub(crate) hwnd: HWND,
    pub(crate) font: HFONT,
    pub(crate) point: POINT,
    pub(crate) kind: Tool,
}
pub(crate) struct NativeMonitor {
    pub(crate) index: usize,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) scale: f64,
    pub(crate) hwnd: HWND,
    pub(crate) bg: Dib,
    pub(crate) back: Dib,
}
impl NativeMonitor {
    pub(crate) fn new(frame: CapturedMonitor) -> Result<Self, String> {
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
pub(crate) struct Session {
    pub(crate) app: AppHandle,
    pub(crate) hidden: bool,
    pub(crate) monitors: Vec<NativeMonitor>,
    pub(crate) stage: Stage,
    pub(crate) selection: Option<Area>,
    pub(crate) selection_monitor: usize,
    pub(crate) default_action: String,
    pub(crate) hover: Option<Hit>,
    pub(crate) hover_at_down: Option<Hit>,
    pub(crate) last_probe: Option<Instant>,
    pub(crate) drag: Option<Drag>,
    pub(crate) tool: Option<Tool>,
    /// 形状族 / 线条族上次选中的工具，用来决定下拉按钮上显示哪个图标
    pub(crate) shape_tool: Tool,
    pub(crate) line_tool: Tool,
    /// 展开中的下拉组下标
    pub(crate) menu: Option<usize>,
    pub(crate) color: COLORREF,
    pub(crate) line_width: i32,
    pub(crate) ops: Vec<Op>,
    pub(crate) redo: Vec<Op>,
    pub(crate) draft: Option<Op>,
    pub(crate) editor: Option<NativeEditor>,
    pub(crate) busy: bool,
    /// 鼠标当前悬停的工具条按钮（屏幕坐标）
    pub(crate) ui_hover: Option<Area>,
}
impl Session {
    pub(crate) fn new(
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
            // 线宽记住上次选的档位（只在进程内存里，重启回到最细）
            line_width: last_width(),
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

    pub(crate) fn show(&self) {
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

    pub(crate) fn monitor(&self, index: usize) -> Option<&NativeMonitor> {
        self.monitors.iter().find(|m| m.index == index)
    }
    pub(crate) fn can_adjust(&self) -> bool {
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
/// 线宽档位存在临时目录里，随程序重启保留；文件被清理掉就回到最细那档。
pub(crate) fn width_state_path() -> std::path::PathBuf {
    std::env::temp_dir().join("desktopdocs-shot-width.txt")
}
pub(crate) fn load_width_once() {
    if WIDTH_LOADED.swap(true, Ordering::Relaxed) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(width_state_path()) else {
        return;
    };
    let Ok(value) = text.trim().parse::<i32>() else {
        return;
    };
    if WIDTHS.contains(&value) {
        LAST_WIDTH.store(value, Ordering::Relaxed);
    }
}
/// 上一轮用过的线宽，落在 WIDTHS 里才认，否则回到最细那档。
pub(crate) fn last_width() -> i32 {
    load_width_once();
    let stored = LAST_WIDTH.load(Ordering::Relaxed);
    if WIDTHS.contains(&stored) {
        stored
    } else {
        WIDTHS[0]
    }
}
/// 记住这档线宽：内存立即生效，顺手落一份到临时文件，写不进去也不影响本轮。
pub(crate) fn remember_width(width: i32) {
    if !WIDTHS.contains(&width) {
        return;
    }
    load_width_once();
    LAST_WIDTH.store(width, Ordering::Relaxed);
    let _ = std::fs::write(width_state_path(), width.to_string());
}
pub(crate) fn begin_annotate(session: &mut Session) {
    session.stage = Stage::Annotate;
    session.hover = None;
    session.ops.clear();
    session.redo.clear();
    session.draft = None;
}
pub(crate) fn set_tool(tool: Option<Tool>) {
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
pub(crate) fn undo() {
    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut() {
            if let Some(op) = session.ops.pop() {
                session.redo.push(op);
            }
        }
    });
    invalidate_all();
}
pub(crate) fn redo() {
    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut() {
            if let Some(op) = session.redo.pop() {
                session.ops.push(op);
            }
        }
    });
    invalidate_all();
}
/// 点工具按钮：正用着的再点一下就取消选择（回到"没有工具"，此时拖选区内部是移动选区），
/// 没在用的直接切过去。
pub(crate) fn toggle_tool(tool: Tool) {
    let active = SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map(|session| session.tool == Some(tool))
            .unwrap_or(false)
    });
    set_tool(if active { None } else { Some(tool) });
}

