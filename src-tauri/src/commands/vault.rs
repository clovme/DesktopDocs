use std::fs;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, State};

use crate::db;
use crate::docfile;
use crate::state::{AppState, reset_refs};
use crate::types::{DataDirs, TreeNode, VaultStats};
use crate::util::{
    documents_dir, ensure_vault, read_settings, safe_join, vault_root, with_lib, write_settings,
};

#[tauri::command]
pub(crate) fn default_vault_path(app: AppHandle) -> String {
    let base = app
        .path()
        .document_dir()
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("DesktopDocs").to_string_lossy().to_string()
}

#[tauri::command]
pub(crate) fn data_dirs(app: AppHandle) -> DataDirs {
    DataDirs {
        documents: documents_dir(&app).to_string_lossy().to_string(),
    }
}

/// 把根目录建好。只建根目录——走 git 克隆时，目标必须是空的
#[tauri::command]
pub(crate) fn prepare_data_dir(app: AppHandle, _location: String) -> Result<String, String> {
    let dir = documents_dir(&app);
    fs::create_dir_all(&dir).map_err(|e| format!("创建数据文件夹失败：{e}"))?;
    Ok(dir.to_string_lossy().to_string())
}

#[tauri::command]
pub(crate) fn open_vault(
    app: AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<(), String> {
    let root = PathBuf::from(&path);
    ensure_vault(&root)?;
    // 记一下原来是哪个库：重新装界面时也会走这里（路径没变，口令必须留着）
    #[cfg(feature = "sqlcipher")]
    let prev = state.vault.lock().map_err(|e| e.to_string())?.clone();
    *state.vault.lock().map_err(|e| e.to_string())? = Some(root.clone());
    // 换库：丢掉旧连接，下次访问时打开新库（库为空则自动迁移磁盘内容）
    *state.lib.lock().map_err(|e| e.to_string())? = None;
    // 加密版在没有密钥前不能打开库，等 unlock_db 再连
    #[cfg(not(feature = "sqlcipher"))]
    {
        // 密文库先不碰（当前构建可能不带 SQLCipher），等前端判断完再决定
        let dbp = root.join(".desktopdocs").join("library.db");
        let size = fs::metadata(&dbp).map(|m| m.len()).unwrap_or(0);
        if size == 0 || db::is_plain_db(&dbp) {
            with_lib(&app, &state, |_| Ok(()))?;
        }
    }
    // 换库后旧密钥对新库不适用，清掉强制重新解锁；
    // 还是同一个库（加密之后重新装界面）就绝对不能清，否则刚设好的口令当场失效
    #[cfg(feature = "sqlcipher")]
    if prev.as_ref() != Some(&root) {
        *state.db_pwd.lock().map_err(|e| e.to_string())? = None;
    }
    // 换了库，引用索引整份作废
    reset_refs();

    let mut s = read_settings(&app);
    if s.vault_path != path {
        s.vault_path = path.clone();
        s.recent_vaults.retain(|v| v != &path);
        s.recent_vaults.insert(0, path);
        s.recent_vaults.truncate(5);
        write_settings(&app, &s)?;
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn scan_tree(app: AppHandle, state: State<AppState>) -> Result<TreeNode, String> {
    let folders = with_lib(&app, &state, |l| Ok(l.folders()))?;
    let docs = with_lib(&app, &state, |l| Ok(l.docs()))?;
    Ok(build_tree("", &folders, &docs))
}

pub(crate) fn build_tree(rel: &str, folders: &[String], docs: &[db::DocRow]) -> TreeNode {
    let name = if rel.is_empty() {
        "documents".to_string()
    } else {
        rel.rsplit('/').next().unwrap_or(rel).to_string()
    };
    let mut children: Vec<TreeNode> = vec![];
    for f in folders.iter().filter(|f| db::split_path(f).0 == rel) {
        children.push(build_tree(f, folders, docs));
    }
    for d in docs.iter().filter(|d| d.folder == rel) {
        children.push(TreeNode {
            path: d.path.clone(),
            name: d.name.clone(),
            is_dir: false,
            children: vec![],
            mtime: d.mtime as u64,
            size: d.size as u64,
            tags: serde_json::from_str::<Vec<String>>(&d.tags).unwrap_or_default(),
            starred: d.starred != 0,
            opens: d.opens.max(0) as u64,
            api: d.api != 0,
            api_copy: d.api != 0 && d.api_copy != 0,
            api_download: d.api != 0 && d.api_copy != 0 && d.api_download != 0,
        });
    }
    children.sort_by(|a, b| {
        if a.is_dir != b.is_dir {
            return if a.is_dir {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        a.name.to_lowercase().cmp(&b.name.to_lowercase())
    });
    TreeNode {
        path: rel.to_string(),
        name,
        is_dir: true,
        children,
        mtime: 0,
        size: 0,
        tags: vec![],
        starred: false,
        opens: 0,
        api: false,
        api_copy: false,
        api_download: false,
    }
}

#[tauri::command]
pub(crate) fn path_exists(path: String) -> bool {
    PathBuf::from(&path).is_dir()
}

#[tauri::command]
pub(crate) fn resolve_path(
    app: AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<String, String> {
    let root = vault_root(&app, &state)?;
    let p = path.trim_start_matches(['/', '\\']);
    // 文档：正文文件是 documents/<文件夹>/<id>.dd，点「在资源管理器中显示」要指向它
    if !p.starts_with("attachments/") {
        if let Ok(Some(abs)) = with_lib(&app, &state, |l| Ok(l.doc_abs_path(p))) {
            return Ok(abs.to_string_lossy().to_string());
        }
    }
    let abs = if let Some(rest) = p.strip_prefix("attachments/") {
        safe_join(&root.join("attachments"), rest)?
    } else {
        // 文件夹：documents/<文件夹路径>（未必存在，交给前端 fs_exists 判）
        safe_join(&root.join("documents"), &docfile::safe_folder(p))?
    };
    Ok(abs.to_string_lossy().to_string())
}

#[tauri::command]
pub(crate) fn vault_stats(app: AppHandle, state: State<AppState>) -> Result<VaultStats, String> {
    with_lib(&app, &state, |l| {
        let (docs, size, attachments) = l.stats();
        Ok(VaultStats {
            docs: docs as u64,
            size: size as u64,
            attachments: attachments as u64,
            drafts: l.draft_count() as u64,
        })
    })
}

#[tauri::command]
pub(crate) fn reveal_path(
    app: AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<(), String> {
    let root = vault_root(&app, &state)?;
    let abs = path_or_abs(&root, &path)?;
    // 统一打开「所在目录」而不是 /select 定位文件：
    // 文件不存在时 explorer 的 /select 会退化成「我的电脑」，而且中文路径下也不稳。
    let dir = if abs.is_dir() {
        abs.clone()
    } else {
        abs.parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| abs.clone())
    };
    let target = path_nearest_existing(&dir);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("explorer.exe");
        cmd.raw_arg(format!("\"{}\"", target.to_string_lossy()));
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&target).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&target).spawn();
    }
    Ok(())
}

pub(crate) fn resolve_abs(root: &Path, path: &str) -> Result<PathBuf, String> {
    let p = path.trim_start_matches(['/', '\\']);
    if let Some(rest) = p.strip_prefix("attachments/") {
        safe_join(&root.join("attachments"), rest)
    } else if let Some(rest) = p.strip_prefix(".desktopdocs/") {
        safe_join(&root.join(".desktopdocs"), rest)
    } else {
        safe_join(&root.join("documents"), p)
    }
}

/// 前端有时传库内相对路径（"笔记/补充1.md"），有时传已经解析好的绝对路径。
pub(crate) fn path_or_abs(root: &Path, path: &str) -> Result<PathBuf, String> {
    let p = path.trim();
    let as_path = PathBuf::from(p);
    if as_path.is_absolute() {
        if p.split(['/', '\\']).any(|seg| seg == "..") {
            return Err("非法路径".into());
        }
        return Ok(as_path);
    }
    resolve_abs(root, p)
}

pub(crate) fn path_nearest_existing(p: &Path) -> PathBuf {
    let mut cur = p.to_path_buf();
    loop {
        if cur.exists() {
            return cur;
        }
        match cur.parent() {
            Some(par) => cur = par.to_path_buf(),
            None => return p.to_path_buf(),
        }
    }
}

#[tauri::command]
pub(crate) fn fs_exists(path: String) -> bool {
    PathBuf::from(&path).exists()
}

#[tauri::command]
pub(crate) fn open_path(
    app: AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<(), String> {
    let root = vault_root(&app, &state)?;
    let abs = path_or_abs(&root, &path)?;
    let target = path_nearest_existing(&abs);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("explorer.exe");
        cmd.raw_arg(format!("\"{}\"", target.to_string_lossy()));
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&target).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&target).spawn();
    }
    Ok(())
}
