//! GDI / GDI+ 基础设施：`Dib` 位图缓冲、`Gfx` 抗锯齿画布、填充描边、字体与文字。

#![allow(unused_imports)] // 兄弟模块统一预导入，个别文件用不到

use super::*;
use super::deliver::*;
use super::geom::*;
use super::icons::*;
use super::input::*;
use super::ops::*;
use super::paint::*;
use super::pin::*;
use super::session::*;
use super::toolbar::*;
use super::toolbar_view::*;

pub(crate) struct Dib {
    pub(crate) dc: HDC,
    pub(crate) bmp: HBITMAP,
    pub(crate) old: HGDIOBJ,
    pub(crate) bits: *mut u8,
    pub(crate) width: i32,
    pub(crate) height: i32,
}
impl Dib {
    pub(crate) fn new(width: i32, height: i32, bgra: Option<&[u8]>) -> Result<Self, String> {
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

    pub(crate) fn bytes(&self) -> &[u8] {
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
pub(crate) fn alpha_rect(hdc: HDC, area: Area, color: COLORREF, alpha: u8) {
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
pub(crate) fn fill_rect(hdc: HDC, area: Area, color: COLORREF) {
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
pub(crate) fn fill_round_rect(hdc: HDC, area: Area, radius: i32, color: COLORREF) {
    let Some(gfx) = Gfx::new(hdc) else { return };
    let Some(path) = gfx.round_path(area, radius as f32) else {
        return;
    };
    gfx.fill_path(path, color);
    unsafe { gdip::GdipDeletePath(path) };
}
pub(crate) fn stroke_round_rect(hdc: HDC, area: Area, radius: i32, color: COLORREF, width: i32) {
    let Some(gfx) = Gfx::new(hdc) else { return };
    let Some(path) = gfx.round_path(area, radius as f32) else {
        return;
    };
    gfx.stroke_path(path, color, width as f32);
    unsafe { gdip::GdipDeletePath(path) };
}
pub(crate) fn fill_ellipse(hdc: HDC, area: Area, color: COLORREF) {
    let Some(gfx) = Gfx::new(hdc) else { return };
    gfx.fill_ellipse(area, color);
}
pub(crate) fn stroke_ellipse(hdc: HDC, area: Area, color: COLORREF, width: i32) {
    let Some(gfx) = Gfx::new(hdc) else { return };
    gfx.stroke_ellipse(area, color, width as f32);
}
pub(crate) static GDIPLUS_TOKEN: OnceLock<usize> = OnceLock::new();
/// GDI+ 只需要在进程里启动一次；失败也不致命，绘制函数会自动退回 GDI。
pub(crate) fn gdiplus_start() {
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
pub(crate) fn argb(color: COLORREF) -> u32 {
    let r = color & 0xff;
    let g = (color >> 8) & 0xff;
    let b = (color >> 16) & 0xff;
    0xff00_0000 | (r << 16) | (g << 8) | b
}
/// 一次绘制用的 GDI+ 画布：抗锯齿、半像素对齐，用完自动释放。
pub(crate) struct Gfx(pub(crate) *mut gdip::GpGraphics);
impl Gfx {
    pub(crate) fn new(hdc: HDC) -> Option<Self> {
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

    pub(crate) fn pen(&self, color: COLORREF, width: f32) -> Option<GpPen> {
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

    pub(crate) fn round_path(&self, area: Area, radius: f32) -> Option<*mut gdip::GpPath> {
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

    pub(crate) fn fill_path(&self, path: *mut gdip::GpPath, color: COLORREF) {
        let mut brush: *mut gdip::GpSolidFill = null_mut();
        unsafe {
            if gdip::GdipCreateSolidFill(argb(color), &mut brush) != 0 {
                return;
            }
            gdip::GdipFillPath(self.0, brush as *mut gdip::GpBrush, path);
            gdip::GdipDeleteBrush(brush as *mut gdip::GpBrush);
        }
    }

    pub(crate) fn stroke_path(&self, path: *mut gdip::GpPath, color: COLORREF, width: f32) {
        let Some(pen) = self.pen(color, width) else {
            return;
        };
        unsafe {
            gdip::GdipDrawPath(self.0, pen.0, path);
        }
    }

    pub(crate) fn fill_ellipse(&self, area: Area, color: COLORREF) {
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

    pub(crate) fn stroke_ellipse(&self, area: Area, color: COLORREF, width: f32) {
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
    pub(crate) fn stroke_rect(&self, area: Area, color: COLORREF, width: f32) {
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
    pub(crate) fn stroke_lines(&self, points: &[(f64, f64)], color: COLORREF, width: f32) {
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

    pub(crate) fn fill_poly(&self, pts: &[(f64, f64)], color: COLORREF) {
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
pub(crate) struct GpPen(pub(crate) *mut gdip::GpPen);
impl Drop for GpPen {
    fn drop(&mut self) {
        unsafe {
            gdip::GdipDeletePen(self.0);
        }
    }
}
/// 圆角矩形的软投影：按距离场逐像素算 Alpha，再一次性 AlphaBlend 贴回去。
pub(crate) fn soft_shadow(hdc: HDC, area: Area, radius: i32, blur: i32, alpha: u8) {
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
pub(crate) fn stroke_rect(hdc: HDC, area: Area, color: COLORREF, width: i32) {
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
pub(crate) fn create_font(height: i32, weight: i32) -> HFONT {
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
pub(crate) fn draw_text(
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
pub(crate) fn draw_text_aa(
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
pub(crate) fn measure_text(hdc: HDC, text: &str, rect: &mut RECT, height: i32, weight: i32, flags: u32) {
    draw_text(hdc, text, rect, 0, height, weight, flags | DT_CALCRECT);
}
pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as COLORREF) | ((g as COLORREF) << 8) | ((b as COLORREF) << 16)
}
pub(crate) fn show_error(owner: HWND, message: &str) {
    unsafe {
        let text = wide(message);
        let title = wide("原生截图");
        MessageBoxW(owner, text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}


