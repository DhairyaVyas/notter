//! Optional end-to-end encryption of everything stored remotely.
//!
//! passphrase --Argon2id(salt)--> 32-byte key --XChaCha20-Poly1305--> objects.
//! Every object is `nonce (24 random bytes) || ciphertext+tag`. The object's
//! logical name is passed as associated data, so objects can't be swapped
//! around in the bucket without detection.
//!
//! `.notter/crypto.json` (not secret) holds the salt, the Argon2 parameters and
//! a small encrypted check value used to tell a wrong passphrase apart from
//! damaged data.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

const NONCE_LEN: usize = 24;
const CHECK_PLAINTEXT: &[u8] = b"notter-passphrase-check-v1";
const CHECK_AAD: &[u8] = b"notter:check";

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CryptoHeader {
    pub version: u32,
    pub kdf: String,
    /// Argon2 memory cost in KiB.
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
    pub salt: String,
    pub cipher: String,
    /// `CHECK_PLAINTEXT` encrypted with the derived key.
    pub check: String,
}

pub struct Cipher {
    aead: XChaCha20Poly1305,
}

impl std::fmt::Debug for Cipher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cipher(..)")
    }
}

fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| Error::Other(format!("no secure random numbers: {e}")))?;
    Ok(b)
}

/// Largest Argon2 settings accepted from `crypto.json`: 64 MiB, 8 passes, 4
/// lanes. Notter has always written the defaults (19 MiB, 2 passes, 1 lane),
/// so this leaves room without letting a tampered file ask for a gigabyte.
const MAX_M_COST: u32 = 64 * 1024;
const MAX_T_COST: u32 = 8;
const MAX_P_COST: u32 = 4;

fn params_ok(m: u32, t: u32, p: u32) -> bool {
    m <= MAX_M_COST && (1..=MAX_T_COST).contains(&t) && (1..=MAX_P_COST).contains(&p)
}

fn derive_key(passphrase: &str, salt: &[u8], m: u32, t: u32, p: u32) -> Result<[u8; 32]> {
    let params = Params::new(m, t, p, Some(32))
        .map_err(|e| Error::Invalid(format!("bad encryption settings: {e}")))?;
    let mut key = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|e| Error::Invalid(format!("can't derive the encryption key: {e}")))?;
    Ok(key)
}

impl Cipher {
    fn from_key(key: &[u8; 32]) -> Self {
        Cipher {
            aead: XChaCha20Poly1305::new(key.into()),
        }
    }

    /// Sets up encryption for a new (empty) sync storage.
    pub fn create(passphrase: &str) -> Result<(CryptoHeader, Cipher)> {
        let salt: [u8; 16] = random_bytes()?;
        let (m, t, p) = (
            Params::DEFAULT_M_COST,
            Params::DEFAULT_T_COST,
            Params::DEFAULT_P_COST,
        );
        let cipher = Cipher::from_key(&derive_key(passphrase, &salt, m, t, p)?);
        let check = cipher.encrypt(CHECK_PLAINTEXT, CHECK_AAD)?;
        let header = CryptoHeader {
            version: 1,
            kdf: "argon2id".into(),
            m_cost: m,
            t_cost: t,
            p_cost: p,
            salt: b64().encode(salt),
            cipher: "xchacha20poly1305".into(),
            check: b64().encode(check),
        };
        Ok((header, cipher))
    }

    /// Derives the key for an existing storage; fails with [`Error::Auth`] on a wrong passphrase.
    pub fn open(passphrase: &str, header: &CryptoHeader) -> Result<Cipher> {
        if header.version != 1 || header.kdf != "argon2id" || header.cipher != "xchacha20poly1305" {
            return Err(Error::Invalid(
                "the sync storage uses an encryption format this version of Notter doesn't know; update the app".into(),
            ));
        }
        // Refuse parameters far from what Notter writes (a tampered header could
        // otherwise make every sync burn a lot of memory and CPU).
        if !params_ok(header.m_cost, header.t_cost, header.p_cost) {
            return Err(Error::Invalid(
                "the sync storage has invalid encryption settings".into(),
            ));
        }
        let salt = b64().decode(&header.salt).map_err(|_| {
            Error::Invalid("the sync storage has invalid encryption settings".into())
        })?;
        let check = b64().decode(&header.check).map_err(|_| {
            Error::Invalid("the sync storage has invalid encryption settings".into())
        })?;
        let cipher = Cipher::from_key(&derive_key(
            passphrase,
            &salt,
            header.m_cost,
            header.t_cost,
            header.p_cost,
        )?);
        match cipher.decrypt(&check, CHECK_AAD) {
            Ok(plain) if plain == CHECK_PLAINTEXT => Ok(cipher),
            _ => Err(Error::Auth(
                "Wrong encryption passphrase: it doesn't match the one used for this sync storage."
                    .into(),
            )),
        }
    }

    pub fn encrypt(&self, plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
        let nonce_bytes: [u8; NONCE_LEN] = random_bytes()?;
        let nonce = XNonce::from(nonce_bytes);
        let ct = self
            .aead
            .encrypt(
                &nonce,
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| Error::Other("encryption failed".into()))?;
        let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
        out.extend_from_slice(&nonce_bytes);
        out.extend_from_slice(&ct);
        Ok(out)
    }

    pub fn decrypt(&self, data: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
        if data.len() < NONCE_LEN + 16 {
            return Err(Error::Remote(
                "an encrypted object in the sync storage is damaged".into(),
            ));
        }
        let (nonce, ct) = data.split_at(NONCE_LEN);
        let nonce = XNonce::try_from(nonce)
            .map_err(|_| Error::Remote("damaged encrypted object".into()))?;
        self.aead
            .decrypt(&nonce, Payload { msg: ct, aad })
            .map_err(|_| Error::Remote("an encrypted object in the sync storage can't be decrypted (damaged, or written with a different passphrase)".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_wrong_passphrase() {
        let (header, c) = Cipher::create("correct horse").unwrap();
        let ct = c.encrypt(b"hello", b"note:1").unwrap();
        assert_eq!(c.decrypt(&ct, b"note:1").unwrap(), b"hello");
        assert!(
            c.decrypt(&ct, b"note:2").is_err(),
            "aad binds the object name"
        );
        let again = Cipher::open("correct horse", &header).unwrap();
        assert_eq!(again.decrypt(&ct, b"note:1").unwrap(), b"hello");
        assert!(matches!(
            Cipher::open("wrong", &header),
            Err(Error::Auth(_))
        ));
    }

    #[test]
    fn settings_far_from_the_defaults_are_refused_before_any_work() {
        let (header, _) = Cipher::create("correct horse").unwrap();
        assert_eq!(
            (header.m_cost, header.t_cost, header.p_cost),
            (19 * 1024, 2, 1),
            "what Notter writes is accepted"
        );
        for (m, t, p) in [
            (1024 * 1024, 2, 1), // 1 GiB of memory
            (64 * 1024 + 1, 2, 1),
            (19 * 1024, 64, 1), // 64 passes
            (19 * 1024, 9, 1),
            (19 * 1024, 2, 16),
            (19 * 1024, 0, 1),
        ] {
            let bad = CryptoHeader {
                m_cost: m,
                t_cost: t,
                p_cost: p,
                ..header.clone()
            };
            let started = std::time::Instant::now();
            assert!(
                matches!(Cipher::open("correct horse", &bad), Err(Error::Invalid(_))),
                "{m} {t} {p}"
            );
            assert!(started.elapsed() < std::time::Duration::from_secs(1));
        }
        // The largest accepted settings (not derived here: slow in test builds).
        assert!(params_ok(64 * 1024, 8, 4));
        assert!(params_ok(19 * 1024, 2, 1));
    }
}
