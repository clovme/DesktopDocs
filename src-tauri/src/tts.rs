//! 语音朗读：直连微软 Edge「大声朗读」的在线合成接口。
//!
//! 这里不做 Azure 账号体系，也不走第三方中转。请求格式与 `edge-tts` 一致：
//! WebSocket + SSML，`Sec-MS-GEC` 由本机时间现算。它适合个人自用，
//! 不是微软公开承诺的正式 API，所以设置里默认关闭。

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, connect};

const WIN_EPOCH: i64 = 11_644_473_600;
const TRUSTED_CLIENT_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
const SEC_MS_GEC_VERSION: &str = "2-143.0.3650.75";
const ORIGIN: &str = "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold";
const MAX_TEXT_CHARS: usize = 120_000;
/// 单次 SSML 的正文上限，留足 XML 与请求头的字节余量
const CHUNK_BYTES: usize = 2_800;
/// 设置里的语速上限：+500% = 6 倍速
const MAX_RATE: i32 = 500;
/// Edge 的 SSML rate 实际上最多到 +100%（2 倍速），再快由播放器继续加速
const MAX_SYNTH_RATE: i32 = 100;

/// 语音缓存：AES-256-GCM 加密后落盘，只保存密文；前端需要播放时才解密到内存
const CACHE_MAGIC: &[u8; 8] = b"DDTTSv1\0";
const CACHE_AAD: &[u8] = b"DesktopDocs/tts-cache/v1";
/// DPAPI 额外熵：换用户 / 换机器都解不开缓存密钥
const CACHE_KEY_ENTROPY: &[u8] = b"DesktopDocs/tts-cache-key/v1";
pub const DEFAULT_CACHE_MB: u32 = 200;
pub const MIN_CACHE_MB: u32 = 10;
pub const MAX_CACHE_MB: u32 = 4096;

const SHA256_INITIAL: [u32; 8] = [
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19,
];
const SHA256_STATE: [u32; 8] = [
    0xFD9FBEA2, 0x91243CE7, 0xBE499094, 0xCD2E1E0A, 0x6C006F49, 0x04BD35AB, 0xFEB0A7E4, 0x03EFFBD2,
];
const SHA256_SCHEDULE: [u32; 14] = [
    0xEB24BF9E, 0x1558691F, 0xA0C09EE2, 0x0CFA32BA, 0xA622EE8C, 0xD1DD9491, 0xC0DD25A0, 0xF9E70AB6,
    0xF0C31573, 0x7058CE4E, 0x7188E606, 0x00E5AB33, 0xD258B060, 0x72766564,
];
const SHA256_ROUND_CONSTANTS: [u32; 64] = [
    0x428A2F98, 0x71374491, 0xB5C0FBCF, 0xE9B5DBA5, 0x3956C25B, 0x59F111F1, 0x923F82A4, 0xAB1C5ED5,
    0xD807AA98, 0x12835B01, 0x243185BE, 0x550C7DC3, 0x72BE5D74, 0x80DEB1FE, 0x9BDC06A7, 0xC19BF174,
    0xE49B69C1, 0xEFBE4786, 0x0FC19DC6, 0x240CA1CC, 0x2DE92C6F, 0x4A7484AA, 0x5CB0A9DC, 0x76F988DA,
    0x983E5152, 0xA831C66D, 0xB00327C8, 0xBF597FC7, 0xC6E00BF3, 0xD5A79147, 0x06CA6351, 0x14292967,
    0x27B70A85, 0x2E1B2138, 0x4D2C6DFC, 0x53380D13, 0x650A7354, 0x766A0ABB, 0x81C2C92E, 0x92722C85,
    0xA2BFE8A1, 0xA81A664B, 0xC24B8B70, 0xC76C51A3, 0xD192E819, 0xD6990624, 0xF40E3585, 0x106AA070,
    0x19A4C116, 0x1E376C08, 0x2748774C, 0x34B0BCB5, 0x391C0CB3, 0x4ED8AA4A, 0x5B9CCA4F, 0x682E6FF3,
    0x748F82EE, 0x78A5636F, 0x84C87814, 0x8CC70208, 0x90BEFFFA, 0xA4506CEB, 0xBEF9A3F7, 0xC67178F2,
];
const SHA256_ADJUSTMENT: u32 = 0xC9DC06A7;
const SHA256_SIGMA0_ADJUSTMENT: u32 = 0x059C0B80;
const SHA256_SIGMA1_ADJUSTMENT: u32 = 0x000B92C0;
const CS64_COEFFICIENTS: [(u32, u32); 14] = [
    (0xE82E91B1, 0xB32700D0),
    (0x44DE24C6, 0x88DFF51D),
    (0x3BEB65BC, 0x29514038),
    (0xC89C5933, 0xB328CBDF),
    (0x8D1EC211, 0xD405B4D5),
    (0x314EF5D5, 0x26E55F3C),
    (0xE92491B1, 0x607801C6),
    (0xF0A5B9D5, 0x82B2C1FB),
    (0x06064CF3, 0xFA51A3DA),
    (0xDA79FA60, 0x207CC464),
    (0xBED20560, 0x3C3C74F3),
    (0x89F9C9F8, 0xD2D14B61),
    (0x35FA38C6, 0xBB04A2C1),
    (0xCB49E3C6, 0xC5626167),
];
const CS64_FACTOR: u32 = 0x82893933;
const CS64_ADJUSTMENT0: u32 = 0xF2F90B1A;
const CS64_ADJUSTMENT1: u32 = 0x0B1A0000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsAudio {
    /// base64 编码的 mp3；磁盘上只有密文，播放前才在内存里解密
    pub audio: String,
    pub chars: usize,
    pub cached: bool,
    /// 播放器还需要额外加速的倍率；Edge 合成最多 2x，更高语速由 audio.playbackRate 补足
    pub playback_rate: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsCacheStats {
    pub bytes: u64,
    pub files: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsPreview {
    pub audio: String,
    pub playback_rate: f64,
}

/// 把整篇 Markdown 拆成可直接逐段合成的纯文本片段。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsSegments {
    pub segments: Vec<String>,
    pub chars: usize,
}

fn rol16(value: u32) -> u32 {
    value.rotate_left(16)
}

fn sigma0(value: u32) -> u32 {
    (value >> 7) ^ (value << 25) ^ (value >> 18) ^ (value << 14) ^ (value >> 3)
}

fn sigma1(value: u32) -> u32 {
    (value >> 17) ^ (value << 15) ^ (value >> 19) ^ (value << 13) ^ (value >> 10)
}

fn sha256_rounds(state: [u32; 8], words: &[u32], first_round: usize) -> [u32; 8] {
    let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) = (
        state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7],
    );
    let mut constants = SHA256_ROUND_CONSTANTS;
    if first_round == 14 {
        constants[14] = SHA256_ADJUSTMENT;
    }

    let aligned = (first_round + 7).div_ceil(8) * 8;
    let aligned = aligned.min(64);
    for index in first_round..aligned {
        let rot_e = (e as u64) * 0x1_0000_0001;
        let rot_a = (a as u64) * 0x1_0000_0001;
        let t1 = (h as u64)
            + ((rot_e >> 6) ^ (rot_e >> 11) ^ (rot_e >> 25))
            + ((g ^ (e & (f ^ g))) as u64)
            + (constants[index] as u64)
            + (words[index] as u64);
        let t2 = ((rot_a >> 2) ^ (rot_a >> 13) ^ (rot_a >> 22))
            + (((a & b) | (c & (a | b))) as u64);
        let next_a = (t1 + t2) as u32;
        let next_e = (d as u64 + t1) as u32;
        (a, b, c, d, e, f, g, h) = (next_a, a, b, c, next_e, e, f, g);
    }

    let mut index = aligned;
    while index < 64 {
        let rot_e = (e as u64) * 0x1_0000_0001;
        let rot_a = (a as u64) * 0x1_0000_0001;
        let t1 = (h as u64)
            + ((rot_e >> 6) ^ (rot_e >> 11) ^ (rot_e >> 25))
            + ((g ^ (e & (f ^ g))) as u64)
            + (constants[index] as u64)
            + (words[index] as u64);
        d = (d as u64 + t1) as u32;
        h = (t1
            + ((rot_a >> 2) ^ (rot_a >> 13) ^ (rot_a >> 22))
            + (((a & b) | (c & (a | b))) as u64)) as u32;

        let rot_e = (d as u64) * 0x1_0000_0001;
        let rot_a = (h as u64) * 0x1_0000_0001;
        let t1 = (g as u64)
            + ((rot_e >> 6) ^ (rot_e >> 11) ^ (rot_e >> 25))
            + ((f ^ (d & (e ^ f))) as u64)
            + (constants[index + 1] as u64)
            + (words[index + 1] as u64);
        c = (c as u64 + t1) as u32;
        g = (t1
            + ((rot_a >> 2) ^ (rot_a >> 13) ^ (rot_a >> 22))
            + (((h & a) | (b & (h | a))) as u64)) as u32;

        let rot_e = (c as u64) * 0x1_0000_0001;
        let rot_a = (g as u64) * 0x1_0000_0001;
        let t1 = (f as u64)
            + ((rot_e >> 6) ^ (rot_e >> 11) ^ (rot_e >> 25))
            + ((e ^ (c & (d ^ e))) as u64)
            + (constants[index + 2] as u64)
            + (words[index + 2] as u64);
        b = (b as u64 + t1) as u32;
        f = (t1
            + ((rot_a >> 2) ^ (rot_a >> 13) ^ (rot_a >> 22))
            + (((g & h) | (a & (g | h))) as u64)) as u32;

        let rot_e = (b as u64) * 0x1_0000_0001;
        let rot_a = (f as u64) * 0x1_0000_0001;
        let t1 = (e as u64)
            + ((rot_e >> 6) ^ (rot_e >> 11) ^ (rot_e >> 25))
            + ((d ^ (b & (c ^ d))) as u64)
            + (constants[index + 3] as u64)
            + (words[index + 3] as u64);
        a = (a as u64 + t1) as u32;
        e = (t1
            + ((rot_a >> 2) ^ (rot_a >> 13) ^ (rot_a >> 22))
            + (((f & g) | (h & (f | g))) as u64)) as u32;

        let rot_e = (a as u64) * 0x1_0000_0001;
        let rot_a = (e as u64) * 0x1_0000_0001;
        let t1 = (d as u64)
            + ((rot_e >> 6) ^ (rot_e >> 11) ^ (rot_e >> 25))
            + ((c ^ (a & (b ^ c))) as u64)
            + (constants[index + 4] as u64)
            + (words[index + 4] as u64);
        h = (h as u64 + t1) as u32;
        d = (t1
            + ((rot_a >> 2) ^ (rot_a >> 13) ^ (rot_a >> 22))
            + (((e & f) | (g & (e | f))) as u64)) as u32;

        let rot_e = (h as u64) * 0x1_0000_0001;
        let rot_a = (d as u64) * 0x1_0000_0001;
        let t1 = (c as u64)
            + ((rot_e >> 6) ^ (rot_e >> 11) ^ (rot_e >> 25))
            + ((b ^ (h & (a ^ b))) as u64)
            + (constants[index + 5] as u64)
            + (words[index + 5] as u64);
        g = (g as u64 + t1) as u32;
        c = (t1
            + ((rot_a >> 2) ^ (rot_a >> 13) ^ (rot_a >> 22))
            + (((d & e) | (f & (d | e))) as u64)) as u32;

        let rot_e = (g as u64) * 0x1_0000_0001;
        let rot_a = (c as u64) * 0x1_0000_0001;
        let t1 = (b as u64)
            + ((rot_e >> 6) ^ (rot_e >> 11) ^ (rot_e >> 25))
            + ((a ^ (g & (h ^ a))) as u64)
            + (constants[index + 6] as u64)
            + (words[index + 6] as u64);
        f = (f as u64 + t1) as u32;
        b = (t1
            + ((rot_a >> 2) ^ (rot_a >> 13) ^ (rot_a >> 22))
            + (((c & d) | (e & (c | d))) as u64)) as u32;

        let rot_e = (f as u64) * 0x1_0000_0001;
        let rot_a = (b as u64) * 0x1_0000_0001;
        let t1 = (a as u64)
            + ((rot_e >> 6) ^ (rot_e >> 11) ^ (rot_e >> 25))
            + ((h ^ (f & (g ^ h))) as u64)
            + (constants[index + 7] as u64)
            + (words[index + 7] as u64);
        e = (e as u64 + t1) as u32;
        a = (t1
            + ((rot_a >> 2) ^ (rot_a >> 13) ^ (rot_a >> 22))
            + (((b & c) | (d & (b | c))) as u64)) as u32;

        index += 8;
    }
    [a, b, c, d, e, f, g, h]
}

fn expand_schedule(words: &mut Vec<u32>, first_word: usize) {
    for index in first_word..64 {
        let x = words[index - 2];
        let y = words[index - 15];
        let s1 = (x >> 17) ^ (x << 15) ^ (x >> 19) ^ (x << 13) ^ (x >> 10);
        let s0 = (y >> 7) ^ (y << 25) ^ (y >> 18) ^ (y << 14) ^ (y >> 3);
        words.push(
            s1.wrapping_add(words[index - 7])
                .wrapping_add(s0)
                .wrapping_add(words[index - 16]),
        );
    }
}

fn sha256_init(data: &[u8]) -> [u32; 8] {
    let mut words = vec![0u32; 16];
    words[14] = ((data[0] as u32) << 16) | ((data[1] as u32) << 8) | data[2] as u32;
    words[15] = u32::from_be_bytes([data[3], data[4], data[5], data[6]]);
    for index in 16..=29 {
        let mut value = SHA256_SCHEDULE[index - 16];
        if index - 2 >= 14 {
            value = value.wrapping_add(if index == 16 {
                sigma1(words[index - 2]) ^ SHA256_SIGMA1_ADJUSTMENT
            } else {
                sigma1(words[index - 2])
            });
        }
        if index - 7 >= 14 {
            value = value.wrapping_add(words[index - 7]);
        }
        if index - 15 >= 14 {
            value = value.wrapping_add(if index == 29 {
                sigma0(words[index - 15]) ^ SHA256_SIGMA0_ADJUSTMENT
            } else {
                sigma0(words[index - 15])
            });
        }
        words.push(value);
    }
    words.push(
        sigma1(words[28])
            .wrapping_add(words[23])
            .wrapping_add(sigma0(words[15]))
            .wrapping_add(words[14])
            .wrapping_add(SHA256_ADJUSTMENT)
            .wrapping_sub(SHA256_ROUND_CONSTANTS[14]),
    );
    expand_schedule(&mut words, 31);
    let working = sha256_rounds(SHA256_STATE, &words, 14);
    let mut out = [0u32; 8];
    for i in 0..8 {
        out[i] = SHA256_INITIAL[i].wrapping_add(working[i]);
    }
    out
}

fn sha256_digest(data: &[u8]) -> [u8; 32] {
    let length = 57 + data.len();
    let mut padded = Vec::new();
    padded.extend_from_slice(&data[7..]);
    padded.push(0x80);
    let zeros = ((55i64 - length as i64).rem_euclid(64)) as usize;
    padded.extend(std::iter::repeat_n(0u8, zeros));
    padded.extend_from_slice(&((length as u64) * 8).to_be_bytes());
    let mut state = sha256_init(&data[..7]);
    for chunk in padded.chunks(64) {
        let mut words: Vec<u32> = chunk
            .chunks(4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        expand_schedule(&mut words, 16);
        let working = sha256_rounds(state, &words, 0);
        for i in 0..8 {
            state[i] = state[i].wrapping_add(working[i]);
        }
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[i * 4..i * 4 + 4].copy_from_slice(&state[i].to_be_bytes());
    }
    out
}

fn words_le4_even(data: &[u8]) -> Vec<u32> {
    let mut padded = data.to_vec();
    while padded.len() % 4 != 0 {
        padded.push(0);
    }
    let mut words: Vec<u32> = padded
        .chunks(4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    if words.len() % 2 != 0 {
        words.push(0);
    }
    words
}

fn cs64_digest(data: &[u8], digest: &[u8; 32]) -> (u32, u32) {
    let key_a = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]) | 1;
    let key_b = u32::from_le_bytes([digest[4], digest[5], digest[6], digest[7]]) | 1;
    let factors = [
        key_a.wrapping_mul(CS64_FACTOR),
        key_b.wrapping_mul(CS64_FACTOR),
    ];
    let mut terms: Vec<u32> = CS64_COEFFICIENTS
        .iter()
        .enumerate()
        .map(|(i, (coefficient, _))| coefficient.wrapping_mul(factors[i % 2]))
        .collect();
    let mut offsets: Vec<u32> = CS64_COEFFICIENTS.iter().map(|(_, offset)| *offset).collect();

    let mut prefixed = Vec::with_capacity(data.len() + 1);
    prefixed.push(0);
    prefixed.extend_from_slice(data);
    for (index, word) in words_le4_even(&prefixed).into_iter().enumerate() {
        let mut term = word.wrapping_mul(if index % 2 == 0 { key_a } else { key_b });
        let mut offset = rol16(word).wrapping_mul(if index % 2 == 0 {
            0xEF0569FB
        } else {
            0xC31713DB
        });
        if index == 0 {
            term = term.wrapping_add(CS64_ADJUSTMENT0.wrapping_mul(factors[0]));
            offset = offset.wrapping_add(CS64_ADJUSTMENT1);
        }
        terms.push(term);
        offsets.push(offset);
    }

    let mut swap_acc: u32 = 0;
    let mut swap_last: u32 = 0;
    let mut state: u32 = 0;
    let mut acc: u32 = 0;
    let mut index = 0;
    while index + 1 < terms.len() {
        let x = terms[index];
        let y = terms[index + 1];
        let t = rol16(offsets[index].wrapping_add(x));
        let q = t.wrapping_mul(0x76F50F34);
        swap_acc = swap_acc.wrapping_add(rol16(q).wrapping_mul(0xC3EFEA97).wrapping_add(q));
        let t = rol16(offsets[index + 1].wrapping_add(y));
        let q = t.wrapping_mul(0x1881CE3C);
        swap_last = rol16(q).wrapping_mul(0x35BD1EC9).wrapping_add(q);
        swap_acc = swap_acc.wrapping_add(swap_last);

        state = state.wrapping_mul(key_a).wrapping_add(x);
        state = rol16(state).wrapping_mul(0xCF98B111);
        state = rol16(state).wrapping_mul(0x87085B9F);
        state = rol16(state).wrapping_mul(0x12CEB96D);
        state = rol16(state).wrapping_mul(0x257E1D83);
        acc = acc.wrapping_add(state);
        let t = state.wrapping_mul(key_b).wrapping_add(y);
        let t = rol16(t).wrapping_mul(0xA27416F5);
        let t = rol16(t).wrapping_mul(0xD38396FF);
        state = rol16(rol16(t).wrapping_mul(0x7C932B89)).wrapping_mul(0xBFA49F69);
        acc = acc.wrapping_add(state);
        index += 2;
    }
    (swap_last ^ state, swap_acc ^ acc)
}

fn token_hash(data: &[u8]) -> (String, String) {
    let digest = sha256_digest(data);
    let (a, b) = cs64_digest(data, &digest);
    let packed = [a.to_le_bytes(), b.to_le_bytes()].concat();
    let cs64 = packed
        .iter()
        .map(|b| format!("{:02X}", b))
        .collect::<String>();
    let sha = digest
        .iter()
        .map(|b| format!("{:02X}", b))
        .collect::<String>();
    (cs64, sha)
}

fn sec_ms_gec() -> Result<String, String> {
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("系统时间异常：{e}"))?
        .as_secs() as i64;
    let mut ticks = unix + WIN_EPOCH;
    ticks -= ticks % 300;
    let ticks = ticks * 10_000_000;
    let data = format!("{ticks}{TRUSTED_CLIENT_TOKEN}");
    let (cs64, sha) = token_hash(data.as_bytes());
    Ok(format!("{cs64}-{sha}"))
}

fn random_hex(bytes: usize, upper: bool) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf).map_err(|e| format!("随机数失败：{e}"))?;
    Ok(buf
        .iter()
        .map(|b| {
            if upper {
                format!("{b:02X}")
            } else {
                format!("{b:02x}")
            }
        })
        .collect())
}

fn utc_date_string() -> String {
    // 格式与 edge-tts 的 date_to_string 一致：Wed Dec 02 2026 10:00:00 GMT+0000 (...)
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;
    // 1970-01-01 是周四
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][((days + 0) % 7) as usize];
    let (year, month, day) = civil_from_days(days);
    let month_name = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(month - 1) as usize];
    format!(
        "{weekday} {month_name} {day:02} {year} {hour:02}:{minute:02}:{second:02} GMT+0000 (Coordinated Universal Time)"
    )
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m as u32, d as u32)
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// 把 Markdown 粗略变成适合朗读的纯文本：跳过代码块、图片地址、表格分隔线。
fn plain_text(md: &str) -> String {
    let mut text = String::with_capacity(md.len());
    let mut in_code = false;
    let mut in_frontmatter = false;
    let mut at_start = true;

    for (line_index, line) in md.lines().enumerate() {
        let trimmed = line.trim();
        if at_start {
            if line_index == 0 && trimmed == "---" {
                in_frontmatter = true;
                continue;
            }
            if in_frontmatter {
                if trimmed == "---" {
                    in_frontmatter = false;
                }
                continue;
            }
            if !trimmed.is_empty() {
                at_start = false;
            }
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        if trimmed.is_empty()
            || trimmed.starts_with("<!--")
            || trimmed.starts_with("[^")
            || trimmed.chars().all(|c| c == '-' || c == '|' || c == ':')
        {
            text.push('\n');
            continue;
        }

        let mut s = line.to_string();
        // 图片保留 alt 文本，链接保留链接文字
        while let Some(start) = s.find("![") {
            if let Some(mid) = s[start..].find("](") {
                if let Some(end) = s[start + mid..].find(')') {
                    let alt = s[start + 2..start + mid].to_string();
                    let after = start + mid + end + 1;
                    s.replace_range(start..after, &alt);
                    continue;
                }
            }
            break;
        }
        while let Some(start) = s.find('[') {
            if let Some(mid) = s[start..].find("](") {
                if let Some(end) = s[start + mid..].find(')') {
                    let label = s[start + 1..start + mid].to_string();
                    let after = start + mid + end + 1;
                    s.replace_range(start..after, &label);
                    continue;
                }
            }
            break;
        }
        // 去掉 HTML 标签
        let mut cleaned = String::with_capacity(s.len());
        let mut in_tag = false;
        for c in s.chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                _ if !in_tag => cleaned.push(c),
                _ => {}
            }
        }
        // Markdown 标记与表格竖线
        cleaned = cleaned
            .chars()
            .filter(|c| !matches!(c, '#' | '*' | '_' | '`' | '~' | '|' | '>' | '\\'))
            .collect();
        let cleaned = cleaned.trim();
        if cleaned.is_empty() {
            continue;
        }
        text.push_str(cleaned);
        text.push('\n');
    }

    // 折叠空白，但保留段落换行，让朗读有停顿
    let mut out = String::with_capacity(text.len());
    let mut last_space = false;
    let mut newlines = 0;
    for c in text.chars() {
        if c == '\n' {
            newlines += 1;
            if newlines <= 2 {
                out.push('\n');
            }
            last_space = false;
        } else if c.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(c);
            last_space = false;
            newlines = 0;
        }
    }
    out.trim().to_string()
}

fn split_chunks(text: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_bytes = 0;
    for c in text.chars() {
        let bytes = c.len_utf8();
        if current_bytes + bytes > CHUNK_BYTES && !current.is_empty() {
            chunks.push(current.trim().to_string());
            current.clear();
            current_bytes = 0;
        }
        current.push(c);
        current_bytes += bytes;
    }
    if !current.trim().is_empty() {
        chunks.push(current.trim().to_string());
    }
    chunks.retain(|c| !c.is_empty());
    chunks
}

fn build_request(connection_id: &str, gec: &str, muid: &str) -> Result<tungstenite::http::Request<()>, String> {
    let mut key = [0u8; 16];
    getrandom::getrandom(&mut key).map_err(|e| format!("随机数失败：{e}"))?;
    let url = format!(
        "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1?TrustedClientToken={TRUSTED_CLIENT_TOKEN}&ConnectionId={connection_id}&Sec-MS-GEC={gec}&Sec-MS-GEC-Version={SEC_MS_GEC_VERSION}"
    );
    tungstenite::http::Request::builder()
        .uri(url)
        .header("Host", "speech.platform.bing.com")
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", STANDARD.encode(key))
        .header("Pragma", "no-cache")
        .header("Cache-Control", "no-cache")
        .header("Origin", ORIGIN)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0",
        )
        .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
        .header("Cookie", format!("muid={muid};"))
        .body(())
        .map_err(|e| format!("构造语音请求失败：{e}"))
}

fn synthesize_chunk(text: &str, voice: &str, rate: i32) -> Result<Vec<u8>, String> {
    let gec = sec_ms_gec()?;
    let connection_id = random_hex(16, false)?;
    let muid = random_hex(16, true)?;
    let request = build_request(&connection_id, &gec, &muid)?;
    let (mut socket, _) = connect(request).map_err(|e| format!("连接语音服务失败：{e}"))?;
    if let MaybeTlsStream::NativeTls(stream) = socket.get_mut() {
        let _ = stream.get_ref().set_read_timeout(Some(Duration::from_secs(45)));
    }

    let timestamp = utc_date_string();
    let config = format!(
        "X-Timestamp:{timestamp}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n{{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"false\",\"wordBoundaryEnabled\":\"false\"}},\"outputFormat\":\"audio-24khz-48kbitrate-mono-mp3\"}}}}}}}}\r\n"
    );
    socket
        .send(Message::Text(config.into()))
        .map_err(|e| format!("发送语音配置失败：{e}"))?;

    let rate_text = if rate == 0 {
        "+0%".to_string()
    } else {
        format!("{:+}%", rate)
    };
    let ssml = format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='zh-CN'><voice name='{voice}'><prosody pitch='+0Hz' rate='{rate_text}' volume='+0%'>{}</prosody></voice></speak>",
        escape_xml(text)
    );
    let ssml_request = format!(
        "X-RequestId:{connection_id}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{timestamp}Z\r\nPath:ssml\r\n\r\n{ssml}"
    );
    socket
        .send(Message::Text(ssml_request.into()))
        .map_err(|e| format!("发送朗读文本失败：{e}"))?;

    let mut audio = Vec::new();
    loop {
        let msg = socket
            .read()
            .map_err(|e| format!("读取语音流失败：{e}"))?;
        match msg {
            Message::Text(text) => {
                if let Some(header_end) = text.find("\r\n\r\n") {
                    let headers = &text[..header_end];
                    if headers.contains("Path:turn.end") {
                        break;
                    }
                }
            }
            Message::Binary(data) => {
                if data.len() < 2 {
                    continue;
                }
                let header_len = u16::from_be_bytes([data[0], data[1]]) as usize;
                let body_start = header_len + 2;
                if body_start > data.len() {
                    continue;
                }
                let headers = &data[2..body_start];
                if headers
                    .windows(b"Path:audio".len())
                    .any(|w| w == b"Path:audio")
                {
                    audio.extend_from_slice(&data[body_start..]);
                }
            }
            Message::Close(_) => break,
            Message::Ping(payload) => {
                let _ = socket.send(Message::Pong(payload));
            }
            _ => {}
        }
    }
    let _ = socket.close(None);
    if audio.is_empty() {
        return Err("语音服务没有返回音频，可能被限流或音色不可用".into());
    }
    Ok(audio)
}

fn cache_root() -> PathBuf {
    std::env::temp_dir().join("DesktopDocs").join("tts")
}

fn cache_dir() -> PathBuf {
    cache_root().join("cache")
}

fn cache_key_path() -> PathBuf {
    cache_root().join("key.bin")
}

fn cache_name(text: &str, voice: &str, rate: i32) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"edge-v1|");
    hasher.update(voice.as_bytes());
    hasher.update(b"|");
    hasher.update(rate.to_string().as_bytes());
    hasher.update(b"|");
    hasher.update(text.as_bytes());
    let hash = hasher.finalize();
    hash.iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>()
}

fn cache_path(text: &str, voice: &str, rate: i32) -> PathBuf {
    cache_dir().join(format!("{}.enc", cache_name(text, voice, rate)))
}

/// DPAPI 不可用时的兜底密钥：和设置文件一样是编译期材料，至少保证缓存不是明文
fn fallback_key() -> [u8; 32] {
    let mut h = Sha256::new();
    for part in [
        b"DesktopDocs/tts-cache-key/".as_slice(),
        b"2026-12-07/".as_slice(),
        b"aes-256-gcm/v1".as_slice(),
    ] {
        h.update(part);
        h.update([0u8]);
    }
    let out = h.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&out[..32]);
    key
}

/// 缓存密钥：随机生成后用 DPAPI 包一层存在临时目录；换用户 / 换机器解不开
fn load_key() -> [u8; 32] {
    static KEY: OnceLock<[u8; 32]> = OnceLock::new();
    *KEY.get_or_init(|| {
        if let Ok(blob) = std::fs::read(cache_key_path()) {
            if let Ok(raw) = crate::dpapi::unprotect(&blob, CACHE_KEY_ENTROPY) {
                if raw.len() == 32 {
                    let mut key = [0u8; 32];
                    key.copy_from_slice(&raw);
                    return key;
                }
            }
        }
        let mut key = [0u8; 32];
        if getrandom::getrandom(&mut key).is_err() {
            return fallback_key();
        }
        if let Ok(blob) = crate::dpapi::protect(&key, CACHE_KEY_ENTROPY) {
            let _ = std::fs::create_dir_all(cache_root());
            if std::fs::write(cache_key_path(), blob).is_ok() {
                return key;
            }
        }
        fallback_key()
    })
}

fn seal_audio(audio: &[u8]) -> Result<Vec<u8>, String> {
    let key = load_key();
    let cipher =
        Aes256Gcm::new_from_slice(&key).map_err(|e| format!("初始化语音缓存加密器失败：{e}"))?;
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).map_err(|e| format!("生成语音缓存随机数失败：{e}"))?;
    let body = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: audio,
                aad: CACHE_AAD,
            },
        )
        .map_err(|_| "加密语音缓存失败".to_string())?;
    let mut out = Vec::with_capacity(CACHE_MAGIC.len() + nonce.len() + body.len());
    out.extend_from_slice(CACHE_MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&body);
    Ok(out)
}

fn open_audio(blob: &[u8]) -> Result<Vec<u8>, String> {
    let rest = blob
        .strip_prefix(CACHE_MAGIC)
        .ok_or_else(|| "不是 DesktopDocs 语音缓存".to_string())?;
    if rest.len() < 12 + 16 {
        return Err("语音缓存内容不完整".into());
    }
    let (nonce, body) = rest.split_at(12);
    let key = load_key();
    let cipher =
        Aes256Gcm::new_from_slice(&key).map_err(|e| format!("初始化语音缓存解密器失败：{e}"))?;
    cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: body,
                aad: CACHE_AAD,
            },
        )
        .map_err(|_| "语音缓存解不开：密钥不匹配或文件被改动".to_string())
}

fn cache_entries() -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(cache_dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("enc") {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            out.push((path, meta.len(), meta.modified().unwrap_or(UNIX_EPOCH)));
        }
    }
    out
}

pub fn cache_stats() -> TtsCacheStats {
    let entries = cache_entries();
    TtsCacheStats {
        bytes: entries.iter().map(|(_, size, _)| *size).sum(),
        files: entries.len() as u64,
    }
}

fn cache_limit_bytes(limit_mb: u32) -> u64 {
    limit_mb.clamp(MIN_CACHE_MB, MAX_CACHE_MB) as u64 * 1024 * 1024
}

/// 超过上限时从最旧的文件开始删；keep 是刚写入的那个，尽量留着
fn enforce_limit(limit_mb: u32, keep: &Path) {
    let limit = cache_limit_bytes(limit_mb);
    let mut entries = cache_entries();
    let mut total: u64 = entries.iter().map(|(_, size, _)| *size).sum();
    if total <= limit {
        return;
    }
    entries.sort_by_key(|(_, _, time)| *time);
    for (path, size, _) in entries {
        if total <= limit {
            break;
        }
        if path == keep {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}

/// 清理所有加密语音缓存；返回清理前的大小
pub fn clear_cache() -> TtsCacheStats {
    let before = cache_stats();
    let _ = std::fs::remove_dir_all(cache_dir());
    clean_legacy_plaintext();
    before
}

/// 按新的上限立刻裁一次缓存
pub fn trim_cache(limit_mb: u32) -> TtsCacheStats {
    enforce_limit(limit_mb, Path::new(""));
    cache_stats()
}

/// 老版本的缓存是明文 mp3，升级后直接删掉，不再沿用
pub fn clean_legacy_plaintext() {
    if let Ok(entries) = std::fs::read_dir(cache_root()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("mp3") {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

fn check_voice(voice: &str) -> Result<(), String> {
    if voice.is_empty()
        || !voice
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err("音色 id 不合法".into());
    }
    Ok(())
}

/// 设置值是总倍速百分比；SSML 只用到 +100%，余下交给播放器。
fn synth_rate(rate: i32) -> i32 {
    rate.clamp(-50, MAX_RATE).min(MAX_SYNTH_RATE)
}

/// 总倍速减去 SSML 已经加速的部分，得到播放器还要补的倍率。
fn playback_rate(rate: i32) -> f64 {
    let total = 1.0 + rate.clamp(-50, MAX_RATE) as f64 / 100.0;
    let synth = 1.0 + synth_rate(rate) as f64 / 100.0;
    total / synth
}

/// 清洗 Markdown 并切成朗读片段，供前端逐段合成、边合成边播。
pub fn segments(text: &str) -> Result<TtsSegments, String> {
    let plain = plain_text(text);
    if plain.trim().is_empty() {
        return Err("这篇文档没有可朗读的文字".into());
    }
    let chars = plain.chars().count();
    if chars > MAX_TEXT_CHARS {
        return Err(format!(
            "文档太长，一次最多朗读 {MAX_TEXT_CHARS} 个字符（当前约 {chars} 个）"
        ));
    }
    let segments = split_chunks(&plain);
    if segments.is_empty() {
        return Err("这篇文档没有可朗读的文字".into());
    }
    Ok(TtsSegments { segments, chars })
}

/// 合成一个片段并缓存；缓存只存密文，返回值是解密后的 base64 mp3。
pub fn synthesize_piece(
    text: &str,
    voice: &str,
    rate: i32,
    limit_mb: u32,
) -> Result<TtsAudio, String> {
    check_voice(voice)?;
    let rate = rate.clamp(-50, MAX_RATE);
    let synth = synth_rate(rate);
    let piece = text.trim();
    if piece.is_empty() {
        return Err("朗读片段为空".into());
    }
    let chars = piece.chars().count();
    let path = cache_path(piece, voice, synth);
    if path.is_file() {
        match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|blob| open_audio(&blob)) {
            Ok(audio) => {
                return Ok(TtsAudio {
                    audio: STANDARD.encode(audio),
                    chars,
                    cached: true,
                    playback_rate: playback_rate(rate),
                });
            }
            Err(_) => {
                // 密钥变了 / 文件坏了：删掉重新合成，别让播放卡死
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建语音缓存目录失败：{e}"))?;
    }

    let audio = synthesize_chunk(piece, voice, synth)?;
    let sealed = seal_audio(&audio)?;
    let tmp = path.with_file_name(format!(
        "{}.{}.tmp",
        cache_name(piece, voice, synth),
        std::process::id()
    ));
    std::fs::write(&tmp, &sealed).map_err(|e| format!("写入语音缓存失败：{e}"))?;
    if std::fs::rename(&tmp, &path).is_err() {
        // 并发请求可能已经写好了同一个片段，谁先落盘算谁的
        let _ = std::fs::remove_file(&tmp);
    }
    enforce_limit(limit_mb, &path);
    Ok(TtsAudio {
        audio: STANDARD.encode(audio),
        chars,
        cached: false,
        playback_rate: playback_rate(rate),
    })
}

/// 音色试听：不走缓存，直接返回 base64 给前端播放。
pub fn preview(text: &str, voice: &str, rate: i32) -> Result<TtsPreview, String> {
    let rate = rate.clamp(-50, MAX_RATE);
    let synth = synth_rate(rate);
    let chunk = split_chunks(text).into_iter().next().unwrap_or_default();
    if chunk.is_empty() {
        return Err("试听文本为空".into());
    }
    check_voice(voice)?;
    let audio = synthesize_chunk(&chunk, voice, synth)?;
    Ok(TtsPreview {
        audio: STANDARD.encode(audio),
        playback_rate: playback_rate(rate),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gec_matches_python_edge_tts() {
        assert_eq!(
            token_hash(
                b"1340447340000000006A5AA1D4EAFF4E9FB37E23D68491D6F4"
            )
            .0
                + "-"
                + &token_hash(
                    b"1340447340000000006A5AA1D4EAFF4E9FB37E23D68491D6F4"
                )
                .1,
            "6D50DDDB91812C33-DD68EFB01898B0750C9797D51A5FF93471DFDAE6888A1039D532CBDCCE54545D"
        );
    }

    #[test]
    fn rate_mapping_caps_ssml_at_2x() {
        assert_eq!(synth_rate(0), 0);
        assert_eq!(synth_rate(100), 100);
        assert_eq!(synth_rate(300), 100);
        assert_eq!(synth_rate(500), 100);
        assert!((playback_rate(100) - 1.0).abs() < 1e-9);
        assert!((playback_rate(300) - 2.0).abs() < 1e-9);
        assert!((playback_rate(500) - 3.0).abs() < 1e-9);
    }
}
