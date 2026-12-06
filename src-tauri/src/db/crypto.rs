use std::fs;
use std::path::Path;

use rusqlite::Connection;
#[cfg(feature = "sqlcipher")]
use zeroize::Zeroizing;

/* --------------------------- 加密 / 解密 / 换密码 --------------------------- */

/// 库文件头是不是明文 SQLite（16 字节魔数）
pub fn is_plain_db(path: &Path) -> bool {
    use std::io::Read;
    let mut f = match fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut head = [0u8; 16];
    if f.read_exact(&mut head).is_err() {
        return false;
    }
    &head == b"SQLite format 3\0"
}

/// 加密库文件头里的 16 字节 salt（base64）；明文库 / 空文件返回 None
pub fn db_salt_of(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = fs::File::open(path).ok()?;
    let mut head = [0u8; 16];
    f.read_exact(&mut head).ok()?;
    if &head == b"SQLite format 3\0" {
        return None;
    }
    const B: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(24);
    for c in head.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B[(n >> 18) as usize & 63] as char);
        out.push(B[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            B[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            B[n as usize & 63] as char
        } else {
            '='
        });
    }
    Some(out)
}

fn sql_quote(s: &str) -> String {
    s.replace('\'', "''")
}

/// 用一个口令试着打开库并读一下结构：能读通才是真口令
pub fn verify_file(path: &Path, pass: &str) -> bool {
    if !path.is_file() {
        return false;
    }
    let conn = match Connection::open(path) {
        Ok(c) => c,
        Err(_) => return false,
    };
    let _ = conn.execute_batch(&format!("PRAGMA key = '{}';", sql_quote(pass)));
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .is_ok()
}

/// 把一个库文件从「明文 / 某口令」转成「明文 / 另一口令」：
/// `from = None` 表示现在没有密码，`to = None` 表示转成明文。
/// 走 sqlcipher_export 到临时文件再整文件替换，避免 PRAGMA rekey 在 WAL 下的坑。
#[cfg(feature = "sqlcipher")]
pub fn convert_file(path: &Path, from: Option<&str>, to: Option<&str>) -> Result<(), String> {
    let conn = Connection::open(path).map_err(|e| format!("打开数据库失败：{e}"))?;
    if let Some(p) = from {
        if p.is_empty() {
            return Err("旧密码不能为空".into());
        }
        conn.execute_batch(&Zeroizing::new(format!(
            "PRAGMA key = '{}';",
            Zeroizing::new(sql_quote(p)).as_str()
        )))
        .map_err(|e| format!("设置旧密钥失败：{e}"))?;
    }
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .map_err(|_| "原密码不对，打不开这个文档库".to_string())?;
    // WAL 里还有没落盘的内容，先 checkpoint 成单文件
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    let _: String = conn
        .query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))
        .unwrap_or_default();

    let tmp = path.with_extension("rekey-tmp");
    let _ = fs::remove_file(&tmp);
    let tmp_s = tmp.to_string_lossy().replace('\'', "''");
    let key_clause = Zeroizing::new(match to {
        Some(p) if !p.is_empty() => format!("KEY '{}'", Zeroizing::new(sql_quote(p)).as_str()),
        _ => "KEY ''".to_string(),
    });
    let sql = Zeroizing::new(format!(
        "ATTACH DATABASE '{tmp_s}' AS target {key_clause};\n\
         SELECT sqlcipher_export('target');\n\
         DETACH DATABASE target;",
        key_clause = key_clause.as_str()
    ));
    conn.execute_batch(&sql)
        .map_err(|e| format!("转换数据库失败：{e}"))?;
    drop(conn);
    for suffix in ["-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{suffix}", path.to_string_lossy()));
    }
    fs::rename(&tmp, path).map_err(|e| format!("替换库文件失败：{e}"))?;

    // 转完立刻验一遍，别把打不开的文件留在原地
    let ok = match to {
        Some(p) => verify_file(path, p),
        None => is_plain_db(path),
    };
    if !ok {
        return Err("转换后校验失败，库文件没有被正确写入".into());
    }
    Ok(())
}
