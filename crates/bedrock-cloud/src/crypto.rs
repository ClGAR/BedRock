//! Encryption with a passphrase, hashes, and the Windows protection for stored secrets.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

pub type Key = [u8; 32];

pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

pub fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn base64(data: &[u8]) -> String {
    STANDARD.encode(data)
}

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    STANDARD.decode(text).ok()
}

/// Base64 for addresses and file names.
pub fn base64_url(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

pub fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut data = [0; N];
    getrandom::fill(&mut data).map_err(|err| format!("Windows gave no random numbers: {err}"))?;
    Ok(data)
}

pub fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut block = [0_u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&sha256(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |with: u8| block.map(|byte| byte ^ with);
    let inner = Sha256::new().chain_update(pad(0x36)).chain_update(data).finalize();
    Sha256::new().chain_update(pad(0x5C)).chain_update(inner).finalize().into()
}

/// PBKDF2-HMAC-SHA-256, the only slow key function browsers have.
pub fn pbkdf2(password: &[u8], salt: &[u8], rounds: u32) -> Key {
    let mut block = salt.to_vec();
    block.extend(1_u32.to_be_bytes());
    let mut last = hmac(password, &block);
    let mut key = last;
    for _ in 1..rounds {
        last = hmac(password, &last);
        key.iter_mut().zip(last).for_each(|(key, last)| *key ^= last);
    }
    key
}

/// A key from a passphrase. Takes a moment and 64 MB on purpose.
pub fn passphrase_key(passphrase: &str, salt: &[u8]) -> Result<Key, String> {
    use argon2::{Algorithm, Argon2, Params, Version};
    let params = Params::new(64 * 1024, 3, 1, Some(32)).map_err(|err| err.to_string())?;
    let mut key = [0; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|err| err.to_string())?;
    Ok(key)
}

fn encrypt(key: &Key, nonce: [u8; 12], data: &[u8], bound_to: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|err| err.to_string())?;
    let sealed = cipher
        .encrypt(&Nonce::from(nonce), Payload { msg: data, aad: bound_to })
        .map_err(|_| "encryption failed".to_string())?;
    Ok([nonce.as_slice(), &sealed].concat())
}

/// Encrypts with a new nonce. `bound_to` must be the same when it is opened.
pub fn seal(key: &Key, data: &[u8], bound_to: &str) -> Result<Vec<u8>, String> {
    encrypt(key, random()?, data, bound_to.as_bytes())
}

pub fn open(key: &Key, sealed: &[u8], bound_to: &str) -> Result<Vec<u8>, String> {
    let wrong = || "this could not be decrypted: another passphrase, or it was changed".to_string();
    let (nonce, data) = sealed.split_at_checked(12).ok_or_else(wrong)?;
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| wrong())?;
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|err| err.to_string())?;
    let payload = Payload { msg: data, aad: bound_to.as_bytes() };
    cipher.decrypt(&Nonce::from(nonce), payload).map_err(|_| wrong())
}

/// The keys for one vault.
#[derive(Clone)]
pub struct Keys {
    content: Key,
    names: Key,
    nonces: Key,
}

/// Longest part of a path that every file system takes.
const NAME_PART: usize = 200;

impl Keys {
    pub fn new(master: &Key) -> Self {
        let part = |name: &str| hmac(master, name.as_bytes());
        Self { content: part("bedrock content"), names: part("bedrock names"), nonces: part("bedrock nonces") }
    }

    pub fn seal(&self, data: &[u8], path: &str) -> Result<Vec<u8>, String> {
        seal(&self.content, data, path)
    }

    pub fn open(&self, sealed: &[u8], path: &str) -> Result<Vec<u8>, String> {
        open(&self.content, sealed, path)
    }

    /// The same path always gets the same name, so the nonce comes from the path itself.
    pub fn seal_path(&self, path: &str) -> Result<String, String> {
        let mut nonce = [0; 12];
        nonce.copy_from_slice(&hmac(&self.nonces, path.as_bytes())[..12]);
        let name = base64_url(&encrypt(&self.names, nonce, path.as_bytes(), b"path")?);
        let parts: Vec<&str> = (0..name.len()).step_by(NAME_PART).map(|at| &name[at..name.len().min(at + NAME_PART)]).collect();
        Ok(format!("{}/{}", &name[..2].to_lowercase(), parts.join("/")))
    }

    pub fn open_path(&self, name: &str) -> Option<String> {
        let name: String = name.split_once('/')?.1.split('/').collect();
        let sealed = URL_SAFE_NO_PAD.decode(name).ok()?;
        String::from_utf8(open(&self.names, &sealed, "path").ok()?).ok()
    }
}

/// Text that must not appear in logs, errors or on the screen.
#[derive(Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The text itself. Only for the place that needs it.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

/// Encrypts for the Windows user who is signed in (DPAPI).
#[cfg(windows)]
pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    dpapi::run(data, true)
}

#[cfg(windows)]
pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    dpapi::run(data, false)
}

#[cfg(windows)]
mod dpapi {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    #[repr(C)]
    struct Blob {
        length: u32,
        data: *mut u8,
    }

    type Convert = unsafe extern "system" fn(
        *const Blob,
        *const c_void,
        *const Blob,
        *const c_void,
        *const c_void,
        u32,
        *mut Blob,
    ) -> i32;

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            input: *const Blob,
            name: *const c_void,
            extra: *const Blob,
            reserved: *const c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const Blob,
            name: *const c_void,
            extra: *const Blob,
            reserved: *const c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    /// Other programs would have to know this too, which keeps simple collectors out.
    const EXTRA: &[u8] = b"BedRock accounts 1";
    const NO_WINDOWS: u32 = 1;

    pub fn run(data: &[u8], is_protecting: bool) -> Result<Vec<u8>, String> {
        let blob = |data: &[u8]| Blob { length: data.len() as u32, data: data.as_ptr().cast_mut() };
        let (input, extra) = (blob(data), blob(EXTRA));
        let mut output = Blob { length: 0, data: null_mut() };
        let convert: Convert = if is_protecting { CryptProtectData } else { CryptUnprotectData };
        // SAFETY: the documented signature. The inputs live during the call and are not
        // changed; the output was allocated by Windows and is copied before it is freed.
        unsafe {
            if convert(&input, null(), &extra, null(), null(), NO_WINDOWS, &mut output) == 0 {
                return Err("Windows could not unlock the stored accounts for this user".to_string());
            }
            let copy = std::slice::from_raw_parts(output.data, output.length as usize).to_vec();
            LocalFree(output.data.cast());
            Ok(copy)
        }
    }
}

#[cfg(not(windows))]
pub fn protect(_: &[u8]) -> Result<Vec<u8>, String> {
    Err("accounts can only be stored on Windows".to_string())
}

#[cfg(not(windows))]
pub fn unprotect(_: &[u8]) -> Result<Vec<u8>, String> {
    Err("accounts can only be stored on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_answers() {
        assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // RFC 4231, cases 2 and 6.
        assert_eq!(
            hex(&hmac(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hex(&hmac(&[0xAA; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
        // RFC 7914, section 11.
        assert_eq!(&hex(&pbkdf2(b"passwd", b"salt", 1))[..32], "55ac046e56e3089fec1691c22544b605");
        assert_eq!(&hex(&pbkdf2(b"Password", b"NaCl", 80_000))[..32], "4ddcd8f60b98be21830cee5ef22701f9");
    }

    #[test]
    fn sealed_texts_open_only_with_the_same_key_and_path() {
        let keys = Keys::new(&passphrase_key("correct horse", b"0123456789abcdef").expect("key"));
        let other = Keys::new(&passphrase_key("correct horsf", b"0123456789abcdef").expect("key"));
        let sealed = keys.seal("Größe".as_bytes(), "a/b.md").expect("seal");
        assert_ne!(sealed, keys.seal("Größe".as_bytes(), "a/b.md").expect("seal"), "a new nonce each time");
        assert_eq!(keys.open(&sealed, "a/b.md").expect("open"), "Größe".as_bytes());
        assert!(keys.open(&sealed, "a/c.md").is_err() && other.open(&sealed, "a/b.md").is_err());
        let mut changed = sealed;
        changed[14] ^= 1;
        assert!(keys.open(&changed, "a/b.md").is_err() && keys.open(b"short", "").is_err());
    }

    #[test]
    fn paths_become_names_and_back() {
        let keys = Keys::new(&[7; 32]);
        let long = format!("{}/ü.md", "long folder ".repeat(40));
        for path in ["a.md", "x/y z.png", &long] {
            let name = keys.seal_path(path).expect("name");
            assert_eq!(name, keys.seal_path(path).expect("name"));
            assert!(!name.contains(' ') && name.split('/').all(|part| part.len() <= NAME_PART));
            assert_eq!(keys.open_path(&name).as_deref(), Some(path));
        }
        assert_eq!(keys.open_path("README.md"), None);
        assert_eq!(Keys::new(&[8; 32]).open_path(&keys.seal_path("a.md").expect("name")), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_protects_secrets_and_logs_never_show_them() {
        let locked = protect(b"token 123").expect("protect");
        assert!(!locked.windows(5).any(|part| part == b"token"));
        assert_eq!(unprotect(&locked).expect("unprotect"), b"token 123");
        assert!(unprotect(b"nonsense").is_err());
        let secret = Secret::new("ghp_abc");
        assert_eq!(format!("{secret:?} {:?}", Some(&secret)), "*** Some(***)");
    }
}
