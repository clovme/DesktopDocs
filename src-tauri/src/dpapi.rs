/* -------- 凭据里那层加密：DPAPI（当前 Windows 用户 + 本机绑定，附带库的熵） -------- */

#[cfg(windows)]
use std::ptr;

#[cfg(windows)]
use windows_sys::Win32::Foundation::LocalFree;
#[cfg(windows)]
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

#[cfg(windows)]
fn blob(v: &mut Vec<u8>) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: v.len() as u32,
        pbData: v.as_mut_ptr(),
    }
}

/// 加密：只有本机、当前用户、拿着同样的 entropy 才解得开
#[cfg(windows)]
pub(crate) fn protect(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
    let (mut data, mut entropy) = (data.to_vec(), entropy.to_vec());
    let (inb, entb) = (blob(&mut data), blob(&mut entropy));
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &inb,
            ptr::null(),
            &entb,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
    };
    take(ok, out)
}

/// 解密：换机器 / 换用户 / 换库都会失败，返回 Err 让上层当作「这台机器没记」
#[cfg(windows)]
pub(crate) fn unprotect(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
    let (mut data, mut entropy) = (data.to_vec(), entropy.to_vec());
    let (inb, entb) = (blob(&mut data), blob(&mut entropy));
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &inb,
            ptr::null_mut(),
            &entb,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
    };
    take(ok, out)
}

#[cfg(windows)]
fn take(ok: i32, out: CRYPT_INTEGER_BLOB) -> Result<Vec<u8>, String> {
    if ok == 0 || out.pbData.is_null() {
        return Err("DPAPI 调用失败".into());
    }
    let bytes = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe { LocalFree(out.pbData as _) };
    Ok(bytes)
}

#[cfg(not(windows))]
pub(crate) fn protect(_data: &[u8], _entropy: &[u8]) -> Result<Vec<u8>, String> {
    Err("凭据加密只在 Windows 上可用".into())
}
#[cfg(not(windows))]
pub(crate) fn unprotect(_data: &[u8], _entropy: &[u8]) -> Result<Vec<u8>, String> {
    Err("凭据加密只在 Windows 上可用".into())
}
