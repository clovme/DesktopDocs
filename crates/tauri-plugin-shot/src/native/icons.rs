//! 图标绘制：`IconPen` 描边笔、`draw_icon` 以及圆弧采样等细节。

#![allow(unused_imports)] // 兄弟模块统一预导入，个别文件用不到

use super::*;
use super::deliver::*;
use super::geom::*;
use super::gfx::*;
use super::input::*;
use super::ops::*;
use super::paint::*;
use super::pin::*;
use super::session::*;
use super::toolbar::*;
use super::toolbar_view::*;

/// 24×24 视图框里的描边图标；走 GDI+，线条才有抗锯齿，不会出现毛边。
pub(crate) struct IconPen {
    pub(crate) gfx: Gfx,
    pub(crate) pen: GpPen,
    pub(crate) color: COLORREF,
    pub(crate) ox: f32,
    pub(crate) oy: f32,
    pub(crate) k: f32,
}
impl IconPen {
    pub(crate) fn new(hdc: HDC, area: Area, color: COLORREF, width: f64, scale: f64) -> Option<Self> {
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

    pub(crate) fn color(&self) -> COLORREF {
        self.color
    }

    pub(crate) fn p(&self, x: f64, y: f64) -> (f32, f32) {
        (self.ox + x as f32 * self.k, self.oy + y as f32 * self.k)
    }

    pub(crate) fn line(&self, a: (f64, f64), b: (f64, f64)) {
        let (x1, y1) = self.p(a.0, a.1);
        let (x2, y2) = self.p(b.0, b.1);
        unsafe {
            gdip::GdipDrawLine(self.gfx.0, self.pen.0, x1, y1, x2, y2);
        }
    }

    pub(crate) fn poly(&self, pts: &[(f64, f64)]) {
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
    pub(crate) fn bezier(&self, pts: &[(f64, f64)]) {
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

    pub(crate) fn round_rect(&self, x: f64, y: f64, w: f64, h: f64, radius: f64) {
        let area = self.area_of(x, y, w, h);
        if let Some(path) = self.gfx.round_path(area, radius as f32 * self.k) {
            unsafe {
                gdip::GdipDrawPath(self.gfx.0, self.pen.0, path);
                gdip::GdipDeletePath(path);
            }
        }
    }

    pub(crate) fn ellipse(&self, cx: f64, cy: f64, rx: f64, ry: f64) {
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

    pub(crate) fn fill_poly(&self, pts: &[(f64, f64)], color: COLORREF) {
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

    pub(crate) fn fill_round_rect(&self, x: f64, y: f64, w: f64, h: f64, radius: f64, color: COLORREF) {
        let area = self.area_of(x, y, w, h);
        if let Some(path) = self.gfx.round_path(area, radius as f32 * self.k) {
            self.gfx.fill_path(path, color);
            unsafe {
                gdip::GdipDeletePath(path);
            }
        }
    }

    pub(crate) fn area_of(&self, x: f64, y: f64, w: f64, h: f64) -> Area {
        let (px, py) = self.p(x, y);
        Area {
            x: px.round() as i32,
            y: py.round() as i32,
            w: (w as f32 * self.k).round() as i32,
            h: (h as f32 * self.k).round() as i32,
        }
    }
}
pub(crate) fn arc_points(cx: f64, cy: f64, r: f64, from: f64, to: f64, steps: usize) -> Vec<(f64, f64)> {
    (0..=steps)
        .map(|i| {
            let a = (from + (to - from) * i as f64 / steps as f64).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}
/// t 为 0 时返回 a，为 1 时返回 b。
pub(crate) fn mix(a: COLORREF, b: COLORREF, t: f64) -> COLORREF {
    let channel = |shift: u32| {
        let av = ((a >> shift) & 0xff) as f64;
        let bv = ((b >> shift) & 0xff) as f64;
        (((av + (bv - av) * t).round().clamp(0.0, 255.0)) as u32) << shift
    };
    channel(0) | channel(8) | channel(16)
}
pub(crate) fn draw_icon(hdc: HDC, icon: Icon, area: Area, color: COLORREF, width: f64, scale: f64) {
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

