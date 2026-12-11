//! 覆盖层窗口过程与鼠标 / 键盘输入：框选、拖控制点、标注、快捷键。

#![allow(unused_imports)] // 兄弟模块统一预导入，个别文件用不到

use super::*;
use super::deliver::*;
use super::geom::*;
use super::gfx::*;
use super::icons::*;
use super::ops::*;
use super::paint::*;
use super::pin::*;
use super::session::*;
use super::toolbar::*;
use super::toolbar_view::*;

pub(crate) fn on_mouse_down(hwnd: HWND) {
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
pub(crate) fn shift_held() -> bool {
    unsafe { GetKeyState(VK_SHIFT as i32) < 0 }
}
pub(crate) fn on_mouse_move(hwnd: HWND) {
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
                // 拉新选区时按住 Shift 裁正方形
                "new" => {
                    if shift_held() {
                        square_selection(drag.start, p, m)
                    } else {
                        norm_area(drag.start, p)
                    }
                }
                "move" => Area {
                    x: clamp(o.x + p.x - drag.start.x, m.x, m.x + m.width - o.w),
                    y: clamp(o.y + p.y - drag.start.y, m.y, m.y + m.height - o.h),
                    w: o.w,
                    h: o.h,
                },
                // 拖四角改尺寸时按住 Shift，同样锁成正方形（对角固定不动）
                handle if shift_held() && handle.len() == 2 => {
                    let anchor = POINT {
                        x: if handle.contains('w') { o.right() } else { o.x },
                        y: if handle.contains('n') { o.bottom() } else { o.y },
                    };
                    square_selection(anchor, p, m)
                }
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
pub(crate) fn on_mouse_up() {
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
pub(crate) fn on_double_click() {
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
pub(crate) fn on_key(hwnd: HWND, key: u32) {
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
pub(crate) unsafe extern "system" fn overlay_wndproc(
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

