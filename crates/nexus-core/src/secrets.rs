//! Encrypted secret storage. Values are sealed with XChaCha20-Poly1305 under a
//! master key that lives outside the database.

use std::{fmt, io::Write, path::Path};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chacha20poly1305::{
    aead::{Aead, Payload},
    KeyInit, XChaCha20Poly1305, XNonce,
};
use rand::{rngs::OsRng, RngCore};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;

use crate::{config::create_private_dir, db::Db, new_id, now, Error, Result};

/// A value that must not appear in logs or debug output.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Sensitive(String);

impl Sensitive {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Sensitive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    OsRng.fill_bytes(&mut bytes);
    bytes
}

pub fn random_token() -> String {
    hex::encode(random_bytes::<32>())
}

/// Write a file that only the current user can read. Fails if it exists.
pub fn write_private_file(path: &Path, contents: &[u8]) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(contents)?;
    file.sync_all()?;
    Ok(())
}

#[derive(Clone)]
pub struct SecretStore {
    db: Db,
    key: [u8; 32],
}

impl SecretStore {
    /// Use `NEXUS_MASTER_KEY` (base64, 32 bytes) if set, else a key file that is
    /// created on first use.
    pub fn open(db: Db, data_dir: &Path) -> Result<Self> {
        let encoded = match std::env::var("NEXUS_MASTER_KEY") {
            Ok(value) => value,
            Err(_) => {
                let dir = data_dir.join("keys");
                create_private_dir(&dir)?;
                let path = dir.join("master.key");
                if !path.exists() {
                    write_private_file(&path, BASE64.encode(random_bytes::<32>()).as_bytes())?;
                }
                std::fs::read_to_string(path)?
            }
        };
        let key = BASE64
            .decode(encoded.trim())
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| Error::invalid("the master key must be 32 bytes in base64"))?;
        Ok(Self::with_key(db, key))
    }

    pub fn with_key(db: Db, key: [u8; 32]) -> Self {
        Self { db, key }
    }

    /// Key for encrypting files such as profile backups.
    pub fn file_key(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        Sha256::new().chain_update(b"nexus-file-key-v1").chain_update(self.key).finalize().into()
    }

    /// Id under which the two-step secret of an account is stored.
    pub fn mfa_id(user_id: &str) -> String {
        format!("mfa-{user_id}")
    }

    pub fn put(&self, value: &Sensitive) -> Result<String> {
        let id = new_id();
        self.put_as(&id, value)?;
        Ok(id)
    }

    /// Store a secret under a well-known id, replacing any previous value.
    pub fn put_as(&self, id: &str, value: &Sensitive) -> Result<()> {
        let nonce = random_bytes::<24>();
        let ciphertext = XChaCha20Poly1305::new(&self.key.into())
            .encrypt(XNonce::from_slice(&nonce), Payload { msg: value.expose().as_bytes(), aad: id.as_bytes() })
            .map_err(|_| Error::internal("could not encrypt a secret"))?;
        self.db.lock().execute(
            "INSERT INTO secrets (id, nonce, ciphertext, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (id) DO UPDATE SET nonce = ?2, ciphertext = ?3",
            params![id, nonce, ciphertext, now()],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<Sensitive>> {
        let row: Option<(Vec<u8>, Vec<u8>)> = self
            .db
            .lock()
            .query_row("SELECT nonce, ciphertext FROM secrets WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((nonce, ciphertext)) = row else { return Ok(None) };
        let unreadable = || Error::internal("a stored secret cannot be decrypted; the master key has changed");
        if nonce.len() != 24 {
            return Err(unreadable());
        }
        let plain = XChaCha20Poly1305::new(&self.key.into())
            .decrypt(XNonce::from_slice(&nonce), Payload { msg: &ciphertext, aad: id.as_bytes() })
            .map_err(|_| unreadable())?;
        String::from_utf8(plain).map(|s| Some(Sensitive(s))).map_err(|_| unreadable())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.db.lock().execute("DELETE FROM secrets WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_without_storing_plaintext() {
        let db = Db::in_memory().unwrap();
        let store = SecretStore::with_key(db.clone(), [7; 32]);
        let id = store.put(&Sensitive::new("hunter2-hunter2")).unwrap();
        assert_eq!(store.get(&id).unwrap().unwrap().expose(), "hunter2-hunter2");
        let raw: Vec<u8> = db.lock().query_row("SELECT ciphertext FROM secrets", [], |r| r.get(0)).unwrap();
        assert!(!raw.windows(7).any(|w| w == b"hunter2"));
        assert!(SecretStore::with_key(db, [8; 32]).get(&id).is_err());
    }

    #[test]
    fn ciphertext_is_bound_to_its_id() {
        let db = Db::in_memory().unwrap();
        let store = SecretStore::with_key(db.clone(), [7; 32]);
        let a = store.put(&Sensitive::new("a")).unwrap();
        db.lock().execute("UPDATE secrets SET id = 'other' WHERE id = ?1", [&a]).unwrap();
        assert!(store.get("other").is_err());
    }

    #[test]
    fn debug_output_is_redacted() {
        assert_eq!(format!("{:?}", Sensitive::new("x")), "[redacted]");
    }
}
