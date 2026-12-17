use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use tauri::{AppHandle, State};

use crate::db;
use crate::state::{AppState, SEARCH_INDEX_BUILDING, mark_refs_dirty};
use crate::util::{is_markdown, is_mindmap, vault_root, with_lib};

#[tauri::command]
pub(crate) fn read_doc(
    app: AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<String, String> {
    with_lib(&app, &state, |l| {
        // 打开一次记一次，供导航树的「使用频率」排序
        l.bump_open(&path);
        Ok(l.doc_content(&path).unwrap_or_default())
    })
}

#[tauri::command]
pub(crate) fn search_docs(
    app: AppHandle,
    state: State<AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<db::SearchResponse, String> {
    let mut r = with_lib(&app, &state, |l| l.search_docs(&query, limit.unwrap_or(20)))?;
    r.indexing = r.enabled && SEARCH_INDEX_BUILDING.load(Ordering::SeqCst);
    Ok(r)
}

/// 设置页「索引」用：开关、已建 / 总数、待补建数、文件位置与大小
#[tauri::command]
pub(crate) fn search_index_status(
    app: AppHandle,
    state: State<AppState>,
) -> Result<db::SearchIndexStatus, String> {
    let (indexed, total, pending, stale) = with_lib(&app, &state, |l| {
        let plan = l.search_index_plan()?;
        Ok((
            l.search_indexed_count(),
            l.doc_count(),
            plan.pending.len() as i64,
            plan.stale.len() as i64,
        ))
    })?;
    let root = vault_root(&app, &state)?;
    let path = root.join(".desktopdocs").join("index").join("search.db");
    let meta = fs::metadata(&path).ok();
    let bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0)
        + fs::metadata(path.with_extension("db-wal"))
            .map(|m| m.len())
            .unwrap_or(0);
    let updated = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let enabled = db::search_index_enabled();
    Ok(db::SearchIndexStatus {
        enabled,
        indexed,
        total,
        pending,
        stale,
        building: enabled && SEARCH_INDEX_BUILDING.load(Ordering::SeqCst),
        path: path.to_string_lossy().to_string(),
        bytes,
        encrypted: meta.is_some() && !db::is_plain_db(&path),
        updated,
    })
}

#[tauri::command]
pub(crate) fn set_search_index_enabled(enabled: bool) {
    db::set_search_index_enabled(enabled);
    SEARCH_INDEX_BUILDING.store(enabled, Ordering::SeqCst);
}

#[tauri::command]
pub(crate) fn rebuild_search_index(app: AppHandle, state: State<AppState>) -> Result<i64, String> {
    if !db::search_index_enabled() {
        return Err("全文索引已关闭，先打开开关再重建".to_string());
    }
    // 只清空，真正逐篇重建交给后台线程；命令立即返回，不卡界面
    let total = with_lib(&app, &state, |l| l.clear_search_index())?;
    SEARCH_INDEX_BUILDING.store(true, Ordering::SeqCst);
    Ok(total)
}

#[tauri::command]
pub(crate) fn write_doc(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    content: String,
) -> Result<(), String> {
    let r = with_lib(&app, &state, |l| l.put_doc(&path, &content));
    if r.is_ok() {
        // 正文变了，引用关系可能跟着变，交给后台线程重算
        mark_refs_dirty();
    }
    r
}

#[tauri::command]
pub(crate) fn write_text_file(path: String, content: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if let Some(dir) = p.parent() {
        if !dir.exists() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(p, content).map_err(|e| e.to_string())
}

/// 写二进制文件：前端把画布导成 data URL（PNG 等）传过来，这里解码落盘。
/// 只走用户自己在系统对话框里选好的路径，不接受别处调用。
#[tauri::command]
pub(crate) fn write_binary_file(path: String, data: String) -> Result<(), String> {
    use base64::Engine as _;
    let raw = data.rsplit(',').next().unwrap_or(&data);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw.trim())
        .map_err(|e| format!("内容解码失败：{e}"))?;
    let p = std::path::Path::new(&path);
    if let Some(dir) = p.parent() {
        if !dir.exists() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(p, bytes).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn create_doc(
    app: AppHandle,
    state: State<AppState>,
    dir: String,
    name: String,
) -> Result<String, String> {
    // 脑图文档用 .mindmap 结尾，正文存 JSON，别被补成 .md
    let name = if is_markdown(&name) || is_mindmap(&name) {
        name
    } else {
        format!("{name}.md")
    };
    with_lib(&app, &state, |l| {
        let path = l.unique_doc_path(&dir, &name);
        // 新建文档只要一个空文件：内容区由编辑器自己给空段落，标题用文件名就够了
        l.put_doc(&path, "")?;
        l.ensure_chain(&dir);
        Ok(path)
    })
}

#[tauri::command]
pub(crate) fn create_dir(
    app: AppHandle,
    state: State<AppState>,
    dir: String,
    name: String,
) -> Result<String, String> {
    with_lib(&app, &state, |l| {
        let path = l.unique_dir_path(&dir, &name);
        l.add_folder(&path);
        Ok(path)
    })
}

#[tauri::command]
pub(crate) fn import_docs(
    app: AppHandle,
    state: State<AppState>,
    paths: Vec<String>,
    dir: String,
) -> Result<Vec<String>, String> {
    with_lib(&app, &state, |l| {
        l.ensure_chain(&dir);
        let mut out = vec![];
        for src in paths {
            let from = PathBuf::from(&src);
            if !from.is_file() {
                continue;
            }
            let name = match from.file_name() {
                Some(n) => n.to_string_lossy().to_string(),
                None => continue,
            };
            if !is_markdown(&name) {
                continue;
            }
            let content = fs::read_to_string(&from).unwrap_or_default();
            let path = l.unique_doc_path(&dir, &name);
            l.put_doc(&path, &content)?;
            out.push(path);
        }
        Ok(out)
    })
}

#[tauri::command]
pub(crate) fn rename_path(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    new_name: String,
) -> Result<String, String> {
    let new_name = new_name.trim().to_string();
    if new_name.is_empty() || new_name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err("名称包含不允许的字符".into());
    }
    with_lib(&app, &state, |l| {
        if l.folder_exists(&path) {
            l.rename_folder(&path, &new_name)
        } else {
            l.rename_doc(&path, &new_name)
        }
    })
}

#[tauri::command]
pub(crate) fn set_doc_tags(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    tags: Vec<String>,
) -> Result<(), String> {
    let json = serde_json::to_string(&tags).map_err(|e| format!("标签格式错误：{e}"))?;
    with_lib(&app, &state, |l| {
        if !l.doc_exists(&path) {
            return Err("文档不存在".into());
        }
        l.set_tags(&path, &json)
    })
}

#[tauri::command]
pub(crate) fn set_doc_star(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    starred: bool,
) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        if !l.doc_exists(&path) {
            return Err("文档不存在".into());
        }
        l.set_star(&path, starred)
    })
}

#[tauri::command]
pub(crate) fn set_doc_api(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    api: bool,
) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        if !l.doc_exists(&path) {
            return Err("文档不存在".into());
        }
        l.set_api(&path, api)
    })
}

#[tauri::command]
pub(crate) fn set_doc_api_download(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    download: bool,
) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        if !l.doc_exists(&path) {
            return Err("文档不存在".into());
        }
        l.set_api_download(&path, download)
    })
}

#[tauri::command]
pub(crate) fn set_doc_api_copy(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    copy: bool,
) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        if !l.doc_exists(&path) {
            return Err("文档不存在".into());
        }
        l.set_api_copy(&path, copy)
    })
}

#[tauri::command]
pub(crate) fn move_path(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    target_dir: String,
) -> Result<String, String> {
    with_lib(&app, &state, |l| {
        if l.folder_exists(&path) {
            l.move_folder(&path, &target_dir)
        } else {
            l.move_doc(&path, &target_dir)
        }
    })
}

#[tauri::command]
pub(crate) fn delete_path(
    app: AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<Vec<String>, String> {
    let root = vault_root(&app, &state)?;
    with_lib(&app, &state, |l| {
        let affected = if l.folder_exists(&path) {
            l.doc_paths_under(&path)
        } else {
            vec![path.clone()]
        };
        // 删之前先记下这些文档引用过哪些附件
        let contents = affected
            .iter()
            .filter_map(|p| l.doc_content(p))
            .collect::<Vec<_>>()
            .join("\n");
        let atts = l.attachments();
        let ids: Vec<String> = atts
            .iter()
            .filter(|a| db::Library::refers_to(&contents, a))
            .map(|a| a.id.clone())
            .collect();

        if l.folder_exists(&path) {
            l.delete_folder(&path);
        } else {
            l.delete_doc(&path);
        }
        // 只删「除了刚删掉的文档之外没人再引用」的，还被别处用着的留在库里
        let gone = l.purge_unused(&root, &ids);
        // 文档和附件都可能少了，引用索引要重算
        mark_refs_dirty();
        Ok(gone)
    })
}

/// 帮助弹窗里的「打开使用文档」：丢了就按内置模板补一份，返回文档路径
#[tauri::command]
pub(crate) fn ensure_welcome_doc(app: AppHandle, state: State<AppState>) -> Result<String, String> {
    with_lib(&app, &state, |l| {
        let path = "使用文档/使用文档.md";
        if l.doc_content(path).is_some() {
            return Ok(path.to_string());
        }
        l.ensure_chain("使用文档");
        l.put_doc(path, db::welcome_doc())?;
        Ok(path.to_string())
    })
}
