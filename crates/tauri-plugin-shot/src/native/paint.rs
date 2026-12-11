//! 覆盖层画面：底图、选区蒙层、控制点、取色放大镜。

#![allow(unused_imports)] // 兄弟模块统一预导入，个别文件用不到

use super::*;
use super::deliver::*;
use super::geom::*;
use super::gfx::*;
use super::icons::*;
use super::input::*;
use super::ops::*;
use super::pin::*;
use super::session::*;
use super::toolbar::*;
use super::toolbar_view::*;

pub(crate) fn paint_window(hwnd: HWND) {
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
pub(crate) fn draw_handles(hdc: HDC, sel: Area, scale: f64) {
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
pub(crate) fn draw_loupe(hdc: HDC, bg: &Dib, local: POINT, screen: POINT, scale: f64) {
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

