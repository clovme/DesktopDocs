use std::fs;
use std::path::{Path, PathBuf};

use super::now_secs;

/// 递归删空目录：先清子目录，删不掉（里面还有文件）就留着
pub(super) fn rm_empty_tree(p: &Path) {
    if let Ok(rd) = fs::read_dir(p) {
        let kids: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        for k in kids {
            if k.is_dir() {
                rm_empty_tree(&k);
            }
        }
    }
    let _ = fs::remove_dir(p);
}

/* ------------------------------- 工具 ------------------------------- */

pub fn split_path(path: &str) -> (String, String) {
    match path.rsplit_once('/') {
        Some((f, n)) => (f.to_string(), n.to_string()),
        None => (String::new(), path.to_string()),
    }
}

pub fn join_path(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

pub(super) fn stem(name: &str) -> String {
    let lower = name.to_lowercase();
    if lower.ends_with(".markdown") {
        name[..name.len() - 9].to_string()
    } else if lower.ends_with(".md") {
        name[..name.len() - 3].to_string()
    } else {
        name.to_string()
    }
}

pub fn mime_of(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "ts" | "m2ts" | "mts" => "video/mp2t",
        "avi" => "video/x-msvideo",
        "wmv" => "video/x-ms-wmv",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        "aac" => "audio/aac",
        "pdf" => "application/pdf",
        "txt" | "md" | "markdown" => "text/plain; charset=utf-8",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "rtf" => "application/rtf",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

pub(super) fn join_rel(base: &Path, rel: &str) -> Result<PathBuf, String> {
    if rel.split(['/', '\\']).any(|p| p == "..") || rel.contains(':') {
        return Err("非法路径".into());
    }
    Ok(base.join(rel.trim_start_matches(['/', '\\'])))
}

/// 从 dir 往上删空目录，止于 stop；任何一层非空就停，绝不动文件
pub(super) fn prune_empty_dirs(mut dir: PathBuf, stop: &Path) {
    while dir != stop {
        if fs::remove_dir(&dir).is_err() {
            return;
        }
        match dir.parent() {
            Some(parent) => dir = parent.to_path_buf(),
            None => return,
        }
    }
}

/// 今天的年月日（UTC+8 的本地日历就用秒数换算，够用）
pub(super) fn ymd_today() -> (i64, i64, i64) {
    let days = now_secs().div_euclid(86400);
    // Howard Hinnant 的 civil_from_days
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 }.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// 从 from_dir 到 to_abs 的相对链接（都用 / 分隔），用于镜像里的图片地址
pub(super) fn rel_link(from_dir: &Path, to_abs: &Path) -> String {
    let mut base = from_dir.to_path_buf();
    let mut ups = 0usize;
    let rest: Vec<String> = loop {
        if let Ok(rest) = to_abs.strip_prefix(&base) {
            break rest
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect();
        }
        match base.parent() {
            Some(p) if !p.as_os_str().is_empty() => {
                base = p.to_path_buf();
                ups += 1;
            }
            _ => {
                break to_abs
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect();
            }
        }
    };
    let mut out = "../".repeat(ups);
    out.push_str(&rest.join("/"));
    out
}
