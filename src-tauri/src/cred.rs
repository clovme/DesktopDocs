use std::path::Path;

use zeroize::Zeroizing;

use crate::dpapi;

/* --------------------------- Windows 凭据（记住数据库密码） --------------------------- */

pub(crate) const CRED_SERVICE: &str = "com.desktopdocs.app";

/// 凭据值前缀：`ddc1:` 后面是 base64(DPAPI 密文)，凭据管理器里看不到明文口令
pub(crate) const CRED_PREFIX: &str = "ddc1:";

/// 凭据只用固定条目名：库换了文件夹、换了盘，这台电脑记住的密码照样能自动开库。
/// 应用一次只服务一个库，没必要按路径分开记（也不把用户目录暴露在凭据管理器里）。
pub(crate) const CRED_ACCOUNT: &str = "db-key";

/// 老版本按「库绝对路径的哈希」记条目，读到就迁移到固定名下（见 cred_get）
pub(crate) fn cred_account_legacy(root: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let norm = root
        .canonicalize()
        .unwrap_or_else(|_| root.to_path_buf())
        .to_string_lossy()
        .to_lowercase();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    norm.hash(&mut h);
    format!("db-{:016x}", h.finish())
}

/* -------- 凭据里那层加密：DPAPI（当前 Windows 用户 + 本机绑定，附带库的熵） -------- */

/// 额外的熵：应用常量 + 条目名，别的程序即便拿到凭据也解不开
pub(crate) fn cred_entropy(account: &str) -> Vec<u8> {
    let mut v = b"DesktopDocs/cred/v1\0".to_vec();
    v.extend_from_slice(account.as_bytes());
    v
}

pub(crate) fn b64_encode(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = ((chunk[0] as u32) << 16)
            | ((*chunk.get(1).unwrap_or(&0) as u32) << 8)
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(A[((n >> 18) & 63) as usize] as char);
        out.push(A[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            A[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            A[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub(crate) fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    let s: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if s.is_empty() || s.len() % 4 != 0 {
        return Err("凭据内容长度不对".into());
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    for chunk in s.chunks(4) {
        let mut v = [0u32; 4];
        let mut pad = 0usize;
        for (i, &c) in chunk.iter().enumerate() {
            v[i] = match c {
                b'A'..=b'Z' => (c - b'A') as u32,
                b'a'..=b'z' => (c - b'a' + 26) as u32,
                b'0'..=b'9' => (c - b'0' + 52) as u32,
                b'+' => 62,
                b'/' => 63,
                b'=' => {
                    pad += 1;
                    0
                }
                _ => return Err("凭据内容含非法字符".into()),
            };
        }
        let n = (v[0] << 18) | (v[1] << 12) | (v[2] << 6) | v[3];
        out.push(((n >> 16) & 0xff) as u8);
        if pad < 2 {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if pad < 1 {
            out.push((n & 0xff) as u8);
        }
    }
    Ok(out)
}

/// 口令 → 凭据里存的字符串（加密后）
pub(crate) fn cred_seal_as(account: &str, plain: &str) -> Result<String, String> {
    let ent = cred_entropy(account);
    let blob = dpapi::protect(plain.as_bytes(), &ent)?;
    Ok(format!("{CRED_PREFIX}{}", b64_encode(&blob)))
}

/// 当前条目名下加密口令
pub(crate) fn cred_seal(plain: &str) -> Result<String, String> {
    cred_seal_as(CRED_ACCOUNT, plain)
}

/// 凭据里存的字符串 → 口令（解密后）；旧版明文凭据也会原样返回
pub(crate) fn cred_open_as(account: &str, raw: &str) -> Result<String, String> {
    let enc = raw.strip_prefix(CRED_PREFIX).ok_or("凭据里不是密文")?;
    let blob = b64_decode(enc)?;
    let ent = cred_entropy(account);
    let plain = Zeroizing::new(dpapi::unprotect(&blob, &ent)?);
    String::from_utf8(plain.to_vec()).map_err(|_| "凭据内容不是文本".into())
}

/// 当前条目名下的口令（测试用）
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn cred_open(raw: &str) -> Result<String, String> {
    cred_open_as(CRED_ACCOUNT, raw)
}

/// 读某条目名下记住的口令；`upgrade` = 顺手把旧版明文凭据改成密文
pub(crate) fn cred_read(account: &str, upgrade: bool) -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(CRED_SERVICE, account).map_err(|e| e.to_string())?;
    let raw = match entry.get_password() {
        Ok(p) => p,
        Err(keyring::Error::NoEntry) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    if !raw.starts_with(CRED_PREFIX) {
        // 旧版凭据里存的是明文：顺手升级成密文，这次照旧返回明文
        if upgrade {
            if let Ok(sealed) = cred_seal_as(account, &raw) {
                let _ = entry.set_password(&sealed);
            }
        }
        return Ok(Some(raw));
    }
    // 解不开（换了机器 / 换了用户 / 被人改过）：当作这台机器没记过，转手输
    Ok(cred_open_as(account, &raw).ok())
}

/* ------------------------------- 自测 ------------------------------- */

/// 只测凭据那层加密：口令能封能解，且凭据里看不到明文
#[cfg(all(test, windows))]
mod cred_seal_tests {
    use super::*;

    #[test]
    fn seal_roundtrip() {
        let sealed = cred_seal("p@ss-中文-42").expect("封口失败");
        assert!(sealed.starts_with(CRED_PREFIX));
        assert!(!sealed.contains("p@ss"), "凭据里不该出现明文");
        assert_eq!(cred_open(&sealed).expect("解封失败"), "p@ss-中文-42");
        // 条目名不同（entropy 不同）就解不开
        assert!(cred_open_as("other-entry", &sealed).is_err());
    }

    /// 真进一次 Windows 凭据管理器：写进去的必须是密文（用完即删）
    #[test]
    fn keyring_stores_ciphertext() {
        let entry = keyring::Entry::new("com.desktopdocs.app.selftest", "cred-format").unwrap();
        let sealed = cred_seal("db-pass-123").unwrap();
        entry.set_password(&sealed).unwrap();
        let stored = entry.get_password().unwrap();
        assert!(
            stored.starts_with(CRED_PREFIX),
            "凭据里存的应是 ddc1: 前缀的密文"
        );
        assert!(!stored.contains("db-pass-123"), "凭据里不该有明文口令");
        assert_eq!(cred_open(&stored).unwrap(), "db-pass-123");
        entry.delete_credential().unwrap();
    }
}
