use tauri::AppHandle;

use crate::util::read_settings;

/// 重新注册全部全局快捷键：显示 / 隐藏 + 截图。
/// 注意不能各自 unregister_all，否则后注册的会把先前那条清掉。
pub(crate) fn register_hotkeys(app: &AppHandle, toggle: &str, shot: &str) -> Result<(), String> {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
    let _ = app.global_shortcut().unregister_all();
    for accel in [toggle, shot] {
        let a = accel.trim();
        if a.is_empty() {
            continue;
        }
        let sc = a
            .parse::<Shortcut>()
            .map_err(|e| format!("快捷键格式不对（{a}）：{e}"))?;
        app.global_shortcut()
            .register(sc)
            .map_err(|e| format!("注册失败（{a} 可能已被别的程序占用）：{e}"))?;
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn set_toggle_hotkey(app: AppHandle, accel: String) -> Result<bool, String> {
    let s = read_settings(&app);
    let a = accel.trim().to_string();
    if !a.is_empty() && a == s.hotkey_shot.trim() {
        return Err("这个组合已经留给截图了，换一个".into());
    }
    if let Err(e) = register_hotkeys(&app, &a, &s.hotkey_shot) {
        // 注册失败就把现场恢复成原来的两条，别让用户白丢一个快捷键
        let _ = register_hotkeys(&app, &s.hotkey_toggle, &s.hotkey_shot);
        return Err(e);
    }
    Ok(!a.is_empty())
}

/// 截图快捷键单独改：同样要连显示 / 隐藏那条一起重注册
#[tauri::command]
pub(crate) fn set_shot_hotkey(app: AppHandle, accel: String) -> Result<bool, String> {
    let s = read_settings(&app);
    let a = accel.trim().to_string();
    if !a.is_empty() && a == s.hotkey_toggle.trim() {
        return Err("这个组合已经给显示 / 隐藏用了，换一个".into());
    }
    if let Err(e) = register_hotkeys(&app, &s.hotkey_toggle, &a) {
        let _ = register_hotkeys(&app, &s.hotkey_toggle, &s.hotkey_shot);
        return Err(e);
    }
    Ok(!a.is_empty())
}
