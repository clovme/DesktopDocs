//! 恢复密钥：忘记数据库密码时的离线后门。
//!
//! 设计取舍：
//! - 不把恢复密钥存盘，只存「用恢复密钥派生出的密钥加密后的数据库密码」；
//! - 恢复密钥是 160 位随机数，只生成时返回一次，磁盘上没有任何明文；
//! - 因为输入本身是高熵随机数，这里用带域分隔的 SHA-256 派生即可，
//!   不需要 Argon2 那种抗暴力破解的慢 KDF；
//! - 落盘文件再套一层写死密钥的二进制壳，只是让文件「不像 JSON 明文」，
//!   防随手查看，不防逆向；真正保护数据库密码的仍然是恢复密钥。
#![cfg_attr(not(feature = "sqlcipher"), allow(dead_code))]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

const FILE_NAME: &str = "recovery.bin";
const LEGACY_FILE_NAME: &str = "recovery.json";
const VERSION: u8 = 1;
const AAD: &[u8] = b"DesktopDocs/recovery-key/v1";
const KDF_LABEL: &[u8] = b"DesktopDocs/recovery-kdf/v1";
/// 外层二进制壳：magic + 版本 + salt + nonce + 密文
const SHELL_MAGIC: &[u8; 8] = b"DDRCBIN\0";
const SHELL_VERSION: u8 = 1;
const SHELL_AAD: &[u8] = b"DesktopDocs/recovery-shell/v1";
const SHELL_HEADER: usize = 8 + 1 + 16 + 12;
/// 写死在程序里的壳密钥：只做「别让人一眼看懂」的混淆层，不算安全边界
const SHELL_SECRET: &[u8] = b"DesktopDocs/recovery-shell/v1/9f2c7a4e6b1d8350c5f2";
/// 20 字节 = 160 位，正好编码成 32 个 Base32 字符
const KEY_BYTES: usize = 20;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryStatus {
    pub enabled: bool,
    pub created: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoverySecret {
    pub key: String,
    pub created: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct RecoveryFile {
    v: u8,
    created: u64,
    salt: String,
    nonce: String,
    cipher: String,
}

impl RecoveryFile {
    pub fn created(&self) -> u64 {
        self.created
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn file_path(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

/* ------------------------------ 密钥编码 ------------------------------ */

fn b32_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() * 8 + 4) / 5);
    let mut buf: u32 = 0;
    let mut bits = 0u32;
    for &b in bytes {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buf >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn b32_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(s.len() * 5 / 8);
    let mut buf: u32 = 0;
    let mut bits = 0u32;
    for raw in s.chars() {
        // Crockford：I/L 当 1，O 当 0
        let c = match raw {
            'I' | 'L' | 'i' | 'l' => '1',
            'O' | 'o' => '0',
            c => c.to_ascii_uppercase(),
        };
        let v = ALPHABET
            .iter()
            .position(|&x| x == c as u8)
            .ok_or_else(|| format!("恢复密钥里有非法字符：{raw}"))? as u32;
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    if bits > 0 && (buf & ((1 << bits) - 1)) != 0 {
        return Err("恢复密钥末尾有多余的位，可能抄错了".into());
    }
    Ok(out)
}

/// 2 个字符的校验位：取 SHA-256 前 10 位
fn checksum(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    let bits = ((d[0] as u16) << 2) | ((d[1] as u16) >> 6);
    let mut s = String::with_capacity(2);
    s.push(ALPHABET[(bits >> 5) as usize] as char);
    s.push(ALPHABET[(bits & 31) as usize] as char);
    s
}

fn format_key(body: &str, check: &str) -> String {
    let mut parts: Vec<&str> = body
        .as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect();
    parts.push(check);
    parts.join("-")
}

/// 生成一把新的恢复密钥，返回「给人看的形式」和原始字节
pub fn generate() -> (String, [u8; KEY_BYTES]) {
    let mut bytes = [0u8; KEY_BYTES];
    getrandom::getrandom(&mut bytes).expect("生成恢复密钥失败：系统随机数不可用");
    let body = b32_encode(&bytes);
    let check = checksum(&bytes);
    (format_key(&body, &check), bytes)
}

/// 把用户输入的密钥（允许小写、空格、连字符、I/L/O 混淆）还原成字节
pub fn normalize_key(raw: &str) -> Result<[u8; KEY_BYTES], String> {
    let s: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase();
    if s.len() != 34 {
        return Err("恢复密钥长度不对，应该是 8 组 4 位字母数字".into());
    }
    let (body, check) = s.split_at(32);
    let bytes = b32_decode(body)?;
    if bytes.len() != KEY_BYTES {
        return Err("恢复密钥长度不对".into());
    }
    let expect = checksum(&bytes);
    if check != expect {
        return Err("恢复密钥校验位不对，可能抄错了".into());
    }
    let mut out = [0u8; KEY_BYTES];
    out.copy_from_slice(&bytes);
    Ok(out)
}

/* ------------------------------ 包裹 / 解包 ------------------------------ */

fn derive(bytes: &[u8], salt: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut h = Sha256::new();
    h.update(KDF_LABEL);
    h.update(salt);
    h.update(bytes);
    Zeroizing::new(h.finalize().into())
}

/// 用恢复密钥把数据库密码包成可落盘的密文
pub fn seal(password: &str, key: &[u8]) -> Result<RecoveryFile, String> {
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut salt).map_err(|e| format!("生成盐失败：{e}"))?;
    getrandom::getrandom(&mut nonce).map_err(|e| format!("生成随机数失败：{e}"))?;
    let kek = derive(key, &salt);
    let cipher =
        Aes256Gcm::new_from_slice(kek.as_ref()).map_err(|_| "初始化加密器失败".to_string())?;
    let ct = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: password.as_bytes(),
                aad: AAD,
            },
        )
        .map_err(|_| "加密数据库密码失败".to_string())?;
    Ok(RecoveryFile {
        v: VERSION,
        created: now_ms(),
        salt: B64.encode(salt),
        nonce: B64.encode(nonce),
        cipher: B64.encode(ct),
    })
}

/// 用恢复密钥解开数据库密码；密钥不对时 GCM 会直接失败
pub fn open_password(file: &RecoveryFile, key: &[u8]) -> Result<Zeroizing<String>, String> {
    if file.v != VERSION {
        return Err("恢复密钥文件版本不支持，请重新生成".into());
    }
    let salt = B64
        .decode(&file.salt)
        .map_err(|_| "恢复记录损坏（salt）".to_string())?;
    let nonce = B64
        .decode(&file.nonce)
        .map_err(|_| "恢复记录损坏（nonce）".to_string())?;
    let ct = B64
        .decode(&file.cipher)
        .map_err(|_| "恢复记录损坏（密文）".to_string())?;
    if nonce.len() != 12 {
        return Err("恢复记录损坏（nonce 长度）".into());
    }
    let kek = derive(key, &salt);
    let cipher =
        Aes256Gcm::new_from_slice(kek.as_ref()).map_err(|_| "初始化解密器失败".to_string())?;
    let pt = cipher
        .decrypt(Nonce::from_slice(&nonce), Payload { msg: &ct, aad: AAD })
        .map_err(|_| "恢复密钥不对，解不开这条记录".to_string())?;
    let s = String::from_utf8(pt).map_err(|_| "恢复记录里的密码已损坏".to_string())?;
    Ok(Zeroizing::new(s))
}

/* ------------------------------ 落盘 ------------------------------ */

fn legacy_path(dir: &Path) -> PathBuf {
    dir.join(LEGACY_FILE_NAME)
}

fn shell_key(salt: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut h = Sha256::new();
    h.update(SHELL_SECRET);
    h.update(salt);
    h.update(b"shell");
    Zeroizing::new(h.finalize().into())
}

/// 把内层记录序列化后再套一层二进制壳
fn encode_shell(file: &RecoveryFile) -> Result<Vec<u8>, String> {
    let inner = serde_json::to_vec(file).map_err(|e| format!("序列化恢复记录失败：{e}"))?;
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut salt).map_err(|e| format!("生成盐失败：{e}"))?;
    getrandom::getrandom(&mut nonce).map_err(|e| format!("生成随机数失败：{e}"))?;
    let key = shell_key(&salt);
    let cipher =
        Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| "初始化壳加密器失败".to_string())?;
    let ct = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &inner,
                aad: SHELL_AAD,
            },
        )
        .map_err(|_| "加密恢复记录失败".to_string())?;
    let mut out = Vec::with_capacity(SHELL_HEADER + ct.len());
    out.extend_from_slice(SHELL_MAGIC);
    out.push(SHELL_VERSION);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

fn decode_shell(raw: &[u8]) -> Option<RecoveryFile> {
    if raw.len() < SHELL_HEADER || raw[..8] != SHELL_MAGIC[..] || raw[8] != SHELL_VERSION {
        return None;
    }
    let salt = &raw[9..25];
    let nonce = &raw[25..37];
    let ct = &raw[SHELL_HEADER..];
    let key = shell_key(salt);
    let cipher = Aes256Gcm::new_from_slice(key.as_ref()).ok()?;
    let pt = cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ct,
                aad: SHELL_AAD,
            },
        )
        .ok()?;
    serde_json::from_slice(&pt).ok()
}

fn read_legacy(dir: &Path) -> Option<RecoveryFile> {
    let raw = fs::read(legacy_path(dir)).ok()?;
    serde_json::from_slice(&raw).ok()
}

fn read_file(dir: &Path) -> Option<RecoveryFile> {
    if let Ok(raw) = fs::read(file_path(dir)) {
        if let Some(f) = decode_shell(&raw) {
            return Some(f);
        }
    }
    // 老版本是明文 JSON：读出来顺手迁到二进制壳
    let f = read_legacy(dir)?;
    let _ = save(dir, &f);
    Some(f)
}

pub fn status(dir: &Path) -> RecoveryStatus {
    match read_file(dir) {
        Some(f) => RecoveryStatus {
            enabled: true,
            created: f.created,
        },
        None => RecoveryStatus {
            enabled: false,
            created: 0,
        },
    }
}

pub fn save(dir: &Path, file: &RecoveryFile) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("创建恢复密钥目录失败：{e}"))?;
    let tmp = dir.join(format!("{FILE_NAME}.tmp"));
    let raw = encode_shell(file)?;
    fs::write(&tmp, raw).map_err(|e| format!("写入恢复记录失败：{e}"))?;
    fs::rename(&tmp, file_path(dir)).map_err(|e| format!("保存恢复记录失败：{e}"))?;
    // 迁移完成，旧明文文件不该再留着
    let _ = fs::remove_file(legacy_path(dir));
    Ok(())
}

pub fn load(dir: &Path) -> Option<RecoveryFile> {
    read_file(dir)
}

/// 删掉恢复记录；返回之前是否存在
pub fn remove(dir: &Path) -> bool {
    let existed = file_path(dir).exists() || legacy_path(dir).exists();
    let _ = fs::remove_file(file_path(dir));
    let _ = fs::remove_file(legacy_path(dir));
    existed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_roundtrip_accepts_lowercase_and_confusables() {
        let (shown, bytes) = generate();
        assert_eq!(shown.split('-').count(), 9);
        let parsed = normalize_key(&shown).unwrap();
        assert_eq!(parsed, bytes);

        // 小写、去连字符、I/L/O 混淆都应该能还原
        let messy = shown.replace('-', " ").to_lowercase();
        assert_eq!(normalize_key(&messy).unwrap(), bytes);
    }

    #[test]
    fn wrong_checksum_is_rejected() {
        let (shown, _) = generate();
        let mut s = shown.replace('-', "");
        let last = s.pop().unwrap();
        s.push(if last == '0' { '1' } else { '0' });
        assert!(normalize_key(&s).is_err());
    }

    #[test]
    fn seal_and_open_roundtrip() {
        let (_, bytes) = generate();
        let file = seal("correct horse battery staple", &bytes).unwrap();
        let opened = open_password(&file, &bytes).unwrap();
        assert_eq!(opened.as_str(), "correct horse battery staple");

        let (_, other) = generate();
        assert!(open_password(&file, &other).is_err());
    }

    #[test]
    fn status_and_remove() {
        let dir = std::env::temp_dir().join(format!("dd-recovery-status-{}", now_ms()));
        assert!(!status(&dir).enabled);
        let (_, bytes) = generate();
        let file = seal("abcdefgh", &bytes).unwrap();
        save(&dir, &file).unwrap();
        let st = status(&dir);
        assert!(st.enabled);
        assert!(remove(&dir));
        assert!(!status(&dir).enabled);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shell_file_is_binary_and_hides_password() {
        let dir = std::env::temp_dir().join(format!("dd-recovery-shell-{}", now_ms()));
        let (_, bytes) = generate();
        let file = seal("my-secret-password", &bytes).unwrap();
        save(&dir, &file).unwrap();

        let raw = fs::read(file_path(&dir)).unwrap();
        assert_eq!(&raw[..8], &SHELL_MAGIC[..]);
        // 文件里不应该出现 JSON 字段名，也不应该出现数据库密码
        assert!(!raw.windows(6).any(|w| w == b"cipher"));
        assert!(!raw.windows(18).any(|w| w == b"my-secret-password"));

        let loaded = load(&dir).unwrap();
        assert_eq!(
            open_password(&loaded, &bytes).unwrap().as_str(),
            "my-secret-password"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_json_is_migrated_to_binary() {
        let dir = std::env::temp_dir().join(format!("dd-recovery-legacy-{}", now_ms()));
        fs::create_dir_all(&dir).unwrap();
        let (_, bytes) = generate();
        let file = seal("abcdefgh", &bytes).unwrap();
        fs::write(legacy_path(&dir), serde_json::to_vec(&file).unwrap()).unwrap();

        let st = status(&dir);
        assert!(st.enabled);
        assert!(file_path(&dir).exists());
        assert!(!legacy_path(&dir).exists());

        let loaded = load(&dir).unwrap();
        assert_eq!(open_password(&loaded, &bytes).unwrap().as_str(), "abcdefgh");
        let _ = fs::remove_dir_all(&dir);
    }
}
