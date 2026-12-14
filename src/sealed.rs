//! The accounts file kept in your own cloud (`crate::app::devices_ui`):
//! sealed with a key worked out from a passphrase only you know, so the
//! cloud holds nothing it can read.
//!
//! ChaCha20-Poly1305, its key from the passphrase by PBKDF2-HMAC-SHA256
//! (600,000 rounds, a random salt kept in the file). A new random nonce
//! each time it's sealed. The file is JSON:
//! `{"ichioshi": "accounts", "v": 1, "kdf": "pbkdf2-sha256", "rounds": …,
//! "salt": …, "nonce": …, "data": …}` (base64).

use std::num::NonZeroU32;

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

/// PBKDF2's rounds for new files (OWASP's advice for SHA-256).
const ROUNDS: u32 = 600_000;
/// What the sealed data is bound to (a file of something else, sealed
/// with the same key, doesn't open as this).
const AAD: &[u8] = b"ichioshi accounts 1";

/// A key from a passphrase, and the salt it was worked out with (the
/// file's: a file with another salt needs the passphrase again).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub salt: String,
    pub rounds: u32,
    key: String,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Key")
            .field("salt", &self.salt)
            .field("rounds", &self.rounds)
            .finish_non_exhaustive()
    }
}

impl Key {
    /// A key for a new file: a new salt. (Slow on purpose: a second or so.)
    pub fn new(passphrase: &str) -> Result<Self> {
        Self::new_with(passphrase, ROUNDS)
    }

    fn new_with(passphrase: &str, rounds: u32) -> Result<Self> {
        let mut salt = [0u8; 16];
        SystemRandom::new()
            .fill(&mut salt)
            .map_err(|_| anyhow!("no secure randomness available"))?;
        Ok(Self::derive(passphrase, &STANDARD.encode(salt), rounds))
    }

    /// The key for an existing file (its salt and rounds). (Slow.)
    pub fn for_file(passphrase: &str, file: &[u8]) -> Result<Self> {
        let f = File::read(file)?;
        if f.rounds == 0 || f.rounds > 10_000_000 {
            bail!("the accounts file asks for an odd number of rounds");
        }
        Ok(Self::derive(passphrase, &f.salt, f.rounds))
    }

    fn derive(passphrase: &str, salt: &str, rounds: u32) -> Self {
        let mut key = [0u8; 32];
        ring::pbkdf2::derive(
            ring::pbkdf2::PBKDF2_HMAC_SHA256,
            NonZeroU32::new(rounds).unwrap_or(NonZeroU32::MIN),
            salt.as_bytes(),
            passphrase.as_bytes(),
            &mut key,
        );
        Self {
            salt: salt.to_owned(),
            rounds,
            key: STANDARD.encode(key),
        }
    }

    fn aead(&self) -> Result<LessSafeKey> {
        let bytes = STANDARD.decode(&self.key).context("a damaged key")?;
        let key = UnboundKey::new(&CHACHA20_POLY1305, &bytes).map_err(|_| anyhow!("a bad key"))?;
        Ok(LessSafeKey::new(key))
    }

    /// Whether `file` was sealed with this key's salt (if not, it needs
    /// the passphrase again).
    pub fn fits(&self, file: &[u8]) -> bool {
        File::read(file).is_ok_and(|f| f.salt == self.salt && f.rounds == self.rounds)
    }

    /// `plain`, sealed into the file's JSON.
    pub fn seal(&self, plain: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0u8; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| anyhow!("no secure randomness available"))?;
        let mut data = plain.to_vec();
        self.aead()?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(AAD),
                &mut data,
            )
            .map_err(|_| anyhow!("couldn't seal the accounts"))?;
        let file = File {
            ichioshi: "accounts".into(),
            v: 1,
            kdf: "pbkdf2-sha256".into(),
            rounds: self.rounds,
            salt: self.salt.clone(),
            nonce: STANDARD.encode(nonce),
            data: STANDARD.encode(data),
        };
        Ok(serde_json::to_vec_pretty(&file)?)
    }

    /// What a sealed file holds; a wrong passphrase (or a changed file)
    /// says so.
    pub fn open(&self, file: &[u8]) -> Result<Vec<u8>> {
        let f = File::read(file)?;
        if f.salt != self.salt || f.rounds != self.rounds {
            bail!(WrongPassphrase);
        }
        let nonce: [u8; 12] = STANDARD
            .decode(&f.nonce)
            .ok()
            .and_then(|n| n.try_into().ok())
            .context("a damaged accounts file")?;
        let mut data = STANDARD
            .decode(&f.data)
            .context("a damaged accounts file")?;
        let plain = self
            .aead()?
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(AAD),
                &mut data,
            )
            .map_err(|_| anyhow!(WrongPassphrase))?;
        Ok(plain.to_vec())
    }
}

/// The passphrase doesn't open the file.
#[derive(Debug)]
pub struct WrongPassphrase;

impl std::fmt::Display for WrongPassphrase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("That passphrase doesn't open the synced accounts")
    }
}

impl std::error::Error for WrongPassphrase {}

#[derive(Serialize, Deserialize)]
struct File {
    ichioshi: String,
    v: u32,
    kdf: String,
    rounds: u32,
    salt: String,
    nonce: String,
    data: String,
}

impl File {
    fn read(bytes: &[u8]) -> Result<Self> {
        let f: File =
            serde_json::from_slice(bytes).context("that isn't Ichioshi's accounts file")?;
        if f.ichioshi != "accounts" || f.kdf != "pbkdf2-sha256" {
            bail!("that isn't Ichioshi's accounts file");
        }
        if f.v != 1 {
            bail!("the accounts file is from a newer Ichioshi: update this one");
        }
        Ok(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Few rounds: the tests are quick.
    fn quick(passphrase: &str) -> Key {
        Key::derive(passphrase, "c2FsdHNhbHRzYWx0c2FsdA==", 1000)
    }

    #[test]
    fn what_is_sealed_opens_with_the_passphrase() {
        let key = quick("lamp street");
        let sealed = key.seal(b"{\"accounts\": 1}").unwrap();
        let text = String::from_utf8(sealed.clone()).unwrap();
        assert!(!text.contains("\"accounts\": 1"), "{text}");
        assert!(key.fits(&sealed));
        assert_eq!(key.open(&sealed).unwrap(), b"{\"accounts\": 1}");
        let again = Key::for_file("lamp street", &sealed).unwrap();
        assert_eq!(again.open(&sealed).unwrap(), b"{\"accounts\": 1}");
    }

    #[test]
    fn a_wrong_passphrase_is_said() {
        let sealed = quick("lamp street").seal(b"x").unwrap();
        let e = quick("night tide").open(&sealed).unwrap_err();
        assert!(e.downcast_ref::<WrongPassphrase>().is_some(), "{e}");
        let e = Key::for_file("night tide", &sealed)
            .unwrap()
            .open(&sealed)
            .unwrap_err();
        assert!(e.downcast_ref::<WrongPassphrase>().is_some(), "{e}");
    }

    #[test]
    fn a_changed_file_doesnt_open() {
        let key = quick("lamp street");
        let mut f: serde_json::Value = serde_json::from_slice(&key.seal(b"abc").unwrap()).unwrap();
        let mut data = STANDARD.decode(f["data"].as_str().unwrap()).unwrap();
        data[0] ^= 1;
        f["data"] = STANDARD.encode(data).into();
        assert!(key.open(&serde_json::to_vec(&f).unwrap()).is_err());
    }

    #[test]
    fn a_new_key_has_its_own_salt() {
        let (a, b) = (
            Key::new_with("p", 1000).unwrap(),
            Key::new_with("p", 1000).unwrap(),
        );
        assert_ne!(a.salt, b.salt);
        assert!(!a.fits(&b.seal(b"x").unwrap()));
        assert!(format!("{a:?}").find(&a.key).is_none());
    }
}
