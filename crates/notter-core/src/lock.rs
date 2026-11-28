//! Password-locked notes.
//!
//! A locked note stays a Markdown file. Its front matter and its first line
//! (the title) stay readable; everything else is encrypted:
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
//! v1
//! AQEATAAAAgAAAAEAAAAbV1dpcm9uIHdhcyBoZXJlIGFuZCB0aGlzIGlzIGFuIGV4YW1wbGUgcGF5
//! …
//! ~~~
//! ```
//!
//! The base64 lines (76 characters wide) hold one binary payload:
//!
//! ```text
//! header = format (1 byte, = 1) | kdf (1 byte, 1 = Argon2id v1.3)
//!        | m_cost u32 LE (KiB) | t_cost u32 LE | p_cost u32 LE
//!        | salt (16) | key created (i64 LE, ms) | password check (16)
//!        | id length (1) | note id (UTF-8)
//! payload = header | nonce (24) | XChaCha20-Poly1305 ciphertext + tag
//! ```
//!
//! * master key = Argon2id(password, salt, m, t, p), 32 bytes;
//! * encryption key and password check are derived from it with BLAKE3
//!   (`derive_key`, separate contexts), so a wrong password ([`Error::Auth`])
//!   can be told apart from a damaged payload ([`Error::Invalid`]);
//! * associated data = a fixed prefix + the whole header, so nothing in the
//!   header (salt, parameters, note id) can be changed without detection;
//! * the plaintext is the full original body (first line included), with
//!   attachment links written as seen from the top-level folder, so moving
//!   the note between folders doesn't break its images.
//!
//! The note id in the header is the note the payload was written for. A copy
//! of a locked file (a sync conflict copy, a file duplicated by hand) gets a
//! new id but stays readable, and is bound to its own id on its next save.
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

const FENCE_OPEN: &str = "~~~notter-locked";
const FENCE_CLOSE: &str = "~~~";
const TEXT_VERSION: &str = "v1";
const FORMAT_VERSION: u8 = 1;
const KDF_ARGON2ID: u8 = 1;
pub const SALT_LEN: usize = 16;
const CHECK_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
/// format + kdf + m + t + p + salt + created + check + id length.
const FIXED_HEADER_LEN: usize = 1 + 1 + 4 + 4 + 4 + SALT_LEN + 8 + CHECK_LEN + 1;
const LINE_WIDTH: usize = 76;
const AAD_PREFIX: &[u8] = b"notter-locked-note-v1\0";
const ENC_CONTEXT: &str = "notter 2026-11-28 locked note v1 encryption key";
const CHECK_CONTEXT: &str = "notter 2026-11-28 locked note v1 password check";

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
    /// well under a second even on an older phone.
    pub const DEFAULT: KdfParams = KdfParams {
        m_cost: 19_456,
        t_cost: 2,
        p_cost: 1,
    };

    /// Refuses parameters a damaged or tampered file could use to exhaust
    /// memory or time (more than 256 MiB, more than 16 passes or lanes).
    fn validate(&self) -> Result<()> {
        let ok = (1..=16).contains(&self.t_cost)
            && (1..=16).contains(&self.p_cost)
            && self.m_cost >= 8 * self.p_cost
            && self.m_cost <= 256 * 1024;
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
    header: Vec<u8>,
    nonce: [u8; NONCE_LEN],
    ct: Vec<u8>,
}

fn encode_header(key: &KeyInfo, note_id: &str) -> Result<Vec<u8>> {
    let id = note_id.as_bytes();
    if id.len() > 255 {
        return Err(Error::Invalid("note id too long".into()));
    }
    let p = key.spec.params;
    let mut h = Vec::with_capacity(FIXED_HEADER_LEN + id.len());
    h.push(FORMAT_VERSION);
    h.push(KDF_ARGON2ID);
    h.extend_from_slice(&p.m_cost.to_le_bytes());
    h.extend_from_slice(&p.t_cost.to_le_bytes());
    h.extend_from_slice(&p.p_cost.to_le_bytes());
    h.extend_from_slice(&key.spec.salt);
    h.extend_from_slice(&key.spec.created.to_le_bytes());
    h.extend_from_slice(&key.check);
    h.push(id.len() as u8);
    h.extend_from_slice(id);
    Ok(h)
}

fn aad(header: &[u8]) -> Vec<u8> {
    let mut a = Vec::with_capacity(AAD_PREFIX.len() + header.len());
    a.extend_from_slice(AAD_PREFIX);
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
        if data[0] != FORMAT_VERSION || data[1] != KDF_ARGON2ID {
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
        let id_len = data[54] as usize;
        let header_len = FIXED_HEADER_LEN + id_len;
        if data.len() < header_len + NONCE_LEN + TAG_LEN {
            return Err(damaged());
        }
        let note_id = std::str::from_utf8(&data[FIXED_HEADER_LEN..header_len])
            .map_err(|_| damaged())?
            .to_string();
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

    /// The text between the fences: `v1` and the base64 lines (no trailing newline).
    pub fn to_text(&self) -> String {
        let encoded = b64().encode(self.to_bytes());
        let mut out = String::with_capacity(encoded.len() + encoded.len() / LINE_WIDTH + 4);
        out.push_str(TEXT_VERSION);
        for chunk in encoded.as_bytes().chunks(LINE_WIDTH) {
            out.push('\n');
            out.push_str(std::str::from_utf8(chunk).expect("base64 is ASCII"));
        }
        out
    }

    pub fn from_text(text: &str) -> Result<Sealed> {
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        match lines.next() {
            Some(TEXT_VERSION) => {}
            Some(v) if v.starts_with('v') && v.len() <= 4 => return Err(too_new()),
            _ => return Err(damaged()),
        }
        let encoded: String = lines.collect();
        let data = b64().decode(encoded.as_bytes()).map_err(|_| damaged())?;
        Sealed::from_bytes(&data)
    }
}

/// Encrypts `plaintext` for note `note_id` with a fresh random nonce.
pub fn seal(key: &LockKey, note_id: &str, plaintext: &str) -> Result<Sealed> {
    let info = key.info();
    let header = encode_header(&info, note_id)?;
    let nonce: [u8; NONCE_LEN] = random_bytes()?;
    let ct = key
        .aead()
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plaintext.as_bytes(),
                aad: &aad(&header),
            },
        )
        .map_err(|_| Error::Other("encryption failed".into()))?;
    Ok(Sealed {
        key: info,
        note_id: note_id.to_string(),
        header,
        nonce,
        ct,
    })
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
                aad: &aad(&sealed.header),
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

/// Puts the visible title line (which may have been renamed outside the app,
/// e.g. a sync conflict copy) into decrypted text, so the rename survives.
pub fn apply_visible_title(plain: &str, visible: &str) -> String {
    let visible = visible.trim_end();
    if visible.trim().is_empty() {
        return plain.to_string();
    }
    match title_line(plain) {
        Some(r) if &plain[r.clone()] == visible => plain.to_string(),
        Some(r) => format!("{}{}{}", &plain[..r.start], visible, &plain[r.end..]),
        None if plain.is_empty() => visible.to_string(),
        None => format!("{visible}\n{plain}"),
    }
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
}

/// How many other keys a typed password is tried against (each costs one Argon2 run).
const MAX_CANDIDATES: usize = 3;

/// Works out whether `password` is the password for locked notes.
///
/// 1. It matches this device's verifier → that key.
/// 2. Otherwise it is tried on the keys of locked notes (`notes`, any order)
///    that are newer than the verifier (all of them if there is no
///    verifier), newest first, `prefer` first if eligible: a password set up
///    or changed on another device replaces this device's one. An older
///    password (or a typo) never does.
///
/// `Ok(None)`: wrong password.
pub fn resolve_password(
    password: &[u8],
    verifier: Option<&KeyInfo>,
    notes: &[KeyInfo],
    prefer: Option<&KeyInfo>,
) -> Result<Option<Resolved>> {
    if let Some(v) = verifier {
        let key = LockKey::derive(password, v.spec)?;
        if key.opens(v) {
            return Ok(Some(Resolved {
                key,
                adopted: false,
            }));
        }
    }
    let newer_than = verifier.map(|v| v.spec.created);
    let eligible = |k: &KeyInfo| {
        newer_than.is_none_or(|t| k.spec.created > t) && verifier.is_none_or(|v| v.spec != k.spec)
    };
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
            return Ok(Some(Resolved { key, adopted: true }));
        }
    }
    Ok(None)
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

impl Session {
    /// `verifier` is what [`Verifier::load`] read from `path`.
    pub fn new(path: impl Into<std::path::PathBuf>, verifier: Option<Verifier>) -> Self {
        Session {
            path: path.into(),
            verifier,
            ring: KeyRing::new(),
            params: KdfParams::DEFAULT,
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
    }

    /// Records locked-note activity.
    pub fn touch(&mut self) {
        self.ring.touch();
    }

    /// Locks after `timeout` without activity. True if it just locked.
    pub fn expire_if_idle(&mut self, timeout: Duration) -> bool {
        self.ring.expire_if_idle(timeout)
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
        if self.verifier.is_some() || has_locked_notes {
            return Err(Error::Invalid(
                "A password for locked notes is already set.".into(),
            ));
        }
        let key = LockKey::generate(password.as_bytes(), self.params)?;
        self.adopt(&key, hint)?;
        self.ring.unlock(password, key);
        Ok(())
    }

    /// Checks a typed password (`notes`: the keys of all locked notes) and
    /// unlocks the session with it. `Ok(false)`: wrong password.
    pub fn unlock(
        &mut self,
        password: &Secret,
        notes: &[KeyInfo],
        prefer: Option<&KeyInfo>,
    ) -> Result<bool> {
        let verifier = self.verifier_info()?;
        if verifier.is_none() && notes.is_empty() {
            return Err(no_password());
        }
        let Some(r) = resolve_password(password.as_bytes(), verifier.as_ref(), notes, prefer)?
        else {
            return Ok(false);
        };
        if r.adopted {
            // No hint: one on file belonged to the replaced password.
            self.adopt(&r.key, "")?;
        }
        self.ring.unlock(password.clone(), r.key);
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
            if self.unlock(pw, &notes(), Some(info))? {
                unlocked_now = true;
            } else if self.try_own(info, pw)? {
                // Not this device's password, but the one this note uses.
                return Ok(false);
            } else {
                return Err(wrong_password());
            }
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
    /// opens, and the new key. Every key is derived before `reencrypt` runs,
    /// so it can hold the library lock without waiting for Argon2.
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
        let verifier = self.verifier_info()?;
        if verifier.is_none() && notes.is_empty() {
            return Err(no_password());
        }
        let Some(r) = resolve_password(old.as_bytes(), verifier.as_ref(), notes, None)? else {
            return Err(Error::Auth("The current password is wrong.".into()));
        };
        let new_key = LockKey::generate(new.as_bytes(), self.params)?;
        let mut old_ring = KeyRing::unlocked(old, r.key);
        let mut new_ring = KeyRing::for_reading(new.clone());
        for info in notes {
            if old_ring.key_for(info).is_err() {
                let _ = new_ring.key_for(info);
            }
        }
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
        self.ring.unlock(new, new_key);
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
        let sealed = seal(&k, "01ABC", BODY).unwrap();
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
        let text = seal(&k, "01ABC", &"x".repeat(500)).unwrap().to_text();
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("v1"));
        let rest: Vec<&str> = lines.collect();
        assert!(rest.len() > 2);
        assert!(rest[..rest.len() - 1].iter().all(|l| l.len() == 76));
        assert!(rest.last().unwrap().len() <= 76);
    }

    #[test]
    fn wrong_password_is_auth() {
        let k = key("right");
        let sealed = seal(&k, "A", BODY).unwrap();
        let wrong = LockKey::derive(b"wrong", sealed.key.spec).unwrap();
        assert!(!wrong.opens(&sealed.key));
        assert!(matches!(open(&wrong, &sealed), Err(Error::Auth(_))));
    }

    #[test]
    fn tampered_payload_is_invalid() {
        let k = key("pw");
        let sealed = seal(&k, "A", BODY).unwrap();
        let bytes = sealed.to_bytes();
        // Flip a byte in the ciphertext, the nonce and the header's note id.
        let header_len = FIXED_HEADER_LEN + 1;
        for at in [
            bytes.len() - 1,
            bytes.len() - 20,
            header_len + 3,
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
            Sealed::from_text("v2\nQUJD")
                .unwrap_err()
                .to_string()
                .contains("newer version")
        );
        let mut newer = bytes.clone();
        newer[0] = 2;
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
        let a = seal(&k, "A", BODY).unwrap();
        let b = seal(&k, "A", BODY).unwrap();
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
        let sealed = seal(&k, "NOTE-A", BODY).unwrap();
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
        let sealed = seal(&k, "A", BODY).unwrap();
        let body = build_body("# Bank details", &sealed);
        assert!(body.starts_with(&format!(
            "# Bank details\n\n{NOTICE}\n\n~~~notter-locked\nv1\n"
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
    fn visible_title_rules() {
        // Same title: unchanged.
        assert_eq!(apply_visible_title(BODY, "# Bank details"), BODY);
        // Renamed outside the app (e.g. a conflict copy): the visible title wins.
        assert_eq!(
            apply_visible_title(BODY, "# Bank details (conflict – Laptop – 2026-11-28)"),
            BODY.replacen(
                "# Bank details",
                "# Bank details (conflict – Laptop – 2026-11-28)",
                1
            )
        );
        // The title isn't the first line of the text.
        assert_eq!(
            apply_visible_title("\n\n# A\nbody\n", "# B"),
            "\n\n# B\nbody\n"
        );
        // No visible title: the text is kept as it is.
        assert_eq!(apply_visible_title(BODY, ""), BODY);
        // No title in the text: the visible one is added.
        assert_eq!(apply_visible_title("", "# T"), "# T");
        assert_eq!(apply_visible_title("\n\n", "# T"), "# T\n\n\n");

        // Conflict copies change the visible line of the locked body.
        let sealed = seal(&key("pw"), "A", BODY).unwrap();
        let body = build_body("# Bank details", &sealed);
        let copy = append_to_visible_title(&body, "(conflict – Phone – 2026-11-28)");
        assert_eq!(
            visible_line(&copy),
            "# Bank details (conflict – Phone – 2026-11-28)"
        );
        assert_eq!(parse_body(&copy).unwrap().sealed, sealed);
        let untitled = build_body("", &sealed);
        let copy = append_to_visible_title(&untitled, "(conflict)");
        assert_eq!(visible_line(&copy), "(conflict)");
        assert_eq!(parse_body(&copy).unwrap().sealed, sealed);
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
        // The device's password.
        let r = resolve_password(b"old", Some(&v), &notes, None)
            .unwrap()
            .unwrap();
        assert!(!r.adopted && r.key.opens(&v));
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
