use std::path::PathBuf;
use std::sync::atomic::Ordering;

use tauri::AppHandle;

use crate::git;
use crate::types::GitSyncInfo;
use crate::util::{
    GIT_BUSY, GIT_LAST, checkpoint_lib, machine_name, read_settings, remember_git,
    vault_of_settings,
};

#[tauri::command]
pub(crate) fn git_probe() -> git::GitInfo {
    git::probe()
}

#[tauri::command]
pub(crate) fn git_repo_state(app: AppHandle, path: Option<String>) -> git::GitRepoState {
    let dir = match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(read_settings(&app).vault_path),
    };
    if dir.as_os_str().is_empty() {
        return git::GitRepoState::default();
    }
    git::state(&dir)
}

/// 克隆到指定位置（私有库登录交给 git 自己的凭据窗口）
#[tauri::command]
pub(crate) async fn git_clone(url: String, path: String) -> Result<(), String> {
    let u = url.trim().to_string();
    if u.is_empty() {
        return Err("仓库地址不能为空".to_string());
    }
    let target = PathBuf::from(&path);
    tauri::async_runtime::spawn_blocking(move || git::clone(&u, &target))
        .await
        .map_err(|e| format!("克隆线程出错：{e}"))?
}

/// 列出可恢复的快照
#[tauri::command]
pub(crate) fn git_snapshots(app: AppHandle) -> Vec<git::SnapshotInfo> {
    let s = read_settings(&app);
    let Ok(dir) = vault_of_settings(&s) else {
        return Vec::new();
    };
    git::list_snapshots(&dir)
}

/// 把指定快照恢复到一个新文件夹：不动当前正在用的数据文件夹
#[tauri::command]
pub(crate) async fn git_restore_snapshot(
    app: AppHandle,
    tag: String,
    target: String,
) -> Result<String, String> {
    let s = read_settings(&app);
    let dir = vault_of_settings(&s)?;
    let target = PathBuf::from(target.trim());
    if target.as_os_str().is_empty() {
        return Err("先选一个空文件夹".to_string());
    }
    let out = target.to_string_lossy().to_string();
    tauri::async_runtime::spawn_blocking(move || git::restore_snapshot(&dir, &tag, &target))
        .await
        .map_err(|e| format!("恢复线程出错：{e}"))??;
    Ok(out)
}

/// 立即备份：打一个快照（孤儿提交 + 标签）；开了自动推送就推到远端
#[tauri::command]
pub(crate) async fn git_snapshot_now(app: AppHandle) -> Result<git::SnapshotOutcome, String> {
    let s = read_settings(&app);
    let dir = vault_of_settings(&s)?;
    if !git::looks_syncable(&dir) {
        return Err(
            "这个数据文件夹还不是 git 仓库，先在「设置 › 备份」里配置仓库地址。".to_string(),
        );
    }
    if GIT_BUSY.swap(true, Ordering::SeqCst) {
        return Err("上一次备份还没结束，稍等一下".to_string());
    }
    // 手动点「立即备份」就当作真的要备份：配了远端就推，跟自动推送开关无关
    let push = git::has_remote(&dir);
    let keep = s.git_keep_snapshots;
    let msg = git::commit_message(&machine_name());
    checkpoint_lib(&app);
    let r = tauri::async_runtime::spawn_blocking(move || {
        // 先在本机提交一次：既清掉「未备份」提示，也是这次的变化检测
        let mut out = git::snapshot(&dir, false, keep, &msg)?;
        if push {
            match git::push_latest(&dir, keep) {
                Ok(Some(tag)) => {
                    out.pushed = true;
                    if out.skipped {
                        out.message = format!("本机没有新改动；{tag} 之前还没推，这次补推上去了");
                    } else {
                        out.tag = tag.clone();
                        out.message.push_str("；已推到远端");
                    }
                }
                Ok(None) => {
                    if !out.skipped {
                        out.message.push_str("；远端已经有这个快照");
                    }
                }
                Err(e) => return Err(e),
            }
        } else if !out.skipped {
            out.message.push_str("；只存在本机");
        }
        Ok(out)
    })
    .await;
    GIT_BUSY.store(false, Ordering::SeqCst);
    match r {
        Ok(Ok(out)) => {
            remember_git(out.ok, false, &out.message);
            Ok(out)
        }
        Ok(Err(e)) => {
            remember_git(false, false, &e);
            Err(e)
        }
        Err(e) => Err(format!("备份线程出错：{e}")),
    }
}

/// 只改仓库地址（不动工作区）
#[tauri::command]
pub(crate) fn git_remote_set(app: AppHandle, url: String) -> Result<(), String> {
    let s = read_settings(&app);
    let dir = vault_of_settings(&s)?;
    git::remote_set(&dir, url.trim())
}

/// 一键清空云端备份：只删远端 snap-* 标签，本地文件、本地库、本地快照一个不动；
/// also_local = true 时连本机快照一起清，下一次备份就是全新的第一份
#[tauri::command]
pub(crate) async fn git_purge_remote(
    app: AppHandle,
    also_local: Option<bool>,
) -> Result<git::PurgeOutcome, String> {
    let s = read_settings(&app);
    let dir = vault_of_settings(&s)?;
    if !git::looks_syncable(&dir) {
        return Err(
            "这个数据文件夹还不是 git 仓库，先在「设置 › 备份」里配置仓库地址。".to_string(),
        );
    }
    if GIT_BUSY.swap(true, Ordering::SeqCst) {
        return Err("上一次备份还没结束，稍等一下".to_string());
    }
    let with_local = also_local.unwrap_or(false);
    let r = tauri::async_runtime::spawn_blocking(move || git::purge_remote(&dir, with_local)).await;
    GIT_BUSY.store(false, Ordering::SeqCst);
    match r {
        Ok(Ok(o)) => {
            remember_git(true, false, &o.message);
            Ok(o)
        }
        Ok(Err(e)) => {
            remember_git(false, false, &e);
            Err(e)
        }
        Err(e) => Err(format!("清理线程出错：{e}")),
    }
}

#[tauri::command]
pub(crate) fn git_last_sync() -> Option<GitSyncInfo> {
    GIT_LAST.lock().ok().and_then(|g| g.clone())
}
