//! 标注绘制：矩形、椭圆、箭头、画笔、高亮、马赛克。

#![allow(unused_imports)] // 兄弟模块统一预导入，个别文件用不到

use super::*;
use super::deliver::*;
use super::geom::*;
use super::gfx::*;
use super::icons::*;
use super::input::*;
use super::paint::*;
use super::pin::*;
use super::session::*;
use super::toolbar::*;
use super::toolbar_view::*;

pub(crate) fn draw_op(hdc: HDC, bg: &Dib, op: &Op, ox: i32, oy: i32, scale: f64) {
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
pub(crate) fn draw_arrow(hdc: HDC, p: POINT, q: POINT, color: COLORREF, width: i32, scale: f64) {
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
pub(crate) fn draw_polyline_aa(hdc: HDC, points: &[POINT], color: COLORREF, width: i32) {
    let Some(gfx) = Gfx::new(hdc) else { return };
    let pts: Vec<(f64, f64)> = points.iter().map(|p| (p.x as f64, p.y as f64)).collect();
    gfx.stroke_lines(&pts, color, width as f32);
}
pub(crate) fn draw_highlight(hdc: HDC, points: &[POINT], color: COLORREF, width: i32) {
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
pub(crate) fn draw_mosaic(hdc: HDC, bg: &Dib, a: POINT, b: POINT, ox: i32, oy: i32, scale: f64) {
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

