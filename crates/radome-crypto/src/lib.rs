//! Secret management, OS keyring abstraction, local encrypted fallback store,
//! and XChaCha20-Poly1305 team-shared encrypted vaults for Radome.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore as _;
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

/// OS Keychain / Credential Manager service namespace for Radome.
pub const KEYRING_SERVICE_NAME: &str = "dev.radome.app";

/// Maximum encrypted vault file size accepted when reading from disk.
pub const MAX_VAULT_FILE_BYTES: u64 = 4 * 1024 * 1024;

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const SALT_LEN: usize = 16;
const VAULT_VERSION: u32 = 1;
const DEK_WRAP_AAD: &[u8] = b"radome:vault:v1:dek";
const KDF_MEMORY_KIB_MIN: u32 = 8;
const KDF_MEMORY_KIB_MAX: u32 = 262_144;
const KDF_ITERATIONS_MIN: u32 = 1;
const KDF_ITERATIONS_MAX: u32 = 16;
const KDF_PARALLELISM_MIN: u32 = 1;
const KDF_PARALLELISM_MAX: u32 = 8;

/// Secret byte buffer automatically zeroed on drop.
pub type SecretBytes = Zeroizing<Vec<u8>>;

/// Secret UTF-8 string automatically zeroed on drop.
pub type SecretString = Zeroizing<String>;

/// Errors produced by `radome-crypto`.
#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("key derivation failed: {0}")]
    KeyDerivation(String),
    #[error("encryption failed")]
    Encryption,
    #[error("decryption failed (wrong passphrase or tampered ciphertext)")]
    Decryption,
    #[error("invalid base64 encoding: {0}")]
    Base64(#[from] base64::DecodeError),
    #[error("invalid utf-8 in decrypted secret: {0}")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("invalid vault format: {0}")]
    InvalidFormat(String),
    #[error("keyring error: {0}")]
    Keyring(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("internal vault mutex poisoned")]
    LockPoisoned,
}

/// Synchronous secret storage backend abstraction.
pub trait SecretBackend: Send + Sync + std::fmt::Debug {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretString>, CryptoError>;
    fn set_secret(&self, scope: &str, key: &str, value: &SecretString) -> Result<(), CryptoError>;
    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), CryptoError>;
}

/// OS-native keyring backend (Windows Credential Manager, macOS Keychain, Linux Secret Service).
#[derive(Debug, Clone)]
pub struct OsKeyringBackend {
    service: String,
}

impl Default for OsKeyringBackend {
    fn default() -> Self {
        Self::new(KEYRING_SERVICE_NAME)
    }
}

impl OsKeyringBackend {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry_for(&self, scope: &str, key: &str) -> Result<keyring::Entry, CryptoError> {
        let account = format!("{scope}:{key}");
        keyring::Entry::new(&self.service, &account)
            .map_err(|err| CryptoError::Keyring(err.to_string()))
    }
}

impl SecretBackend for OsKeyringBackend {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretString>, CryptoError> {
        let entry = self.entry_for(scope, key)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(Zeroizing::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(CryptoError::Keyring(err.to_string())),
        }
    }

    fn set_secret(&self, scope: &str, key: &str, value: &SecretString) -> Result<(), CryptoError> {
        let entry = self.entry_for(scope, key)?;
        entry
            .set_password(value.as_str())
            .map_err(|err| CryptoError::Keyring(err.to_string()))
    }

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), CryptoError> {
        let entry = self.entry_for(scope, key)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(CryptoError::Keyring(err.to_string())),
        }
    }
}

/// Argon2id KDF parameters stored alongside encrypted vault files.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct KdfParams {
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
}

impl KdfParams {
    /// Production OWASP-aligned defaults (64 MiB, 3 iterations, parallelism 4).
    pub const PRODUCTION: Self = Self {
        memory_kib: 65_536,
        iterations: 3,
        parallelism: 4,
    };

    /// Fast parameters strictly intended for unit tests.
    #[cfg(test)]
    pub const FAST_TEST: Self = Self {
        memory_kib: 1_024,
        iterations: 1,
        parallelism: 1,
    };
}

impl Default for KdfParams {
    fn default() -> Self {
        Self::PRODUCTION
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EncryptedEntry {
    nonce_b64: String,
    ciphertext_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VaultFileFormat {
    version: u32,
    kdf: KdfParams,
    salt_b64: String,
    wrapped_dek_nonce_b64: String,
    wrapped_dek_b64: String,
    entries: BTreeMap<String, EncryptedEntry>,
}

/// Envelope-encrypted vault backed by XChaCha20-Poly1305 and Argon2id.
///
/// Used both for team-shared `.radome/secrets.vault.enc` files and as the
/// local encrypted fallback secret store on Linux environments without Secret Service.
#[derive(Clone)]
pub struct EncryptedVault {
    version: u32,
    kdf: KdfParams,
    salt: [u8; SALT_LEN],
    wrapped_dek_nonce: [u8; NONCE_LEN],
    wrapped_dek: Vec<u8>,
    dek: Zeroizing<[u8; KEY_LEN]>,
    entries: BTreeMap<String, EncryptedEntry>,
}

impl std::fmt::Debug for EncryptedVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncryptedVault")
            .field("version", &self.version)
            .field("kdf", &self.kdf)
            .field("entry_count", &self.entries.len())
            .finish_non_exhaustive()
    }
}

impl EncryptedVault {
    /// Creates a new empty vault protected by `passphrase`.
    pub fn create(passphrase: &SecretString, kdf: KdfParams) -> Result<Self, CryptoError> {
        validate_kdf_params(kdf)?;

        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);

        let mut dek = Zeroizing::new([0u8; KEY_LEN]);
        OsRng.fill_bytes(dek.as_mut());

        let kek = derive_kek(passphrase.as_bytes(), &salt, kdf)?;
        let (wrapped_dek_nonce, wrapped_dek) = encrypt_raw(&kek, dek.as_ref(), DEK_WRAP_AAD)?;

        Ok(Self {
            version: VAULT_VERSION,
            kdf,
            salt,
            wrapped_dek_nonce,
            wrapped_dek,
            dek,
            entries: BTreeMap::new(),
        })
    }

    /// Loads and unlocks an existing vault file from disk.
    pub fn open(path: &Path, passphrase: &SecretString) -> Result<Self, CryptoError> {
        let metadata = fs::metadata(path)?;
        if metadata.len() > MAX_VAULT_FILE_BYTES {
            return Err(CryptoError::InvalidFormat(format!(
                "vault file exceeds maximum size of {MAX_VAULT_FILE_BYTES} bytes"
            )));
        }
        let raw = fs::read_to_string(path)?;
        Self::from_json(&raw, passphrase)
    }

    /// Parses and unlocks a vault from its JSON representation.
    pub fn from_json(json: &str, passphrase: &SecretString) -> Result<Self, CryptoError> {
        let file: VaultFileFormat = serde_json::from_str(json)?;
        if file.version != VAULT_VERSION {
            return Err(CryptoError::InvalidFormat(format!(
                "unsupported vault version: {}",
                file.version
            )));
        }
        validate_kdf_params(file.kdf)?;

        let salt = decode_fixed::<SALT_LEN>(&file.salt_b64, "salt")?;
        let wrapped_dek_nonce =
            decode_fixed::<NONCE_LEN>(&file.wrapped_dek_nonce_b64, "wrapped_dek_nonce")?;
        let wrapped_dek = B64.decode(&file.wrapped_dek_b64)?;

        let kek = derive_kek(passphrase.as_bytes(), &salt, file.kdf)?;
        let dek_vec = decrypt_raw(&kek, &wrapped_dek_nonce, &wrapped_dek, DEK_WRAP_AAD)?;
        if dek_vec.len() != KEY_LEN {
            return Err(CryptoError::InvalidFormat(
                "unwrapped DEK has unexpected length".to_owned(),
            ));
        }

        let mut dek = Zeroizing::new([0u8; KEY_LEN]);
        dek.copy_from_slice(&dek_vec);

        Ok(Self {
            version: file.version,
            kdf: file.kdf,
            salt,
            wrapped_dek_nonce,
            wrapped_dek,
            dek,
            entries: file.entries,
        })
    }

    /// Serializes the vault deterministically with LF line endings.
    pub fn to_json(&self) -> Result<String, CryptoError> {
        let file = VaultFileFormat {
            version: self.version,
            kdf: self.kdf,
            salt_b64: B64.encode(self.salt),
            wrapped_dek_nonce_b64: B64.encode(self.wrapped_dek_nonce),
            wrapped_dek_b64: B64.encode(&self.wrapped_dek),
            entries: self.entries.clone(),
        };
        let mut out = serde_json::to_string_pretty(&file)?;
        out.push('\n');
        Ok(out)
    }

    /// Writes the vault atomically to disk with restrictive permissions on Unix.
    pub fn save(&self, path: &Path) -> Result<(), CryptoError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = self.to_json()?;
        write_private_file(path, json.as_bytes())?;
        Ok(())
    }

    /// Encrypts and stores a secret under `key`, binding `key` as AAD to prevent swapping.
    pub fn set(&mut self, key: &str, value: &SecretString) -> Result<(), CryptoError> {
        let (nonce, ciphertext) = encrypt_raw(&self.dek, value.as_bytes(), key.as_bytes())?;
        self.entries.insert(
            key.to_owned(),
            EncryptedEntry {
                nonce_b64: B64.encode(nonce),
                ciphertext_b64: B64.encode(ciphertext),
            },
        );
        Ok(())
    }

    /// Decrypts and returns a secret for `key`, or `Ok(None)` if absent.
    pub fn get(&self, key: &str) -> Result<Option<SecretString>, CryptoError> {
        let Some(entry) = self.entries.get(key) else {
            return Ok(None);
        };
        let nonce = decode_fixed::<NONCE_LEN>(&entry.nonce_b64, "entry nonce")?;
        let ciphertext = B64.decode(&entry.ciphertext_b64)?;
        let mut plaintext = decrypt_raw(&self.dek, &nonce, &ciphertext, key.as_bytes())?;
        // Validate UTF-8 while bytes remain inside `Zeroizing<Vec<u8>>` so an error
        // drops and zeroes the buffer immediately without leaking bytes into an error.
        std::str::from_utf8(&plaintext)?;
        let raw_vec = std::mem::take(&mut *plaintext);
        match String::from_utf8(raw_vec) {
            Ok(text) => Ok(Some(Zeroizing::new(text))),
            Err(err) => {
                let utf8_err = err.utf8_error();
                let _zeroized = Zeroizing::new(err.into_bytes());
                Err(CryptoError::Utf8(utf8_err))
            }
        }
    }

    /// Deletes a secret key from the vault.
    pub fn remove(&mut self, key: &str) -> bool {
        self.entries.remove(key).is_some()
    }

    /// Returns all stored secret key names in sorted order.
    pub fn keys(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileFingerprint {
    len: u64,
    modified: Option<SystemTime>,
}

struct CachedVault {
    vault: EncryptedVault,
    fingerprint: Option<FileFingerprint>,
}

/// File-backed encrypted fallback backend for headless Linux or restricted environments.
///
/// Serializes all read-modify-write operations behind an internal mutex and caches
/// the unlocked vault/DEK in memory to prevent concurrent lost updates and repeated
/// Argon2id key derivations on every access.
pub struct FileVaultBackend {
    path: PathBuf,
    passphrase: SecretString,
    kdf: KdfParams,
    cache: Mutex<Option<CachedVault>>,
    kdf_unlocks: AtomicUsize,
}

impl std::fmt::Debug for FileVaultBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let is_cached = self.cache.lock().is_ok_and(|guard| guard.is_some());
        f.debug_struct("FileVaultBackend")
            .field("path", &self.path)
            .field("kdf", &self.kdf)
            .field("cached", &is_cached)
            .finish_non_exhaustive()
    }
}

impl FileVaultBackend {
    pub fn new(path: PathBuf, passphrase: SecretString, kdf: KdfParams) -> Self {
        Self {
            path,
            passphrase,
            kdf,
            cache: Mutex::new(None),
            kdf_unlocks: AtomicUsize::new(0),
        }
    }

    fn current_fingerprint(&self) -> Result<Option<FileFingerprint>, CryptoError> {
        match fs::metadata(&self.path) {
            Ok(meta) => Ok(Some(FileFingerprint {
                len: meta.len(),
                modified: meta.modified().ok(),
            })),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(CryptoError::Io(err)),
        }
    }

    fn reload_from_disk(
        &self,
        existing: Option<&EncryptedVault>,
    ) -> Result<EncryptedVault, CryptoError> {
        let raw = fs::read_to_string(&self.path)?;
        if let Some(cached) = existing
            && let Ok(file) = serde_json::from_str::<VaultFileFormat>(&raw)
            && file.version == cached.version
            && file.kdf == cached.kdf
            && decode_fixed::<SALT_LEN>(&file.salt_b64, "salt").ok() == Some(cached.salt)
            && decode_fixed::<NONCE_LEN>(&file.wrapped_dek_nonce_b64, "wrapped_dek_nonce").ok()
                == Some(cached.wrapped_dek_nonce)
            && B64.decode(&file.wrapped_dek_b64).ok().as_deref()
                == Some(cached.wrapped_dek.as_slice())
        {
            return Ok(EncryptedVault {
                version: cached.version,
                kdf: cached.kdf,
                salt: cached.salt,
                wrapped_dek_nonce: cached.wrapped_dek_nonce,
                wrapped_dek: cached.wrapped_dek.clone(),
                dek: cached.dek.clone(),
                entries: file.entries,
            });
        }
        self.kdf_unlocks.fetch_add(1, Ordering::Relaxed);
        EncryptedVault::from_json(&raw, &self.passphrase)
    }

    fn sync_cache_existing<'a>(
        &self,
        slot: &'a mut Option<CachedVault>,
    ) -> Result<Option<&'a mut EncryptedVault>, CryptoError> {
        let Some(disk_fp) = self.current_fingerprint()? else {
            *slot = None;
            return Ok(None);
        };

        let needs_reload = slot
            .as_ref()
            .is_none_or(|cached| cached.fingerprint != Some(disk_fp));
        if needs_reload {
            let prev = slot.as_ref().map(|c| &c.vault);
            let vault = self.reload_from_disk(prev)?;
            *slot = Some(CachedVault {
                vault,
                fingerprint: Some(disk_fp),
            });
        }
        Ok(slot.as_mut().map(|c| &mut c.vault))
    }

    fn sync_cache_or_create<'a>(
        &self,
        slot: &'a mut Option<CachedVault>,
    ) -> Result<&'a mut EncryptedVault, CryptoError> {
        if let Some(disk_fp) = self.current_fingerprint()? {
            let needs_reload = slot
                .as_ref()
                .is_none_or(|cached| cached.fingerprint != Some(disk_fp));
            if needs_reload {
                let prev = slot.as_ref().map(|c| &c.vault);
                let vault = self.reload_from_disk(prev)?;
                *slot = Some(CachedVault {
                    vault,
                    fingerprint: Some(disk_fp),
                });
            }
        } else {
            self.kdf_unlocks.fetch_add(1, Ordering::Relaxed);
            let vault = EncryptedVault::create(&self.passphrase, self.kdf)?;
            *slot = Some(CachedVault {
                vault,
                fingerprint: None,
            });
        }

        slot.as_mut()
            .map(|c| &mut c.vault)
            .ok_or_else(|| CryptoError::InvalidFormat("vault cache unavailable".to_owned()))
    }
}

impl SecretBackend for FileVaultBackend {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretString>, CryptoError> {
        let mut guard = self.cache.lock().map_err(|_| CryptoError::LockPoisoned)?;
        let Some(vault) = self.sync_cache_existing(&mut guard)? else {
            return Ok(None);
        };
        vault.get(&format!("{scope}:{key}"))
    }

    fn set_secret(&self, scope: &str, key: &str, value: &SecretString) -> Result<(), CryptoError> {
        let mut guard = self.cache.lock().map_err(|_| CryptoError::LockPoisoned)?;
        let vault = self.sync_cache_or_create(&mut guard)?;
        vault.set(&format!("{scope}:{key}"), value)?;
        vault.save(&self.path)?;
        let new_fp = self.current_fingerprint()?;
        if let Some(cached) = guard.as_mut() {
            cached.fingerprint = new_fp;
        }
        Ok(())
    }

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), CryptoError> {
        let mut guard = self.cache.lock().map_err(|_| CryptoError::LockPoisoned)?;
        let Some(vault) = self.sync_cache_existing(&mut guard)? else {
            return Ok(());
        };
        if vault.remove(&format!("{scope}:{key}")) {
            vault.save(&self.path)?;
            let new_fp = self.current_fingerprint()?;
            if let Some(cached) = guard.as_mut() {
                cached.fingerprint = new_fp;
            }
        }
        Ok(())
    }
}

/// Fills `dest` with cryptographically secure random bytes from the OS CSPRNG.
pub fn fill_random_bytes(dest: &mut [u8]) {
    OsRng.fill_bytes(dest);
}

/// Encodes `input` using standard RFC 4648 Base64.
pub fn base64_encode(input: &[u8]) -> String {
    B64.encode(input)
}

/// Decodes standard RFC 4648 Base64, ignoring ASCII whitespace in the input.
pub fn base64_decode(input: &str) -> Result<Vec<u8>, CryptoError> {
    let cleaned: String = input
        .chars()
        .filter(|ch| !ch.is_ascii_whitespace())
        .collect();
    Ok(B64.decode(cleaned.as_bytes())?)
}

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Computes the FIPS 180-4 SHA-256 digest of `data`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Zeroizing::new(Vec::with_capacity(data.len() + 72));
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut sched = Zeroizing::new([0u32; 64]);
        for (i, word) in sched.iter_mut().take(16).enumerate() {
            let offset = i * 4;
            *word = u32::from_be_bytes([
                chunk[offset],
                chunk[offset + 1],
                chunk[offset + 2],
                chunk[offset + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = sched[i - 15].rotate_right(7)
                ^ sched[i - 15].rotate_right(18)
                ^ (sched[i - 15] >> 3);
            let s1 = sched[i - 2].rotate_right(17)
                ^ sched[i - 2].rotate_right(19)
                ^ (sched[i - 2] >> 10);
            sched[i] = sched[i - 16]
                .wrapping_add(s0)
                .wrapping_add(sched[i - 7])
                .wrapping_add(s1);
        }

        let [
            mut v0,
            mut v1,
            mut v2,
            mut v3,
            mut v4,
            mut v5,
            mut v6,
            mut v7,
        ] = state;
        for i in 0..64 {
            let s1 = v4.rotate_right(6) ^ v4.rotate_right(11) ^ v4.rotate_right(25);
            let ch = (v4 & v5) ^ ((!v4) & v6);
            let temp1 = v7
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(sched[i]);
            let s0 = v0.rotate_right(2) ^ v0.rotate_right(13) ^ v0.rotate_right(22);
            let maj = (v0 & v1) ^ (v0 & v2) ^ (v1 & v2);
            let temp2 = s0.wrapping_add(maj);

            v7 = v6;
            v6 = v5;
            v5 = v4;
            v4 = v3.wrapping_add(temp1);
            v3 = v2;
            v2 = v1;
            v1 = v0;
            v0 = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(v0);
        state[1] = state[1].wrapping_add(v1);
        state[2] = state[2].wrapping_add(v2);
        state[3] = state[3].wrapping_add(v3);
        state[4] = state[4].wrapping_add(v4);
        state[5] = state[5].wrapping_add(v5);
        state[6] = state[6].wrapping_add(v6);
        state[7] = state[7].wrapping_add(v7);
    }

    let mut out = [0u8; 32];
    for (i, word) in state.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Computes RFC 2104 HMAC-SHA256, zeroizing intermediate key material on drop.
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> Zeroizing<[u8; 32]> {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = Zeroizing::new([0u8; BLOCK_SIZE]);
    if key.len() > BLOCK_SIZE {
        let hashed = sha256(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut inner = Zeroizing::new(Vec::with_capacity(BLOCK_SIZE + data.len()));
    for &b in key_block.iter() {
        inner.push(b ^ 0x36);
    }
    inner.extend_from_slice(data);
    let inner_hash = sha256(&inner);

    let mut outer = Zeroizing::new([0u8; BLOCK_SIZE + 32]);
    for (dst, &b) in outer.iter_mut().take(BLOCK_SIZE).zip(key_block.iter()) {
        *dst = b ^ 0x5c;
    }
    outer[BLOCK_SIZE..].copy_from_slice(&inner_hash);
    Zeroizing::new(sha256(outer.as_ref()))
}

/// Computes lowercase hex-encoded RFC 2104 HMAC-SHA256.
pub fn hmac_sha256_hex(key: &[u8], data: &[u8]) -> String {
    let mac = hmac_sha256(key, data);
    let mut out = String::with_capacity(64);
    for b in mac.as_ref() {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn validate_kdf_params(kdf: KdfParams) -> Result<(), CryptoError> {
    let memory_ok = (KDF_MEMORY_KIB_MIN..=KDF_MEMORY_KIB_MAX).contains(&kdf.memory_kib);
    let iterations_ok = (KDF_ITERATIONS_MIN..=KDF_ITERATIONS_MAX).contains(&kdf.iterations);
    let parallelism_ok = (KDF_PARALLELISM_MIN..=KDF_PARALLELISM_MAX).contains(&kdf.parallelism);
    if !(memory_ok && iterations_ok && parallelism_ok) {
        return Err(CryptoError::InvalidFormat(
            "kdf parameters out of range".to_owned(),
        ));
    }
    Ok(())
}

/// Validates the JSON shape of an encrypted vault file without deriving a key or decrypting.
///
/// Verifies the JSON structure, vault version, KDF parameter bounds, fixed lengths of
/// the salt/nonce fields, and encoded entry payload shapes so corrupted or tampered
/// vault files are rejected before import.
pub fn validate_vault_file_json(json: &str) -> Result<(), CryptoError> {
    let file: VaultFileFormat = serde_json::from_str(json)?;
    if file.version != VAULT_VERSION {
        return Err(CryptoError::InvalidFormat(format!(
            "unsupported vault version: {}",
            file.version
        )));
    }
    validate_kdf_params(file.kdf)?;
    let _salt = decode_fixed::<SALT_LEN>(&file.salt_b64, "salt")?;
    let _dek_nonce = decode_fixed::<NONCE_LEN>(&file.wrapped_dek_nonce_b64, "wrapped_dek_nonce")?;
    let wrapped_dek = B64.decode(&file.wrapped_dek_b64)?;
    if wrapped_dek.len() != KEY_LEN + 16 {
        return Err(CryptoError::InvalidFormat(
            "wrapped_dek must be exactly 48 bytes".to_owned(),
        ));
    }
    for (key, entry) in &file.entries {
        let _entry_nonce = decode_fixed::<NONCE_LEN>(&entry.nonce_b64, "entry nonce")?;
        let ciphertext = B64.decode(&entry.ciphertext_b64)?;
        if ciphertext.len() < 16 {
            return Err(CryptoError::InvalidFormat(format!(
                "entry `{key}` ciphertext is too short"
            )));
        }
    }
    Ok(())
}

/// Parses and validates the KDF parameters of an encrypted vault JSON file without
/// deriving a key.
pub fn vault_kdf_params_from_json(json: &str) -> Result<KdfParams, CryptoError> {
    validate_vault_file_json(json)?;
    let file: VaultFileFormat = serde_json::from_str(json)?;
    Ok(file.kdf)
}

fn derive_kek(
    passphrase: &[u8],
    salt: &[u8; SALT_LEN],
    kdf: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
    let params = Params::new(
        kdf.memory_kib,
        kdf.iterations,
        kdf.parallelism,
        Some(KEY_LEN),
    )
    .map_err(|err| CryptoError::KeyDerivation(err.to_string()))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; KEY_LEN]);
    argon2
        .hash_password_into(passphrase, salt, out.as_mut())
        .map_err(|err| CryptoError::KeyDerivation(err.to_string()))?;
    Ok(out)
}

fn encrypt_raw(
    key: &[u8; KEY_LEN],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<([u8; NONCE_LEN], Vec<u8>), CryptoError> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CryptoError::Encryption)?;
    Ok((nonce_bytes, ciphertext))
}

fn decrypt_raw(
    key: &[u8; KEY_LEN],
    nonce_bytes: &[u8; NONCE_LEN],
    ciphertext: &[u8],
    aad: &[u8],
) -> Result<SecretBytes, CryptoError> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let nonce = XNonce::from_slice(nonce_bytes);
    let plaintext = cipher
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| CryptoError::Decryption)?;
    Ok(Zeroizing::new(plaintext))
}

fn decode_fixed<const N: usize>(b64: &str, field: &str) -> Result<[u8; N], CryptoError> {
    let raw = B64.decode(b64)?;
    raw.try_into()
        .map_err(|_| CryptoError::InvalidFormat(format!("{field} must be exactly {N} bytes")))
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), CryptoError> {
    use std::io::Write as _;

    const HEX: &[u8; 16] = b"0123456789abcdef";

    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| CryptoError::InvalidFormat("vault path has no file name".to_owned()))?;
    let mut suffix = [0u8; 8];
    OsRng.fill_bytes(&mut suffix);
    let mut suffix_hex = String::with_capacity(suffix.len() * 2);
    for byte in suffix {
        suffix_hex.push(char::from(HEX[usize::from(byte >> 4)]));
        suffix_hex.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    let tmp_path = parent.join(format!(".{file_name}.tmp-{suffix_hex}"));

    let write_result = (|| -> Result<(), std::io::Error> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(CryptoError::Io(err));
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(CryptoError::Io(err));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_roundtrip_and_wrong_passphrase_fails() {
        let pass = Zeroizing::new("correct-horse-battery-staple".to_owned());
        let wrong = Zeroizing::new("wrong-passphrase".to_owned());

        let mut vault = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        vault
            .set(
                "prod_api_key",
                &Zeroizing::new("sk-secret-12345".to_owned()),
            )
            .unwrap();

        let json = vault.to_json().unwrap();
        assert!(!json.contains("sk-secret-12345"));

        let reopened = EncryptedVault::from_json(&json, &pass).unwrap();
        assert_eq!(
            reopened.get("prod_api_key").unwrap().as_deref(),
            Some(&"sk-secret-12345".to_owned())
        );

        let err = EncryptedVault::from_json(&json, &wrong).unwrap_err();
        assert!(matches!(err, CryptoError::Decryption));
    }

    #[test]
    fn vault_aad_prevents_key_swapping() {
        let pass = Zeroizing::new("team-vault-pass".to_owned());
        let mut vault = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        vault
            .set("key_a", &Zeroizing::new("value_a".to_owned()))
            .unwrap();

        let mut parsed: VaultFileFormat = serde_json::from_str(&vault.to_json().unwrap()).unwrap();
        let entry = parsed.entries.remove("key_a").unwrap();
        parsed.entries.insert("key_b".to_owned(), entry);
        let tampered_json = serde_json::to_string(&parsed).unwrap();

        let reopened = EncryptedVault::from_json(&tampered_json, &pass).unwrap();
        assert!(matches!(
            reopened.get("key_b"),
            Err(CryptoError::Decryption)
        ));
    }

    #[test]
    fn file_vault_backend_crud() {
        let dir = tempfile::tempdir().unwrap();
        let vault_path = dir.path().join("fallback.vault.enc");
        let backend = FileVaultBackend::new(
            vault_path,
            Zeroizing::new("local-master-pass".to_owned()),
            KdfParams::FAST_TEST,
        );

        assert!(backend.get_secret("ws1", "token").unwrap().is_none());

        let secret = Zeroizing::new("ghp_example_token".to_owned());
        backend.set_secret("ws1", "token", &secret).unwrap();
        assert_eq!(
            backend.get_secret("ws1", "token").unwrap().as_deref(),
            Some(&"ghp_example_token".to_owned())
        );

        backend.delete_secret("ws1", "token").unwrap();
        assert!(backend.get_secret("ws1", "token").unwrap().is_none());
    }

    #[test]
    fn vault_rejects_out_of_range_kdf_params() {
        let pass = Zeroizing::new("kdf-bounds-pass".to_owned());
        let vault = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&vault.to_json().unwrap()).unwrap();

        let cases = [
            (0, 1, 1),
            (7, 1, 1),
            (262_145, 1, 1),
            (1_024, 0, 1),
            (1_024, 17, 1),
            (1_024, 1, 0),
            (1_024, 1, 9),
            (u32::MAX, u32::MAX, u32::MAX),
        ];
        for (memory_kib, iterations, parallelism) in cases {
            let mut tampered = value.clone();
            tampered["kdf"] = serde_json::json!({
                "memory_kib": memory_kib,
                "iterations": iterations,
                "parallelism": parallelism,
            });
            let err = EncryptedVault::from_json(&tampered.to_string(), &pass).unwrap_err();
            assert!(
                matches!(
                    err,
                    CryptoError::InvalidFormat(ref msg) if msg == "kdf parameters out of range"
                ),
                "unexpected error for ({memory_kib}, {iterations}, {parallelism}): {err}"
            );
        }

        // In-range boundary parameters pass validation and reach key derivation.
        value["kdf"] = serde_json::json!({
            "memory_kib": 8,
            "iterations": 1,
            "parallelism": 1,
        });
        let err = EncryptedVault::from_json(&value.to_string(), &pass).unwrap_err();
        assert!(matches!(err, CryptoError::Decryption));

        // Upper-bound KDF parameters are accepted: a deliberately short
        // wrapped_dek_nonce_b64 fails decoding after validation, proving the
        // bounds check passed without paying for an expensive Argon2id derivation.
        for (memory_kib, iterations, parallelism) in [(8u32, 1u32, 1u32), (262_144, 16, 8)] {
            let mut boundary = value.clone();
            boundary["kdf"] = serde_json::json!({
                "memory_kib": memory_kib,
                "iterations": iterations,
                "parallelism": parallelism,
            });
            boundary["wrapped_dek_nonce_b64"] = serde_json::json!(B64.encode([0u8; 4]));
            let err = EncryptedVault::from_json(&boundary.to_string(), &pass).unwrap_err();
            assert!(
                matches!(
                    err,
                    CryptoError::InvalidFormat(ref msg)
                        if msg == "wrapped_dek_nonce must be exactly 24 bytes"
                ),
                "boundary ({memory_kib}, {iterations}, {parallelism}) rejected before decode: {err}"
            );
        }
    }

    #[test]
    fn validate_kdf_params_enforces_documented_bounds() {
        let accepted = [
            KdfParams {
                memory_kib: 8,
                iterations: 1,
                parallelism: 1,
            },
            KdfParams {
                memory_kib: 262_144,
                iterations: 16,
                parallelism: 8,
            },
        ];
        for params in accepted {
            assert!(
                validate_kdf_params(params).is_ok(),
                "should accept {params:?}"
            );
        }
        let rejected = [
            KdfParams {
                memory_kib: 7,
                iterations: 1,
                parallelism: 1,
            },
            KdfParams {
                memory_kib: 262_145,
                iterations: 16,
                parallelism: 8,
            },
            KdfParams {
                memory_kib: 8,
                iterations: 0,
                parallelism: 1,
            },
            KdfParams {
                memory_kib: 8,
                iterations: 17,
                parallelism: 8,
            },
            KdfParams {
                memory_kib: 8,
                iterations: 1,
                parallelism: 0,
            },
            KdfParams {
                memory_kib: 8,
                iterations: 1,
                parallelism: 9,
            },
            KdfParams {
                memory_kib: u32::MAX,
                iterations: u32::MAX,
                parallelism: u32::MAX,
            },
        ];
        for params in rejected {
            assert!(
                validate_kdf_params(params).is_err(),
                "should reject {params:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn vault_file_is_lf_private_and_atomic() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets.vault.enc");
        let pass = Zeroizing::new("atomic-save-pass".to_owned());

        let mut vault = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        vault.set("k1", &Zeroizing::new("v1".to_owned())).unwrap();
        vault.save(&path).unwrap();

        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains('\r'));
        assert!(raw.ends_with('\n'));
        let leftovers: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp"))
            .collect();
        assert_eq!(leftovers, Vec::<String>::new());

        vault.set("k2", &Zeroizing::new("v2".to_owned())).unwrap();
        vault.save(&path).unwrap();
        let mode_after = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode_after, 0o600);
        let reopened = EncryptedVault::open(&path, &pass).unwrap();
        assert_eq!(
            reopened.get("k1").unwrap().as_deref(),
            Some(&"v1".to_owned())
        );
        assert_eq!(
            reopened.get("k2").unwrap().as_deref(),
            Some(&"v2".to_owned())
        );
        let leftovers_after: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp"))
            .collect();
        assert_eq!(leftovers_after, Vec::<String>::new());
    }

    #[test]
    fn file_vault_backend_persists_across_instances() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fallback.vault.enc");
        let pass = Zeroizing::new("persist-master-pass".to_owned());

        let backend_a = FileVaultBackend::new(path.clone(), pass.clone(), KdfParams::FAST_TEST);
        let secret = Zeroizing::new("persisted-secret-value".to_owned());
        backend_a.set_secret("ws_a", "api_key", &secret).unwrap();

        let backend_b = FileVaultBackend::new(path.clone(), pass.clone(), KdfParams::FAST_TEST);
        assert_eq!(
            backend_b.get_secret("ws_a", "api_key").unwrap().as_deref(),
            Some(&"persisted-secret-value".to_owned())
        );

        backend_b.delete_secret("ws_a", "api_key").unwrap();
        let backend_c = FileVaultBackend::new(path, pass, KdfParams::FAST_TEST);
        assert!(backend_c.get_secret("ws_a", "api_key").unwrap().is_none());
    }

    #[test]
    fn file_vault_backend_delete_missing_ok() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.vault.enc");
        let backend = FileVaultBackend::new(
            path.clone(),
            Zeroizing::new("delete-pass".to_owned()),
            KdfParams::FAST_TEST,
        );

        backend.delete_secret("ws", "nope").unwrap();
        assert!(!path.exists());

        let secret = Zeroizing::new("value-1234".to_owned());
        backend.set_secret("ws", "present", &secret).unwrap();
        backend.delete_secret("ws", "absent").unwrap();
        assert_eq!(
            backend.get_secret("ws", "present").unwrap().as_deref(),
            Some(&"value-1234".to_owned())
        );
    }

    #[test]
    fn vault_rejects_unsupported_version_and_bad_lengths() {
        let pass = Zeroizing::new("bad-format-pass".to_owned());
        let vault = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        let base: serde_json::Value = serde_json::from_str(&vault.to_json().unwrap()).unwrap();

        let mut version_two = base.clone();
        version_two["version"] = serde_json::json!(2);
        let err = EncryptedVault::from_json(&version_two.to_string(), &pass).unwrap_err();
        assert!(matches!(err, CryptoError::InvalidFormat(_)));

        let mut short_salt = base.clone();
        short_salt["salt_b64"] = serde_json::json!(B64.encode([0u8; 15]));
        let err = EncryptedVault::from_json(&short_salt.to_string(), &pass).unwrap_err();
        assert!(matches!(err, CryptoError::InvalidFormat(_)));

        let mut short_nonce = base.clone();
        short_nonce["wrapped_dek_nonce_b64"] = serde_json::json!(B64.encode([0u8; 23]));
        let err = EncryptedVault::from_json(&short_nonce.to_string(), &pass).unwrap_err();
        assert!(matches!(err, CryptoError::InvalidFormat(_)));

        let mut bad_b64 = base;
        bad_b64["wrapped_dek_b64"] = serde_json::json!("!!!not-base64!!!");
        let err = EncryptedVault::from_json(&bad_b64.to_string(), &pass).unwrap_err();
        assert!(matches!(err, CryptoError::Base64(_)));
    }

    #[test]
    fn vault_tampered_ciphertext_rejected() {
        let pass = Zeroizing::new("tamper-pass".to_owned());
        let mut vault = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        vault
            .set("key", &Zeroizing::new("secret-value".to_owned()))
            .unwrap();
        let mut parsed: VaultFileFormat = serde_json::from_str(&vault.to_json().unwrap()).unwrap();
        let entry = parsed.entries.get_mut("key").unwrap();
        let mut ciphertext = B64.decode(&entry.ciphertext_b64).unwrap();
        ciphertext[0] ^= 0x01;
        entry.ciphertext_b64 = B64.encode(ciphertext);
        let tampered_json = serde_json::to_string(&parsed).unwrap();

        let reopened = EncryptedVault::from_json(&tampered_json, &pass).unwrap();
        assert!(matches!(reopened.get("key"), Err(CryptoError::Decryption)));
    }

    #[test]
    fn vault_set_overwrites_and_remove_and_keys_sorted() {
        let pass = Zeroizing::new("overwrite-pass".to_owned());
        let mut vault = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        vault
            .set("zeta", &Zeroizing::new("first".to_owned()))
            .unwrap();
        vault.set("alpha", &Zeroizing::new("a".to_owned())).unwrap();
        vault.set("beta", &Zeroizing::new("b".to_owned())).unwrap();
        assert_eq!(
            vault.keys(),
            vec!["alpha".to_owned(), "beta".to_owned(), "zeta".to_owned()]
        );

        vault
            .set("zeta", &Zeroizing::new("second".to_owned()))
            .unwrap();
        assert_eq!(
            vault.get("zeta").unwrap().as_deref(),
            Some(&"second".to_owned())
        );
        assert_eq!(vault.keys().len(), 3);
        assert!(vault.remove("beta"));
        assert!(!vault.remove("beta"));
        assert_eq!(vault.keys(), vec!["alpha".to_owned(), "zeta".to_owned()]);
        assert!(vault.get("beta").unwrap().is_none());

        let json = vault.to_json().unwrap();
        let reopened = EncryptedVault::from_json(&json, &pass).unwrap();
        assert_eq!(reopened.keys(), vec!["alpha".to_owned(), "zeta".to_owned()]);
        assert_eq!(
            reopened.get("zeta").unwrap().as_deref(),
            Some(&"second".to_owned())
        );
    }

    #[test]
    fn vault_empty_and_unicode_secret_roundtrip() {
        let pass = Zeroizing::new("unicode-pass".to_owned());
        let mut vault = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        vault.set("empty", &Zeroizing::new(String::new())).unwrap();
        vault
            .set("unicode", &Zeroizing::new("pässwörd-🔐-秘密".to_owned()))
            .unwrap();
        let json = vault.to_json().unwrap();
        let reopened = EncryptedVault::from_json(&json, &pass).unwrap();
        assert_eq!(
            reopened.get("empty").unwrap().as_deref(),
            Some(&String::new())
        );
        assert_eq!(
            reopened.get("unicode").unwrap().as_deref(),
            Some(&"pässwörd-🔐-秘密".to_owned())
        );
    }

    #[test]
    fn vault_create_rejects_out_of_range_kdf_params() {
        let pass = Zeroizing::new("create-kdf-bounds".to_owned());
        let cases = [
            KdfParams {
                memory_kib: 0,
                iterations: 1,
                parallelism: 1,
            },
            KdfParams {
                memory_kib: 262_145,
                iterations: 1,
                parallelism: 1,
            },
            KdfParams {
                memory_kib: 1_024,
                iterations: 0,
                parallelism: 1,
            },
            KdfParams {
                memory_kib: 1_024,
                iterations: 17,
                parallelism: 1,
            },
            KdfParams {
                memory_kib: 1_024,
                iterations: 1,
                parallelism: 0,
            },
            KdfParams {
                memory_kib: 1_024,
                iterations: 1,
                parallelism: 9,
            },
        ];
        for params in cases {
            let err = EncryptedVault::create(&pass, params).unwrap_err();
            assert!(matches!(
                err,
                CryptoError::InvalidFormat(ref msg) if msg == "kdf parameters out of range"
            ));
        }
    }

    #[test]
    fn vault_get_invalid_utf8_returns_utf8_error_without_leaking_bytes() {
        let pass = Zeroizing::new("utf8-err-pass".to_owned());
        let mut vault = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        let bad_bytes = b"super-secret-prefix-\xff\xfe-suffix";
        let (nonce, ciphertext) = encrypt_raw(&vault.dek, bad_bytes, b"bad_utf8").unwrap();
        vault.entries.insert(
            "bad_utf8".to_owned(),
            EncryptedEntry {
                nonce_b64: B64.encode(nonce),
                ciphertext_b64: B64.encode(ciphertext),
            },
        );

        let err = vault.get("bad_utf8").unwrap_err();
        assert!(matches!(err, CryptoError::Utf8(_)));
        let rendered = format!("{err:?} {err}");
        assert!(!rendered.contains("super-secret-prefix"));
        assert!(!rendered.contains("suffix"));
    }

    #[test]
    fn file_vault_backend_debug_redacts_passphrase() {
        let dir = tempfile::tempdir().unwrap();
        let backend = FileVaultBackend::new(
            dir.path().join("redacted.vault.enc"),
            Zeroizing::new("top-secret-master-passphrase".to_owned()),
            KdfParams::FAST_TEST,
        );
        let debug_str = format!("{backend:?}");
        assert!(!debug_str.contains("top-secret-master-passphrase"));
    }

    #[test]
    fn file_vault_backend_concurrent_writes_preserve_all_secrets_and_cache_dek() {
        use std::sync::Arc;
        use std::thread;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("concurrent.vault.enc");
        let backend = Arc::new(FileVaultBackend::new(
            path,
            Zeroizing::new("concurrent-pass".to_owned()),
            KdfParams::FAST_TEST,
        ));

        let mut handles = Vec::new();
        for idx in 0..8 {
            let b = Arc::clone(&backend);
            handles.push(thread::spawn(move || {
                let key = format!("key_{idx}");
                let val = Zeroizing::new(format!("val_{idx}"));
                b.set_secret("ws", &key, &val).unwrap();
            }));
        }
        for h in handles {
            h.join().unwrap();
        }

        for idx in 0..8 {
            let key = format!("key_{idx}");
            let expected = format!("val_{idx}");
            assert_eq!(
                backend.get_secret("ws", &key).unwrap().as_deref(),
                Some(&expected)
            );
        }

        // Only a single Argon2id derivation should have occurred across all 16 ops!
        assert_eq!(backend.kdf_unlocks.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn file_vault_backend_reloads_external_updates_without_stale_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.vault.enc");
        let pass = Zeroizing::new("shared-pass".to_owned());

        let backend_a = FileVaultBackend::new(path.clone(), pass.clone(), KdfParams::FAST_TEST);
        let backend_b = FileVaultBackend::new(path, pass, KdfParams::FAST_TEST);

        backend_a
            .set_secret("ws", "k1", &Zeroizing::new("v1".to_owned()))
            .unwrap();
        assert_eq!(
            backend_b.get_secret("ws", "k1").unwrap().as_deref(),
            Some(&"v1".to_owned())
        );

        // External write via backend_b; backend_a must pick up the new key.
        backend_b
            .set_secret("ws", "k2", &Zeroizing::new("v2-longer-value".to_owned()))
            .unwrap();
        assert_eq!(
            backend_a.get_secret("ws", "k2").unwrap().as_deref(),
            Some(&"v2-longer-value".to_owned())
        );
    }

    #[test]
    fn sha256_and_hmac_sha256_rfc4231_vectors() {
        // NIST SHA-256("abc")
        let digest = sha256(b"abc");
        let mut hex = String::new();
        for b in digest {
            let _ = write!(hex, "{b:02x}");
        }
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        // RFC 4231 Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
        assert_eq!(
            hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn base64_decode_roundtrips_and_tolerates_whitespace() {
        let encoded = base64_encode(b"radome team bundle payload");
        assert_eq!(
            base64_decode(&encoded).unwrap(),
            b"radome team bundle payload"
        );

        let messy = format!("  {}\n\t{}\r\n", &encoded[..8], &encoded[8..]);
        assert_eq!(
            base64_decode(&messy).unwrap(),
            b"radome team bundle payload"
        );
        assert_eq!(
            base64_decode(&format!("{}\n", base64_encode(&[0u8; 48]))).unwrap(),
            vec![0u8; 48]
        );
        assert_eq!(base64_decode("").unwrap(), Vec::<u8>::new());
        assert_eq!(base64_decode(" \n\t ").unwrap(), Vec::<u8>::new());

        for bad in ["!!!not-base64!!!", "abc", "aGVsbG8*", "é"] {
            let err = base64_decode(bad).unwrap_err();
            assert!(
                matches!(err, CryptoError::Base64(_)),
                "expected Base64 error for {bad:?}, got {err:?}"
            );
        }
    }

    #[test]
    fn validate_vault_file_json_accepts_valid_vault_without_passphrase() {
        let pass = Zeroizing::new("validate-pass".to_owned());
        let mut vault = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        vault
            .set("API_KEY", &Zeroizing::new("secret-value".to_owned()))
            .unwrap();
        let json = vault.to_json().unwrap();

        validate_vault_file_json(&json).unwrap();
        validate_vault_file_json(&format!("{json}\n\n")).unwrap();

        let empty = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        validate_vault_file_json(&empty.to_json().unwrap()).unwrap();
    }

    #[test]
    fn validate_vault_file_json_rejects_corrupt_shape_version_and_kdf() {
        let pass = Zeroizing::new("validate-bad-pass".to_owned());
        let mut vault = EncryptedVault::create(&pass, KdfParams::FAST_TEST).unwrap();
        vault.set("k", &Zeroizing::new("v".to_owned())).unwrap();
        let base: serde_json::Value = serde_json::from_str(&vault.to_json().unwrap()).unwrap();

        assert!(matches!(
            validate_vault_file_json("not-json").unwrap_err(),
            CryptoError::Serde(_)
        ));
        assert!(matches!(
            validate_vault_file_json("{}").unwrap_err(),
            CryptoError::Serde(_)
        ));

        let mut version_two = base.clone();
        version_two["version"] = serde_json::json!(2);
        assert!(matches!(
            validate_vault_file_json(&version_two.to_string()).unwrap_err(),
            CryptoError::InvalidFormat(msg) if msg.contains("unsupported vault version")
        ));

        for (memory_kib, iterations, parallelism) in [
            (7u32, 1u32, 1u32),
            (1_024, 0, 1),
            (1_024, 1, 9),
            (262_145, 1, 1),
        ] {
            let mut bad_kdf = base.clone();
            bad_kdf["kdf"] = serde_json::json!({
                "memory_kib": memory_kib,
                "iterations": iterations,
                "parallelism": parallelism,
            });
            assert!(matches!(
                validate_vault_file_json(&bad_kdf.to_string()).unwrap_err(),
                CryptoError::InvalidFormat(msg) if msg == "kdf parameters out of range"
            ));
        }

        let mut short_salt = base.clone();
        short_salt["salt_b64"] = serde_json::json!(B64.encode([0u8; 15]));
        assert!(matches!(
            validate_vault_file_json(&short_salt.to_string()).unwrap_err(),
            CryptoError::InvalidFormat(_)
        ));

        let mut short_nonce = base.clone();
        short_nonce["wrapped_dek_nonce_b64"] = serde_json::json!(B64.encode([0u8; 23]));
        assert!(matches!(
            validate_vault_file_json(&short_nonce.to_string()).unwrap_err(),
            CryptoError::InvalidFormat(_)
        ));

        let mut bad_wrapped = base.clone();
        bad_wrapped["wrapped_dek_b64"] = serde_json::json!(B64.encode([0u8; 47]));
        assert!(matches!(
            validate_vault_file_json(&bad_wrapped.to_string()).unwrap_err(),
            CryptoError::InvalidFormat(_)
        ));

        let mut bad_b64 = base.clone();
        bad_b64["wrapped_dek_b64"] = serde_json::json!("!!!not-base64!!!");
        assert!(matches!(
            validate_vault_file_json(&bad_b64.to_string()).unwrap_err(),
            CryptoError::Base64(_)
        ));

        let mut bad_entry_nonce = base.clone();
        bad_entry_nonce["entries"]["k"]["nonce_b64"] = serde_json::json!(B64.encode([0u8; 4]));
        assert!(matches!(
            validate_vault_file_json(&bad_entry_nonce.to_string()).unwrap_err(),
            CryptoError::InvalidFormat(_)
        ));

        let mut short_ciphertext = base.clone();
        short_ciphertext["entries"]["k"]["ciphertext_b64"] =
            serde_json::json!(B64.encode([0u8; 4]));
        assert!(matches!(
            validate_vault_file_json(&short_ciphertext.to_string()).unwrap_err(),
            CryptoError::InvalidFormat(_)
        ));

        let mut bad_entry_b64 = base;
        bad_entry_b64["entries"]["k"]["ciphertext_b64"] = serde_json::json!("%%%");
        assert!(matches!(
            validate_vault_file_json(&bad_entry_b64.to_string()).unwrap_err(),
            CryptoError::Base64(_)
        ));
    }

    #[test]
    fn open_rejects_vault_file_exceeding_max_size() {
        let dir = std::env::temp_dir().join(format!(
            "radome-crypto-oversize-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("secrets.vault.enc");
        let oversized = vec![b'x'; usize::try_from(MAX_VAULT_FILE_BYTES).unwrap() + 1];
        fs::write(&path, &oversized).unwrap();

        let pass = Zeroizing::new("oversize-pass".to_owned());
        let err = EncryptedVault::open(&path, &pass).unwrap_err();
        match err {
            CryptoError::InvalidFormat(msg) => {
                assert!(
                    msg.contains("exceeds maximum size"),
                    "unexpected msg: {msg}"
                );
            }
            other => panic!("expected InvalidFormat, got {other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn vault_kdf_params_from_json_reads_production_params_and_rejects_invalid() {
        let pass = Zeroizing::new("kdf-prod-pass".to_owned());
        let vault = EncryptedVault::create(&pass, KdfParams::PRODUCTION).unwrap();
        let json = vault.to_json().unwrap();

        let kdf = vault_kdf_params_from_json(&json).unwrap();
        assert_eq!(kdf, KdfParams::PRODUCTION);

        assert!(matches!(
            vault_kdf_params_from_json("not-json").unwrap_err(),
            CryptoError::Serde(_)
        ));
        assert!(matches!(
            vault_kdf_params_from_json("{}").unwrap_err(),
            CryptoError::Serde(_)
        ));
    }
}
