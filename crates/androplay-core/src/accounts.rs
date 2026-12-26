//! DPAPI-encrypted Google account credential storage for AndroPlay.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB,
};

use crate::config::AppConfig;

/// DPAPI flag that prevents displaying a user interface during encryption/decryption.
const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

/// A stored Google account profile with DPAPI-encrypted credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleAccount {
    /// Unique stable identifier for the account.
    pub id: Uuid,
    /// Human-readable label for the account (e.g., `"Main Gaming"`).
    pub label: String,
    /// Google account email address.
    pub email: String,
    /// Windows DPAPI-encrypted secret encoded as lowercase hexadecimal.
    /// Plaintext passwords are never stored on disk.
    #[serde(default)]
    pub encrypted_secret_hex: Option<String>,
    /// Optional golden AVD template name associated with this account.
    #[serde(default)]
    pub golden_avd_name: Option<String>,
    /// Free-form user notes.
    #[serde(default)]
    pub notes: String,
    /// UTC timestamp when the account entry was created.
    pub created_at: DateTime<Utc>,
    /// UTC timestamp when the account was last used.
    #[serde(default)]
    pub last_used_at: Option<DateTime<Utc>>,
}

/// Persistent collection of Google accounts stored as TOML.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountStore {
    /// Configured Google accounts.
    #[serde(default)]
    pub accounts: Vec<GoogleAccount>,
}

impl AccountStore {
    /// Returns the default path for `accounts.toml` (`%LOCALAPPDATA%\AndroPlay\accounts.toml`).
    pub fn default_accounts_path() -> PathBuf {
        AppConfig::default_data_dir().join("accounts.toml")
    }

    /// Loads `AccountStore` from `path`, or returns an empty `AccountStore` if the
    /// file does not exist yet.
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read accounts store from {}", path.display()))?;
        let parsed: Self = toml::from_str(&raw)
            .with_context(|| format!("failed to parse TOML accounts store at {}", path.display()))?;
        Ok(parsed)
    }

    /// Serializes `AccountStore` to TOML and writes it to `path`, creating parent
    /// directories as needed.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create accounts directory {}", parent.display())
            })?;
        }
        let encoded = toml::to_string_pretty(self).context("failed to serialize AccountStore")?;
        fs::write(path, encoded)
            .with_context(|| format!("failed to write accounts store to {}", path.display()))?;
        Ok(())
    }

    /// Encrypts any provided plaintext secret via Windows DPAPI, appends a new
    /// [`GoogleAccount`] to the store, and returns a reference to it.
    pub fn add_account(
        &mut self,
        label: String,
        email: String,
        plaintext_secret: Option<&str>,
        golden_avd_name: Option<String>,
    ) -> Result<&GoogleAccount> {
        let encrypted_secret_hex = match plaintext_secret {
            Some(secret) if !secret.is_empty() => Some(protect_secret(secret)?),
            _ => None,
        };

        let account = GoogleAccount {
            id: Uuid::new_v4(),
            label,
            email,
            encrypted_secret_hex,
            golden_avd_name,
            notes: String::new(),
            created_at: Utc::now(),
            last_used_at: None,
        };

        self.accounts.push(account);
        self.accounts
            .last()
            .context("pushed account should be present")
    }

    /// Decrypts the DPAPI-protected secret for `account`, if one is stored.
    pub fn decrypt_secret(account: &GoogleAccount) -> Result<Option<String>> {
        match account.encrypted_secret_hex.as_deref() {
            Some(hex_blob) if !hex_blob.is_empty() => Ok(Some(unprotect_secret(hex_blob)?)),
            _ => Ok(None),
        }
    }

    /// Looks up a stored account by its unique UUID.
    pub fn find_by_id(&self, id: Uuid) -> Option<&GoogleAccount> {
        self.accounts.iter().find(|account| account.id == id)
    }
}

/// Encrypts a UTF-8 secret using Windows DPAPI (`CryptProtectData`) for the
/// current user and returns the ciphertext as a lowercase hexadecimal string.
pub fn protect_secret(secret: &str) -> Result<String> {
    let bytes = secret.as_bytes();
    let mut input_bytes = bytes.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input_bytes.len()).context("secret exceeds u32 length")?,
        pbData: if input_bytes.is_empty() {
            ptr::null_mut()
        } else {
            input_bytes.as_mut_ptr()
        },
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };

    // SAFETY: `in_blob` points to valid memory for `input_bytes.len()` bytes and
    // `out_blob` is a valid mutable `CRYPT_INTEGER_BLOB` initialized to zero.
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 {
        bail!(
            "CryptProtectData failed: {}",
            std::io::Error::last_os_error()
        );
    }

    // SAFETY: `CryptProtectData` succeeded, so `out_blob.pbData` is a `LocalAlloc`
    // buffer of `out_blob.cbData` bytes that must be freed with `LocalFree`.
    let encrypted = unsafe {
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let copy = slice.to_vec();
        LocalFree(out_blob.pbData.cast());
        copy
    };

    Ok(encode_hex_lower(&encrypted))
}

/// Decrypts a lowercase hexadecimal DPAPI ciphertext produced by [`protect_secret`]
/// using `CryptUnprotectData` and returns the original UTF-8 secret.
pub fn unprotect_secret(hex_blob: &str) -> Result<String> {
    let mut encrypted = decode_hex(hex_blob)?;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(encrypted.len()).context("ciphertext exceeds u32 length")?,
        pbData: if encrypted.is_empty() {
            ptr::null_mut()
        } else {
            encrypted.as_mut_ptr()
        },
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };

    // SAFETY: `in_blob` points to valid memory for `encrypted.len()` bytes and
    // `out_blob` is a valid mutable `CRYPT_INTEGER_BLOB` initialized to zero.
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 {
        bail!(
            "CryptUnprotectData failed: {}",
            std::io::Error::last_os_error()
        );
    }

    // SAFETY: `CryptUnprotectData` succeeded, so `out_blob.pbData` is a `LocalAlloc`
    // buffer of `out_blob.cbData` bytes that must be freed with `LocalFree`.
    let decrypted = unsafe {
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let copy = slice.to_vec();
        LocalFree(out_blob.pbData.cast());
        copy
    };

    String::from_utf8(decrypted).context("decrypted DPAPI payload is not valid UTF-8")
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn decode_hex(hex: &str) -> Result<Vec<u8>> {
    if hex.len() % 2 != 0 {
        bail!("invalid hex length: {}", hex.len());
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let raw = hex.as_bytes();
    for pair in raw.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> Result<u8> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => bail!("invalid hex character: {:?}", byte as char),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_encrypts_and_decrypts_secret() {
        let plaintext = "hunter2-super-secret-app-password!";
        let hex_cipher = protect_secret(plaintext).expect("DPAPI encrypt should succeed");

        assert_ne!(hex_cipher, plaintext);
        assert!(!hex_cipher.contains(plaintext));
        assert!(hex_cipher.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));

        let decrypted = unprotect_secret(&hex_cipher).expect("DPAPI decrypt should succeed");
        assert_eq!(decrypted, plaintext);
    }

    #[test]
    fn account_store_toml_roundtrip_never_contains_plaintext_secret() {
        let temp_dir =
            std::env::temp_dir().join(format!("androplay_accounts_test_{}", Uuid::new_v4()));
        let accounts_path = temp_dir.join("accounts.toml");

        let loaded_missing = AccountStore::load_or_default(&accounts_path).unwrap();
        assert!(loaded_missing.accounts.is_empty());

        let secret = "VerySecretPassword_98765";
        let mut store = AccountStore::default();
        let added_id = {
            let acc = store
                .add_account(
                    "Main".to_string(),
                    "player@example.com".to_string(),
                    Some(secret),
                    Some("golden_pixel8".to_string()),
                )
                .expect("add_account should succeed");
            acc.id
        };

        store.save(&accounts_path).expect("save should succeed");
        let on_disk = fs::read_to_string(&accounts_path).expect("read accounts.toml");
        assert!(
            !on_disk.contains(secret),
            "accounts.toml must never contain plaintext secret"
        );

        let reloaded = AccountStore::load_or_default(&accounts_path).expect("reload should succeed");
        assert_eq!(reloaded, store);

        let found = reloaded
            .find_by_id(added_id)
            .expect("account should be found by id");
        assert_eq!(found.email, "player@example.com");
        assert_eq!(found.golden_avd_name.as_deref(), Some("golden_pixel8"));

        let decrypted = AccountStore::decrypt_secret(found).expect("decrypt should succeed");
        assert_eq!(decrypted.as_deref(), Some(secret));

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
