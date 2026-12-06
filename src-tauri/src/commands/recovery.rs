//! 恢复密钥相关命令：开启 / 重新生成 / 关闭 / 忘记密码时重置。

use std::path::PathBuf;

use tauri::{AppHandle, State};

use crate::db;
use crate::recovery;
use crate::state::AppState;
use crate::util::vault_root;
#[cfg(feature = "sqlcipher")]
use crate::util::with_lib;

#[cfg(feature = "sqlcipher")]
use zeroize::Zeroizing;

fn data_dir(app: &AppHandle, state: &State<AppState>) -> Result<PathBuf, String> {
    Ok(vault_root(app, state)?.join(".desktopdocs"))
}

/// 校验当前数据库密码，并返回 .desktopdocs 目录。
/// 恢复密钥包的是「当前数据库密码」，所以开启前必须先证明自己知道它。
fn prepare(app: &AppHandle, state: &State<AppState>, password: &str) -> Result<PathBuf, String> {
    if password.is_empty() {
        return Err("先输入当前数据库密码".into());
    }
    let root = vault_root(app, state)?;
    let db_path = root.join(".desktopdocs").join("library.db");
    if db::is_plain_db(&db_path) {
        return Err("这个库还没加密，先设置数据库密码再生成恢复密钥".into());
    }
    if !db::verify_file(&db_path, password) {
        return Err("数据库密码不对".into());
    }
    Ok(root.join(".desktopdocs"))
}

#[tauri::command]
pub(crate) fn recovery_status(
    app: AppHandle,
    state: State<AppState>,
) -> Result<recovery::RecoveryStatus, String> {
    Ok(recovery::status(&data_dir(&app, &state)?))
}

#[tauri::command]
pub(crate) fn recovery_enable(
    app: AppHandle,
    state: State<AppState>,
    password: String,
) -> Result<recovery::RecoverySecret, String> {
    let dir = prepare(&app, &state, &password)?;
    let (key, bytes) = recovery::generate();
    let file = recovery::seal(&password, &bytes)?;
    recovery::save(&dir, &file)?;
    Ok(recovery::RecoverySecret {
        key,
        created: file.created(),
    })
}

/// 重新生成：旧密钥立刻作废，返回新的密钥（只返回这一次）
#[tauri::command]
pub(crate) fn recovery_regenerate(
    app: AppHandle,
    state: State<AppState>,
    password: String,
) -> Result<recovery::RecoverySecret, String> {
    recovery_enable(app, state, password)
}

#[tauri::command]
pub(crate) fn recovery_disable(
    app: AppHandle,
    state: State<AppState>,
    password: String,
) -> Result<(), String> {
    let dir = prepare(&app, &state, &password)?;
    recovery::remove(&dir);
    Ok(())
}

/// 忘记数据库密码：用恢复密钥解出旧密码 → 整库 rekey → 生成新恢复密钥并返回
#[tauri::command]
pub(crate) fn recovery_unlock(
    app: AppHandle,
    state: State<AppState>,
    key: String,
    new_password: String,
) -> Result<recovery::RecoverySecret, String> {
    if new_password.len() < 8 {
        return Err("新数据库密码至少 8 位".into());
    }
    #[cfg(not(feature = "sqlcipher"))]
    {
        let _ = (app, state, key, new_password);
        return Err("当前版本不带数据库加密（SQLCipher）".into());
    }
    #[cfg(feature = "sqlcipher")]
    {
        let dir = data_dir(&app, &state)?;
        let db_path = dir.join("library.db");
        let file = recovery::load(&dir).ok_or_else(|| "这个库没有开启恢复密钥".to_string())?;
        let bytes = recovery::normalize_key(&key)?;
        let old = recovery::open_password(&file, &bytes)?;

        *state.lib.lock().map_err(|e| e.to_string())? = None;
        *state.db_pwd.lock().map_err(|e| e.to_string())? = None;
        db::convert_file(&db_path, Some(old.as_str()), Some(&new_password))?;
        *state.db_pwd.lock().map_err(|e| e.to_string())? = Some(Zeroizing::new(new_password.clone()));
        *state.lib.lock().map_err(|e| e.to_string())? = None;

        // 按约定：用过一次恢复密钥就换新的。
        // 先把旧记录删掉再写新的：即使写失败，也不会留下包着旧密码的记录。
        recovery::remove(&dir);
        let (new_key, new_bytes) = recovery::generate();
        let new_file = recovery::seal(&new_password, &new_bytes)?;
        recovery::save(&dir, &new_file)
            .map_err(|e| format!("密码已重置，但新恢复密钥保存失败：{e}"))?;

        with_lib(&app, &state, |_| Ok(()))
            .map_err(|e| format!("密码已重置，但库连接失败：{e}"))?;
        Ok(recovery::RecoverySecret {
            key: new_key,
            created: new_file.created(),
        })
    }
}
