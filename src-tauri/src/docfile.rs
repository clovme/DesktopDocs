// DesktopDocs · 正文与附件的落盘加密
//
// 设计：正文不再躺进 SQLite，每篇文档 / 每个附件落成磁盘上的一个密文文件：
//   文件内容 = nonce(12) ‖ AES-256-GCM(明文)
//   密钥     = SHA256("DesktopDocs/<域>/v1" ‖ salt ‖ id)
//
// 要点：salt 和 id 都存在库里（加密库时随之被加密），与数据库密码完全无关。
//   → 换数据库密码 / 整库解密都不需要重写任何文件（rekey 只动库本身）。
//   → 代价：明文库时 salt 和 id 明文可读，这层只算「内容不进库 + 混淆」，
//     真正的保护仍然只有「库设了数据库密码」这一条。
//
// 文件名用 id 而不是标题：标题里有冒号等 Windows 非法字符，而且改名不该动文件。

use std::fs;
use std::path::Path;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub const DOC_DOMAIN: &str = "doc";
pub const ATT_DOMAIN: &str = "att";

const ID_LEN: usize = 16;
const ALPH: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// 16 位 base36 NanoID：只含 0-9a-z，文件名、URL 都安全
pub fn new_id() -> String {
    let mut out = String::with_capacity(ID_LEN);
    while out.len() < ID_LEN {
        let mut buf = [0u8; 1];
        if getrandom::getrandom(&mut buf).is_err() {
            // 极端情况下退化成时间戳兜底，绝不返回空 id
            out.push_str(&format!(
                "{:x}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            continue;
        }
        // 256 不是 36 的整数倍，取尾部丢弃一点点，保证均匀
        if buf[0] < 252 {
            out.push(ALPH[(buf[0] as usize) % 36] as char);
        }
    }
    out
}

/// 每个文件一份 16 字节 salt
pub fn new_salt() -> Vec<u8> {
    let mut salt = vec![0u8; 16];
    if getrandom::getrandom(&mut salt).is_err() {
        // 兜底：用时间 + 进程号填，仍然保证不重复到可用程度
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1);
        for (i, b) in salt.iter_mut().enumerate() {
            *b = ((n >> ((i % 8) * 8)) & 0xff) as u8 ^ (i as u8) ^ (std::process::id() as u8);
        }
    }
    salt
}

/// 派生密钥：域 + salt + id，三段拼起来做 SHA-256
fn key_for(domain: &str, salt: &[u8], id: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"DesktopDocs/");
    h.update(domain.as_bytes());
    h.update(b"/v1\0");
    h.update(salt);
    h.update(b"\0");
    h.update(id.as_bytes());
    let out = h.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&out[..32]);
    key
}

/// 加密：返回 nonce ‖ 密文（含 16 字节 GCM tag）
pub fn seal(domain: &str, salt: &[u8], id: &str, plain: &[u8]) -> Result<Vec<u8>, String> {
    let key = Zeroizing::new(key_for(domain, salt, id));
    let cipher =
        Aes256Gcm::new_from_slice(&key[..]).map_err(|e| format!("初始化加密器失败：{e}"))?;
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).map_err(|e| format!("生成随机数失败：{e}"))?;
    let body = cipher
        .encrypt(Nonce::from_slice(&nonce), plain)
        .map_err(|_| "加密失败".to_string())?;
    let mut out = Vec::with_capacity(12 + body.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&body);
    Ok(out)
}

/// 解密；salt / id 对不上或文件被改过都会失败
pub fn open(domain: &str, salt: &[u8], id: &str, blob: &[u8]) -> Result<Vec<u8>, String> {
    if blob.len() < 12 + 16 {
        return Err("文件内容不完整".into());
    }
    let key = Zeroizing::new(key_for(domain, salt, id));
    let cipher =
        Aes256Gcm::new_from_slice(&key[..]).map_err(|e| format!("初始化解密器失败：{e}"))?;
    let (nonce, body) = blob.split_at(12);
    cipher
        .decrypt(Nonce::from_slice(nonce), body)
        .map_err(|_| "文件解不开：密钥不匹配或内容被改动".to_string())
}

/// 原子写：先写 .tmp 再 rename，避免半个文件
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes).map_err(|e| format!("写入失败：{e}"))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("替换文件失败：{e}")
    })
}

/// 文件名里只留 id：id 是 base36，天然安全
pub fn doc_file_name(id: &str) -> String {
    format!("{id}.dd")
}

/// 目录名清洗：Windows 非法字符换下划线，保留层级
pub fn safe_folder(folder: &str) -> String {
    folder
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.chars()
                .map(|c| match c {
                    '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
                    c if (c as u32) < 32 => '_',
                    c => c,
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// 附件扩展名（带点，小写）；没有扩展名返回空串
pub fn ext_of(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, e))
            if !e.is_empty() && e.len() <= 8 && e.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            format!(".{}", e.to_lowercase())
        }
        _ => String::new(),
    }
}
