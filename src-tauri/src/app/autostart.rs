/* ------------------------------ 开机自启 ------------------------------ */

#[cfg(windows)]
const AUTOSTART_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const AUTOSTART_NAME: &str = "DesktopDocs";

/// reg.exe 走无窗口模式，避免设置页点一下闪一个黑框
#[cfg(windows)]
pub(crate) fn reg_command() -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new("reg");
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd
}

#[cfg(windows)]
pub(crate) fn autostart_exe() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("找不到程序路径：{e}"))?;
    Ok(format!("\"{}\"", exe.display()))
}

/// 当前这台电脑是不是已经登记了开机自启（还要求登记的是现在这个 exe）
#[tauri::command]
pub(crate) fn autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        let Ok(out) = reg_command()
            .args(["query", AUTOSTART_KEY, "/v", AUTOSTART_NAME])
            .output()
        else {
            return false;
        };
        if !out.status.success() {
            return false;
        }
        let Ok(exe) = autostart_exe() else {
            return false;
        };
        String::from_utf8_lossy(&out.stdout)
            .to_lowercase()
            .contains(&exe.to_lowercase())
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[tauri::command]
pub(crate) fn set_autostart(enabled: bool) -> Result<bool, String> {
    #[cfg(windows)]
    {
        if enabled {
            let exe = autostart_exe()?;
            let out = reg_command()
                .args([
                    "add",
                    AUTOSTART_KEY,
                    "/v",
                    AUTOSTART_NAME,
                    "/t",
                    "REG_SZ",
                    "/d",
                    exe.as_str(),
                    "/f",
                ])
                .output()
                .map_err(|e| format!("写注册表失败：{e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "写注册表失败：{}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        } else {
            // 值不存在时 reg delete 会返回非 0，这里直接忽略：目标就是「没有这个启动项」
            let _ = reg_command()
                .args(["delete", AUTOSTART_KEY, "/v", AUTOSTART_NAME, "/f"])
                .output();
        }
        Ok(enabled)
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("这个平台还没有接开机自启".into())
    }
}
