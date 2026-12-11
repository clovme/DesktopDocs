//! 几何小工具：`Area`、坐标换算、缩放、光标形状、控制点命中、Shift 约束。

#![allow(unused_imports)] // 兄弟模块统一预导入，个别文件用不到

use super::*;
use super::deliver::*;
use super::gfx::*;
use super::icons::*;
use super::input::*;
use super::ops::*;
use super::paint::*;
use super::pin::*;
use super::session::*;
use super::toolbar::*;
use super::toolbar_view::*;

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Area {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: i32,
    pub(crate) h: i32,
}
impl Area {
    pub(crate) fn right(self) -> i32 {
        self.x + self.w
    }
    pub(crate) fn bottom(self) -> i32 {
        self.y + self.h
    }
    pub(crate) fn valid(self) -> bool {
        self.w >= 8 && self.h >= 8
    }
    pub(crate) fn contains(self, p: POINT) -> bool {
        p.x >= self.x && p.x <= self.right() && p.y >= self.y && p.y <= self.bottom()
    }
    pub(crate) fn to_rect(self) -> RECT {
        RECT {
            left: self.x,
            top: self.y,
            right: self.right(),
            bottom: self.bottom(),
        }
    }
}
pub(crate) fn norm_area(a: POINT, b: POINT) -> Area {
    Area {
        x: a.x.min(b.x),
        y: a.y.min(b.y),
        w: (a.x - b.x).abs(),
        h: (a.y - b.y).abs(),
    }
}
pub(crate) fn cursor_pos() -> POINT {
    let mut p = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut p);
    }
    p
}
pub(crate) fn sc(v: i32, scale: f64) -> i32 {
    (v as f64 * scale).round().max(1.0) as i32
}
pub(crate) fn clamp(v: i32, lo: i32, hi: i32) -> i32 {
    v.max(lo).min(hi.max(lo))
}
pub(crate) fn monitor_at(session: &Session, hwnd: HWND) -> Option<usize> {
    session.monitors.iter().position(|m| m.hwnd == hwnd)
}
pub(crate) fn point_in_monitor(m: &NativeMonitor, p: POINT) -> POINT {
    POINT {
        x: clamp(p.x, m.x, m.x + m.width),
        y: clamp(p.y, m.y, m.y + m.height),
    }
}
pub(crate) fn hit_handle(sel: Area, p: POINT, scale: f64) -> Option<&'static str> {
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
pub(crate) fn handle_cursor(name: &str) -> windows_sys::core::PCWSTR {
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
pub(crate) fn cursor_for(session: &Session, mi: usize, raw: POINT) -> windows_sys::core::PCWSTR {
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
/// 框选时按住 Shift：从起点出发裁一个正方形，边长取鼠标位移里较长的一边，
/// 方向跟着鼠标走，并且不越出当前这块屏。
pub(crate) fn square_selection(start: POINT, p: POINT, m: &NativeMonitor) -> Area {
    let dx = p.x - start.x;
    let dy = p.y - start.y;
    let sx = if dx < 0 { -1 } else { 1 };
    let sy = if dy < 0 { -1 } else { 1 };
    let room_x = if sx > 0 {
        m.x + m.width - start.x
    } else {
        start.x - m.x
    };
    let room_y = if sy > 0 {
        m.y + m.height - start.y
    } else {
        start.y - m.y
    };
    let side = dx
        .abs()
        .max(dy.abs())
        .min(room_x.max(0))
        .min(room_y.max(0));
    Area {
        x: if sx > 0 { start.x } else { start.x - side },
        y: if sy > 0 { start.y } else { start.y - side },
        w: side,
        h: side,
    }
}
/// 按住 Shift 时的约束：矩形 / 椭圆锁成正方形 / 正圆，箭头、画笔、高亮锁成水平或垂直。
/// 结果始终夹在选区里，正方形边长按较短的一边收。
pub(crate) fn constrain_point(tool: Tool, start: POINT, p: POINT, sel: Area) -> POINT {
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
pub(crate) fn inflated(area: Area, by: i32) -> Area {
    Area {
        x: area.x - by,
        y: area.y - by,
        w: area.w + by * 2,
        h: area.h + by * 2,
    }
}

