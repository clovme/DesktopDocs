// DesktopDocs · 本地配置的加密二进制存储
//
// 设置里虽然没有数据库口令，但有数据文件夹路径、最近打开的库、Git 远端等隐私信息。
// 落盘时不再写明文 JSON，而是：
//   文件内容 = DDCFGv1\0(8) ‖ nonce(12) ‖ AES-256-GCM(JSON, aad=SETTINGS_AAD)
//   密钥     = SHA256(产品域 + 版本 + 编译期固定秘密)
//
// 文件名去掉了 .dll / .so 伪装，统一叫 desktopdocs.cfg；仍是加密二进制，
// 不是文本配置，也不会被当成可执行文件。旧版本留下的伪装名会在启动时自动迁移。
//
// 注意：设置要在启动时自动读取，解密密钥只能编进程序，所以这层是静态混淆加密，
// 不是对抗逆向的密码箱。

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"DDCFGv1\0";
const AAD: &[u8] = b"DesktopDocs/settings/v1";

/// 编译进程序的配置密钥材料。分成几段拼，避免整串直接出现在字符串表里。
const KEY_PARTS: [&[u8]; 4] = [
    b"DesktopDocs/local-config/",
    b"clovme/DesktopDocs/",
    b"2026-11-30/settings-store/",
    b"aes-256-gcm/v1",
];

pub fn file_name() -> &'static str {
    "desktopdocs.cfg"
}

/// 旧版本用过的文件名：首次升级时读出来重新写到 desktopdocs.cfg，再删掉
pub fn old_file_names() -> &'static [&'static str] {
    &[
        "desktopdocs.cfg.dll",
        "libdesktopdocs.cfg.so",
        "libdesktopdocs.cfg.dylib",
        "settings.json",
    ]
}

fn key() -> [u8; 32] {
    let mut h = Sha256::new();
    for part in KEY_PARTS {
        h.update(part);
        h.update([0u8]);
    }
    let out = h.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&out[..32]);
    key
}

/// 文件是不是新的加密格式；不是的话交给调用方按旧 JSON 兼容读取
pub fn is_encrypted(blob: &[u8]) -> bool {
    blob.starts_with(MAGIC)
}

/// JSON 明文 → 加密二进制
pub fn seal(plain: &[u8]) -> Result<Vec<u8>, String> {
    let key = Zeroizing::new(key());
    let cipher =
        Aes256Gcm::new_from_slice(&key[..]).map_err(|e| format!("初始化配置加密器失败：{e}"))?;
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).map_err(|e| format!("生成配置随机数失败：{e}"))?;
    let body = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plain,
                aad: AAD,
            },
        )
        .map_err(|_| "加密配置失败".to_string())?;
    let mut out = Vec::with_capacity(MAGIC.len() + nonce.len() + body.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&body);
    Ok(out)
}

/// 加密二进制 → JSON 明文
pub fn open(blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    let rest = blob
        .strip_prefix(MAGIC)
        .ok_or_else(|| "不是 DesktopDocs 配置格式".to_string())?;
    if rest.len() < 12 + 16 {
        return Err("配置文件内容不完整".into());
    }
    let (nonce, body) = rest.split_at(12);
    let key = Zeroizing::new(key());
    let cipher =
        Aes256Gcm::new_from_slice(&key[..]).map_err(|e| format!("初始化配置解密器失败：{e}"))?;
    let plain = cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: body,
                aad: AAD,
            },
        )
        .map_err(|_| "配置解不开：密钥不匹配或文件被改动".to_string())?;
    Ok(Zeroizing::new(plain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_not_plain_text() {
        let plain = br#"{"vaultPath":"D:\\Docs\\Data","theme":"light"}"#;
        let blob = seal(plain).unwrap();
        assert!(is_encrypted(&blob));
        assert!(!blob.windows(9).any(|w| w == b"vaultPath"));
        let opened = open(&blob).unwrap();
        assert_eq!(opened.as_slice(), plain);
    }

    #[test]
    fn tampered_blob_fails() {
        let mut blob = seal(b"hello").unwrap();
        let last = blob.len() - 1;
        blob[last] ^= 0x55;
        assert!(open(&blob).is_err());
    }

    #[test]
    fn file_name_is_plain_cfg() {
        assert_eq!(file_name(), "desktopdocs.cfg");
        assert!(old_file_names().iter().any(|n| n.ends_with(".dll")));
    }
}
