//! 结果交付：合成、复制/另存/插入、文字与便签输入框。

#![allow(unused_imports)] // 兄弟模块统一预导入，个别文件用不到

use super::*;
use super::geom::*;
use super::gfx::*;
use super::icons::*;
use super::input::*;
use super::ops::*;
use super::paint::*;
use super::pin::*;
use super::session::*;
use super::toolbar::*;
use super::toolbar_view::*;

pub(crate) fn deliver_default() {
    let action = SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map(|session| session.default_action.clone())
    });
    if let Some(action) = action {
        deliver(&action);
    }
}
pub(crate) fn compose() -> Result<RgbaImage, String> {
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
pub(crate) fn set_overlay_visibility(visible: bool) {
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
pub(crate) fn deliver(action: &str) {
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
pub(crate) fn copy_image_to_clipboard(image: &RgbaImage) -> Result<(), String> {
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
pub(crate) fn encode_png(image: RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| format!("截图编码失败：{e}"))?;
    Ok(out.into_inner())
}
pub(crate) fn suggested_name() -> String {
    unsafe {
        let mut st = zeroed();
        GetLocalTime(&mut st);
        format!(
            "截图 {:04}-{:02}-{:02} {:02}-{:02}-{:02}.png",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
        )
    }
}
pub(crate) fn save_dialog(owner: HWND, suggested: &str) -> Option<String> {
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
pub(crate) fn open_editor(parent: HWND, monitor_index: usize, point: POINT, kind: Tool) {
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
pub(crate) unsafe extern "system" fn edit_subclass(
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
pub(crate) fn commit_editor(cancelled: bool) {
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

