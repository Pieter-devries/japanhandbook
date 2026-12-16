use std::ffi::{c_char, c_int, c_long, c_uint, c_void, CString};
use std::io::{self, Read, Write};
use std::net::TcpStream;
#[cfg(unix)]
use std::os::fd::AsRawFd;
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

#[repr(C)]
struct SslMethod {
    _private: [u8; 0],
}

#[repr(C)]
struct SslCtx {
    _private: [u8; 0],
}

#[repr(C)]
struct Ssl {
    _private: [u8; 0],
}

#[repr(C)]
struct X509VerifyParam {
    _private: [u8; 0],
}

const EVP_CTRL_AEAD_SET_IVLEN: c_int = 0x9;
const EVP_CTRL_AEAD_GET_TAG: c_int = 0x10;
const EVP_CTRL_AEAD_SET_TAG: c_int = 0x11;

const SSL_VERIFY_PEER: c_int = 1;
const SSL_CTRL_SET_TLSEXT_HOSTNAME: c_int = 55;
const TLSEXT_NAMETYPE_HOST_NAME: c_long = 0;
const SSL_CTRL_SET_MIN_PROTO_VERSION: c_int = 123;
const TLS1_2_VERSION: c_long = 0x0303;
const SSL_ERROR_WANT_READ: c_int = 2;
const SSL_ERROR_WANT_WRITE: c_int = 3;
const SSL_ERROR_SYSCALL: c_int = 5;
const SSL_ERROR_ZERO_RETURN: c_int = 6;
const X509_V_OK: c_long = 0;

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

    fn ERR_clear_error();
    fn TLS_client_method() -> *const SslMethod;
    fn SSL_CTX_new(meth: *const SslMethod) -> *mut SslCtx;
    fn SSL_CTX_free(ctx: *mut SslCtx);
    fn SSL_CTX_set_default_verify_paths(ctx: *mut SslCtx) -> c_int;
    fn SSL_CTX_set_verify(ctx: *mut SslCtx, mode: c_int, callback: *const c_void);
    fn SSL_CTX_ctrl(
        ctx: *mut SslCtx,
        cmd: c_int,
        larg: c_long,
        parg: *mut c_void,
    ) -> c_long;
    fn SSL_new(ctx: *mut SslCtx) -> *mut Ssl;
    fn SSL_free(ssl: *mut Ssl);
    fn SSL_set_fd(ssl: *mut Ssl, fd: c_int) -> c_int;
    fn SSL_ctrl(ssl: *mut Ssl, cmd: c_int, larg: c_long, parg: *mut c_void) -> c_long;
    fn SSL_set1_host(ssl: *mut Ssl, hostname: *const c_char) -> c_int;
    fn SSL_get0_param(ssl: *const Ssl) -> *mut X509VerifyParam;
    fn X509_VERIFY_PARAM_set1_ip_asc(param: *mut X509VerifyParam, ipasc: *const c_char) -> c_int;
    fn SSL_connect(ssl: *mut Ssl) -> c_int;
    fn SSL_get_verify_result(ssl: *mut Ssl) -> c_long;
    fn SSL_read(ssl: *mut Ssl, buf: *mut c_void, num: c_int) -> c_int;
    fn SSL_write(ssl: *mut Ssl, buf: *const c_void, num: c_int) -> c_int;
    fn SSL_shutdown(ssl: *mut Ssl) -> c_int;
    fn SSL_get_error(ssl: *const Ssl, ret_code: c_int) -> c_int;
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

struct SslCtxGuard(*mut SslCtx);

impl SslCtxGuard {
    fn new_tls_client() -> Result<Self, String> {
        let meth = unsafe { TLS_client_method() };
        if meth.is_null() {
            return Err("OpenSSL TLS_client_method failed".to_string());
        }
        let ctx = unsafe { SSL_CTX_new(meth) };
        if ctx.is_null() {
            return Err("OpenSSL SSL_CTX_new failed".to_string());
        }
        let guard = Self(ctx);
        let min_rc = unsafe {
            SSL_CTX_ctrl(
                guard.0,
                SSL_CTRL_SET_MIN_PROTO_VERSION,
                TLS1_2_VERSION,
                std::ptr::null_mut(),
            )
        };
        if min_rc != 1 {
            return Err("OpenSSL failed to enforce minimum TLS 1.2".to_string());
        }
        if unsafe { SSL_CTX_set_default_verify_paths(guard.0) } != 1 {
            return Err("OpenSSL failed to load default CA verify paths".to_string());
        }
        unsafe { SSL_CTX_set_verify(guard.0, SSL_VERIFY_PEER, std::ptr::null()) };
        Ok(guard)
    }
}

impl Drop for SslCtxGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { SSL_CTX_free(self.0) };
        }
    }
}

struct SslGuard {
    ptr: *mut Ssl,
    can_shutdown: bool,
}

impl SslGuard {
    fn new(ctx: &SslCtxGuard) -> Result<Self, String> {
        let ptr = unsafe { SSL_new(ctx.0) };
        if ptr.is_null() {
            Err("OpenSSL SSL_new failed".to_string())
        } else {
            Ok(Self {
                ptr,
                can_shutdown: false,
            })
        }
    }
}

impl Drop for SslGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                if self.can_shutdown {
                    let _ = SSL_shutdown(self.ptr);
                }
                SSL_free(self.ptr);
            }
        }
    }
}

/// Safe OpenSSL 3 TLS client wrapper over an active TCP socket.
/// Field declaration order is significant: `ssl` drops (shutdown + free)
/// before `_ctx` and `_tcp` so the underlying fd remains open during TLS teardown.
pub struct TlsStream {
    ssl: SslGuard,
    _ctx: SslCtxGuard,
    _tcp: TcpStream,
}

impl TlsStream {
    #[cfg(unix)]
    pub fn connect(host: &str, tcp: TcpStream) -> Result<Self, String> {
        let trimmed_host = host.trim().trim_start_matches('[').trim_end_matches(']');
        if trimmed_host.is_empty() {
            return Err("TLS target host must not be empty".to_string());
        }
        let c_host =
            CString::new(trimmed_host).map_err(|_| "TLS host contains NUL byte".to_string())?;
        let ctx = SslCtxGuard::new_tls_client()?;
        let mut ssl = SslGuard::new(&ctx)?;

        if trimmed_host.parse::<std::net::IpAddr>().is_ok() {
            let param = unsafe { SSL_get0_param(ssl.ptr) };
            if param.is_null() {
                return Err("OpenSSL SSL_get0_param returned null".to_string());
            }
            if unsafe { X509_VERIFY_PARAM_set1_ip_asc(param, c_host.as_ptr()) } != 1 {
                return Err("OpenSSL failed to set certificate verification IP".to_string());
            }
        } else {
            let sni_rc = unsafe {
                SSL_ctrl(
                    ssl.ptr,
                    SSL_CTRL_SET_TLSEXT_HOSTNAME,
                    TLSEXT_NAMETYPE_HOST_NAME,
                    c_host.as_ptr() as *mut c_void,
                )
            };
            if sni_rc != 1 {
                return Err("OpenSSL failed to set TLS SNI hostname".to_string());
            }
            if unsafe { SSL_set1_host(ssl.ptr, c_host.as_ptr()) } != 1 {
                return Err("OpenSSL failed to set certificate verification hostname".to_string());
            }
        }

        if unsafe { SSL_set_fd(ssl.ptr, tcp.as_raw_fd()) } != 1 {
            return Err("OpenSSL SSL_set_fd failed".to_string());
        }
        unsafe { ERR_clear_error() };
        if unsafe { SSL_connect(ssl.ptr) } != 1 {
            let verify_rc = unsafe { SSL_get_verify_result(ssl.ptr) };
            if verify_rc != X509_V_OK {
                return Err(format!(
                    "TLS certificate verification failed (code {verify_rc})"
                ));
            }
            return Err("TLS handshake failed".to_string());
        }
        let verify_rc = unsafe { SSL_get_verify_result(ssl.ptr) };
        if verify_rc != X509_V_OK {
            return Err(format!(
                "TLS certificate verification failed (code {verify_rc})"
            ));
        }
        ssl.can_shutdown = true;

        Ok(Self {
            ssl,
            _ctx: ctx,
            _tcp: tcp,
        })
    }

    #[cfg(not(unix))]
    pub fn connect(_host: &str, _tcp: TcpStream) -> Result<Self, String> {
        Err("Built-in OpenSSL TLS client requires a Unix target".to_string())
    }
}

impl Read for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(c_int::MAX as usize) as c_int;
        unsafe { ERR_clear_error() };
        let rc = unsafe { SSL_read(self.ssl.ptr, buf.as_mut_ptr() as *mut c_void, len) };
        if rc > 0 {
            return Ok(rc as usize);
        }
        let err = unsafe { SSL_get_error(self.ssl.ptr, rc) };
        if !matches!(err, SSL_ERROR_WANT_READ | SSL_ERROR_WANT_WRITE) {
            self.ssl.can_shutdown = false;
        }
        match err {
            SSL_ERROR_ZERO_RETURN => Ok(0),
            SSL_ERROR_WANT_READ | SSL_ERROR_WANT_WRITE => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "TLS read timed out or would block",
            )),
            SSL_ERROR_SYSCALL => {
                let os_err = io::Error::last_os_error();
                if os_err.raw_os_error() == Some(0) {
                    Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "TLS connection terminated without close_notify",
                    ))
                } else {
                    Err(os_err)
                }
            }
            _ => Err(io::Error::other(format!("OpenSSL SSL_read error ({err})"))),
        }
    }
}

impl Write for TlsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(c_int::MAX as usize) as c_int;
        unsafe { ERR_clear_error() };
        let rc = unsafe { SSL_write(self.ssl.ptr, buf.as_ptr() as *const c_void, len) };
        if rc > 0 {
            return Ok(rc as usize);
        }
        let err = unsafe { SSL_get_error(self.ssl.ptr, rc) };
        if !matches!(err, SSL_ERROR_WANT_READ | SSL_ERROR_WANT_WRITE) {
            self.ssl.can_shutdown = false;
        }
        match err {
            SSL_ERROR_WANT_READ | SSL_ERROR_WANT_WRITE => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "TLS write timed out or would block",
            )),
            SSL_ERROR_ZERO_RETURN => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "TLS connection closed by peer",
            )),
            SSL_ERROR_SYSCALL => Err(io::Error::last_os_error()),
            _ => Err(io::Error::other(format!("OpenSSL SSL_write error ({err})"))),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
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

pub fn now_plus_minutes_iso8601(minutes: u64) -> String {
    let target = SystemTime::now() + Duration::from_secs(minutes.saturating_mul(60));
    format_iso8601(target)
}

pub fn now_minus_minutes_iso8601(minutes: u64) -> String {
    let dur = Duration::from_secs(minutes.saturating_mul(60));
    let target = SystemTime::now().checked_sub(dur).unwrap_or(UNIX_EPOCH);
    format_iso8601(target)
}

pub fn today_ymd() -> String {
    now_iso8601()[..10].to_string()
}
