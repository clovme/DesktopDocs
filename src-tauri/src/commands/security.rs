use std::fs;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, State};
#[cfg(feature = "sqlcipher")]
use zeroize::Zeroizing;

use crate::cred::{
    CRED_ACCOUNT, CRED_SERVICE, cred_account_legacy, cred_read, cred_seal, cred_seal_as,
};
use crate::db;
#[cfg(feature = "sqlcipher")]
use crate::recovery;
use crate::state::AppState;
use crate::types::VaultProbe;
use crate::util::{read_settings, vault_root, with_lib};

pub(crate) fn probe_db(path: &Path) -> (bool, String, Option<String>) {
    let size = match fs::metadata(path) {
        Ok(m) => m.len(),
        Err(_) => return (false, "none".into(), None),
    };
    if size == 0 {
        return (true, "none".into(), None);
    }
    if db::is_plain_db(path) {
        return (true, "plain".into(), None);
    }
    // 密文库最小的页是 1024 字节；比这还小说明文件是坏的，别硬猜密码
    if size < 1024 {
        return (true, "corrupt".into(), None);
    }
    (true, "encrypted".into(), db::db_salt_of(path))
}

#[tauri::command]
pub(crate) fn vault_probe(
    app: AppHandle,
    state: State<AppState>,
    path: Option<String>,
) -> Result<VaultProbe, String> {
    // 前端可以显式传路径（切换目录时要先判断新目录，不能碰旧库）
    let dir = path.filter(|p| !p.trim().is_empty()).unwrap_or_else(|| {
        state
            .vault
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| read_settings(&app).vault_path.clone())
    });
    let db = if dir.is_empty() {
        PathBuf::new()
    } else {
        PathBuf::from(&dir).join(".desktopdocs").join("library.db")
    };
    let (has_db, db_state, salt) = if dir.is_empty() {
        (false, "none".to_string(), None)
    } else {
        probe_db(&db)
    };
    Ok(VaultProbe {
        path: dir,
        has_db,
        db_state,
        salt,
        sqlcipher: cfg!(feature = "sqlcipher"),
    })
}

/// 用数据库密码打开库（明文库会在这一步被就地加密成密文库）
#[tauri::command]
pub(crate) fn unlock_db(
    app: AppHandle,
    state: State<AppState>,
    password: String,
) -> Result<(), String> {
    if password.is_empty() {
        return Err("数据库密码不能为空".into());
    }
    #[cfg(feature = "sqlcipher")]
    {
        *state.db_pwd.lock().map_err(|e| e.to_string())? = Some(Zeroizing::new(password));
        *state.lib.lock().map_err(|e| e.to_string())? = None;
        if let Err(e) = with_lib(&app, &state, |_| Ok(())) {
            // 口令不对就别留在内存里，否则后面每个命令都会拿错密码反复失败
            *state.db_pwd.lock().map_err(|e| e.to_string())? = None;
            *state.lib.lock().map_err(|e| e.to_string())? = None;
            return Err(e);
        }
        Ok(())
    }
    #[cfg(not(feature = "sqlcipher"))]
    {
        let _ = (app, state);
        Err("当前版本不带数据库加密（SQLCipher），打不开加密的库".into())
    }
}

/// 只校验口令、不进内存：设置页「清除 / 更换数据库密码」前的第一道关
#[tauri::command]
pub(crate) fn verify_db_password(
    app: AppHandle,
    state: State<AppState>,
    password: String,
) -> Result<bool, String> {
    let root = vault_root(&app, &state)?;
    let db = root.join(".desktopdocs").join("library.db");
    Ok(db::verify_file(&db, &password))
}

/// 给明文库加密：跑完这一步，库文件头就变成密文，口令只由你保管
#[tauri::command]
pub(crate) fn encrypt_db(
    app: AppHandle,
    state: State<AppState>,
    password: String,
) -> Result<(), String> {
    if password.is_empty() {
        return Err("数据库密码不能为空".into());
    }
    #[cfg(not(feature = "sqlcipher"))]
    {
        let _ = (app, state, password);
        return Err("当前版本不带数据库加密（SQLCipher），无法加密文档库".into());
    }
    #[cfg(feature = "sqlcipher")]
    {
        let root = vault_root(&app, &state)?;
        let db = root.join(".desktopdocs").join("library.db");
        if db::is_plain_db(&db) {
            *state.lib.lock().map_err(|e| e.to_string())? = None;
            *state.db_pwd.lock().map_err(|e| e.to_string())? = None;
            db::convert_file(&db, None, Some(&password))?;
        }
        // 密码变了，旧恢复密钥包的是旧密码，直接作废
        recovery::remove(&root.join(".desktopdocs"));
        *state.db_pwd.lock().map_err(|e| e.to_string())? = Some(Zeroizing::new(password));
        *state.lib.lock().map_err(|e| e.to_string())? = None;
        with_lib(&app, &state, |_| Ok(()))?;
        Ok(())
    }
}

/// 换数据库密码（加密库 rekey）：先验旧口令，再整库重新加密到新口令。
/// 返回旧恢复密钥是否因此失效（失效了前端要提醒重新生成）。
#[tauri::command]
pub(crate) fn change_db_password(
    app: AppHandle,
    state: State<AppState>,
    old: String,
    new: String,
) -> Result<bool, String> {
    if new.is_empty() {
        return Err("新密码不能为空".into());
    }
    #[cfg(not(feature = "sqlcipher"))]
    {
        let _ = (app, state, old, new);
        return Err("当前版本不带数据库加密（SQLCipher）".into());
    }
    #[cfg(feature = "sqlcipher")]
    {
        let root = vault_root(&app, &state)?;
        let db = root.join(".desktopdocs").join("library.db");
        *state.lib.lock().map_err(|e| e.to_string())? = None;
        *state.db_pwd.lock().map_err(|e| e.to_string())? = None;
        db::convert_file(&db, Some(&old), Some(&new))?;
        // 旧恢复记录包的是旧密码，留着只会误导，直接删掉
        let invalidated = recovery::remove(&root.join(".desktopdocs"));
        *state.db_pwd.lock().map_err(|e| e.to_string())? = Some(Zeroizing::new(new));
        *state.lib.lock().map_err(|e| e.to_string())? = None;
        with_lib(&app, &state, |_| Ok(()))?;
        Ok(invalidated)
    }
}

/// 锁定：关掉连接。有访问密码时口令留在内存（解锁那关要读门锁），
/// 没有访问密码才连口令一起清掉。真正需要重输数据库密码的只有「重启应用」或「换机器」。
#[tauri::command]
pub(crate) fn lock_db(state: State<AppState>, keep_key: Option<bool>) -> Result<(), String> {
    *state.lib.lock().map_err(|e| e.to_string())? = None;
    // 锁屏时把附件预览解出来的明文一并清掉
    crate::util::clean_preview_cache();
    // 锁屏只是把连接关掉。有访问密码时把数据库口令留在内存里，解锁那一关
    // 读门锁（security_get）才能透明地把库重开；否则读不到 security 行，
    // 好密码也会被判成「密码不正确」。没有访问密码才把口令一起丢掉。
    if !keep_key.unwrap_or(false) {
        *state.db_pwd.lock().map_err(|e| e.to_string())? = None;
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn cred_get(app: AppHandle, state: State<AppState>) -> Result<Option<String>, String> {
    let root = vault_root(&app, &state)?;
    if let Some(p) = cred_read(CRED_ACCOUNT, true)? {
        return Ok(Some(p));
    }
    // 老版本用「库路径哈希」当条目名：库一挪位置就自动开不了库，这里搬过来
    let legacy = cred_account_legacy(&root);
    if let Some(p) = cred_read(&legacy, false)? {
        if let Ok(sealed) = cred_seal_as(CRED_ACCOUNT, &p) {
            if let Ok(entry) = keyring::Entry::new(CRED_SERVICE, CRED_ACCOUNT) {
                let _ = entry.set_password(&sealed);
            }
        }
        if let Ok(entry) = keyring::Entry::new(CRED_SERVICE, &legacy) {
            let _ = entry.delete_credential();
        }
        return Ok(Some(p));
    }
    Ok(None)
}

#[tauri::command]
pub(crate) fn cred_set(
    app: AppHandle,
    state: State<AppState>,
    password: String,
) -> Result<(), String> {
    let root = vault_root(&app, &state)?;
    let sealed = cred_seal(&password)?;
    let entry = keyring::Entry::new(CRED_SERVICE, CRED_ACCOUNT).map_err(|e| e.to_string())?;
    entry
        .set_password(&sealed)
        .map_err(|e| format!("写入凭据管理器失败：{e}"))?;
    // 老条目留着会变成「看着记住了、其实开的还是旧库」的坑
    if let Ok(old) = keyring::Entry::new(CRED_SERVICE, &cred_account_legacy(&root)) {
        let _ = old.delete_credential();
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn cred_clear(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let root = vault_root(&app, &state)?;
    for account in [CRED_ACCOUNT.to_string(), cred_account_legacy(&root)] {
        let entry = keyring::Entry::new(CRED_SERVICE, &account).map_err(|e| e.to_string())?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => return Err(format!("清除凭据失败：{e}")),
        }
    }
    Ok(())
}

/* --------------------------- 门锁（访问密码 / 密保，存在库内） --------------------------- */

#[tauri::command]
pub(crate) fn security_get(
    app: AppHandle,
    state: State<AppState>,
) -> Result<Option<db::Security>, String> {
    with_lib(&app, &state, |l| Ok(l.security_get()))
}

#[tauri::command]
pub(crate) fn security_set(
    app: AppHandle,
    state: State<AppState>,
    security: db::Security,
) -> Result<(), String> {
    with_lib(&app, &state, |l| l.security_set(&security))
}
