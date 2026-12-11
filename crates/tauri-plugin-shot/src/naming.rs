// 文件名与临时件：插件对外只承诺「insert 会给一个 PNG 路径」，怎么起名、放哪、多久清，
// 都在这里。

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 插入宿主文档走「临时文件 + 事件」，不把几 MB 的字节塞进 IPC，
/// 也不越过宿主自己的附件管道（加密、封面、索引都还在宿主手里）。
pub fn stage_for_insert(png: &[u8], name: Option<&str>) -> Result<String, String> {
    let dir = std::env::temp_dir().join("tauri-plugin-shot-inbox");
    fs::create_dir_all(&dir).map_err(|e| format!("建临时目录失败：{e}"))?;
    prune_inbox(&dir);

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let base = sanitize_name(name.unwrap_or("截图"));
    let path = dir.join(format!("{base}-{stamp}.png"));
    fs::write(&path, png).map_err(|e| format!("写临时截图失败：{e}"))?;
    Ok(path.to_string_lossy().to_string())
}

/// 文件名里不能出现的字符换掉，别让 Windows 直接拒绝落盘
pub fn sanitize_name(raw: &str) -> String {
    let mut s: String = raw
        .trim()
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if (c as u32) < 0x20 => '-',
            c => c,
        })
        .collect();
    if s.chars().count() > 60 {
        s = s.chars().take(60).collect();
    }
    if s.trim().is_empty() {
        "截图".to_string()
    } else {
        s.trim().to_string()
    }
}

/// 只留最近一天：截图临时件，宿主没接走就该消失
fn prune_inbox(dir: &PathBuf) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let cutoff = SystemTime::now() - Duration::from_secs(24 * 3600);
    for e in entries.flatten() {
        let Ok(meta) = e.metadata() else { continue };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if modified < cutoff {
            let _ = fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_keeps_chinese_and_drops_illegal() {
        assert_eq!(
            sanitize_name("截图 2026/12/04 17:30"),
            "截图 2026-12-04 17-30"
        );
        assert_eq!(sanitize_name("   "), "截图");
        assert_eq!(sanitize_name("a\"b<c>d|e"), "a-b-c-d-e");
    }

    #[test]
    fn sanitize_caps_length() {
        let long = "长".repeat(200);
        assert_eq!(sanitize_name(&long).chars().count(), 60);
    }
}
