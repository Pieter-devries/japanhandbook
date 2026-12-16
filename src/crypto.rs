use std::ffi::{c_char, c_int, c_uint, c_void};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[repr(C)]
struct EvpMd {
    _private: [u8; 0],
}

#[repr(C)]
struct EvpCipher {
    _private: [u8; 0],
}

#[repr(C)]
struct EvpCipherCtx {
    _private: [u8; 0],
}

const EVP_CTRL_AEAD_SET_IVLEN: c_int = 0x9;
const EVP_CTRL_AEAD_GET_TAG: c_int = 0x10;
const EVP_CTRL_AEAD_SET_TAG: c_int = 0x11;

extern "C" {
    fn RAND_bytes(buf: *mut u8, num: c_int) -> c_int;
    fn EVP_sha256() -> *const EvpMd;
    fn EVP_Digest(
        data: *const c_void,
        count: usize,
        md: *mut u8,
        size: *mut c_uint,
        md_type: *const EvpMd,
        engine: *mut c_void,
    ) -> c_int;
    fn PKCS5_PBKDF2_HMAC(
        pass: *const c_char,
        passlen: c_int,
        salt: *const u8,
        saltlen: c_int,
        iter: c_int,
        digest: *const EvpMd,
        keylen: c_int,
        out: *mut u8,
    ) -> c_int;
    fn EVP_PBE_scrypt(
        pass: *const c_char,
        passlen: usize,
        salt: *const u8,
        saltlen: usize,
        n: u64,
        r: u64,
        p: u64,
        maxmem: u64,
        key: *mut u8,
        keylen: usize,
    ) -> c_int;
    fn EVP_CIPHER_CTX_new() -> *mut EvpCipherCtx;
    fn EVP_CIPHER_CTX_free(ctx: *mut EvpCipherCtx);
    fn EVP_aes_256_gcm() -> *const EvpCipher;
    fn EVP_EncryptInit_ex(
        ctx: *mut EvpCipherCtx,
        cipher: *const EvpCipher,
        engine: *mut c_void,
        key: *const u8,
        iv: *const u8,
    ) -> c_int;
    fn EVP_EncryptUpdate(
        ctx: *mut EvpCipherCtx,
        out: *mut u8,
        outl: *mut c_int,
        input: *const u8,
        inl: c_int,
    ) -> c_int;
    fn EVP_EncryptFinal_ex(
        ctx: *mut EvpCipherCtx,
        out: *mut u8,
        outl: *mut c_int,
    ) -> c_int;
    fn EVP_DecryptInit_ex(
        ctx: *mut EvpCipherCtx,
        cipher: *const EvpCipher,
        engine: *mut c_void,
        key: *const u8,
        iv: *const u8,
    ) -> c_int;
    fn EVP_DecryptUpdate(
        ctx: *mut EvpCipherCtx,
        out: *mut u8,
        outl: *mut c_int,
        input: *const u8,
        inl: c_int,
    ) -> c_int;
    fn EVP_DecryptFinal_ex(
        ctx: *mut EvpCipherCtx,
        out: *mut u8,
        outl: *mut c_int,
    ) -> c_int;
    fn EVP_CIPHER_CTX_ctrl(
        ctx: *mut EvpCipherCtx,
        ctrl_type: c_int,
        arg: c_int,
        ptr: *mut c_void,
    ) -> c_int;
    fn CRYPTO_memcmp(a: *const c_void, b: *const c_void, len: usize) -> c_int;
}

struct CipherCtxGuard(*mut EvpCipherCtx);

impl CipherCtxGuard {
    fn new() -> Result<Self, String> {
        let ptr = unsafe { EVP_CIPHER_CTX_new() };
        if ptr.is_null() {
            Err("Failed to allocate OpenSSL EVP_CIPHER_CTX".to_string())
        } else {
            Ok(Self(ptr))
        }
    }
}

impl Drop for CipherCtxGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { EVP_CIPHER_CTX_free(self.0) };
        }
    }
}

pub fn zeroize_bytes(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        // Volatile byte stores prevent the compiler from optimizing away key/plaintext wiping.
        unsafe {
            std::ptr::write_volatile(byte, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

pub fn random_bytes(len: usize) -> Result<Vec<u8>, String> {
    if len == 0 {
        return Ok(Vec::new());
    }
    if len > c_int::MAX as usize {
        return Err("Requested random byte length exceeds limit".to_string());
    }
    let mut buf = vec![0u8; len];
    let rc = unsafe { RAND_bytes(buf.as_mut_ptr(), len as c_int) };
    if rc != 1 {
        return Err("OpenSSL RAND_bytes failed".to_string());
    }
    Ok(buf)
}

pub fn uuid_v4() -> String {
    let mut bytes = random_bytes(16).expect("CSPRNG failure");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5],
        bytes[6], bytes[7],
        bytes[8], bytes[9],
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let mut out_len: c_uint = 0;
    let rc = unsafe {
        EVP_Digest(
            data.as_ptr() as *const c_void,
            data.len(),
            out.as_mut_ptr(),
            &mut out_len,
            EVP_sha256(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, 1, "OpenSSL EVP_Digest SHA-256 failed");
    out
}

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256_bytes(data);
    let mut s = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut s, "{:02x}", b);
    }
    s
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    if a.is_empty() {
        return true;
    }
    unsafe { CRYPTO_memcmp(a.as_ptr() as *const c_void, b.as_ptr() as *const c_void, a.len()) == 0 }
}

pub fn pbkdf2_sha256(
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    key_len: usize,
) -> Result<Vec<u8>, String> {
    if iterations == 0
        || iterations > 5_000_000
        || key_len == 0
        || key_len > 1024
        || password.len() > c_int::MAX as usize
        || salt.len() > c_int::MAX as usize
    {
        return Err("Invalid PBKDF2 parameters".to_string());
    }
    let mut out = vec![0u8; key_len];
    let rc = unsafe {
        PKCS5_PBKDF2_HMAC(
            password.as_ptr() as *const c_char,
            password.len() as c_int,
            salt.as_ptr(),
            salt.len() as c_int,
            iterations as c_int,
            EVP_sha256(),
            key_len as c_int,
            out.as_mut_ptr(),
        )
    };
    if rc != 1 {
        zeroize_bytes(&mut out);
        return Err("OpenSSL PKCS5_PBKDF2_HMAC failed".to_string());
    }
    Ok(out)
}

pub fn scrypt_derive(
    password: &[u8],
    salt: &[u8],
    n: u64,
    r: u64,
    p: u64,
    key_len: usize,
) -> Result<Vec<u8>, String> {
    if n < 2
        || !n.is_power_of_two()
        || n > 1_048_576
        || !(1..=16).contains(&r)
        || !(1..=8).contains(&p)
        || key_len == 0
        || key_len > 1024
    {
        return Err("Invalid scrypt parameters".to_string());
    }
    let mut out = vec![0u8; key_len];
    let maxmem: u64 = 64 * 1024 * 1024;
    let rc = unsafe {
        EVP_PBE_scrypt(
            password.as_ptr() as *const c_char,
            password.len(),
            salt.as_ptr(),
            salt.len(),
            n,
            r,
            p,
            maxmem,
            out.as_mut_ptr(),
            key_len,
        )
    };
    if rc != 1 {
        zeroize_bytes(&mut out);
        return Err("OpenSSL EVP_PBE_scrypt failed".to_string());
    }
    Ok(out)
}

pub fn aes_256_gcm_encrypt(
    key: &[u8],
    iv: &[u8],
    aad: Option<&[u8]>,
    plaintext: &[u8],
) -> Result<(Vec<u8>, [u8; 16]), String> {
    if key.len() != 32 {
        return Err("AES-256-GCM key must be 32 bytes".to_string());
    }
    if iv.len() != 12 {
        return Err("AES-256-GCM IV must be 12 bytes".to_string());
    }
    if plaintext.len() > (c_int::MAX as usize) - 16 {
        return Err("AES-256-GCM plaintext exceeds limit".to_string());
    }
    if aad.is_some_and(|a| a.len() > c_int::MAX as usize) {
        return Err("AES-256-GCM AAD exceeds limit".to_string());
    }

    let ctx = CipherCtxGuard::new()?;
    unsafe {
        if EVP_EncryptInit_ex(
            ctx.0,
            EVP_aes_256_gcm(),
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
        ) != 1
        {
            return Err("EVP_EncryptInit_ex cipher failed".to_string());
        }
        if EVP_CIPHER_CTX_ctrl(ctx.0, EVP_CTRL_AEAD_SET_IVLEN, iv.len() as c_int, std::ptr::null_mut())
            != 1
        {
            return Err("EVP_CTRL_AEAD_SET_IVLEN failed".to_string());
        }
        if EVP_EncryptInit_ex(
            ctx.0,
            std::ptr::null(),
            std::ptr::null_mut(),
            key.as_ptr(),
            iv.as_ptr(),
        ) != 1
        {
            return Err("EVP_EncryptInit_ex key/iv failed".to_string());
        }

        if let Some(aad_bytes) = aad {
            if !aad_bytes.is_empty() {
                let mut aad_len: c_int = 0;
                if EVP_EncryptUpdate(
                    ctx.0,
                    std::ptr::null_mut(),
                    &mut aad_len,
                    aad_bytes.as_ptr(),
                    aad_bytes.len() as c_int,
                ) != 1
                {
                    return Err("EVP_EncryptUpdate AAD failed".to_string());
                }
            }
        }

        let mut out = vec![0u8; plaintext.len() + 16];
        let mut out_len: c_int = 0;
        if !plaintext.is_empty()
            && EVP_EncryptUpdate(
                ctx.0,
                out.as_mut_ptr(),
                &mut out_len,
                plaintext.as_ptr(),
                plaintext.len() as c_int,
            ) != 1
        {
            return Err("EVP_EncryptUpdate plaintext failed".to_string());
        }

        if out_len < 0 {
            return Err("EVP_EncryptUpdate returned negative length".to_string());
        }
        let mut final_len: c_int = 0;
        if EVP_EncryptFinal_ex(ctx.0, out.as_mut_ptr().add(out_len as usize), &mut final_len) != 1 {
            return Err("EVP_EncryptFinal_ex failed".to_string());
        }
        if final_len < 0 {
            return Err("EVP_EncryptFinal_ex returned negative length".to_string());
        }
        out.truncate((out_len + final_len) as usize);

        let mut tag = [0u8; 16];
        if EVP_CIPHER_CTX_ctrl(ctx.0, EVP_CTRL_AEAD_GET_TAG, 16, tag.as_mut_ptr() as *mut c_void) != 1
        {
            return Err("EVP_CTRL_AEAD_GET_TAG failed".to_string());
        }

        Ok((out, tag))
    }
}

pub fn aes_256_gcm_decrypt(
    key: &[u8],
    iv: &[u8],
    aad: Option<&[u8]>,
    ciphertext: &[u8],
    tag: &[u8],
) -> Result<Vec<u8>, String> {
    if key.len() != 32 {
        return Err("AES-256-GCM key must be 32 bytes".to_string());
    }
    if iv.len() != 12 {
        return Err("AES-256-GCM IV must be 12 bytes".to_string());
    }
    if tag.len() != 16 {
        return Err("AES-256-GCM tag must be 16 bytes".to_string());
    }
    if ciphertext.len() > (c_int::MAX as usize) - 16 {
        return Err("AES-256-GCM ciphertext exceeds limit".to_string());
    }
    if aad.is_some_and(|a| a.len() > c_int::MAX as usize) {
        return Err("AES-256-GCM AAD exceeds limit".to_string());
    }

    let ctx = CipherCtxGuard::new()?;
    unsafe {
        if EVP_DecryptInit_ex(
            ctx.0,
            EVP_aes_256_gcm(),
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
        ) != 1
        {
            return Err("EVP_DecryptInit_ex cipher failed".to_string());
        }
        if EVP_CIPHER_CTX_ctrl(ctx.0, EVP_CTRL_AEAD_SET_IVLEN, iv.len() as c_int, std::ptr::null_mut())
            != 1
        {
            return Err("EVP_CTRL_AEAD_SET_IVLEN failed".to_string());
        }
        if EVP_DecryptInit_ex(
            ctx.0,
            std::ptr::null(),
            std::ptr::null_mut(),
            key.as_ptr(),
            iv.as_ptr(),
        ) != 1
        {
            return Err("EVP_DecryptInit_ex key/iv failed".to_string());
        }

        if let Some(aad_bytes) = aad {
            if !aad_bytes.is_empty() {
                let mut aad_len: c_int = 0;
                if EVP_DecryptUpdate(
                    ctx.0,
                    std::ptr::null_mut(),
                    &mut aad_len,
                    aad_bytes.as_ptr(),
                    aad_bytes.len() as c_int,
                ) != 1
                {
                    return Err("EVP_DecryptUpdate AAD failed".to_string());
                }
            }
        }

        let mut out = vec![0u8; ciphertext.len() + 16];
        let mut out_len: c_int = 0;
        if !ciphertext.is_empty()
            && EVP_DecryptUpdate(
                ctx.0,
                out.as_mut_ptr(),
                &mut out_len,
                ciphertext.as_ptr(),
                ciphertext.len() as c_int,
            ) != 1
        {
            zeroize_bytes(&mut out);
            return Err("EVP_DecryptUpdate ciphertext failed".to_string());
        }
        if out_len < 0 {
            zeroize_bytes(&mut out);
            return Err("EVP_DecryptUpdate returned negative length".to_string());
        }

        let mut tag_copy = [0u8; 16];
        tag_copy.copy_from_slice(tag);
        let tag_rc = EVP_CIPHER_CTX_ctrl(
            ctx.0,
            EVP_CTRL_AEAD_SET_TAG,
            16,
            tag_copy.as_mut_ptr() as *mut c_void,
        );
        zeroize_bytes(&mut tag_copy);
        if tag_rc != 1 {
            zeroize_bytes(&mut out);
            return Err("EVP_CTRL_AEAD_SET_TAG failed".to_string());
        }

        let mut final_len: c_int = 0;
        if EVP_DecryptFinal_ex(ctx.0, out.as_mut_ptr().add(out_len as usize), &mut final_len) != 1 {
            zeroize_bytes(&mut out);
            return Err("AES-256-GCM authentication failed".to_string());
        }
        if final_len < 0 {
            zeroize_bytes(&mut out);
            return Err("EVP_DecryptFinal_ex returned negative length".to_string());
        }
        out.truncate((out_len + final_len) as usize);
        Ok(out)
    }
}

const B64_STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64_URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn base64_encode(input: &[u8]) -> String {
    base64_encode_with(input, B64_STD, true)
}

pub fn base64url_encode(input: &[u8]) -> String {
    base64_encode_with(input, B64_URL, false)
}

fn base64_encode_with(input: &[u8], alphabet: &[u8; 64], pad: bool) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        let triple = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);

        out.push(alphabet[((triple >> 18) & 0x3f) as usize] as char);
        out.push(alphabet[((triple >> 12) & 0x3f) as usize] as char);

        if i + 1 < input.len() {
            out.push(alphabet[((triple >> 6) & 0x3f) as usize] as char);
        } else if pad {
            out.push('=');
        }

        if i + 2 < input.len() {
            out.push(alphabet[(triple & 0x3f) as usize] as char);
        } else if pad {
            out.push('=');
        }

        i += 3;
    }
    out
}

fn b64_val(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

pub fn is_strict_base64(input: &str) -> bool {
    base64_decode_strict(input).is_ok()
}

pub fn base64_decode_strict(input: &str) -> Result<Vec<u8>, String> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return Err("Invalid base64 length".to_string());
    }

    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let (chunks, _) = bytes.as_chunks::<4>();
    let total_chunks = chunks.len();

    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == total_chunks;
        let v0 = b64_val(chunk[0]).ok_or_else(|| "Invalid base64 character".to_string())?;
        let v1 = b64_val(chunk[1]).ok_or_else(|| "Invalid base64 character".to_string())?;

        if chunk[2] == b'=' {
            if !is_last || chunk[3] != b'=' {
                return Err("Invalid base64 padding".to_string());
            }
            if (v1 & 0x0f) != 0 {
                return Err("Non-canonical base64 padding bits".to_string());
            }
            out.push((v0 << 2) | (v1 >> 4));
        } else if chunk[3] == b'=' {
            if !is_last {
                return Err("Invalid base64 padding".to_string());
            }
            let v2 = b64_val(chunk[2]).ok_or_else(|| "Invalid base64 character".to_string())?;
            if (v2 & 0x03) != 0 {
                return Err("Non-canonical base64 padding bits".to_string());
            }
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
        } else {
            let v2 = b64_val(chunk[2]).ok_or_else(|| "Invalid base64 character".to_string())?;
            let v3 = b64_val(chunk[3]).ok_or_else(|| "Invalid base64 character".to_string())?;
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
            out.push((v2 << 6) | v3);
        }
    }

    Ok(out)
}

/// Format a SystemTime as UTC RFC 3339 / ISO-8601 (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
pub fn format_iso8601(t: SystemTime) -> String {
    let dur = t.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
    let total_secs = dur.as_secs() as i64;
    let millis = dur.subsec_millis();

    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil_from_days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

pub fn now_iso8601() -> String {
    format_iso8601(SystemTime::now())
}

pub fn now_plus_hours_iso8601(hours: u64) -> String {
    let target = SystemTime::now() + Duration::from_secs(hours.saturating_mul(3600));
    format_iso8601(target)
}

pub fn today_ymd() -> String {
    now_iso8601()[..10].to_string()
}
