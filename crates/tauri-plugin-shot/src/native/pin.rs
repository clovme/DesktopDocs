//! 置顶贴图：独立小窗口的创建、绘制、拖动、缩放、关闭。
//!
//! 截图完成后把画面钉在桌面上，可以拖动、滚轮缩放、右键关掉。它属于独立的
//! 窗口组，不跟截图会话一起销毁，方便一边看一边干活。

#![allow(unused_imports)] // 兄弟模块统一预导入，个别文件用不到

use super::*;
use super::deliver::*;
use super::geom::*;
use super::gfx::*;
use super::icons::*;
use super::input::*;
use super::ops::*;
use super::paint::*;
use super::session::*;
use super::toolbar::*;
use super::toolbar_view::*;

pub(crate) struct Pin {
    pub(crate) hwnd: HWND,
    /// 原始像素，双击复制 / 重新缩放都用它
    pub(crate) image: RgbaImage,
    pub(crate) src: Dib,
    pub(crate) zoom: f64,
    pub(crate) hover: bool,
    /// 拖动中：(按下时的屏幕光标, 窗口左上角)
    pub(crate) press: Option<(POINT, i32, i32)>,
}
pub(crate) const PIN_BORDER: COLORREF = rgb(148, 146, 160);
pub(crate) const PIN_CLOSE_BG: COLORREF = rgb(28, 27, 36);
pub(crate) const PIN_MIN_ZOOM: f64 = 0.15;
pub(crate) const PIN_MAX_ZOOM: f64 = 4.0;
pub(crate) fn virtual_screen() -> Area {
    unsafe {
        Area {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}
pub(crate) fn pin_size(image: &RgbaImage, zoom: f64) -> (i32, i32) {
    let w = (image.width() as f64 * zoom).round().max(24.0);
    let h = (image.height() as f64 * zoom).round().max(24.0);
    (w as i32, h as i32)
}
/// 把窗口左上角限制在虚拟桌面里，别让贴图跑到屏幕外面找不回来。
pub(crate) fn pin_position(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    let vs = virtual_screen();
    let min_x = vs.x + 4;
    let min_y = vs.y + 4;
    let max_x = vs.right() - w - 4;
    let max_y = vs.bottom() - h - 4;
    (clamp(x, min_x, max_x), clamp(y, min_y, max_y))
}
pub(crate) fn pin_with<R>(hwnd: HWND, f: impl FnOnce(&mut Pin) -> R) -> Option<R> {
    PINS.with(|p| p.borrow_mut().iter_mut().find(|v| v.hwnd == hwnd).map(f))
}
pub(crate) fn set_pins_visible(visible: bool) {
    PINS.with(|p| {
        for pin in p.borrow().iter() {
            unsafe {
                ShowWindow(pin.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    });
}
pub(crate) fn close_pin(hwnd: HWND) {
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
pub(crate) fn pin_selection() {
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
pub(crate) fn create_pin(image: RgbaImage, at: POINT) -> Result<(), String> {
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
pub(crate) fn pin_close_area(w: i32, _h: i32) -> Area {
    let s = 20;
    Area {
        x: w - s - 7,
        y: 7,
        w: s,
        h: s,
    }
}
pub(crate) fn paint_pin(hwnd: HWND) {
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
pub(crate) fn pin_zoom(hwnd: HWND, delta: i32) {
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
pub(crate) fn pin_mouse_move(hwnd: HWND) {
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
pub(crate) unsafe extern "system" fn pin_wndproc(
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

