use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Manager, State};
use zeroize::Zeroizing;

use crate::db;
use crate::db::Library;
use crate::docfile;
use crate::settings_store;
use crate::state::{AppState, SEARCH_INDEX_BUILDING};
use crate::types::{GitSyncInfo, Settings};

/* ------------------------------- 基础工具 ------------------------------- */

pub(crate) fn config_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// 本机应用目录：%LOCALAPPDATA%\DesktopDocs
/// 只放窗口状态、附件预览缓存这类「本机临时文件」，不放任何文档数据。
pub(crate) fn local_app_dir() -> PathBuf {
    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(base).join("DesktopDocs");
    }
    std::env::temp_dir().join("DesktopDocs")
}

/// 附件预览解出来的明文目录：只在本机、退出/锁定时清空，不进数据文件夹和备份
pub(crate) fn preview_cache_dir() -> PathBuf {
    local_app_dir().join("preview")
}

/// 返回（总字节，文件数）
pub(crate) fn dir_stats(dir: &Path) -> (u64, u64) {
    let mut bytes = 0u64;
    let mut files = 0u64;
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0);
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_file() {
            bytes += meta.len();
            files += 1;
        } else if meta.is_dir() {
            let (b, f) = dir_stats(&entry.path());
            bytes += b;
            files += f;
        }
    }
    (bytes, files)
}

pub(crate) fn clean_preview_cache() {
    let _ = fs::remove_dir_all(preview_cache_dir());
}

/// 老版本把附件明文预览放在数据文件夹的 .desktopdocs/cache；
/// 升级后清掉，但保留 window-state.json（启动时还要读它做迁移）。
pub(crate) fn clean_legacy_vault_cache(root: &Path) {
    let cache = root.join(".desktopdocs").join("cache");
    let Ok(entries) = fs::read_dir(&cache) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name() == "window-state.json" {
            continue;
        }
        let path = entry.path();
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            let _ = fs::remove_dir_all(path);
        } else {
            let _ = fs::remove_file(path);
        }
    }
}

pub(crate) fn settings_file(app: &AppHandle) -> PathBuf {
    // 设置只存数据文件夹一份：`.desktopdocs/desktopdocs.cfg`
    // 数据位置固定是「文档/DesktopDocs」，不再往 AppData/Roaming 写第二份。
    documents_dir(app)
        .join(".desktopdocs")
        .join(settings_store::file_name())
}

/// 旧版放在 AppData/Roaming/DesktopDocs 的设置文件；升级时读一次、迁走后就删掉
pub(crate) fn legacy_settings_files(app: &AppHandle) -> Vec<PathBuf> {
    let dir = config_dir(app);
    let mut out = vec![dir.join(settings_store::file_name())];
    out.extend(
        settings_store::old_file_names()
            .iter()
            .map(|name| dir.join(name)),
    );
    out
}

/// 新格式解不开时尝试旧 JSON；都不行就返回 None
pub(crate) fn decode_settings(bytes: &[u8]) -> Option<Settings> {
    if settings_store::is_encrypted(bytes) {
        let plain = settings_store::open(bytes).ok()?;
        serde_json::from_slice(&plain).ok()
    } else {
        serde_json::from_slice(bytes).ok()
    }
}

pub(crate) fn read_settings(app: &AppHandle) -> Settings {
    if let Ok(bytes) = fs::read(settings_file(app)) {
        if let Some(s) = decode_settings(&bytes) {
            return s;
        }
    }

    // 旧版 AppData 设置：读出来后立刻迁到数据文件夹，并删掉旧文件
    for old in legacy_settings_files(app) {
        if let Ok(bytes) = fs::read(&old) {
            if let Some(s) = decode_settings(&bytes) {
                let _ = write_settings(app, &s);
                return s;
            }
        }
    }

    Settings::default()
}

pub(crate) fn remove_legacy_settings(file: &Path) {
    match fs::remove_file(file) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => eprintln!("删除旧设置文件失败（{}）：{e}", file.display()),
    }
}

pub(crate) fn cleanup_legacy_config_dir(app: &AppHandle) {
    let dir = config_dir(app);
    if dir == Path::new(".") {
        return;
    }
    // 旧版窗口状态插件留下的文件；现在窗口状态存在 %LOCALAPPDATA%\DesktopDocs
    let _ = fs::remove_file(dir.join(".window-state.json"));
    if let Ok(mut entries) = fs::read_dir(&dir) {
        if entries.next().is_none() {
            let _ = fs::remove_dir(&dir);
        }
    }
}

pub(crate) fn write_settings(app: &AppHandle, s: &Settings) -> Result<(), String> {
    // 首次配置还没选数据文件夹时，不要在空目录里提前创建 `.desktopdocs`：
    // 那会让「用 Git 备份」克隆到一个非空文件夹，直接失败。
    // 选了文件夹之后（克隆完成、或选择纯本地）就要允许写配置，
    // 否则下一步「设置数据库密码」会因为后端读不到 vaultPath 而报「尚未选择文档库」。
    if !s.onboarded && s.vault_path.trim().is_empty() {
        return Ok(());
    }
    let plain = Zeroizing::new(serde_json::to_vec(s).map_err(|e| e.to_string())?);
    let body = settings_store::seal(&plain)?;

    docfile::write_atomic(&settings_file(app), &body)?;
    // 升级后只保留数据文件夹这一份，AppData 里的旧设置清掉
    for old in legacy_settings_files(app) {
        remove_legacy_settings(&old);
    }
    cleanup_legacy_config_dir(app);
    Ok(())
}

pub(crate) fn ensure_vault(root: &Path) -> Result<(), String> {
    if !root.exists() {
        fs::create_dir_all(root).map_err(|e| format!("创建数据文件夹失败：{e}"))?;
    }
    for sub in [
        "documents",
        "attachments",
        ".desktopdocs",
        ".desktopdocs/cache",
    ] {
        fs::create_dir_all(root.join(sub)).map_err(|e| format!("创建 {sub} 失败：{e}"))?;
    }
    Ok(())
}

pub(crate) fn safe_join(base: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim_start_matches(['/', '\\']);
    if rel.split(['/', '\\']).any(|p| p == "..") || rel.contains(':') {
        return Err("非法路径".into());
    }
    Ok(if rel.is_empty() {
        base.to_path_buf()
    } else {
        base.join(rel)
    })
}

pub(crate) fn vault_root(app: &AppHandle, state: &State<AppState>) -> Result<PathBuf, String> {
    if let Some(v) = state.vault.lock().map_err(|e| e.to_string())?.clone() {
        return Ok(v);
    }
    let s = read_settings(app);
    if s.vault_path.is_empty() {
        return Err("尚未选择文档库".into());
    }
    let p = PathBuf::from(&s.vault_path);
    ensure_vault(&p)?;
    *state.vault.lock().map_err(|e| e.to_string())? = Some(p.clone());
    Ok(p)
}

/// 取库连接（首次访问时打开，库为空则从 documents/ 迁移一次）
pub(crate) fn with_lib<T>(
    app: &AppHandle,
    state: &State<AppState>,
    f: impl FnOnce(&Library) -> Result<T, String>,
) -> Result<T, String> {
    let root = vault_root(app, state)?;
    let mut guard = state.lib.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        let meta = root.join(".desktopdocs");
        fs::create_dir_all(&meta).map_err(|e| format!("创建元数据目录失败：{e}"))?;
        let db_path = meta.join("library.db");

        #[cfg(feature = "sqlcipher")]
        let lib = {
            let pass = state.db_pwd.lock().map_err(|e| e.to_string())?.clone();
            match pass {
                Some(p) if !p.is_empty() => Library::open_with_pass(&db_path, &p)?,
                // 正式版数据库必须加密：没有口令时绝不按明文打开，也不顺手建明文库
                _ => return Err("文档库必须加密，请先设置数据库密码".to_string()),
            }
        };
        #[cfg(not(feature = "sqlcipher"))]
        let lib = Library::open(&db_path)?;

        // 老库：把还躺在 BLOB 里的附件搬到 attachments/…（新库不会有这种行）
        let _ = lib.migrate_attachments(&root);
        // 早期附件是 <id> 裸名落盘的，统一补成 <id>.dd，和正文的密文文件同名同扩展
        let _ = lib.normalize_attachment_paths(&root);
        // 早期统一放在 attachments/images/ 下，现在附件不再只有图片，去掉 images 这一层
        let _ = lib.migrate_attachment_layout(&root);
        *guard = Some(lib);
        // 新打开的库先标成「索引中」，后台线程下一轮对账后按实际结果落回 false
        SEARCH_INDEX_BUILDING.store(db::search_index_enabled(), Ordering::SeqCst);
    }
    f(guard.as_ref().unwrap())
}

pub(crate) fn kind_of(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "avif" => "image",
        "mp4" | "mov" | "webm" | "mkv" | "ts" | "m2ts" | "mts" | "avi" | "wmv" => "video",
        "mp3" | "wav" | "m4a" | "flac" | "ogg" | "aac" => "audio",
        "pdf" => "pdf",
        "doc" | "docx" | "md" | "txt" | "rtf" | "xls" | "xlsx" | "ppt" | "pptx" => "doc",
        _ => "other",
    }
}

pub(crate) fn is_markdown(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

/// 脑图文档：正文是节点树的 JSON，不是 Markdown，别混进 .md 里
pub(crate) fn is_mindmap(name: &str) -> bool {
    name.to_lowercase().ends_with(".mindmap")
}

/// 解析单段 HTTP Range，返回闭区间 [start, end]。
/// 只支持最常见的 bytes=start-end / start- / -suffix；多段 Range 不处理。
pub(crate) fn parse_byte_range(raw: &str, total: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(list) = raw.trim().strip_prefix("bytes=") else {
        return Ok(None);
    };
    let Some(first) = list.split(',').next().map(str::trim) else {
        return Err(());
    };
    let Some((a, b)) = first.split_once('-') else {
        return Err(());
    };
    if a.is_empty() {
        let n: u64 = b.parse().map_err(|_| ())?;
        if n == 0 || total == 0 {
            return Err(());
        }
        let start = total.saturating_sub(n);
        return Ok(Some((start, total - 1)));
    }
    let start: u64 = a.parse().map_err(|_| ())?;
    if start >= total {
        return Err(());
    }
    let end = if b.is_empty() {
        total - 1
    } else {
        b.parse::<u64>().map_err(|_| ())?.min(total - 1)
    };
    if end < start {
        return Err(());
    }
    Ok(Some((start, end)))
}

/// 附件预览内存上限（字节）：由设置 `previewMemoryMb` 更新，load_attachment_cached
/// 用它决定解出来的明文要不要常驻缓存（协议层再决定走内存还是落盘）。
pub(crate) static PREVIEW_MEMORY_LIMIT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(96 * 1024 * 1024);

pub(crate) fn cached_attachment(
    state: &State<AppState>,
    id: &str,
) -> Option<(String, Arc<Vec<u8>>)> {
    state
        .att_cache
        .lock()
        .ok()
        .and_then(|c| c.clone())
        .filter(|(cid, _, _)| cid == id)
        .map(|(_, mime, bytes)| (mime, bytes))
}

/// 在后台线程里读密文、解密并放进缓存。这里故意不长时间持有 library 锁：
/// 视频 30MB 在调试版要十几秒，如果锁着库，保存正文、列附件都会被拖住。
pub(crate) fn load_attachment_cached(
    state: &State<AppState>,
    id: &str,
) -> Option<(String, Arc<Vec<u8>>)> {
    if let Some(hit) = cached_attachment(state, id) {
        return Some(hit);
    }
    // 同一附件只解一次；并发的 Range 请求在这里排队，等缓存填好直接复用。
    let _guard = state.att_lock.lock();
    if let Some(hit) = cached_attachment(state, id) {
        return Some(hit);
    }
    let vault = state.vault.lock().ok().and_then(|v| v.clone())?;
    let info = {
        let g = state.lib.lock().ok()?;
        let l = g.as_ref()?;
        let row = l.attachment_by_id(id)?;
        let file = l.attachment_file(&vault, id);
        Some((row.mime, row.salt, file))
    };
    let Some((mime, salt, file)) = info else {
        return None;
    };
    let bytes = if let Some(p) = file {
        fs::read(&p).ok().and_then(|blob| {
            if salt.is_empty() {
                Some(blob)
            } else {
                docfile::open(docfile::ATT_DOMAIN, &salt, id, &blob).ok()
            }
        })
    } else {
        // 老库里还没迁到磁盘的附件，退回库内 BLOB
        state
            .lib
            .lock()
            .ok()
            .and_then(|g| g.as_ref().and_then(|l| l.attachment_bytes(&vault, id)))
    }?;
    let arc = Arc::new(bytes);
    let limit = PREVIEW_MEMORY_LIMIT.load(Ordering::Relaxed);
    if (arc.len() as u64) <= limit {
        if let Ok(mut c) = state.att_cache.lock() {
            *c = Some((id.to_string(), mime.clone(), arc.clone()));
        }
    }
    Some((mime, arc))
}

/// 预览缓存里的文件名：只用附件 id + 扩展名，不把原始文件名写到磁盘上
pub(crate) fn preview_file_name(id: &str, name: &str) -> String {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let safe = !ext.is_empty()
        && ext
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '_');
    if safe {
        format!("{id}.{ext}")
    } else {
        id.to_string()
    }
}

/// 清掉超过 max_age 的预览临时件：只在打开/落盘时顺手做，不常驻后台
pub(crate) fn prune_preview_cache(max_age: std::time::Duration) {
    let Ok(entries) = fs::read_dir(preview_cache_dir()) else {
        return;
    };
    let cutoff = std::time::SystemTime::now()
        .checked_sub(max_age)
        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        if meta.modified().map(|m| m < cutoff).unwrap_or(false) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// 读附件元信息（mime、字节数、原名），协议层用它决定走内存还是磁盘
pub(crate) fn attachment_meta(state: &State<AppState>, id: &str) -> Option<(String, u64, String)> {
    let g = state.lib.lock().ok()?;
    let l = g.as_ref()?;
    let row = l.attachment_by_id(id)?;
    Some((row.mime, row.size.max(0) as u64, row.name))
}

/// 单个附件允许常驻内存的上限；0 = 不限制
pub(crate) fn preview_memory_limit(app: &AppHandle) -> u64 {
    let mb = read_settings(app).preview_memory_mb as u64;
    let bytes = if mb == 0 { u64::MAX } else { mb * 1024 * 1024 };
    PREVIEW_MEMORY_LIMIT.store(bytes, Ordering::Relaxed);
    bytes
}

/// 把附件解密到预览缓存（<id>.<扩展名>），返回 (mime, 路径)。
/// 大附件走这条路：协议层之后从磁盘按 Range 读，不用每个请求都整份解密。
pub(crate) fn materialize_preview(state: &State<AppState>, id: &str) -> Option<(String, PathBuf)> {
    prune_preview_cache(std::time::Duration::from_secs(24 * 3600));
    let vault = state.vault.lock().ok().and_then(|v| v.clone())?;
    let (mime, name, salt, file) = {
        let g = state.lib.lock().ok()?;
        let l = g.as_ref()?;
        let row = l.attachment_by_id(id)?;
        (row.mime, row.name, row.salt, l.attachment_file(&vault, id))
    };
    let target = preview_cache_dir().join(preview_file_name(id, &name));
    if target.is_file() {
        return Some((mime, target));
    }
    // 同一附件只解一次，和内存预览共用一把锁
    let _guard = state.att_lock.lock();
    if target.is_file() {
        return Some((mime, target));
    }
    let bytes = if let Some(p) = file {
        fs::read(&p).ok().and_then(|blob| {
            if salt.is_empty() {
                Some(blob)
            } else {
                docfile::open(docfile::ATT_DOMAIN, &salt, id, &blob).ok()
            }
        })
    } else {
        state
            .lib
            .lock()
            .ok()
            .and_then(|g| g.as_ref().and_then(|l| l.attachment_bytes(&vault, id)))
    }?;
    docfile::write_atomic(&target, &bytes).ok()?;
    Some((mime, target))
}

pub(crate) fn media_response(
    mime: &str,
    bytes: &[u8],
    method: &tauri::http::Method,
    range_header: Option<&str>,
) -> tauri::http::Response<Vec<u8>> {
    let total = bytes.len() as u64;
    let mut status = 200u16;
    let mut content_range: Option<String> = None;
    let mut body = Vec::new();

    if method != tauri::http::Method::HEAD {
        if let Some(raw) = range_header {
            match parse_byte_range(raw, total) {
                Ok(Some((s, e))) => {
                    status = 206;
                    content_range = Some(format!("bytes {s}-{e}/{total}"));
                    body = bytes[s as usize..=e as usize].to_vec();
                }
                _ => {
                    status = 416;
                    content_range = Some(format!("bytes */{total}"));
                }
            }
        } else {
            body = bytes.to_vec();
        }
    }

    let mut builder = tauri::http::Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Accept-Ranges", "bytes")
        .header("Access-Control-Allow-Origin", "*")
        .header(
            "Access-Control-Expose-Headers",
            "Content-Range, Content-Length, Accept-Ranges",
        )
        .header("Cache-Control", "max-age=86400")
        .header(
            "Content-Length",
            if method == tauri::http::Method::HEAD {
                total.to_string()
            } else {
                body.len().to_string()
            },
        );
    if let Some(cr) = content_range {
        builder = builder.header("Content-Range", cr);
    }
    builder.body(body).unwrap()
}

/// 和 media_response 一样，但内容来自磁盘上的预览文件：按 Range 只读需要的一段，
/// 大视频拖进度不会每次都把整份文件读进内存。
pub(crate) fn media_response_from_file(
    mime: &str,
    path: &Path,
    method: &tauri::http::Method,
    range_header: Option<&str>,
) -> tauri::http::Response<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};

    let total = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut status = 200u16;
    let mut content_range: Option<String> = None;
    let mut body = Vec::new();

    if method != tauri::http::Method::HEAD {
        if let Some(raw) = range_header {
            match parse_byte_range(raw, total) {
                Ok(Some((s, e))) => {
                    status = 206;
                    content_range = Some(format!("bytes {s}-{e}/{total}"));
                    if let Ok(mut f) = fs::File::open(path) {
                        if f.seek(SeekFrom::Start(s)).is_ok() {
                            let mut buf = vec![0u8; (e - s + 1) as usize];
                            if f.read_exact(&mut buf).is_ok() {
                                body = buf;
                            }
                        }
                    }
                }
                _ => {
                    status = 416;
                    content_range = Some(format!("bytes */{total}"));
                }
            }
        } else if let Ok(bytes) = fs::read(path) {
            body = bytes;
        }
    }

    let mut builder = tauri::http::Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Accept-Ranges", "bytes")
        .header("Access-Control-Allow-Origin", "*")
        .header(
            "Access-Control-Expose-Headers",
            "Content-Range, Content-Length, Accept-Ranges",
        )
        .header("Cache-Control", "max-age=86400")
        .header(
            "Content-Length",
            if method == tauri::http::Method::HEAD {
                total.to_string()
            } else {
                body.len().to_string()
            },
        );
    if let Some(cr) = content_range {
        builder = builder.header("Content-Range", cr);
    }
    builder.body(body).unwrap()
}

pub(crate) fn documents_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .document_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("DesktopDocs")
}

pub(crate) fn vault_of_settings(s: &Settings) -> Result<PathBuf, String> {
    if s.vault_path.trim().is_empty() {
        return Err("还没选数据文件夹".to_string());
    }
    Ok(PathBuf::from(s.vault_path.trim()))
}

/// 提交前把 WAL 并回主库：整目录进 Git 时，library.db 必须是完整的自洽文件
pub(crate) fn checkpoint_lib(app: &AppHandle) {
    if let Some(st) = app.try_state::<AppState>() {
        if let Ok(g) = st.lib.lock() {
            if let Some(lib) = g.as_ref() {
                let _ = lib.checkpoint();
            }
        }
    }
}

pub(crate) fn machine_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "本机".to_string())
}

pub(crate) static GIT_LAST: Mutex<Option<GitSyncInfo>> = Mutex::new(None);
pub(crate) static GIT_BUSY: AtomicBool = AtomicBool::new(false);

pub(crate) fn epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn remember_git(ok: bool, blocked: bool, message: &str) {
    if let Ok(mut g) = GIT_LAST.lock() {
        *g = Some(GitSyncInfo {
            at: epoch_ms(),
            ok,
            blocked,
            message: message.to_string(),
        });
    }
}

#[cfg(test)]
mod preview_cache_tests {
    use super::*;

    #[test]
    fn preview_file_name_hides_original_name() {
        assert_eq!(preview_file_name("abc123", "借款合同.PDF"), "abc123.pdf");
        assert_eq!(preview_file_name("abc123", "无扩展名"), "abc123");
        assert_eq!(preview_file_name("abc123", "怪名.?"), "abc123");
    }

    #[test]
    fn serves_byte_range_from_disk() {
        let dir = std::env::temp_dir().join(format!("dd-preview-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("abc.pdf");
        fs::write(&file, b"0123456789").unwrap();

        let res = media_response_from_file(
            "application/pdf",
            &file,
            &tauri::http::Method::GET,
            Some("bytes=2-5"),
        );
        assert_eq!(res.status(), 206);
        assert_eq!(res.body().as_slice(), b"2345");

        let head =
            media_response_from_file("application/pdf", &file, &tauri::http::Method::HEAD, None);
        assert_eq!(head.status(), 200);
        assert!(head.body().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
