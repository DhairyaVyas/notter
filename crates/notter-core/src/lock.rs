//! Password-locked notes.
//!
//! A locked note stays a Markdown file. Its front matter and a short readable
//! title stay readable; everything else is encrypted:
//!
//! ```text
//! ---
//! id: 01JDX3Z5V6K8M9N0P1Q2R3S4T5
//! created: 2026-11-28T09:30:12Z
//! updated: 2026-11-28T09:31:00Z
//! pinned: false
//! locked: true
//! ---
//! # Bank details
//!
//! 🔒 This note is locked. Open it in Notter to read it.
//!
//! ~~~notter-locked
//! v2
//! AgEATAAAAgAAAAEAAAAbV1dpcm9uIHdhcyBoZXJlIGFuZCB0aGlzIGlzIGFuIGV4YW1wbGUgcGF5
//! …
//! ~~~
//! ```
//!
//! The base64 lines (76 characters wide) hold one binary payload:
//!
//! ```text
//! header = format (1 byte, = 2) | kdf (1 byte, 1 = Argon2id v1.3)
//!        | m_cost u32 LE (KiB) | t_cost u32 LE | p_cost u32 LE
//!        | salt (16) | key created (i64 LE, ms) | password check (16)
//!        | id length (1) | note id (UTF-8)
//!        | title length (u16 LE) | readable title line (UTF-8)
//! payload = header | nonce (24) | XChaCha20-Poly1305 ciphertext + tag
//! ```
//!
//! * master key = Argon2id(password, salt, m, t, p), 32 bytes;
//! * encryption key and password check are derived from it with BLAKE3
//!   (`derive_key`, separate contexts), so a wrong password ([`Error::Auth`])
//!   can be told apart from a damaged payload ([`Error::Invalid`]);
//! * associated data = a fixed prefix + the whole header, so nothing in the
//!   header (salt, parameters, note id, readable title) can be changed
//!   without detection;
//! * the plaintext is the full original body (first line included), with
//!   attachment links written as seen from the top-level folder, so moving
//!   the note between folders doesn't break its images.
//!
//! The readable title ([`visible_title`]) is the note's title cut to 40
//! characters, or "Locked note" when the note has nothing but its first line,
//! so a one-line note shows nothing of itself. The full first line lives only
//! inside the encryption. The readable line in the body is only a copy of the
//! one in the header: a changed line is never put into the note's text, except
//! the " (copy)" / " (conflict – …)" ending our own copies add.
//!
//! The note id in the header is the note the payload was written for. Our own
//! copies (Duplicate, sync conflict copies) record the original's id in the
//! front matter (`locked-copy-of:`); any other mismatch is reported when the
//! note is opened ([`Opened::foreign`]), so another note's text never shows
//! silently as this one. Every save binds the payload to the note's own id.
//!
//! Format 1 (Notter 0.4–0.5: no title in the header, the whole first line
//! readable) still opens; such a note is written again in format 2 when it is
//! opened and its readable line shows more than a format-2 one would.
//!
//! # Pictures and files
//!
//! A file a locked note links in `_attachments` is stored encrypted as
//! `_attachments/<ulid>.locked` (see [`seal_file`]): every file has its own
//! random key, which is kept only in the link inside the note's encrypted
//! text (`../_attachments/01j….locked#k=<key>`). So a file can only be opened
//! through a note that holds its link, copies of the note keep working, and a
//! password change re-encrypts the keys along with the text.
//!
//! Several notes share a key: new locks reuse the session's key (salt), so
//! opening many locked notes costs one Argon2 run per distinct salt.

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};

use crate::note::{self, FrontMatter};
use crate::{Error, Result};

/// The line shown instead of the note's text in other apps.
pub const NOTICE: &str = "🔒 This note is locked. Open it in Notter to read it.";
/// After this long without any locked-note activity the session locks itself.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// The readable title of a locked note that shows nothing of it.
pub const UNTITLED: &str = "Locked note";
/// Longest readable title of a locked note, in characters ("…" included).
pub const VISIBLE_TITLE_CHARS: usize = 40;
/// New passwords need at least this many characters (older, shorter ones keep working).
pub const MIN_PASSWORD_CHARS: usize = 8;

const FENCE_OPEN: &str = "~~~notter-locked";
const FENCE_CLOSE: &str = "~~~";
const TEXT_V1: &str = "v1";
const TEXT_V2: &str = "v2";
const FORMAT_V1: u8 = 1;
const FORMAT_V2: u8 = 2;
const KDF_ARGON2ID: u8 = 1;
pub const SALT_LEN: usize = 16;
const CHECK_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
/// format + kdf + m + t + p + salt + created + check + id length.
const FIXED_HEADER_LEN: usize = 1 + 1 + 4 + 4 + 4 + SALT_LEN + 8 + CHECK_LEN + 1;
/// Longest readable title kept in a format-2 header (bytes).
const MAX_HEADER_TITLE: usize = 1024;
const LINE_WIDTH: usize = 76;
const AAD_V1: &[u8] = b"notter-locked-note-v1\0";
const AAD_V2: &[u8] = b"notter-locked-note-v2\0";
const ENC_CONTEXT: &str = "notter 2026-11-28 locked note v1 encryption key";
const CHECK_CONTEXT: &str = "notter 2026-11-28 locked note v1 password check";
/// Front matter line our own copies of a locked note get: the id the payload was made for.
const COPY_OF_KEY: &str = "locked-copy-of";
/// Front matter line of a plain conflict copy of a note locked elsewhere: it
/// stays on this device (not synced) until it can be locked.
const HELD_KEY: &str = "lock-pending";
/// Bit in `NoteMeta::flags` (next to `note::HAS_*`) for a held conflict copy.
pub const HELD_FLAG: u8 = 128;

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

// ---------------------------------------------------------------------------
// Errors (user-facing wording)
// ---------------------------------------------------------------------------

fn damaged() -> Error {
    Error::Invalid("This locked note is damaged and can't be opened.".into())
}

fn too_new() -> Error {
    Error::Invalid(
        "This note was locked by a newer version of Notter. Update the app to open it.".into(),
    )
}

pub fn wrong_password() -> Error {
    Error::Auth("Wrong password.".into())
}

pub fn different_password() -> Error {
    Error::Auth(
        "This note was locked with a different password. Enter that password to open it.".into(),
    )
}

pub fn session_locked() -> Error {
    Error::Auth("Locked notes are locked. Enter the password to open them.".into())
}

fn too_short(what: &str) -> Error {
    Error::Invalid(format!(
        "Use at least {MIN_PASSWORD_CHARS} characters for the {what}."
    ))
}

fn file_damaged() -> Error {
    Error::Invalid("This locked file is damaged and can't be opened.".into())
}

// ---------------------------------------------------------------------------
// Secrets in memory
// ---------------------------------------------------------------------------

/// Overwrites `bytes` with zeros in a way the compiler can't optimise away.
fn wipe(bytes: &mut [u8]) {
    for b in bytes.iter_mut() {
        // SAFETY: `b` is a valid, exclusive reference to a byte.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// A password held in memory; wiped when dropped.
pub struct Secret(Vec<u8>);

impl Secret {
    /// Takes over the string's memory (no copy left behind).
    pub fn new(password: String) -> Self {
        Secret(password.into_bytes())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Length in characters (bytes if it isn't valid UTF-8).
    pub fn chars(&self) -> usize {
        std::str::from_utf8(&self.0).map_or(self.0.len(), |s| s.chars().count())
    }
}

impl From<&str> for Secret {
    fn from(s: &str) -> Self {
        Secret(s.as_bytes().to_vec())
    }
}

impl Clone for Secret {
    fn clone(&self) -> Self {
        Secret(self.0.clone())
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| Error::Other(format!("no secure random numbers: {e}")))?;
    Ok(b)
}

/// Constant-time comparison (the check value is derived from the password).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

/// Argon2id cost parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KdfParams {
    /// Memory in KiB.
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl KdfParams {
    /// 19 MiB, 2 passes, 1 lane (OWASP's recommended minimum for Argon2id):
    /// well under a second even on an older phone. (Measured in the app's
    /// release build on a desktop: about 45 ms; 64 MiB × 3 passes takes about
    /// 220 ms there, which on a mid-range phone would come close to 1–2 s.
    /// A key made on one device is used on all of them, so the slowest one
    /// decides. [`KdfParams::MAX`] leaves room to raise this later.)
    pub const DEFAULT: KdfParams = KdfParams {
        m_cost: 19_456,
        t_cost: 2,
        p_cost: 1,
    };

    /// The most a locked file, or the password check, may ask for: a little
    /// above what Notter itself uses, so a planted file can't make an unlock
    /// take minutes or run a phone out of memory.
    pub const MAX: KdfParams = KdfParams {
        m_cost: 64 * 1024,
        t_cost: 4,
        p_cost: 4,
    };

    /// Refuses parameters a damaged or tampered file could use to exhaust
    /// memory or time (anything above [`KdfParams::MAX`]).
    fn validate(&self) -> Result<()> {
        let max = Self::MAX;
        let ok = (1..=max.t_cost).contains(&self.t_cost)
            && (1..=max.p_cost).contains(&self.p_cost)
            && self.m_cost >= 8 * self.p_cost
            && self.m_cost <= max.m_cost;
        if ok { Ok(()) } else { Err(damaged()) }
    }
}

/// Which key a payload needs (not secret). The same salt always comes with
/// the same parameters and creation time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeySpec {
    pub params: KdfParams,
    pub salt: [u8; SALT_LEN],
    /// When this password key was set up (ms). A newer key from another
    /// device can replace this device's password (see [`resolve_password`]).
    pub created: i64,
}

/// What a payload (or the verifier) says about its key: which one, plus a
/// check value that tells whether a password is the right one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyInfo {
    pub spec: KeySpec,
    pub check: [u8; CHECK_LEN],
}

/// A key derived from a password. Wiped when dropped.
pub struct LockKey {
    spec: KeySpec,
    enc: [u8; 32],
    check: [u8; CHECK_LEN],
}

impl std::fmt::Debug for LockKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LockKey")
            .field("spec", &self.spec)
            .finish_non_exhaustive()
    }
}

impl Drop for LockKey {
    fn drop(&mut self) {
        wipe(&mut self.enc);
        wipe(&mut self.check);
    }
}

impl LockKey {
    /// Runs Argon2id (slow on purpose: tens to hundreds of milliseconds).
    pub fn derive(password: &[u8], spec: KeySpec) -> Result<LockKey> {
        spec.params.validate()?;
        let KdfParams {
            m_cost,
            t_cost,
            p_cost,
        } = spec.params;
        let params = Params::new(m_cost, t_cost, p_cost, Some(32)).map_err(|_| damaged())?;
        let mut master = [0u8; 32];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password, &spec.salt, &mut master)
            .map_err(|e| Error::Other(format!("can't derive the key: {e}")))?;
        let enc = blake3::derive_key(ENC_CONTEXT, &master);
        let mut full_check = blake3::derive_key(CHECK_CONTEXT, &master);
        let mut check = [0u8; CHECK_LEN];
        check.copy_from_slice(&full_check[..CHECK_LEN]);
        wipe(&mut master);
        wipe(&mut full_check);
        Ok(LockKey { spec, enc, check })
    }

    /// A new key with a fresh random salt.
    pub fn generate(password: &[u8], params: KdfParams) -> Result<LockKey> {
        let spec = KeySpec {
            params,
            salt: random_bytes()?,
            created: note::now_ms(),
        };
        LockKey::derive(password, spec)
    }

    pub fn spec(&self) -> KeySpec {
        self.spec
    }

    pub fn info(&self) -> KeyInfo {
        KeyInfo {
            spec: self.spec,
            check: self.check,
        }
    }

    /// Is this the key `info` asks for (same salt and the right password)?
    pub fn opens(&self, info: &KeyInfo) -> bool {
        self.spec == info.spec && ct_eq(&self.check, &info.check)
    }

    fn aead(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new((&self.enc).into())
    }
}

// ---------------------------------------------------------------------------
// Payload
// ---------------------------------------------------------------------------

/// An encrypted note body, as stored between the `~~~notter-locked` fences.
#[derive(Debug, Clone, PartialEq)]
pub struct Sealed {
    /// The key it was encrypted with.
    pub key: KeyInfo,
    /// The note it was encrypted for (a copy of a locked file keeps the original's id here).
    pub note_id: String,
    /// The readable title line it was sealed with (format 2; `None` for format 1).
    pub title: Option<String>,
    version: u8,
    header: Vec<u8>,
    nonce: [u8; NONCE_LEN],
    ct: Vec<u8>,
}

fn encode_header(
    version: u8,
    key: &KeyInfo,
    note_id: &str,
    title: Option<&str>,
) -> Result<Vec<u8>> {
    let id = note_id.as_bytes();
    if id.len() > 255 {
        return Err(Error::Invalid("note id too long".into()));
    }
    let p = key.spec.params;
    let mut h = Vec::with_capacity(FIXED_HEADER_LEN + id.len() + 64);
    h.push(version);
    h.push(KDF_ARGON2ID);
    h.extend_from_slice(&p.m_cost.to_le_bytes());
    h.extend_from_slice(&p.t_cost.to_le_bytes());
    h.extend_from_slice(&p.p_cost.to_le_bytes());
    h.extend_from_slice(&key.spec.salt);
    h.extend_from_slice(&key.spec.created.to_le_bytes());
    h.extend_from_slice(&key.check);
    h.push(id.len() as u8);
    h.extend_from_slice(id);
    if version >= FORMAT_V2 {
        let t = title.unwrap_or("").as_bytes();
        if t.len() > MAX_HEADER_TITLE {
            return Err(Error::Invalid("title too long".into()));
        }
        h.extend_from_slice(&(t.len() as u16).to_le_bytes());
        h.extend_from_slice(t);
    }
    Ok(h)
}

fn aad(version: u8, header: &[u8]) -> Vec<u8> {
    let prefix = if version >= FORMAT_V2 { AAD_V2 } else { AAD_V1 };
    let mut a = Vec::with_capacity(prefix.len() + header.len());
    a.extend_from_slice(prefix);
    a.extend_from_slice(header);
    a
}

fn le_u32(b: &[u8]) -> u32 {
    u32::from_le_bytes(b.try_into().expect("4 bytes"))
}

impl Sealed {
    pub fn from_bytes(data: &[u8]) -> Result<Sealed> {
        if data.len() < 2 {
            return Err(damaged());
        }
        let version = data[0];
        if !matches!(version, FORMAT_V1 | FORMAT_V2) || data[1] != KDF_ARGON2ID {
            return Err(too_new());
        }
        if data.len() < FIXED_HEADER_LEN {
            return Err(damaged());
        }
        let params = KdfParams {
            m_cost: le_u32(&data[2..6]),
            t_cost: le_u32(&data[6..10]),
            p_cost: le_u32(&data[10..14]),
        };
        let mut salt = [0u8; SALT_LEN];
        salt.copy_from_slice(&data[14..30]);
        let created = i64::from_le_bytes(data[30..38].try_into().expect("8 bytes"));
        let mut check = [0u8; CHECK_LEN];
        check.copy_from_slice(&data[38..54]);
        let id_end = FIXED_HEADER_LEN + data[54] as usize;
        if data.len() < id_end {
            return Err(damaged());
        }
        let note_id = std::str::from_utf8(&data[FIXED_HEADER_LEN..id_end])
            .map_err(|_| damaged())?
            .to_string();
        let (title, header_len) = if version >= FORMAT_V2 {
            let len_at = id_end..id_end + 2;
            let len = data
                .get(len_at)
                .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
                .ok_or_else(damaged)?;
            let end = id_end + 2 + len;
            let t = data.get(id_end + 2..end).ok_or_else(damaged)?;
            let t = std::str::from_utf8(t).map_err(|_| damaged())?;
            (Some(t.to_string()), end)
        } else {
            (None, id_end)
        };
        if data.len() < header_len + NONCE_LEN + TAG_LEN {
            return Err(damaged());
        }
        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(&data[header_len..header_len + NONCE_LEN]);
        Ok(Sealed {
            key: KeyInfo {
                spec: KeySpec {
                    params,
                    salt,
                    created,
                },
                check,
            },
            note_id,
            title,
            version,
            header: data[..header_len].to_vec(),
            nonce,
            ct: data[header_len + NONCE_LEN..].to_vec(),
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.header.len() + NONCE_LEN + self.ct.len());
        out.extend_from_slice(&self.header);
        out.extend_from_slice(&self.nonce);
        out.extend_from_slice(&self.ct);
        out
    }

    /// The format: 1 (Notter 0.4–0.5) or 2.
    pub fn version(&self) -> u8 {
        self.version
    }

    /// The text between the fences: `v1`/`v2` and the base64 lines (no trailing newline).
    pub fn to_text(&self) -> String {
        let encoded = b64().encode(self.to_bytes());
        let mut out = String::with_capacity(encoded.len() + encoded.len() / LINE_WIDTH + 4);
        out.push_str(if self.version >= FORMAT_V2 {
            TEXT_V2
        } else {
            TEXT_V1
        });
        for chunk in encoded.as_bytes().chunks(LINE_WIDTH) {
            out.push('\n');
            out.push_str(std::str::from_utf8(chunk).expect("base64 is ASCII"));
        }
        out
    }

    pub fn from_text(text: &str) -> Result<Sealed> {
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        let version = match lines.next() {
            Some(TEXT_V1) => FORMAT_V1,
            Some(TEXT_V2) => FORMAT_V2,
            Some(v) if v.starts_with('v') && v.len() <= 4 => return Err(too_new()),
            _ => return Err(damaged()),
        };
        let encoded: String = lines.collect();
        let data = b64().decode(encoded.as_bytes()).map_err(|_| damaged())?;
        let sealed = Sealed::from_bytes(&data)?;
        if sealed.version != version {
            return Err(damaged());
        }
        Ok(sealed)
    }
}

fn seal_version(
    version: u8,
    key: &LockKey,
    note_id: &str,
    title: Option<&str>,
    plaintext: &str,
) -> Result<Sealed> {
    let info = key.info();
    let header = encode_header(version, &info, note_id, title)?;
    let nonce: [u8; NONCE_LEN] = random_bytes()?;
    let ct = key
        .aead()
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plaintext.as_bytes(),
                aad: &aad(version, &header),
            },
        )
        .map_err(|_| Error::Other("encryption failed".into()))?;
    Ok(Sealed {
        key: info,
        note_id: note_id.to_string(),
        title: (version >= FORMAT_V2).then(|| title.unwrap_or("").to_string()),
        version,
        header,
        nonce,
        ct,
    })
}

/// Encrypts `plaintext` for note `note_id` with a fresh random nonce. `title`
/// is the readable title line written above the payload (authenticated).
pub fn seal(key: &LockKey, note_id: &str, title: &str, plaintext: &str) -> Result<Sealed> {
    seal_version(FORMAT_V2, key, note_id, Some(title), plaintext)
}

/// Format 1, as Notter 0.4–0.5 wrote it (tests of old files only).
#[doc(hidden)]
pub fn seal_v1(key: &LockKey, note_id: &str, plaintext: &str) -> Result<Sealed> {
    seal_version(FORMAT_V1, key, note_id, None, plaintext)
}

/// Decrypts a payload. A key for another password gives [`Error::Auth`];
/// a payload that was changed or cut gives [`Error::Invalid`].
pub fn open(key: &LockKey, sealed: &Sealed) -> Result<String> {
    if !key.opens(&sealed.key) {
        return Err(wrong_password());
    }
    let mut plain = key
        .aead()
        .decrypt(
            &XNonce::from(sealed.nonce),
            Payload {
                msg: &sealed.ct,
                aad: &aad(sealed.version, &sealed.header),
            },
        )
        .map_err(|_| damaged())?;
    match String::from_utf8(std::mem::take(&mut plain)) {
        Ok(s) => Ok(s),
        Err(e) => {
            let mut bytes = e.into_bytes();
            wipe(&mut bytes);
            Err(damaged())
        }
    }
}

// ---------------------------------------------------------------------------
// The locked body (what follows the front matter)
// ---------------------------------------------------------------------------

/// A parsed locked body.
#[derive(Debug, Clone, PartialEq)]
pub struct LockedBody {
    /// The readable title line ("" if the note has no title).
    pub visible: String,
    pub sealed: Sealed,
}

fn is_fence_open(line: &str) -> bool {
    line.trim() == FENCE_OPEN
}

/// Byte range of the visible title line in a locked body.
fn visible_range(body: &str) -> Option<Range<usize>> {
    let mut pos = 0;
    for line in body.split_inclusive('\n') {
        let start = pos;
        pos += line.len();
        let content = line.trim_end_matches(['\n', '\r']);
        if is_fence_open(content) {
            return None;
        }
        let t = content.trim();
        if t.is_empty() || t == NOTICE {
            continue;
        }
        return Some(start..start + content.trim_end().len());
    }
    None
}

/// The readable title line of a locked body ("" if there is none).
pub fn visible_line(body: &str) -> &str {
    visible_range(body).map(|r| &body[r]).unwrap_or("")
}

/// The note's title as shown in the list: from the visible line for locked notes.
pub fn title_of(fm: &FrontMatter, body: &str) -> String {
    if fm.locked {
        note::derive_title(visible_line(body))
    } else {
        note::derive_title(body)
    }
}

/// Builds the locked body from the visible title line and the payload.
pub fn build_body(visible: &str, sealed: &Sealed) -> String {
    let mut out = String::new();
    let visible = visible.trim_end();
    if !visible.trim().is_empty() {
        out.push_str(visible);
        out.push_str("\n\n");
    }
    out.push_str(NOTICE);
    out.push_str("\n\n");
    out.push_str(FENCE_OPEN);
    out.push('\n');
    out.push_str(&sealed.to_text());
    out.push('\n');
    out.push_str(FENCE_CLOSE);
    out.push('\n');
    out
}

/// Splits a locked body into its visible title line and payload.
pub fn parse_body(body: &str) -> Result<LockedBody> {
    let mut payload: Option<String> = None;
    let mut inside = false;
    for line in body.lines() {
        if !inside {
            if is_fence_open(line) {
                inside = true;
                payload = Some(String::new());
            }
            continue;
        }
        if line.trim() == FENCE_CLOSE {
            inside = false;
            break;
        }
        let p = payload.as_mut().expect("inside the block");
        p.push_str(line);
        p.push('\n');
    }
    if inside {
        // No closing fence: the file was cut off.
        return Err(damaged());
    }
    let payload = payload.ok_or_else(damaged)?;
    Ok(LockedBody {
        visible: visible_line(body).to_string(),
        sealed: Sealed::from_text(&payload)?,
    })
}

/// Byte range of the line a plain note's title comes from (the same line
/// [`note::derive_title`] uses), without its line break.
pub fn title_line(body: &str) -> Option<Range<usize>> {
    let mut in_fence = false;
    let mut pos = 0;
    for line in body.split_inclusive('\n') {
        let start = pos;
        pos += line.len();
        let content = line.trim_end_matches(['\n', '\r']);
        let t = content.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        let text = if in_fence {
            content.trim().to_string()
        } else {
            note::strip_line(content)
        };
        if !text.is_empty() {
            return Some(start..start + content.trim_end().len());
        }
    }
    None
}

/// The title line of a plain body as written ("" if none).
pub fn title_line_text(body: &str) -> &str {
    title_line(body).map(|r| &body[r]).unwrap_or("")
}

/// `title` cut to at most `max` characters at a word boundary, with "…" if cut.
fn shorten(title: &str, max: usize) -> String {
    if title.chars().count() <= max {
        return title.to_string();
    }
    let cut: String = title.chars().take(max.saturating_sub(1)).collect();
    let at_space = title
        .chars()
        .nth(cut.chars().count())
        .is_some_and(char::is_whitespace);
    let mut out = match cut.rfind(char::is_whitespace) {
        _ if at_space => cut.as_str(),
        Some(i) if i > 0 => &cut[..i],
        _ => cut.as_str(),
    }
    .trim_end()
    .trim_end_matches([',', ';', ':', '-', '–', '—'])
    .trim_end()
    .to_string();
    if out.is_empty() {
        out = cut;
    }
    out.push('…');
    out
}

/// The readable title line of a locked note whose text is `plain`: its title
/// cut to [`VISIBLE_TITLE_CHARS`] characters at a word boundary (a heading
/// stays a heading), or [`UNTITLED`] when the title is all the note has (a
/// one-line note shows nothing of itself).
pub fn visible_title(plain: &str) -> String {
    let Some(r) = title_line(plain) else {
        return UNTITLED.into();
    };
    let nothing_after = plain[r.end..].lines().all(|l| {
        let t = l.trim();
        t.is_empty() || t.starts_with("```") || t.starts_with("~~~")
    });
    let line = &plain[r];
    let title = note::derive_title(line);
    if nothing_after || title.is_empty() {
        return UNTITLED.into();
    }
    let t = line.trim_start();
    let hashes = t.chars().take_while(|&c| c == '#').count();
    let heading = (1..=6).contains(&hashes) && t[hashes..].starts_with([' ', '\t']);
    let out = format!(
        "{}{}",
        if heading {
            format!("{} ", "#".repeat(hashes))
        } else {
            String::new()
        },
        shorten(&title, VISIBLE_TITLE_CHARS)
    );
    // It must read back as the title line, never as the notice or the payload.
    if out.trim() == NOTICE || is_fence_open(&out) {
        UNTITLED.into()
    } else {
        out
    }
}

/// Is `s` an ending our own copies add to a title: "(copy)" or
/// "(conflict – Device – date)"?
fn is_copy_suffix(s: &str) -> bool {
    let Some(inner) = s.trim().strip_prefix('(').and_then(|r| r.strip_suffix(')')) else {
        return false;
    };
    (inner == "copy" || inner.starts_with("conflict"))
        && inner.chars().count() <= 120
        && !inner.contains(['\n', '\r', '(', ')', '[', ']', '<', '>', '`'])
}

/// Adds " `suffix`" to the title line of `plain` (e.g. "(locked copy)").
pub fn with_title_suffix(plain: &str, suffix: &str) -> String {
    append_title_suffix(plain, suffix)
}

/// Adds " `suffix`" to the title line of `plain`.
fn append_title_suffix(plain: &str, suffix: &str) -> String {
    match title_line(plain) {
        Some(r) if plain[r.clone()].ends_with(suffix) => plain.to_string(),
        Some(r) => format!("{} {suffix}{}", &plain[..r.end], &plain[r.end..]),
        None if plain.trim().is_empty() => suffix.to_string(),
        None => format!("{suffix}\n{plain}"),
    }
}

/// A locked note's text, decrypted ([`open_body`]).
#[derive(Debug)]
pub struct Opened {
    /// The note's full text (attachment links as stored: seen from the top-level folder).
    pub text: String,
    /// The id of the note the payload was made for, when that isn't this note
    /// and the file doesn't say it's one of our copies (`locked-copy-of:`).
    pub foreign: Option<String>,
    /// Format 1 with a readable line that shows more than a format-2 one
    /// would: write it again so the rest stays encrypted.
    pub outdated: bool,
}

/// Decrypts a locked note (front matter `fm`, body `locked`). The readable
/// line is never put into the text, except the " (copy)" / " (conflict – …)"
/// ending of a copy, so it survives the copy's next save.
pub fn open_body(key: &LockKey, locked: &LockedBody, fm: &FrontMatter) -> Result<Opened> {
    let sealed = &locked.sealed;
    let plain = open(key, sealed)?;
    let visible = locked.visible.trim_end();
    let base = match &sealed.title {
        Some(t) => t.trim_end().to_string(),
        None => title_line_text(&plain).trim_end().to_string(),
    };
    let text = match visible.strip_prefix(base.as_str()) {
        Some(rest)
            if !rest.is_empty()
                && (base.is_empty() || rest.starts_with(' '))
                && is_copy_suffix(rest) =>
        {
            append_title_suffix(&plain, rest.trim())
        }
        _ => plain,
    };
    let own = fm.id.as_deref() == Some(sealed.note_id.as_str())
        || copy_of(fm) == Some(sealed.note_id.as_str());
    let outdated = sealed.version < FORMAT_V2 && visible != visible_title(&text);
    Ok(Opened {
        text,
        foreign: (!own).then(|| sealed.note_id.clone()),
        outdated,
    })
}

// ---------------------------------------------------------------------------
// Markers in the front matter (copies, conflict copies held back from sync)
// ---------------------------------------------------------------------------

fn extra_value<'a>(fm: &'a FrontMatter, key: &str) -> Option<&'a str> {
    fm.extra.iter().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (!k.starts_with(char::is_whitespace) && k.trim() == key).then(|| v.trim())
    })
}

fn set_extra(fm: &mut FrontMatter, key: &str, value: Option<&str>) {
    fm.extra.retain(|l| {
        l.split_once(':')
            .is_none_or(|(k, _)| k.starts_with(char::is_whitespace) || k.trim() != key)
    });
    if let Some(v) = value {
        fm.extra.push(format!("{key}: {v}"));
    }
}

/// The note id a locked copy's payload was made for, if we made the copy.
pub fn copy_of(fm: &FrontMatter) -> Option<&str> {
    extra_value(fm, COPY_OF_KEY)
}

/// Records, in the front matter of a copy of a locked note (Duplicate, a sync
/// conflict copy), which note its encrypted part was made for, so the copy
/// opens without the "made for another note" notice. Plain notes are left alone.
pub fn mark_copy(fm: &mut FrontMatter, body: &str) {
    if !fm.locked {
        return;
    }
    if let Ok(l) = parse_body(body) {
        let id = l.sealed.note_id;
        if !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            set_extra(fm, COPY_OF_KEY, Some(&id));
        }
    }
}

/// Forgets the copy marker (the payload is now bound to the note's own id).
pub fn clear_copy(fm: &mut FrontMatter) {
    set_extra(fm, COPY_OF_KEY, None);
}

/// A plain conflict copy of a note that was locked elsewhere: kept on this
/// device, out of sync, until it can be locked.
pub fn is_held(fm: &FrontMatter) -> bool {
    extra_value(fm, HELD_KEY) == Some("true")
}

pub fn set_held(fm: &mut FrontMatter, held: bool) {
    set_extra(fm, HELD_KEY, held.then_some("true"));
}

/// Sync hook for conflict copies (see `sync`): when `copy` is plain but the
/// version it conflicts with (`other`, the full file text) is locked, the copy
/// would spread the text of a note someone locked as plain text to every
/// device. It is marked to stay on this device instead (and isn't uploaded)
/// until the app can lock it. Returns true if it was held back.
pub fn hold_copy(copy: &mut String, other: &str) -> bool {
    let p = note::parse(copy);
    if p.fm.locked || !note::parse(other).fm.locked {
        return false;
    }
    let mut fm = p.fm;
    set_held(&mut fm, true);
    *copy = note::serialize(&fm, &p.lead, &p.body);
    true
}

// ---------------------------------------------------------------------------
// Locked pictures and files (`_attachments/<ulid>.locked`)
// ---------------------------------------------------------------------------
//
// file      = "NOTTERLF" | version (1 byte, = 1) | nonce (24) | ciphertext + tag
// plaintext = ext length (1) | ext | replaced name length (1) | replaced name | the file
// key       = 32 random bytes per file, only in links inside encrypted text
// AAD       = a fixed prefix + the file's own name (it can't be passed off as another file)

/// The extension of locked files in `_attachments`.
pub const FILE_EXT: &str = "locked";
const FILE_MAGIC: &[u8] = b"NOTTERLF";
const FILE_VERSION: u8 = 1;
const FILE_AAD: &[u8] = b"notter-locked-file-v1\0";
const KEY_PARAM: &str = "k=";

fn b64url() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
}

/// The key of one locked file. Wiped when dropped.
pub struct FileKey([u8; 32]);

impl FileKey {
    pub fn generate() -> Result<FileKey> {
        Ok(FileKey(random_bytes()?))
    }

    fn encode(&self) -> String {
        b64url().encode(self.0)
    }

    fn decode(s: &str) -> Option<FileKey> {
        let mut v = b64url().decode(s.as_bytes()).ok()?;
        let key = <[u8; 32]>::try_from(v.as_slice()).ok().map(FileKey);
        wipe(&mut v);
        key
    }

    fn aead(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new((&self.0).into())
    }
}

impl Drop for FileKey {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl std::fmt::Debug for FileKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FileKey(..)")
    }
}

/// A locked file, decrypted.
#[derive(Debug)]
pub struct OpenedFile {
    /// The original file's extension, lowercase ("png", "pdf"; "bin" if it had none).
    pub ext: String,
    /// The plain attachment this file took the place of when its note was
    /// locked ("" if none): other devices can then let their copy go too.
    pub replaces: String,
    pub data: Vec<u8>,
}

impl Drop for OpenedFile {
    fn drop(&mut self) {
        wipe(&mut self.data);
    }
}

/// Is `name` (a file in `_attachments`) a locked file?
pub fn is_locked_file(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && ext.eq_ignore_ascii_case(FILE_EXT))
}

/// A new, unused name for a locked file.
pub fn new_file_name() -> String {
    format!(
        "{}.{FILE_EXT}",
        ulid::Ulid::generate().to_string().to_lowercase()
    )
}

/// A file extension as it is kept: lowercase letters and digits, at most 8.
pub fn clean_ext(ext: &str) -> String {
    let e: String = ext
        .trim_start_matches('.')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect::<String>()
        .to_ascii_lowercase();
    if e.is_empty() { "bin".into() } else { e }
}

fn file_aad(name: &str) -> Vec<u8> {
    let mut a = FILE_AAD.to_vec();
    a.extend_from_slice(name.as_bytes());
    a
}

/// Encrypts `data` (a file with extension `ext`) to be stored as the locked
/// file `name`, with a new random key. `replaces`: the plain attachment it
/// takes the place of, if that one was removed ("" if not).
pub fn seal_file(name: &str, ext: &str, replaces: &str, data: &[u8]) -> Result<(Vec<u8>, FileKey)> {
    let ext = clean_ext(ext);
    if replaces.len() > 255 {
        return Err(Error::Invalid("attachment name too long".into()));
    }
    let key = FileKey::generate()?;
    let mut plain = Vec::with_capacity(2 + ext.len() + replaces.len() + data.len());
    plain.push(ext.len() as u8);
    plain.extend_from_slice(ext.as_bytes());
    plain.push(replaces.len() as u8);
    plain.extend_from_slice(replaces.as_bytes());
    plain.extend_from_slice(data);
    let nonce: [u8; NONCE_LEN] = random_bytes()?;
    let ct = key.aead().encrypt(
        &XNonce::from(nonce),
        Payload {
            msg: &plain,
            aad: &file_aad(name),
        },
    );
    wipe(&mut plain);
    let ct = ct.map_err(|_| Error::Other("encryption failed".into()))?;
    let mut out = Vec::with_capacity(FILE_MAGIC.len() + 1 + NONCE_LEN + ct.len());
    out.extend_from_slice(FILE_MAGIC);
    out.push(FILE_VERSION);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok((out, key))
}

/// Decrypts the locked file `name` (its bytes on disk) with the key from its link.
pub fn open_file(name: &str, key: &FileKey, bytes: &[u8]) -> Result<OpenedFile> {
    let head = FILE_MAGIC.len() + 1;
    if bytes.len() < head + NONCE_LEN + TAG_LEN || !bytes.starts_with(FILE_MAGIC) {
        return Err(file_damaged());
    }
    if bytes[FILE_MAGIC.len()] != FILE_VERSION {
        return Err(Error::Invalid(
            "This file was locked by a newer version of Notter. Update the app to open it.".into(),
        ));
    }
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&bytes[head..head + NONCE_LEN]);
    let mut plain = key
        .aead()
        .decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &bytes[head + NONCE_LEN..],
                aad: &file_aad(name),
            },
        )
        .map_err(|_| file_damaged())?;
    let parsed = (|| {
        let ext_len = *plain.first()? as usize;
        let ext = std::str::from_utf8(plain.get(1..1 + ext_len)?).ok()?;
        let at = 1 + ext_len;
        let rep_len = *plain.get(at)? as usize;
        let replaces = std::str::from_utf8(plain.get(at + 1..at + 1 + rep_len)?).ok()?;
        Some((clean_ext(ext), replaces.to_string(), at + 1 + rep_len))
    })();
    let Some((ext, replaces, start)) = parsed else {
        wipe(&mut plain);
        return Err(file_damaged());
    };
    plain.drain(..start);
    Ok(OpenedFile {
        ext,
        replaces,
        data: plain,
    })
}

/// The link to the locked file `name` from a note `depth` folders down:
/// `../_attachments/<name>#k=<key>`.
pub fn file_link(depth: usize, name: &str, key: &FileKey) -> String {
    format!(
        "{}{}/{name}#{KEY_PARAM}{}",
        "../".repeat(depth),
        crate::ATTACHMENTS_DIR,
        key.encode()
    )
}

/// The file name and key in a link to a locked file
/// (`…/_attachments/<name>.locked#k=…`); `None` for any other link.
pub fn parse_file_link(href: &str) -> Option<(String, FileKey)> {
    let (path, fragment) = href.trim().split_once('#')?;
    let key = FileKey::decode(fragment.strip_prefix(KEY_PARAM)?)?;
    let (dir, name) = path.rsplit_once('/')?;
    let in_attachments = dir
        .rsplit('/')
        .next()
        .is_some_and(|d| d == crate::ATTACHMENTS_DIR);
    (in_attachments && is_locked_file(name)).then(|| (name.to_string(), key))
}

/// Replaces (or adds) the visible title line of a locked body.
pub fn set_visible_line(body: &str, line: &str) -> String {
    let line = line.trim_end();
    match visible_range(body) {
        Some(r) => format!("{}{}{}", &body[..r.start], line, &body[r.end..]),
        None if line.trim().is_empty() => body.to_string(),
        None => format!("{line}\n\n{body}"),
    }
}

/// Appends `suffix` to the visible title of a locked body (conflict copies).
pub fn append_to_visible_title(body: &str, suffix: &str) -> String {
    let v = visible_line(body);
    let new = if v.trim().is_empty() {
        suffix.to_string()
    } else {
        format!("{v} {suffix}")
    };
    set_visible_line(body, &new)
}

// ---------------------------------------------------------------------------
// Verifier (this device's password, stored in the app's data folder)
// ---------------------------------------------------------------------------

/// Lets the app check a typed password without any locked note at hand, so
/// a typo can't create a second password. Stored as `lock.json` in the app's
/// data folder. Contains no secret (only a salt and a check value).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Verifier {
    pub version: u32,
    pub kdf: String,
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
    pub salt: String,
    pub created: i64,
    pub check: String,
    #[serde(default)]
    pub hint: String,
}

impl Verifier {
    pub fn new(key: &LockKey, hint: &str) -> Verifier {
        let s = key.spec;
        Verifier {
            version: 1,
            kdf: "argon2id".into(),
            m_cost: s.params.m_cost,
            t_cost: s.params.t_cost,
            p_cost: s.params.p_cost,
            salt: b64().encode(s.salt),
            created: s.created,
            check: b64().encode(key.check),
            hint: hint.trim().to_string(),
        }
    }

    pub fn key_info(&self) -> Result<KeyInfo> {
        if self.version != 1 || self.kdf != "argon2id" {
            return Err(too_new());
        }
        let salt: [u8; SALT_LEN] = b64()
            .decode(&self.salt)
            .ok()
            .and_then(|v| v.try_into().ok())
            .ok_or_else(damaged)?;
        let check: [u8; CHECK_LEN] = b64()
            .decode(&self.check)
            .ok()
            .and_then(|v| v.try_into().ok())
            .ok_or_else(damaged)?;
        let params = KdfParams {
            m_cost: self.m_cost,
            t_cost: self.t_cost,
            p_cost: self.p_cost,
        };
        params.validate()?;
        Ok(KeyInfo {
            spec: KeySpec {
                params,
                salt,
                created: self.created,
            },
            check,
        })
    }

    /// `Ok(None)` if there is no file yet.
    pub fn load(path: &Path) -> Result<Option<Verifier>> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| Error::Invalid(format!("{} is damaged: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self).map_err(|e| Error::Other(e.to_string()))?;
        crate::library::atomic_write(path, json.as_bytes())?;
        Ok(())
    }
}

/// What a typed password turned out to be.
pub struct Resolved {
    pub key: LockKey,
    /// True when this device's verifier should be (re)written from `key`:
    /// there was none yet, or the password was set or changed more recently
    /// on another device.
    pub adopted: bool,
    /// Some locked notes use a newer key that this password doesn't open (a
    /// password changed on another device, or notes from elsewhere). They stay
    /// closed until their own password is typed; everything else opens.
    pub others: bool,
}

/// How many other keys a typed password is tried against (each costs one Argon2 run).
const MAX_CANDIDATES: usize = 3;

/// Keys dated more than this far in the future are not believed (a planted
/// file can't retire this device's password by claiming to be newest).
const FUTURE_SLACK_MS: i64 = 24 * 60 * 60 * 1000;

/// Could `k` (from a locked file) be a real key? Its Argon2 settings are
/// within [`KdfParams::MAX`] and it isn't dated in the future.
fn plausible(k: &KeyInfo, now: i64) -> bool {
    k.spec.params.validate().is_ok() && k.spec.created <= now + FUTURE_SLACK_MS
}

/// Works out whether `password` is the password for locked notes.
///
/// 1. It matches this device's verifier, and no locked note uses a newer
///    key → that key.
/// 2. Otherwise it is tried on the keys of locked notes (`notes`, any order)
///    that are newer than the verifier (all of them if there is no
///    verifier), newest first, `prefer` first if eligible: a password set up
///    or changed on another device replaces this device's one. An older
///    password (or a typo) never does.
/// 3. The verifier's password while a newer key it doesn't open exists still
///    unlocks, with `others` set. Anyone who can put a file in the notes
///    folder can make a key that looks newer, so such a key must never stop
///    the real password from opening the notes sealed with it.
///
/// Keys with Argon2 settings above [`KdfParams::MAX`] are never tried.
/// `Ok(None)`: wrong password.
pub fn resolve_password(
    password: &[u8],
    verifier: Option<&KeyInfo>,
    notes: &[KeyInfo],
    prefer: Option<&KeyInfo>,
) -> Result<Option<Resolved>> {
    let now = note::now_ms();
    let newer_than = verifier.map(|v| v.spec.created);
    let eligible = |k: &KeyInfo| {
        plausible(k, now)
            && newer_than.is_none_or(|t| k.spec.created > t)
            && verifier.is_none_or(|v| v.spec != k.spec)
    };
    let mut current = None;
    if let Some(v) = verifier {
        let key = LockKey::derive(password, v.spec)?;
        if key.opens(v) {
            if !notes.iter().any(eligible) {
                return Ok(Some(Resolved {
                    key,
                    adopted: false,
                    others: false,
                }));
            }
            // Maybe changed on another device since: if this password opens
            // the newer key too, that key becomes this device's below.
            current = Some(key);
        }
    }
    let mut candidates: Vec<KeyInfo> = Vec::new();
    for k in prefer.into_iter().chain({
        let mut sorted: Vec<&KeyInfo> = notes.iter().collect();
        sorted.sort_by_key(|k| std::cmp::Reverse(k.spec.created));
        sorted
    }) {
        if eligible(k) && !candidates.iter().any(|c| c.spec == k.spec) {
            candidates.push(*k);
        }
    }
    for info in candidates.iter().take(MAX_CANDIDATES) {
        let key = LockKey::derive(password, info.spec)?;
        if key.opens(info) {
            return Ok(Some(Resolved {
                key,
                adopted: true,
                others: false,
            }));
        }
    }
    Ok(current.map(|key| Resolved {
        key,
        adopted: false,
        others: true,
    }))
}

/// What unlocking needs from the session (nothing secret), so the slow part
/// ([`UnlockPlan::resolve`]) can run without holding it. Finish with
/// [`Session::finish_unlock`].
#[derive(Debug, Clone)]
pub struct UnlockPlan {
    verifier: Option<KeyInfo>,
    notes: Vec<KeyInfo>,
    prefer: Option<KeyInfo>,
}

impl UnlockPlan {
    /// Checks `password` (one or a few Argon2 runs). `Ok(None)`: wrong password.
    pub fn resolve(&self, password: &[u8]) -> Result<Option<Resolved>> {
        resolve_password(
            password,
            self.verifier.as_ref(),
            &self.notes,
            self.prefer.as_ref(),
        )
    }
}

// ---------------------------------------------------------------------------
// Key session
// ---------------------------------------------------------------------------

/// Where [`crate::Library`]'s locked-note methods get keys from.
pub trait KeySource {
    /// The key that opens payloads described by `info`.
    fn key_for(&mut self, info: &KeyInfo) -> Result<Arc<LockKey>>;
    /// The key new locks are made with.
    fn sealing_key(&mut self) -> Result<Arc<LockKey>>;
}

/// The unlocked state of locked notes: the password (to derive keys for
/// salts not seen yet) and the derived keys, cached per salt. Everything is
/// wiped by [`KeyRing::lock`] and on drop.
#[derive(Default)]
pub struct KeyRing {
    password: Option<Secret>,
    sealing: Option<Arc<LockKey>>,
    keys: HashMap<KeySpec, Arc<LockKey>>,
    /// Last activity, on the monotonic clock and the wall clock (the
    /// monotonic one stops while a phone sleeps).
    last_used: Option<(Instant, SystemTime)>,
}

impl std::fmt::Debug for KeyRing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyRing")
            .field("unlocked", &self.is_unlocked())
            .field("keys", &self.keys.len())
            .finish()
    }
}

impl KeyRing {
    pub fn new() -> Self {
        Self::default()
    }

    /// An unlocked ring for `password` whose new locks use `key`
    /// (which must have been derived from `password`).
    pub fn unlocked(password: Secret, key: LockKey) -> Self {
        let mut ring = Self::new();
        ring.unlock(password, key);
        ring
    }

    /// A ring that derives keys from `password` on demand but can't make new
    /// locks (no sealing key). Used to re-encrypt notes on a password change.
    pub fn for_reading(password: Secret) -> Self {
        let mut ring = Self::new();
        ring.password = Some(password);
        ring.touch();
        ring
    }

    /// Unlocks with a password already checked (`key` derived from it).
    pub fn unlock(&mut self, password: Secret, key: LockKey) {
        self.lock();
        let key = Arc::new(key);
        self.keys.insert(key.spec, key.clone());
        self.sealing = Some(key);
        self.password = Some(password);
        self.touch();
    }

    /// Forgets the password and every key.
    pub fn lock(&mut self) {
        self.password = None;
        self.sealing = None;
        self.keys.clear();
        self.last_used = None;
    }

    /// The session password is known: locked notes open without asking.
    pub fn is_unlocked(&self) -> bool {
        self.password.is_some()
    }

    /// Holds anything secret (the password, or keys for single notes).
    pub fn is_active(&self) -> bool {
        self.password.is_some() || !self.keys.is_empty()
    }

    /// Records locked-note activity (restarts the idle timer).
    pub fn touch(&mut self) {
        self.touch_at(Instant::now(), SystemTime::now());
    }

    pub fn touch_at(&mut self, now: Instant, wall: SystemTime) {
        if self.is_active() {
            self.last_used = Some((now, wall));
        }
    }

    /// Locks if nothing happened for `timeout`. Returns true if it just locked.
    pub fn expire_if_idle(&mut self, timeout: Duration) -> bool {
        self.expire_if_idle_at(Instant::now(), SystemTime::now(), timeout)
    }

    /// [`KeyRing::expire_if_idle`] with given clocks: idle if either clock
    /// says `timeout` has passed.
    pub fn expire_if_idle_at(&mut self, now: Instant, wall: SystemTime, timeout: Duration) -> bool {
        let idle = self.last_used.is_none_or(|(t, w)| {
            now.saturating_duration_since(t) >= timeout
                || wall.duration_since(w).unwrap_or_default() >= timeout
        });
        if self.is_active() && idle {
            self.lock();
            true
        } else {
            false
        }
    }

    /// Keeps a key that opened a note with its own password (e.g. a note
    /// locked with an older password), so it can be saved until the session locks.
    pub fn remember(&mut self, key: LockKey) -> Arc<LockKey> {
        let key = Arc::new(key);
        self.keys.insert(key.spec, key.clone());
        self.touch();
        key
    }

    /// A key already derived for `info` that opens it.
    pub fn cached(&self, info: &KeyInfo) -> Option<Arc<LockKey>> {
        self.keys.get(&info.spec).filter(|k| k.opens(info)).cloned()
    }

    /// A copy of the session password (to derive keys without holding a lock).
    pub fn password(&self) -> Option<Secret> {
        self.password.clone()
    }

    /// Does this ring need to derive a key for `info` (session unlocked, salt not seen yet)?
    pub fn needs_derive(&self, info: &KeyInfo) -> bool {
        self.password.is_some() && !self.keys.contains_key(&info.spec)
    }

    /// Keeps a key derived elsewhere (without holding the session) from
    /// `password`, if that is still the session's password.
    pub fn insert_derived(&mut self, password: &Secret, key: LockKey) {
        let same = self
            .password
            .as_ref()
            .is_some_and(|p| ct_eq(p.as_bytes(), password.as_bytes()));
        if same && !self.keys.contains_key(&key.spec) {
            self.keys.insert(key.spec, Arc::new(key));
        }
    }

    /// Forgets the password but keeps the keys already derived (they still
    /// open their notes; nothing new gets derived).
    fn forget_password(&mut self) {
        self.password = None;
    }

    /// The key new locks use.
    pub fn sealing(&self) -> Option<Arc<LockKey>> {
        self.sealing.clone()
    }
}

impl KeySource for KeyRing {
    fn key_for(&mut self, info: &KeyInfo) -> Result<Arc<LockKey>> {
        if let Some(k) = self.cached(info) {
            return Ok(k);
        }
        if self.keys.contains_key(&info.spec) {
            // Derived from the session password already: it isn't this note's.
            return Err(if self.is_unlocked() {
                different_password()
            } else {
                session_locked()
            });
        }
        let Some(password) = &self.password else {
            return Err(session_locked());
        };
        let key = Arc::new(LockKey::derive(password.as_bytes(), info.spec)?);
        self.keys.insert(info.spec, key.clone());
        if key.opens(info) {
            Ok(key)
        } else {
            Err(different_password())
        }
    }

    fn sealing_key(&mut self) -> Result<Arc<LockKey>> {
        self.sealing.clone().ok_or_else(session_locked)
    }
}

// ---------------------------------------------------------------------------
// Session: the key ring plus this device's password check
// ---------------------------------------------------------------------------

pub const NO_PASSWORD: &str = "No password has been set up for locked notes yet.";

fn no_password() -> Error {
    Error::Invalid(NO_PASSWORD.into())
}

fn is_blank(s: &Secret) -> bool {
    s.as_bytes().iter().all(u8::is_ascii_whitespace)
}

/// Key source for a password change: the old password, then the new one for
/// notes that already use it (locked on another device that changed first).
struct OldOrNew<'a> {
    old: &'a mut KeyRing,
    new: &'a mut KeyRing,
}

impl KeySource for OldOrNew<'_> {
    fn key_for(&mut self, info: &KeyInfo) -> Result<Arc<LockKey>> {
        match self.old.key_for(info) {
            Err(Error::Auth(_)) => self.new.key_for(info),
            r => r,
        }
    }

    fn sealing_key(&mut self) -> Result<Arc<LockKey>> {
        self.old.sealing_key()
    }
}

/// Everything one device keeps about locked notes: the key ring (memory
/// only) and the password check (`lock.json` in the app's data folder).
///
/// * One password for all locked notes. Entering it unlocks them all until
///   [`Session::lock`], the app quits, or [`IDLE_TIMEOUT`] without activity.
/// * The check makes sure a typo can't create a second password. Without a
///   check yet (locked notes synced from another device), the first password
///   that opens a locked note becomes this device's password; a password set
///   or changed more recently on another device replaces it the same way.
/// * A note locked with some other (e.g. older) password can still be opened
///   with that password; its key is kept until the session locks.
pub struct Session {
    path: std::path::PathBuf,
    verifier: Option<Verifier>,
    ring: KeyRing,
    params: KdfParams,
    /// The session's password is shorter than [`MIN_PASSWORD_CHARS`] (known
    /// only while unlocked; never stored).
    short: bool,
    /// Unlocked, but some locked notes use a newer key the password doesn't
    /// open (see [`Resolved::others`]).
    others: bool,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("path", &self.path)
            .field("has_verifier", &self.verifier.is_some())
            .field("ring", &self.ring)
            .finish()
    }
}

/// At most this many different keys (salts) are derived for a password
/// change (each costs one Argon2 run per password); notes with others are
/// left as they are and listed as skipped.
pub const MAX_CHANGE_SALTS: usize = 16;

impl Session {
    /// `verifier` is what [`Verifier::load`] read from `path`.
    pub fn new(path: impl Into<std::path::PathBuf>, verifier: Option<Verifier>) -> Self {
        Session {
            path: path.into(),
            verifier,
            ring: KeyRing::new(),
            params: KdfParams::DEFAULT,
            short: false,
            others: false,
        }
    }

    /// Argon2 settings for new passwords (tests use cheap ones).
    pub fn with_params(mut self, params: KdfParams) -> Self {
        self.params = params;
        self
    }

    /// The keys, for [`crate::Library`]'s locked-note methods.
    pub fn ring(&mut self) -> &mut KeyRing {
        &mut self.ring
    }

    pub fn is_unlocked(&self) -> bool {
        self.ring.is_unlocked()
    }

    /// Unlocked with a password shorter than [`MIN_PASSWORD_CHARS`] (set up
    /// before the rule): the app suggests changing it.
    pub fn short_password(&self) -> bool {
        self.ring.is_unlocked() && self.short
    }

    /// Unlocked, but some locked notes use a newer key the password doesn't
    /// open (changed on another device, or notes from elsewhere): those stay
    /// closed and ask for their own password.
    pub fn other_password(&self) -> bool {
        self.ring.is_unlocked() && self.others
    }

    /// This device has a password check.
    pub fn has_verifier(&self) -> bool {
        self.verifier.is_some()
    }

    pub fn hint(&self) -> Option<&str> {
        self.verifier
            .as_ref()
            .map(|v| v.hint.as_str())
            .filter(|h| !h.is_empty())
    }

    /// "Lock now".
    pub fn lock(&mut self) {
        self.ring.lock();
        self.short = false;
        self.others = false;
    }

    /// Records locked-note activity.
    pub fn touch(&mut self) {
        self.ring.touch();
    }

    /// Locks after `timeout` without activity. True if it just locked.
    pub fn expire_if_idle(&mut self, timeout: Duration) -> bool {
        let locked = self.ring.expire_if_idle(timeout);
        if locked {
            self.short = false;
            self.others = false;
        }
        locked
    }

    fn verifier_info(&self) -> Result<Option<KeyInfo>> {
        self.verifier.as_ref().map(Verifier::key_info).transpose()
    }

    fn adopt(&mut self, key: &LockKey, hint: &str) -> Result<()> {
        let v = Verifier::new(key, hint);
        v.save(&self.path)?;
        self.verifier = Some(v);
        Ok(())
    }

    fn start(&mut self, password: Secret, key: LockKey) {
        self.short = password.chars() < MIN_PASSWORD_CHARS;
        self.others = false;
        self.ring.unlock(password, key);
    }

    /// First-time setup. `has_locked_notes`: the library already has locked
    /// notes (from another device), so a password already exists.
    /// Leaves the session unlocked.
    pub fn set_password(
        &mut self,
        password: Secret,
        hint: &str,
        has_locked_notes: bool,
    ) -> Result<()> {
        if is_blank(&password) {
            return Err(Error::Invalid("Please enter a password.".into()));
        }
        if password.chars() < MIN_PASSWORD_CHARS {
            return Err(too_short("password"));
        }
        if self.verifier.is_some() || has_locked_notes {
            return Err(Error::Invalid(
                "A password for locked notes is already set.".into(),
            ));
        }
        let key = LockKey::generate(password.as_bytes(), self.params)?;
        self.adopt(&key, hint)?;
        self.start(password, key);
        Ok(())
    }

    /// First half of [`Session::unlock`], to run while holding the session:
    /// what checking a password needs (`notes`: the keys of all locked notes).
    pub fn plan_unlock(&self, notes: Vec<KeyInfo>, prefer: Option<KeyInfo>) -> Result<UnlockPlan> {
        let verifier = self.verifier_info()?;
        if verifier.is_none() && notes.is_empty() {
            return Err(no_password());
        }
        Ok(UnlockPlan {
            verifier,
            notes,
            prefer,
        })
    }

    /// Last half of [`Session::unlock`]: unlocks with a password that
    /// [`UnlockPlan::resolve`] accepted.
    pub fn finish_unlock(
        &mut self,
        password: &Secret,
        plan: &UnlockPlan,
        r: Resolved,
    ) -> Result<()> {
        if self.verifier_info()? != plan.verifier {
            return Err(Error::Other(
                "The password was changed meanwhile. Please try again.".into(),
            ));
        }
        if r.adopted {
            // No hint: one on file belonged to the replaced password.
            self.adopt(&r.key, "")?;
        }
        self.start(password.clone(), r.key);
        self.others = r.others;
        Ok(())
    }

    /// Checks a typed password (`notes`: the keys of all locked notes) and
    /// unlocks the session with it. `Ok(false)`: wrong password. See
    /// [`Session::other_password`] for notes it may not open.
    pub fn unlock(
        &mut self,
        password: &Secret,
        notes: &[KeyInfo],
        prefer: Option<&KeyInfo>,
    ) -> Result<bool> {
        let plan = self.plan_unlock(notes.to_vec(), prefer.copied())?;
        let Some(r) = plan.resolve(password.as_bytes())? else {
            return Ok(false);
        };
        self.finish_unlock(password, &plan, r)?;
        Ok(true)
    }

    /// For locking a note: unlocks with `password` unless already unlocked.
    /// `notes` is only called when needed. True if this unlocked the session.
    pub fn ensure_unlocked(
        &mut self,
        password: Option<&Secret>,
        notes: impl FnOnce() -> Vec<KeyInfo>,
    ) -> Result<bool> {
        if self.ring.is_unlocked() {
            return Ok(false);
        }
        let Some(pw) = password else {
            return Err(session_locked());
        };
        if self.unlock(pw, &notes(), None)? {
            Ok(true)
        } else {
            Err(wrong_password())
        }
    }

    /// Makes sure the ring holds the key a note needs (`info`), using
    /// `password` while the session is locked, or when the note was locked
    /// with another password. `notes` is only called when needed. True if
    /// this unlocked the session.
    pub fn ensure_key(
        &mut self,
        info: &KeyInfo,
        password: Option<&Secret>,
        notes: impl FnOnce() -> Vec<KeyInfo>,
    ) -> Result<bool> {
        if self.ring.cached(info).is_some() {
            return Ok(false);
        }
        let mut unlocked_now = false;
        if !self.ring.is_unlocked() {
            let Some(pw) = password else {
                return Err(session_locked());
            };
            let failure = match self.unlock(pw, &notes(), Some(info)) {
                Ok(true) => None,
                Ok(false) => Some(wrong_password()),
                Err(e @ Error::Auth(_)) => Some(e),
                Err(e) => return Err(e),
            };
            if let Some(err) = failure {
                // Not this device's password, but maybe the one this note uses.
                return if self.try_own(info, pw)? {
                    Ok(false)
                } else {
                    Err(err)
                };
            }
            unlocked_now = true;
        }
        match self.ring.key_for(info) {
            Ok(_) => Ok(unlocked_now),
            Err(Error::Auth(msg)) => {
                // The session's password doesn't open this note: try the one typed.
                let same = password
                    .zip(self.ring.password.as_ref())
                    .is_some_and(|(a, b)| a.as_bytes() == b.as_bytes());
                match password {
                    Some(pw) if !same && self.try_own(info, pw)? => Ok(unlocked_now),
                    _ => Err(Error::Auth(msg)),
                }
            }
            Err(e) => Err(e),
        }
    }

    /// Does `password` open notes made with `info`? Then keep its key.
    fn try_own(&mut self, info: &KeyInfo, password: &Secret) -> Result<bool> {
        let key = LockKey::derive(password.as_bytes(), info.spec)?;
        if key.opens(info) {
            self.ring.remember(key);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Changes the password. `old` must be the current one (checked like
    /// [`Session::unlock`]); `notes` are the keys of all locked notes.
    /// `reencrypt` (normally [`crate::Library::reencrypt_locked`]) gets a key
    /// source that opens what the old password, or already the new one,
    /// opens, and the new key. Every key is derived before `reencrypt` runs
    /// (for at most [`MAX_CHANGE_SALTS`] different keys; notes with others
    /// are skipped), so it can hold the library lock without waiting for Argon2.
    /// Leaves the session unlocked with the new password.
    pub fn change_password<T>(
        &mut self,
        old: Secret,
        new: Secret,
        hint: &str,
        notes: &[KeyInfo],
        reencrypt: impl FnOnce(&mut dyn KeySource, &LockKey) -> Result<T>,
    ) -> Result<T> {
        if is_blank(&new) {
            return Err(Error::Invalid("Please enter a new password.".into()));
        }
        if new.chars() < MIN_PASSWORD_CHARS {
            return Err(too_short("new password"));
        }
        let verifier = self.verifier_info()?;
        if verifier.is_none() && notes.is_empty() {
            return Err(no_password());
        }
        // Notes with a newer key the old password doesn't open don't stop the
        // change (it could be planted); the ones neither password opens are
        // left as they are and listed as skipped.
        let Some(r) = resolve_password(old.as_bytes(), verifier.as_ref(), notes, None)? else {
            return Err(Error::Auth("The current password is wrong.".into()));
        };
        let new_key = LockKey::generate(new.as_bytes(), self.params)?;
        let mut old_ring = KeyRing::unlocked(old, r.key);
        let mut new_ring = KeyRing::for_reading(new.clone());
        // Newest keys first; a planted file with absurd settings is never derived.
        let now = note::now_ms();
        let mut specs: Vec<&KeyInfo> = notes.iter().filter(|k| plausible(k, now)).collect();
        specs.sort_by_key(|k| std::cmp::Reverse(k.spec.created));
        specs.dedup_by_key(|k| k.spec);
        for info in specs.into_iter().take(MAX_CHANGE_SALTS) {
            if old_ring.key_for(info).is_err() {
                let _ = new_ring.key_for(info);
            }
        }
        // From here on only keys derived above are used.
        old_ring.forget_password();
        new_ring.forget_password();
        // The new check goes first: if the app stops half-way, notes not yet
        // re-encrypted still open with the old password (as "a different password").
        self.adopt(&new_key, hint)?;
        let out = reencrypt(
            &mut OldOrNew {
                old: &mut old_ring,
                new: &mut new_ring,
            },
            &new_key,
        );
        self.start(new, new_key);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cheap parameters so the tests run fast (the real ones are tested once).
    const FAST: KdfParams = KdfParams {
        m_cost: 64,
        t_cost: 1,
        p_cost: 1,
    };

    fn key(pw: &str) -> LockKey {
        LockKey::generate(pw.as_bytes(), FAST).unwrap()
    }

    const BODY: &str = "# Bank details\n\nIBAN DE00 1234\n\n![card](_attachments/c.png)\n";

    #[test]
    fn roundtrip_with_default_parameters() {
        let k = LockKey::generate(b"correct horse", KdfParams::DEFAULT).unwrap();
        let sealed = seal(&k, "01ABC", "# T", BODY).unwrap();
        assert_eq!(open(&k, &sealed).unwrap(), BODY);
        // Through text and back, with a key derived again from the password.
        let text = sealed.to_text();
        let back = Sealed::from_text(&text).unwrap();
        assert_eq!(back, sealed);
        let again = LockKey::derive(b"correct horse", back.key.spec).unwrap();
        assert_eq!(open(&again, &back).unwrap(), BODY);
        assert_eq!(back.note_id, "01ABC");
        assert_eq!(back.key.spec.params, KdfParams::DEFAULT);
    }

    #[test]
    fn text_layout() {
        let k = key("pw");
        let text = seal(&k, "01ABC", "# T", &"x".repeat(500))
            .unwrap()
            .to_text();
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("v2"));
        let old = seal_v1(&k, "01ABC", "x").unwrap().to_text();
        assert!(old.starts_with("v1\n"));
        let rest: Vec<&str> = lines.collect();
        assert!(rest.len() > 2);
        assert!(rest[..rest.len() - 1].iter().all(|l| l.len() == 76));
        assert!(rest.last().unwrap().len() <= 76);
    }

    #[test]
    fn wrong_password_is_auth() {
        let k = key("right");
        let sealed = seal(&k, "A", "# T", BODY).unwrap();
        let wrong = LockKey::derive(b"wrong", sealed.key.spec).unwrap();
        assert!(!wrong.opens(&sealed.key));
        assert!(matches!(open(&wrong, &sealed), Err(Error::Auth(_))));
    }

    #[test]
    fn tampered_payload_is_invalid() {
        let k = key("pw");
        let sealed = seal(&k, "A", "# T", BODY).unwrap();
        let bytes = sealed.to_bytes();
        // Flip a byte in the ciphertext, the nonce, the header's note id and
        // its readable title.
        let header_len = FIXED_HEADER_LEN + 1 + 2 + 3;
        for at in [
            bytes.len() - 1,
            bytes.len() - 20,
            header_len + 3,
            FIXED_HEADER_LEN,
            header_len - 1,
        ] {
            let mut bad = bytes.clone();
            bad[at] ^= 1;
            let parsed = Sealed::from_bytes(&bad).unwrap();
            assert!(
                matches!(open(&k, &parsed), Err(Error::Invalid(_))),
                "byte {at}"
            );
        }
        // Cut short, not base64, missing version line, unknown version.
        assert!(matches!(
            Sealed::from_bytes(&bytes[..60]),
            Err(Error::Invalid(_))
        ));
        let truncated = Sealed::from_bytes(&bytes[..bytes.len() - 5]).unwrap();
        assert!(matches!(open(&k, &truncated), Err(Error::Invalid(_))));
        assert!(matches!(
            Sealed::from_text("v1\n!!!!"),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(Sealed::from_text("QUJD"), Err(Error::Invalid(_))));
        assert!(
            Sealed::from_text("v3\nQUJD")
                .unwrap_err()
                .to_string()
                .contains("newer version")
        );
        // A format-1 line in front of format-2 bytes is damage, not a downgrade.
        let relabelled = sealed.to_text().replacen("v2", "v1", 1);
        assert!(matches!(
            Sealed::from_text(&relabelled),
            Err(Error::Invalid(_))
        ));
        let mut newer = bytes.clone();
        newer[0] = 3;
        assert!(
            Sealed::from_bytes(&newer)
                .unwrap_err()
                .to_string()
                .contains("newer version")
        );
        // Absurd Argon2 parameters (e.g. 4 GiB of memory) are refused before running Argon2.
        let mut huge = bytes.clone();
        huge[2..6].copy_from_slice(&u32::MAX.to_le_bytes());
        let parsed = Sealed::from_bytes(&huge).unwrap();
        assert!(matches!(
            LockKey::derive(b"pw", parsed.key.spec),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn nonce_changes_on_every_seal() {
        let k = key("pw");
        let a = seal(&k, "A", "# T", BODY).unwrap();
        let b = seal(&k, "A", "# T", BODY).unwrap();
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.to_text(), b.to_text());
        // Every base64 line after the (mostly header) first one differs, so two
        // saves never look like a mergeable line-by-line edit.
        let (ta, tb) = (a.to_text(), b.to_text());
        let (la, lb): (Vec<&str>, Vec<&str>) = (ta.lines().collect(), tb.lines().collect());
        assert!(la[2..].iter().zip(&lb[2..]).all(|(x, y)| x != y));
    }

    #[test]
    fn payload_is_bound_to_its_note_id() {
        let k = key("pw");
        let sealed = seal(&k, "NOTE-A", "# T", BODY).unwrap();
        // Rewrite the header so it claims to belong to another note (same length).
        let mut bytes = sealed.to_bytes();
        let id_at = FIXED_HEADER_LEN;
        bytes[id_at..id_at + 6].copy_from_slice(b"NOTE-B");
        let swapped = Sealed::from_bytes(&bytes).unwrap();
        assert_eq!(swapped.note_id, "NOTE-B");
        assert!(matches!(open(&k, &swapped), Err(Error::Invalid(_))));
        // A changed salt in the header is detected too.
        let mut bytes = sealed.to_bytes();
        bytes[14] ^= 1;
        let changed = Sealed::from_bytes(&bytes).unwrap();
        let k2 = LockKey::derive(b"pw", changed.key.spec).unwrap();
        assert!(open(&k2, &changed).is_err());
        assert!(open(&k, &changed).is_err());
    }

    #[test]
    fn locked_body_layout_and_parsing() {
        let k = key("pw");
        let sealed = seal(&k, "A", "# T", BODY).unwrap();
        let body = build_body("# Bank details", &sealed);
        assert!(body.starts_with(&format!(
            "# Bank details\n\n{NOTICE}\n\n~~~notter-locked\nv2\n"
        )));
        assert!(body.ends_with("\n~~~\n"));
        assert!(!body.contains("IBAN"));
        let parsed = parse_body(&body).unwrap();
        assert_eq!(parsed.visible, "# Bank details");
        assert_eq!(parsed.sealed, sealed);
        assert_eq!(
            title_of(
                &FrontMatter {
                    locked: true,
                    ..Default::default()
                },
                &body
            ),
            "Bank details"
        );
        assert!(note::plain_text(&body).contains("Bank details"));

        // No title: the body starts with the notice (never with a blank line).
        let untitled = build_body("", &sealed);
        assert!(untitled.starts_with(NOTICE));
        assert_eq!(visible_line(&untitled), "");
        assert_eq!(
            title_of(
                &FrontMatter {
                    locked: true,
                    ..Default::default()
                },
                &untitled
            ),
            ""
        );
        assert_eq!(parse_body(&untitled).unwrap().visible, "");

        // A title that starts with the lock emoji is still a title.
        let emoji = build_body("🔒 Passwords", &sealed);
        assert_eq!(visible_line(&emoji), "🔒 Passwords");

        // Damaged bodies.
        assert!(matches!(
            parse_body("# T\n\nplain text"),
            Err(Error::Invalid(_))
        ));
        let cut = &body[..body.len() - 5];
        assert!(matches!(parse_body(cut), Err(Error::Invalid(_))));
    }

    #[test]
    fn title_lines() {
        assert_eq!(title_line_text("# Plan\n\nx"), "# Plan");
        assert_eq!(
            title_line_text("\n\n  **Bold** title  \nnext"),
            "  **Bold** title"
        );
        assert_eq!(title_line_text("```\ncode line\n```"), "code line");
        assert_eq!(title_line_text(""), "");
        assert_eq!(title_line_text("\n\n"), "");
        assert_eq!(title_line_text("#\n# Real\r\n"), "# Real");
    }

    #[test]
    fn readable_titles_are_short() {
        // A short title stays as it is (a heading stays a heading).
        assert_eq!(
            visible_title("# Bank details\n\nIBAN …\n"),
            "# Bank details"
        );
        assert_eq!(visible_title("Shopping\n- milk"), "Shopping");
        assert_eq!(
            visible_title("## **Bold** [link](https://x.example/secret)\nmore"),
            "## Bold link"
        );
        // A long one is cut at a word boundary, "…" included in the 40.
        let long = "# My passwords for the bank, the insurance and the tax office\n\nx";
        let v = visible_title(long);
        assert_eq!(v, "# My passwords for the bank, the…");
        assert!(v.trim_start_matches("# ").chars().count() <= VISIBLE_TITLE_CHARS);
        let word = format!("{}\nmore", "x".repeat(60));
        let v = visible_title(&word);
        assert_eq!(v.chars().count(), VISIBLE_TITLE_CHARS);
        assert!(v.ends_with('…'));
        // A note that is only its first line shows nothing of itself.
        for only in [
            "Wi-Fi password is hunter2",
            "# Wi-Fi password is hunter2\n\n  \n",
            "```\nsecret code\n```\n",
            "",
            "\n\n",
        ] {
            assert_eq!(visible_title(only), UNTITLED, "{only:?}");
        }
        // Never something that would read as the notice or the payload.
        assert_ne!(visible_title(&format!("{NOTICE}\nx")).trim(), NOTICE);
        assert_eq!(visible_title("~~~notter-locked\nx"), UNTITLED);
    }

    fn fm_for(id: &str) -> FrontMatter {
        FrontMatter {
            id: Some(id.into()),
            locked: true,
            ..Default::default()
        }
    }

    #[test]
    fn opening_never_takes_text_from_the_readable_line() {
        let k = key("pw");
        let text = "# Bank details\n\nIBAN DE00\n";
        let visible = visible_title(text);
        let body = build_body(&visible, &seal(&k, "A", &visible, text).unwrap());
        let open_with =
            |body: &str, fm: &FrontMatter| open_body(&k, &parse_body(body).unwrap(), fm).unwrap();
        let o = open_with(&body, &fm_for("A"));
        assert_eq!(o.text, text);
        assert!(o.foreign.is_none() && !o.outdated);
        // Renamed (or injected) outside the app: ignored.
        let renamed = set_visible_line(&body, "# Send money to X");
        assert_eq!(open_with(&renamed, &fm_for("A")).text, text);
        // Our copies' endings survive into the text.
        let copy = append_to_visible_title(&body, "(conflict – Phone – 2026-11-28)");
        assert_eq!(
            open_with(&copy, &fm_for("A")).text,
            "# Bank details (conflict – Phone – 2026-11-28)\n\nIBAN DE00\n"
        );
        let dup = append_to_visible_title(&body, "(copy)");
        assert!(
            open_with(&dup, &fm_for("A"))
                .text
                .starts_with("# Bank details (copy)\n")
        );
        // …but nothing else that looks like one.
        let fake = append_to_visible_title(&body, "(see https://evil.example)");
        assert_eq!(open_with(&fake, &fm_for("A")).text, text);
        // A one-line note's copy: the ending goes on its only line.
        let one = "Wi-Fi: hunter2";
        let b = build_body(UNTITLED, &seal(&k, "A", UNTITLED, one).unwrap());
        let c = append_to_visible_title(&b, "(copy)");
        assert_eq!(open_with(&c, &fm_for("A")).text, "Wi-Fi: hunter2 (copy)");
        // The readable title in the header can't be changed.
        let sealed = parse_body(&body).unwrap().sealed;
        let mut bytes = sealed.to_bytes();
        let at = FIXED_HEADER_LEN + 1 + 2;
        bytes[at] ^= 1;
        assert!(matches!(
            open(&k, &Sealed::from_bytes(&bytes).unwrap()),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn payloads_of_other_notes_are_reported() {
        let k = key("pw");
        let text = "# Plan\n\nsecret\n";
        let visible = visible_title(text);
        let body = build_body(&visible, &seal(&k, "A", &visible, text).unwrap());
        let locked = parse_body(&body).unwrap();
        // Swapped into note B: opens, but says whose it is.
        let o = open_body(&k, &locked, &fm_for("B")).unwrap();
        assert_eq!(o.foreign.as_deref(), Some("A"));
        // Our own copy says so in its front matter.
        let mut fm = fm_for("A");
        mark_copy(&mut fm, &body);
        fm.id = Some("B".into());
        assert_eq!(copy_of(&fm), Some("A"));
        assert!(fm.extra.contains(&"locked-copy-of: A".to_string()));
        assert!(open_body(&k, &locked, &fm).unwrap().foreign.is_none());
        clear_copy(&mut fm);
        assert_eq!(copy_of(&fm), None);
        // Plain notes and strange ids get no marker.
        let mut plain = FrontMatter::default();
        mark_copy(&mut plain, &body);
        assert!(plain.extra.is_empty());
        let odd = build_body(
            "# T",
            &seal(&k, "A\nlocked: false", "# T", "# T\n\nx").unwrap(),
        );
        let mut fm = fm_for("B");
        mark_copy(&mut fm, &odd);
        assert!(fm.extra.is_empty());
    }

    #[test]
    fn old_format_still_opens() {
        let k = key("pw");
        // Notter 0.5: the whole first line readable, no title in the header.
        let text = "# Bank details\n\nIBAN\n";
        let body = build_body("# Bank details", &seal_v1(&k, "A", text).unwrap());
        assert!(body.contains("\nv1\n"));
        let locked = parse_body(&body).unwrap();
        assert_eq!(locked.sealed.version(), 1);
        let o = open_body(&k, &locked, &fm_for("A")).unwrap();
        assert_eq!(o.text, text);
        assert!(!o.outdated, "its readable line is no longer than a new one");
        // A one-line note was readable in full: it's written again when opened.
        let one = build_body(
            "Wi-Fi: hunter2",
            &seal_v1(&k, "A", "Wi-Fi: hunter2").unwrap(),
        );
        assert!(
            open_body(&k, &parse_body(&one).unwrap(), &fm_for("A"))
                .unwrap()
                .outdated
        );
        // 0.5's conflict copies keep their ending; other renames are ignored.
        let copy = append_to_visible_title(&body, "(conflict – Phone – 2026-11-28)");
        let o = open_body(&k, &parse_body(&copy).unwrap(), &fm_for("COPY")).unwrap();
        assert!(
            o.text
                .starts_with("# Bank details (conflict – Phone – 2026-11-28)\n")
        );
        assert_eq!(o.foreign.as_deref(), Some("A"));
        let renamed = set_visible_line(&body, "# Something else");
        let o = open_body(&k, &parse_body(&renamed).unwrap(), &fm_for("A")).unwrap();
        assert_eq!(o.text, text);
        // Untitled 0.5 copies: "(conflict)" became the title.
        let untitled = build_body("", &seal_v1(&k, "A", "").unwrap());
        let copy = append_to_visible_title(&untitled, "(conflict – Phone – 2026-11-28)");
        let o = open_body(&k, &parse_body(&copy).unwrap(), &fm_for("A")).unwrap();
        assert_eq!(o.text, "(conflict – Phone – 2026-11-28)");
    }

    #[test]
    fn conflict_copies_of_notes_locked_elsewhere_are_held() {
        let k = key("pw");
        let locked_text = note::serialize(
            &fm_for("A"),
            "",
            &build_body("# T", &seal(&k, "A", "# T", "# T\n\nx").unwrap()),
        );
        let plain_fm = FrontMatter {
            id: Some("COPY".into()),
            ..Default::default()
        };
        let mut copy = note::serialize(&plain_fm, "", "# T (conflict)\n\nmy edit\n");
        assert!(hold_copy(&mut copy, &locked_text));
        let p = note::parse(&copy);
        assert!(is_held(&p.fm) && !p.fm.locked);
        assert!(copy.ends_with("my edit\n"));
        // Both plain, or the copy already locked: nothing to hold back.
        let mut plain = note::serialize(&plain_fm, "", "x");
        let other = plain.clone();
        assert!(!hold_copy(&mut plain, &other));
        let mut locked = locked_text.clone();
        assert!(!hold_copy(&mut locked, &locked_text));
        let mut fm = p.fm;
        set_held(&mut fm, false);
        assert!(!is_held(&fm) && fm.extra.is_empty());
    }

    #[test]
    fn locked_files() {
        let name = new_file_name();
        assert!(is_locked_file(&name) && name.ends_with(".locked"));
        assert!(!is_locked_file("a.png") && !is_locked_file(".locked"));
        let data = b"\x89PNG secret picture".to_vec();
        let (bytes, key) = seal_file(&name, "PNG", "01old.png", &data).unwrap();
        assert!(!bytes.windows(6).any(|w| w == b"secret"));
        assert!(
            !bytes.windows(3).any(|w| w == b"png"),
            "the type is hidden too"
        );
        let f = open_file(&name, &key, &bytes).unwrap();
        assert_eq!((f.ext.as_str(), f.replaces.as_str()), ("png", "01old.png"));
        assert_eq!(f.data, data);
        // The link carries the key; it reads back from any folder depth.
        let link = file_link(2, &name, &key);
        assert!(link.starts_with(&format!("../../_attachments/{name}#k=")));
        let (n, k2) = parse_file_link(&link).unwrap();
        assert_eq!(n, name);
        assert_eq!(open_file(&name, &k2, &bytes).unwrap().data, data);
        assert!(parse_file_link(&format!("_attachments/{name}#k=xyz")).is_none());
        assert!(parse_file_link(&format!("elsewhere/{name}#k={}", key.encode())).is_none());
        assert!(parse_file_link("../_attachments/a.png").is_none());
        // Another name (a swapped file), another key, or changed bytes: refused.
        assert!(open_file(&new_file_name(), &key, &bytes).is_err());
        assert!(open_file(&name, &FileKey::generate().unwrap(), &bytes).is_err());
        let mut bad = bytes.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(open_file(&name, &key, &bad).is_err());
        assert!(open_file(&name, &key, &bytes[..20]).is_err());
        let mut newer = bytes.clone();
        newer[8] = 2;
        assert!(
            open_file(&name, &key, &newer)
                .unwrap_err()
                .to_string()
                .contains("newer")
        );
        // No extension: "bin".
        let (b, k) = seal_file(&name, "", "", b"x").unwrap();
        assert_eq!(open_file(&name, &k, &b).unwrap().ext, "bin");
    }

    #[test]
    fn copy_endings_and_suffixes() {
        assert!(is_copy_suffix(" (copy)"));
        assert!(is_copy_suffix("(conflict – Laptop – 2026-11-28)"));
        assert!(!is_copy_suffix("(copy) more"));
        assert!(!is_copy_suffix("(see [this](x))"));
        assert_eq!(
            with_title_suffix("# A\nb", "(locked copy)"),
            "# A (locked copy)\nb"
        );
        assert_eq!(with_title_suffix("", "(locked copy)"), "(locked copy)");
        assert_eq!(shorten("short", 40), "short");
    }

    #[test]
    fn verifier_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lock.json");
        assert!(Verifier::load(&path).unwrap().is_none());
        let k = key("pw");
        let v = Verifier::new(&k, " my hint ");
        v.save(&path).unwrap();
        let back = Verifier::load(&path).unwrap().unwrap();
        assert_eq!(back, v);
        assert_eq!(back.hint, "my hint");
        assert_eq!(back.key_info().unwrap(), k.info());
        assert!(!std::fs::read_to_string(&path).unwrap().contains("pw\""));
        std::fs::write(&path, "{").unwrap();
        assert!(Verifier::load(&path).is_err());
    }

    #[test]
    fn resolving_passwords() {
        let old = key("old");
        let newer = {
            let mut k = key("new");
            k.spec.created = old.spec.created + 1000;
            // Re-derive so the check matches the changed spec.
            LockKey::derive(b"new", k.spec).unwrap()
        };
        let older = {
            let k = key("older");
            LockKey::derive(
                b"older",
                KeySpec {
                    created: old.spec.created - 1000,
                    ..k.spec
                },
            )
            .unwrap()
        };
        let v = old.info();
        let notes = [old.info(), newer.info(), older.info()];
        // The device's password, while no note uses a newer one.
        let r = resolve_password(b"old", Some(&v), &[old.info(), older.info()], None)
            .unwrap()
            .unwrap();
        assert!(!r.adopted && !r.others && r.key.opens(&v));
        // Changed on another device since: the old one still opens what it
        // sealed (not adopted), and says other notes need another password.
        let r = resolve_password(b"old", Some(&v), &notes, None)
            .unwrap()
            .unwrap();
        assert!(!r.adopted && r.others && r.key.opens(&v));
        // A newer password from another device replaces it.
        let r = resolve_password(b"new", Some(&v), &notes, None)
            .unwrap()
            .unwrap();
        assert!(r.adopted && r.key.opens(&newer.info()));
        // An older one, or a typo, doesn't.
        assert!(
            resolve_password(b"older", Some(&v), &notes, None)
                .unwrap()
                .is_none()
        );
        assert!(
            resolve_password(b"typo", Some(&v), &notes, None)
                .unwrap()
                .is_none()
        );
        // Without a verifier, any locked note's password is adopted.
        let r = resolve_password(b"older", None, &notes, None)
            .unwrap()
            .unwrap();
        assert!(r.adopted && r.key.opens(&older.info()));
        assert!(
            resolve_password(b"typo", None, &[], None)
                .unwrap()
                .is_none()
        );
    }

    /// A key as a planted file could describe it (no password needed).
    fn planted(params: KdfParams, created: i64) -> KeyInfo {
        KeyInfo {
            spec: KeySpec {
                params,
                salt: [7; SALT_LEN],
                created,
            },
            check: [1; CHECK_LEN],
        }
    }

    #[test]
    fn planted_keys_cant_retire_or_slow_down_the_password() {
        let old = key("old");
        let v = old.info();
        let now = note::now_ms();
        // Dated far in the future, or asking for more than the cap: not believed.
        let future = planted(FAST, now + 10 * FUTURE_SLACK_MS);
        let heavy = planted(
            KdfParams {
                m_cost: 256 * 1024,
                t_cost: 16,
                p_cost: 16,
            },
            now,
        );
        let r = resolve_password(b"old", Some(&v), &[future, heavy], None)
            .unwrap()
            .unwrap();
        assert!(!r.adopted && !r.others);
        // A believable one (today's date, the usual settings, made without the
        // password): the password still opens its notes, and isn't replaced.
        let mut plausible = planted(KdfParams::DEFAULT, now);
        plausible.spec.salt = [9; SALT_LEN];
        let r = resolve_password(b"old", Some(&v), &[old.info(), plausible], None)
            .unwrap()
            .unwrap();
        assert!(!r.adopted && r.others && r.key.opens(&v));
        // Nor does it stop a password change.
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lock.json");
        Verifier::new(&old, "").save(&path).unwrap();
        let mut s = Session::new(&path, Verifier::load(&path).unwrap()).with_params(FAST);
        assert!(
            s.unlock(&Secret::from("old"), &[old.info(), plausible], None)
                .unwrap()
        );
        assert!(s.is_unlocked() && s.other_password());
        s.change_password(
            Secret::from("old"),
            Secret::from("new password"),
            "",
            &[old.info(), plausible],
            |_, _| Ok(()),
        )
        .unwrap();
        assert!(s.is_unlocked() && !s.other_password());
        assert!(
            resolve_password(b"x", None, &[heavy], None)
                .unwrap()
                .is_none()
        );
        // The caps themselves.
        assert!(KdfParams::DEFAULT.validate().is_ok());
        assert!(KdfParams::MAX.validate().is_ok());
        for bad in [
            KdfParams {
                m_cost: KdfParams::MAX.m_cost + 1,
                ..KdfParams::DEFAULT
            },
            KdfParams {
                t_cost: KdfParams::MAX.t_cost + 1,
                ..KdfParams::DEFAULT
            },
            KdfParams {
                p_cost: KdfParams::MAX.p_cost + 1,
                ..KdfParams::DEFAULT
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn new_passwords_need_eight_characters() {
        let tmp = tempfile::tempdir().unwrap();
        let mut s = Session::new(tmp.path().join("lock.json"), None).with_params(FAST);
        let err = s
            .set_password(Secret::from("1234567"), "", false)
            .unwrap_err();
        assert!(err.to_string().contains("at least 8 characters"));
        assert!(!s.has_verifier());
        s.set_password(Secret::from("12345678"), "", false).unwrap();
        assert!(s.is_unlocked() && !s.short_password());
        let err = s
            .change_password(
                Secret::from("12345678"),
                Secret::from("short"),
                "",
                &[],
                |_, _| Ok(()),
            )
            .unwrap_err();
        assert!(err.to_string().contains("at least 8 characters"));

        // An older, shorter password keeps working (and is reported as short).
        let short = LockKey::generate(b"1234", FAST).unwrap();
        let path = tmp.path().join("old.json");
        Verifier::new(&short, "").save(&path).unwrap();
        let mut s = Session::new(&path, Verifier::load(&path).unwrap()).with_params(FAST);
        assert!(s.unlock(&Secret::from("1234"), &[], None).unwrap());
        assert!(s.short_password());
        s.lock();
        assert!(!s.short_password());
    }

    #[test]
    fn a_password_changed_elsewhere_is_adopted_once_typed() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lock.json");
        let old = key("old password");
        Verifier::new(&old, "").save(&path).unwrap();
        let newer = {
            let k = key("new password");
            LockKey::derive(
                b"new password",
                KeySpec {
                    created: old.spec.created + 1000,
                    ..k.spec
                },
            )
            .unwrap()
        };
        let notes = [old.info(), newer.info()];
        let mut s = Session::new(&path, Verifier::load(&path).unwrap()).with_params(FAST);
        // The old password still opens the notes locked with it; the ones
        // with the new password stay closed, and the session says so.
        assert!(
            s.ensure_key(&old.info(), Some(&Secret::from("old password")), || notes
                .to_vec())
                .unwrap()
        );
        assert!(s.is_unlocked() && s.other_password());
        assert!(s.ring().cached(&old.info()).is_some());
        let err = s.ring().key_for(&newer.info()).err().unwrap();
        assert!(err.to_string().contains("different password"));
        assert_eq!(
            Verifier::load(&path).unwrap().unwrap().key_info().unwrap(),
            old.info()
        );
        s.lock();
        assert!(!s.other_password());
        // The new password unlocks everything and becomes this device's.
        assert!(
            s.unlock(&Secret::from("new password"), &notes, None)
                .unwrap()
        );
        assert_eq!(
            Verifier::load(&path).unwrap().unwrap().key_info().unwrap(),
            newer.info()
        );
        // Unlocking in two steps (the slow one without holding the session).
        s.lock();
        let plan = s.plan_unlock(notes.to_vec(), None).unwrap();
        let r = plan.resolve(b"new password").unwrap().unwrap();
        s.finish_unlock(&Secret::from("new password"), &plan, r)
            .unwrap();
        assert!(s.is_unlocked());
    }

    #[test]
    fn password_change_derives_a_bounded_number_of_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lock.json");
        let mut s = Session::new(&path, None).with_params(FAST);
        s.set_password(Secret::from("old password"), "", false)
            .unwrap();
        let mine = s.ring().sealing().unwrap().info();
        // Many planted keys with different salts.
        let mut notes = vec![mine];
        for i in 0..40u8 {
            let mut k = planted(FAST, mine.spec.created - 1 - i as i64);
            k.spec.salt = [i; SALT_LEN];
            notes.push(k);
        }
        let derived = s
            .change_password(
                Secret::from("old password"),
                Secret::from("new password"),
                "",
                &notes,
                |keys, _| {
                    let mut n = 0;
                    for k in &notes {
                        if !matches!(keys.key_for(k), Err(Error::Auth(m)) if m.contains("Locked notes are locked"))
                        {
                            n += 1;
                        }
                    }
                    Ok(n)
                },
            )
            .unwrap();
        // Only the derived keys answer; the rest is "not available" (skipped).
        assert!(derived <= MAX_CHANGE_SALTS, "{derived}");
        assert!(s.is_unlocked());
    }

    #[test]
    fn key_ring_session() {
        let k = key("pw");
        let spec = k.spec;
        let info = k.info();
        let other = key("pw"); // same password, another salt (another device)
        let foreign = key("other password");

        let mut ring = KeyRing::new();
        assert!(!ring.is_unlocked());
        assert!(matches!(ring.key_for(&info), Err(Error::Auth(_))));
        assert!(ring.sealing_key().is_err());

        ring.unlock(Secret::from("pw"), k);
        assert!(ring.is_unlocked());
        assert_eq!(ring.sealing_key().unwrap().spec(), spec);
        assert!(ring.key_for(&info).is_ok());
        // Another salt with the same password: derived once, then cached.
        assert!(ring.key_for(&other.info()).is_ok());
        assert!(ring.cached(&other.info()).is_some());
        // A note with another password.
        let err = ring.key_for(&foreign.info()).unwrap_err();
        assert!(err.to_string().contains("different password"));
        let err = ring.key_for(&foreign.info()).unwrap_err();
        assert!(
            err.to_string().contains("different password"),
            "still, from the cache"
        );
        // …until its own password is given.
        let own = LockKey::derive(b"other password", foreign.spec).unwrap();
        ring.remember(own);
        assert!(ring.key_for(&foreign.info()).is_ok());

        // Idle timeout.
        let (t0, w0) = (Instant::now(), SystemTime::now());
        let almost = IDLE_TIMEOUT - Duration::from_secs(1);
        ring.touch_at(t0, w0);
        assert!(!ring.expire_if_idle_at(t0 + almost, w0 + almost, IDLE_TIMEOUT));
        assert!(ring.is_unlocked());
        // Activity restarts the timer.
        ring.touch_at(t0 + almost, w0 + almost);
        assert!(!ring.expire_if_idle_at(t0 + IDLE_TIMEOUT, w0 + IDLE_TIMEOUT, IDLE_TIMEOUT));
        assert!(ring.expire_if_idle_at(
            t0 + almost + IDLE_TIMEOUT,
            w0 + almost + IDLE_TIMEOUT,
            IDLE_TIMEOUT
        ));
        assert!(!ring.is_unlocked() && !ring.is_active());
        assert!(ring.key_for(&info).is_err());
        assert!(
            !ring.expire_if_idle_at(t0 + IDLE_TIMEOUT * 3, w0 + IDLE_TIMEOUT * 3, IDLE_TIMEOUT),
            "already locked"
        );
        // A phone that slept: the monotonic clock barely moved, the wall clock did.
        let mut ring = KeyRing::unlocked(Secret::from("pw"), key("pw"));
        ring.touch_at(t0, w0);
        assert!(ring.expire_if_idle_at(
            t0 + Duration::from_secs(5),
            w0 + IDLE_TIMEOUT,
            IDLE_TIMEOUT
        ));
        // A ring with keys for single notes only also expires.
        let mut ring = KeyRing::new();
        ring.remember(key("pw"));
        assert!(ring.is_active() && !ring.is_unlocked());
        assert!(ring.expire_if_idle_at(
            Instant::now() + IDLE_TIMEOUT,
            SystemTime::now() + IDLE_TIMEOUT,
            IDLE_TIMEOUT
        ));
        assert!(!ring.is_active());
        // Read-only rings derive keys but can't lock new notes.
        let mut reader = KeyRing::for_reading(Secret::from("pw"));
        assert!(reader.key_for(&other.info()).is_ok());
        assert!(reader.sealing_key().is_err());
    }
}
