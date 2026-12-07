use std::fs;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Emitter, Manager, State};

use crate::db;
use crate::docfile;
use crate::state::{AppState, mark_refs_dirty, ref_counts_cached};
use crate::types::{Attachment, AttachmentDocGroup, AttachmentTransfer, DocRef};
use crate::util::{kind_of, load_attachment_cached, vault_root, with_lib};

pub(crate) fn emit_transfer(app: &AppHandle, kind: &str, stage: &str, done: usize, total: usize, name: &str) {
    let _ = app.emit(
        "attachment-transfer",
        AttachmentTransfer {
            kind: kind.to_string(),
            stage: stage.to_string(),
            done,
            total,
            name: name.to_string(),
        },
    );
}

/// 媒体预览前先把附件在后台解好；这样 docimg 协议只做内存切片，
/// 不会在 WebView 的协议线程里解密 30MB 把整个窗口卡住。
#[tauri::command]
pub(crate) async fn prepare_attachment(app: AppHandle, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let id = attachment_id_of(&path);
        // 超过内存上限的大附件先解密到预览缓存，协议层后面从磁盘按需读
        let limit = crate::util::preview_memory_limit(&app);
        let big = crate::util::attachment_meta(&state, &id)
            .map(|(_, size, _)| size > limit)
            .unwrap_or(false);
        if big && crate::util::materialize_preview(&state, &id).is_some() {
            return Ok(());
        }
        // 落盘失败或没超过上限：退回内存预览
        load_attachment_cached(&state, &id)
            .map(|_| ())
            .ok_or_else(|| "附件不存在或解不开".to_string())
    })
    .await
    .map_err(|e| format!("准备附件线程异常：{e}"))?
}

pub(crate) fn to_attachment(a: db::AttachRow) -> Attachment {
    to_attachment_refs(a, 0)
}

pub(crate) fn to_attachment_refs(a: db::AttachRow, refs: i64) -> Attachment {
    let url = format!("docimg://@{}", a.id);
    let kind = kind_of(&a.name).to_string();
    Attachment {
        id: a.id,
        path: url.clone(),
        name: a.name,
        size: a.size as u64,
        kind,
        mtime: a.mtime as u64,
        rel: url,
        refs,
    }
}

#[tauri::command]
pub(crate) async fn write_attachment_file(app: AppHandle, id: String, dest: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let root = vault_root(&app, &state)?;
        let data = with_lib(&app, &state, |l| Ok(l.attachment_bytes(&root, &id)))?;
        let bytes = data.ok_or_else(|| format!("附件不存在：{id}"))?;
        if let Some(dir) = std::path::Path::new(&dest).parent() {
            if !dir.exists() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
        }
        std::fs::write(&dest, bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("导出附件线程异常：{e}"))?
}

/// 附件被引用情况：{ id → 被多少篇文档引用 }
#[tauri::command]
pub(crate) fn attachment_refs(app: AppHandle, state: State<AppState>) -> Result<Vec<(String, i64)>, String> {
    with_lib(&app, &state, |l| Ok(ref_counts_cached(l)))
}

/// 这个附件都被哪些文档引用了：返回 [{ path, title }]，点一下能直接跳过去
#[tauri::command]
pub(crate) fn attachment_docs(
    app: AppHandle,
    state: State<AppState>,
    id: String,
    name: String,
) -> Result<Vec<DocRef>, String> {
    with_lib(&app, &state, |l| {
        Ok(l.ref_docs(&id, &name)
            .into_iter()
            .map(|(path, title)| DocRef { path, title })
            .collect())
    })
}

/// 附件库「按文章」视图：只返回真正引用了附件的文档，以及每篇用到的附件 id
#[tauri::command]
pub(crate) fn attachment_groups(
    app: AppHandle,
    state: State<AppState>,
) -> Result<Vec<AttachmentDocGroup>, String> {
    with_lib(&app, &state, |l| {
        Ok(l.attachment_groups()
            .into_iter()
            .map(|(path, title, mtime, ids)| AttachmentDocGroup {
                path,
                title,
                mtime,
                ids,
            })
            .collect())
    })
}

/// 一键清理：删掉所有没有任何文档引用的附件（含磁盘文件），返回清掉的名称
#[tauri::command]
pub(crate) fn purge_orphan_attachments(app: AppHandle, state: State<AppState>) -> Result<Vec<String>, String> {
    let root = vault_root(&app, &state)?;
    let r = with_lib(&app, &state, |l| Ok(l.purge_orphans(&root)));
    mark_refs_dirty();
    r
}

/* ------------------------------- 附件 ------------------------------- */

/// 附件密文落盘：加密与写文件都在库锁外面做，调用方通常已在 spawn_blocking 里。
pub(crate) fn seal_attachment_file(
    root: &Path,
    rel: &str,
    id: &str,
    salt: &[u8],
    data: &[u8],
) -> Result<(), String> {
    let abs = root.join(rel);
    if let Some(p) = abs.parent() {
        fs::create_dir_all(p).map_err(|e| format!("创建附件目录失败：{e}"))?;
    }
    let blob = docfile::seal(docfile::ATT_DOMAIN, salt, id, data)
        .map_err(|e| format!("加密附件失败：{e}"))?;
    docfile::write_atomic(&abs, &blob).map_err(|e| format!("写入附件失败：{e}"))?;
    Ok(())
}

#[tauri::command]
pub(crate) fn list_attachments(app: AppHandle, state: State<AppState>) -> Result<Vec<Attachment>, String> {
    with_lib(&app, &state, |l| {
        let counts: std::collections::HashMap<String, i64> =
            ref_counts_cached(l).into_iter().collect();
        Ok(l.attachments()
            .into_iter()
            .map(|a| {
                let n = counts.get(&a.id).copied().unwrap_or(0);
                to_attachment_refs(a, n)
            })
            .collect())
    })
}

#[tauri::command]
pub(crate) async fn import_attachments(app: AppHandle, paths: Vec<String>) -> Result<Vec<Attachment>, String> {
    let total = paths.len();
    // 读文件 + AES 加密 + 落盘都放到阻塞线程池里，文件大 / 网络盘慢时也不堵 UI。
    let task_app = app.clone();
    let out = tauri::async_runtime::spawn_blocking(move || {
        let state = task_app.state::<AppState>();
        let result: Result<Vec<Attachment>, String> = (|| {
            let root = vault_root(&task_app, &state)?;
            let mut added = vec![];
            for (i, src) in paths.into_iter().enumerate() {
                let from = PathBuf::from(&src);
                let name = from
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| src.clone());
                emit_transfer(&task_app, "import", "读取并加密", i, total, &name);
                if !from.is_file() {
                    continue;
                }
                let data = fs::read(&from).map_err(|e| format!("读取 {name} 失败：{e}"))?;
                let mime = db::mime_of(&name);
                // 只拿 id / 唯一名 / 路径，随后在锁外加密写盘；
                // 否则 30MB 附件的 AES 会把 list_attachments 一起堵十几秒。
                let (id, uname, rel) =
                    with_lib(&task_app, &state, |l| Ok(l.reserve_attachment(&name)))?;
                let salt = docfile::new_salt();
                seal_attachment_file(&root, &rel, &id, &salt, &data)?;
                let row = with_lib(&task_app, &state, |l| {
                    Ok(l.commit_attachment(
                        &id,
                        &uname,
                        mime,
                        data.len() as i64,
                        &salt,
                        &rel,
                    ))
                })?;
                added.push(to_attachment(row));
                emit_transfer(&task_app, "import", "读取并加密", i + 1, total, &name);
            }
            Ok(added)
        })();
        emit_transfer(&task_app, "import", "完成", total, total, "");
        result
    })
    .await
    .map_err(|e| format!("导入线程异常：{e}"))??;
    mark_refs_dirty();
    Ok(out)
}

/// 剪贴板里的图片：前端把字节传进来，落盘到 attachments/…，库里只留路径
#[tauri::command]
pub(crate) async fn import_attachment_bytes(
    app: AppHandle,
    name: String,
    data: Vec<u8>,
) -> Result<Attachment, String> {
    if data.is_empty() {
        return Err("图片内容为空".into());
    }
    if data.len() > 64 * 1024 * 1024 {
        return Err("图片太大（超过 64MB）".into());
    }
    let name = clean_attach_name(&name);
    let total = 1usize;
    let task_app = app.clone();
    let task_name = name.clone();
    let out = tauri::async_runtime::spawn_blocking(move || {
        let state = task_app.state::<AppState>();
        emit_transfer(&task_app, "import", "加密图片", 0, total, &task_name);
        let result: Result<Attachment, String> = (|| {
            let root = vault_root(&task_app, &state)?;
            let mime = db::mime_of(&task_name);
            let (id, uname, rel) =
                with_lib(&task_app, &state, |l| Ok(l.reserve_attachment(&task_name)))?;
            let salt = docfile::new_salt();
            seal_attachment_file(&root, &rel, &id, &salt, &data)?;
            let row = with_lib(&task_app, &state, |l| {
                Ok(l.commit_attachment(
                    &id,
                    &uname,
                    mime,
                    data.len() as i64,
                    &salt,
                    &rel,
                ))
            })?;
            Ok(to_attachment(row))
        })();
        emit_transfer(&task_app, "import", "完成", total, total, "");
        result
    })
    .await
    .map_err(|e| format!("保存图片线程异常：{e}"))??;
    mark_refs_dirty();
    Ok(out)
}

/// 附件名只保留安全字符，空名给个兜底
pub(crate) fn clean_attach_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\r' | '\n' => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        "粘贴图片.png".to_string()
    } else {
        cleaned
    }
}

pub(crate) fn attachment_id_of(rel: &str) -> String {
    rel.trim_start_matches("docimg://@")
        .trim_start_matches("docimg://")
        .trim_start_matches("attachments/")
        .to_string()
}

#[tauri::command]
pub(crate) fn delete_attachment(app: AppHandle, state: State<AppState>, path: String) -> Result<(), String> {
    let root = vault_root(&app, &state)?;
    let key = attachment_id_of(&path);
    let r = with_lib(&app, &state, |l| {
        let id = if l.attachment_by_id(&key).is_some() {
            key.clone()
        } else {
            l.attachment_by_name(&key)
                .map(|a| a.id)
                .unwrap_or(key.clone())
        };
        l.delete_attachment(&root, &id);
        Ok(())
    });
    mark_refs_dirty();
    r
}

/// 把库里的附件导出到缓存目录再用系统默认程序打开
#[tauri::command]
pub(crate) async fn open_attachment(app: AppHandle, path: String) -> Result<(), String> {
    // 解密 + 写临时缓存也在后台线程，别让「打开附件」把编辑窗口卡住。
    tauri::async_runtime::spawn_blocking(move || {
        emit_transfer(&app, "open", "准备打开", 0, 1, "");
        let result: Result<(), String> = (|| {
            let state = app.state::<AppState>();
            let root = vault_root(&app, &state)?;
            let key = attachment_id_of(&path);
            let (id, name, data) = with_lib(&app, &state, |l| {
                let id = if l.attachment_by_id(&key).is_some() {
                    key.clone()
                } else {
                    l.attachment_by_name(&key)
                        .map(|a| a.id)
                        .unwrap_or(key.clone())
                };
                let row = l
                    .attachment_by_id(&id)
                    .ok_or_else(|| "附件不存在".to_string())?;
                let data = l
                    .attachment_bytes(&root, &id)
                    .ok_or_else(|| "附件文件缺失".to_string())?;
                Ok((id, row.name, data))
            })?;
            emit_transfer(&app, "open", "写入临时文件", 0, 1, &name);

            let cache = crate::util::preview_cache_dir();
            crate::util::prune_preview_cache(std::time::Duration::from_secs(24 * 3600));
            fs::create_dir_all(&cache).map_err(|e| format!("创建缓存目录失败：{e}"))?;
            // 磁盘上只留 id + 扩展名，不暴露“借款合同.pdf”这种原始文件名
            let abs = cache.join(crate::util::preview_file_name(&id, &name));
            docfile::write_atomic(&abs, &data).map_err(|e| format!("写入缓存失败：{e}"))?;

            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                let mut cmd = std::process::Command::new("explorer.exe");
                cmd.raw_arg(format!("\"{}\"", abs.to_string_lossy()));
                let _ = cmd.spawn();
            }
            #[cfg(target_os = "macos")]
            {
                let _ = std::process::Command::new("open").arg(&abs).spawn();
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                let _ = std::process::Command::new("xdg-open").arg(&abs).spawn();
            }
            Ok(())
        })();
        emit_transfer(&app, "open", "完成", 1, 1, "");
        result
    })
    .await
    .map_err(|e| format!("打开附件线程异常：{e}"))?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PreviewCacheStats {
    bytes: u64,
    files: u64,
}

fn preview_stats() -> PreviewCacheStats {
    let (bytes, files) = crate::util::dir_stats(&crate::util::preview_cache_dir());
    PreviewCacheStats { bytes, files }
}

/// 附件预览缓存目前占多少（只统计 %LOCALAPPDATA%\DesktopDocs\preview）
#[tauri::command]
pub(crate) fn attachment_cache_info() -> PreviewCacheStats {
    preview_stats()
}

/// 清空附件预览缓存：锁定、退出时也会自动清
#[tauri::command]
pub(crate) fn attachment_cache_clear() -> PreviewCacheStats {
    crate::util::clean_preview_cache();
    preview_stats()
}

/// 把附件解密后另存到用户选择的位置
#[tauri::command]
pub(crate) async fn save_attachment(app: AppHandle, path: String, dest: String) -> Result<(), String> {
    // 解密 + 写盘都在后台线程，30MB 以上的附件也不会把窗口噎住。
    let task_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        emit_transfer(&task_app, "save", "读取附件", 0, 1, "");
        let result: Result<(), String> = (|| {
            let state = task_app.state::<AppState>();
            let root = vault_root(&task_app, &state)?;
            let key = attachment_id_of(&path);
            let (name, data) = with_lib(&task_app, &state, |l| {
                let id = if l.attachment_by_id(&key).is_some() {
                    key.clone()
                } else {
                    l.attachment_by_name(&key)
                        .map(|a| a.id)
                        .unwrap_or(key.clone())
                };
                let row = l
                    .attachment_by_id(&id)
                    .ok_or_else(|| "附件不存在".to_string())?;
                let data = l
                    .attachment_bytes(&root, &id)
                    .ok_or_else(|| "附件文件缺失".to_string())?;
                Ok((row.name, data))
            })?;
            emit_transfer(&task_app, "save", "解密并写入", 0, 1, &name);

            let mut target = PathBuf::from(dest);
            if target.as_os_str().is_empty() {
                return Err("没有选择保存位置".into());
            }
            if target.is_dir() {
                return Err("保存位置是一个文件夹，请指定文件名".into());
            }
            // 用户如果删掉了扩展名，沿用附件原名里的扩展名，避免存成无类型文件
            if target.extension().is_none() {
                if let Some(ext) = Path::new(&name).extension() {
                    target.set_extension(ext);
                }
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("创建保存目录失败：{e}"))?;
            }
            fs::write(&target, data).map_err(|e| format!("写入附件失败：{e}"))?;
            Ok(())
        })();
        emit_transfer(&task_app, "save", "完成", 1, 1, "");
        result
    })
    .await
    .map_err(|e| format!("保存附件线程异常：{e}"))?
}
