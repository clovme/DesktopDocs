// 光标下的窗口：Windows 专用的一小片 unsafe。
//
// 不用 xcap 的窗口列表：它是 EnumWindows 的原生顺序，实测不是严格 Z 序
//（豆包窗口压在 Edge 上面，却排在它后面）。这里自己按 Z 序枚举，取第一个把点包住的
// 顶层窗口，再用 DWM 的 EXTENDED_FRAME_BOUNDS 修正阴影多出来的那圈边框。
//
// 非 Windows：返回 None，覆盖层退化成纯框选（功能不少，只是少了整窗吸附）。

use serde::Serialize;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub title: String,
}

#[cfg(windows)]
pub fn cursor_pos() -> (i32, i32) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut p) != 0 {
            (p.x, p.y)
        } else {
            (0, 0)
        }
    }
}

#[cfg(not(windows))]
pub fn cursor_pos() -> (i32, i32) {
    (0, 0)
}

/// 开关某个窗口的 DWM 过渡动画。隐藏宿主主窗口前关掉，否则合成器会把它淡出
/// 描一帧，冻结帧里就留下半透明的自己。
#[cfg(windows)]
pub fn set_transitions(win: &tauri::WebviewWindow, enabled: bool) {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED,
    };
    let Ok(h) = win.hwnd() else { return };
    let value: i32 = if enabled { 0 } else { 1 };
    unsafe {
        DwmSetWindowAttribute(
            h.0 as *mut core::ffi::c_void,
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            &value as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(windows))]
pub fn set_transitions(_win: &tauri::WebviewWindow, _enabled: bool) {}

#[cfg(windows)]
pub fn window_at(px: i32, py: i32) -> Option<Hit> {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowRect, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible,
    };

    struct Ctx {
        pid: u32,
        x: i32,
        y: i32,
        hit: Option<HWND>,
    }

    unsafe extern "system" fn callback(hwnd: HWND, lparam: isize) -> i32 {
        // edition 2024：unsafe fn 里也得显式开 unsafe 块
        unsafe {
            let ctx = &mut *(lparam as *mut Ctx);
            if ctx.hit.is_some() {
                return 0;
            }
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return 1;
            }

            // 自己家的窗口（主窗口、截图覆盖层）永远不算「目标窗口」
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == ctx.pid {
                return 1;
            }

            // 桌面、任务栏、开始菜单这些系统壳层不值得当成窗口高亮
            let mut buf = [0u16; 64];
            let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if n > 0 {
                let class = String::from_utf16_lossy(&buf[..n as usize]);
                const SKIP: [&str; 6] = [
                    "Progman",
                    "WorkerW",
                    "Shell_TrayWnd",
                    "Shell_SecondaryTrayWnd",
                    "Windows.UI.Core.CoreWindow",
                    "ForegroundStaging",
                ];
                if SKIP.contains(&class.as_str()) {
                    return 1;
                }
            }

            // UWP 的幽灵窗口：不可见但还挂在 Z 序里
            let mut cloaked: u32 = 0;
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                &mut cloaked as *mut u32 as *mut _,
                std::mem::size_of::<u32>() as u32,
            );
            if cloaked != 0 {
                return 1;
            }

            // DWM 的真实边框：GetWindowRect 会把阴影多算一圈
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let ok = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                &mut r as *mut RECT as *mut _,
                std::mem::size_of::<RECT>() as u32,
            );
            if ok != 0 {
                let mut raw = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(hwnd, &mut raw) == 0 {
                    return 1;
                }
                r = raw;
            }

            let (w, h) = ((r.right - r.left) as i32, (r.bottom - r.top) as i32);
            if w < 24 || h < 24 {
                return 1;
            }
            if ctx.x < r.left || ctx.x >= r.right || ctx.y < r.top || ctx.y >= r.bottom {
                return 1;
            }
            ctx.hit = Some(hwnd);
            0
        }
    }

    let mut ctx = Ctx {
        pid: std::process::id(),
        x: px,
        y: py,
        hit: None,
    };
    unsafe {
        EnumWindows(Some(callback), &mut ctx as *mut Ctx as isize);
        let hwnd = ctx.hit?;

        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            &mut r as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );
        if ok != 0 {
            if GetWindowRect(hwnd, &mut r) == 0 {
                return None;
            }
        }

        let title = window_title(hwnd);

        Some(Hit {
            x: r.left,
            y: r.top,
            w: (r.right - r.left).max(1) as u32,
            h: (r.bottom - r.top).max(1) as u32,
            title,
        })
    }
}

#[cfg(not(windows))]
pub fn window_at(_px: i32, _py: i32) -> Option<Hit> {
    None
}

/// 取窗口标题。
///
/// 不用 GetWindowTextW：它跨进程发 WM_GETTEXT 且没有超时，目标程序一旦卡住，
/// 调用方就跟着卡死（实测拖框选时把整个界面拖僵过）。改成带超时的
/// SendMessageTimeoutW + SMTO_ABORTIFHUNG，最多等 120ms，拿不到就当空标题。
#[cfg(windows)]
fn window_title(hwnd: windows_sys::Win32::Foundation::HWND) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK, WM_GETTEXT,
    };

    let mut buf = [0u16; 512];
    let mut got: usize = 0;
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_GETTEXT,
            buf.len(),
            buf.as_mut_ptr() as isize,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            120,
            &mut got,
        )
    };
    if ok == 0 || got == 0 {
        return String::new();
    }
    let n = got.min(buf.len());
    String::from_utf16_lossy(&buf[..n])
        .trim_end_matches('\0')
        .to_string()
}