//! Thin wrapper around an `object_store` backend: key prefix, conditional
//! writes when the backend has them, and friendly error messages.
//!
//! Only the core `ObjectStore` methods are used (their futures are `Send`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use object_store::path::Path;
use object_store::{
    BackoffConfig, ClientOptions, GetOptions, ObjectMeta, ObjectStore, PutMode, PutOptions,
    PutPayload, PutResult, RetryConfig,
};

use super::BackendConfig;
use crate::{Error, Result};

pub struct Got {
    pub bytes: Vec<u8>,
    pub e_tag: Option<String>,
    pub version: Option<String>,
    pub last_modified: DateTime<Utc>,
}

pub enum Fetch {
    NotModified,
    Missing,
    /// Bigger than the caller's limit: not downloaded (or download stopped).
    TooBig,
    Got(Got),
}

/// Why a conditional write was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// `PutMode::Create` and something is already there.
    Exists,
    /// `PutMode::Update` and the object changed since it was read.
    Changed,
}

pub struct Remote {
    store: Arc<dyn ObjectStore>,
    prefix: String,
    cas: AtomicBool,
    pub kind: &'static str,
    /// WebDAV: a store for the parent folder plus the base folder's name, used
    /// to create the base folder (object_store can't MKCOL its own root).
    base_parent: Option<(Arc<dyn ObjectStore>, String)>,
    base_ready: tokio::sync::Mutex<bool>,
    /// Held while reading a body bigger than [`BIG_BODY`].
    big: tokio::sync::Mutex<()>,
}

/// Bodies above this size are downloaded one at a time.
const BIG_BODY: usize = 16 * 1024 * 1024;

/// Pauses before trying an upload again after a folder race: about 1.6 s in
/// all, then the error is reported (and the next sync tries again).
const FOLDER_RACE_WAITS_MS: [u64; 4] = [50, 150, 400, 1000];

/// WebDAV: an upload into a folder that doesn't exist yet makes the store
/// create it (MKCOL). When several uploads into the same new folder run in
/// parallel (the first sync), their MKCOLs collide: servers that lock each
/// request briefly (Go's x/net/webdav, used by rclone) answer 423 Locked, and
/// others 405 (the folder exists by now). Trying the upload again shortly
/// after succeeds.
fn folder_race(e: &object_store::Error) -> bool {
    let text = source_chain(e)
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    text.contains("423 Locked")
        || (text.contains("MKCOL")
            && (text.contains("405 Method Not Allowed") || text.contains("409 Conflict")))
}

impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Remote({}, prefix {:?})", self.kind, self.prefix)
    }
}

fn retry_config() -> RetryConfig {
    // Fail fast when offline instead of object_store's default of 3 minutes.
    RetryConfig {
        backoff: BackoffConfig::default(),
        max_retries: 3,
        retry_timeout: Duration::from_secs(20),
    }
}

fn client_options(url: &str) -> Result<ClientOptions> {
    #[allow(unused_mut)]
    let mut o = ClientOptions::new()
        .with_timeout(Duration::from_secs(120))
        .with_connect_timeout(Duration::from_secs(15))
        .with_allow_http(url.trim_start().to_ascii_lowercase().starts_with("http://"))
        .with_content_type_for_suffix("md", "text/markdown; charset=utf-8")
        .with_content_type_for_suffix("json", "application/json");
    #[cfg(target_os = "android")]
    {
        o = o.with_no_system_certificates(true);
        for der in webpki_root_certs::TLS_SERVER_ROOT_CERTS {
            let cert = object_store::Certificate::from_der(der.as_ref())
                .map_err(|e| Error::Other(format!("bad built-in certificate: {e}")))?;
            o = o.with_root_certificate(cert);
        }
    }
    Ok(o)
}

/// Uses rustls' `ring` provider for every HTTPS connection (no-op if the app
/// already installed a provider).
fn install_tls_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Accepts what people paste: with or without `https://`, and with the bucket
/// appended (the Cloudflare dashboard shows `https://<account>.r2.cloudflarestorage.com/<bucket>`).
pub fn normalize_s3(endpoint: &str, bucket: &str) -> (String, String) {
    let mut ep = endpoint.trim().trim_end_matches('/').to_string();
    if !ep.is_empty() && !ep.contains("://") {
        ep = format!("https://{ep}");
    }
    let mut bucket = bucket.trim().trim_matches('/').to_string();
    if let Some(scheme_end) = ep.find("://").map(|i| i + 3)
        && let Some(slash) = ep[scheme_end..].find('/')
    {
        let path = ep[scheme_end + slash + 1..].trim_matches('/').to_string();
        ep.truncate(scheme_end + slash);
        let first = path.split('/').next().unwrap_or("").to_string();
        if bucket.is_empty() {
            bucket = first;
        }
    }
    (ep, bucket)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn basic_auth(user: &str, pass: &str) -> String {
    use base64::Engine;
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"))
    )
}

impl Remote {
    pub fn new(backend: &BackendConfig) -> Result<Remote> {
        let bad = |e: object_store::Error| Error::Invalid(format!("invalid sync settings: {e}"));
        let mut base_parent = None;
        let (store, prefix, cas, kind): (Arc<dyn ObjectStore>, String, bool, &'static str) =
            match backend {
                BackendConfig::S3 {
                    endpoint,
                    bucket,
                    region,
                    access_key,
                    secret_key,
                    prefix,
                } => {
                    install_tls_provider();
                    let (endpoint, bucket) = normalize_s3(endpoint, bucket);
                    if endpoint.is_empty() || bucket.is_empty() {
                        return Err(Error::Invalid(
                            "Enter the endpoint URL and the bucket name.".into(),
                        ));
                    }
                    let region = if region.trim().is_empty() {
                        "auto"
                    } else {
                        region.trim()
                    };
                    let store = object_store::aws::AmazonS3Builder::new()
                        .with_endpoint(&endpoint)
                        .with_bucket_name(&bucket)
                        .with_region(region)
                        .with_access_key_id(access_key.trim())
                        .with_secret_access_key(secret_key.trim())
                        .with_virtual_hosted_style_request(false)
                        .with_conditional_put(object_store::aws::S3ConditionalPut::ETagMatch)
                        .with_client_options(client_options(&endpoint)?)
                        .with_retry(retry_config())
                        .build()
                        .map_err(bad)?;
                    (Arc::new(store), prefix.clone(), true, "S3")
                }
                BackendConfig::WebDav {
                    url,
                    username,
                    password,
                } => {
                    install_tls_provider();
                    let url = url.trim();
                    if url.is_empty() {
                        return Err(Error::Invalid("Enter the WebDAV URL.".into()));
                    }
                    let url = if url.contains("://") {
                        url.to_string()
                    } else {
                        format!("https://{url}")
                    };
                    // object_store appends path segments, so no trailing slash (unless it's the root).
                    let url = match url
                        .find("://")
                        .map(|i| i + 3)
                        .and_then(|s| url[s..].find('/').map(|p| s + p))
                    {
                        Some(path_start) if url.len() > path_start + 1 => {
                            url.trim_end_matches('/').to_string()
                        }
                        _ => url,
                    };
                    let mut opts = client_options(&url)?;
                    if !username.is_empty() || !password.is_empty() {
                        let mut v =
                            object_store::HeaderValue::from_str(&basic_auth(username, password))
                                .map_err(|_| {
                                    Error::Invalid(
                                "the username or password contains characters that can't be sent"
                                    .into(),
                            )
                                })?;
                        v.set_sensitive(true);
                        let mut headers = object_store::HeaderMap::new();
                        headers.insert("authorization", v);
                        opts = opts.with_default_headers(headers);
                    }
                    if let Some(scheme_end) = url.find("://").map(|i| i + 3)
                        && let Some((parent, name)) = url[scheme_end..].rsplit_once('/')
                        && !name.is_empty()
                    {
                        let parent_url = format!("{}{parent}", &url[..scheme_end]);
                        let parent_store = object_store::http::HttpBuilder::new()
                            .with_url(parent_url)
                            .with_client_options(opts.clone())
                            .with_retry(retry_config())
                            .build()
                            .map_err(bad)?;
                        let name = percent_decode(name);
                        base_parent = Some((Arc::new(parent_store) as Arc<dyn ObjectStore>, name));
                    }
                    let store = object_store::http::HttpBuilder::new()
                        .with_url(url)
                        .with_client_options(opts)
                        .with_retry(retry_config())
                        .build()
                        .map_err(bad)?;
                    (Arc::new(store), String::new(), false, "WebDAV")
                }
                BackendConfig::Memory(m) => (
                    m.clone() as Arc<dyn ObjectStore>,
                    String::new(),
                    true,
                    "memory",
                ),
                BackendConfig::Local(dir) => {
                    std::fs::create_dir_all(dir)?;
                    let store =
                        object_store::local::LocalFileSystem::new_with_prefix(dir).map_err(bad)?;
                    (Arc::new(store), String::new(), false, "folder")
                }
                BackendConfig::Custom {
                    store,
                    conditional_writes,
                } => (store.clone(), String::new(), *conditional_writes, "custom"),
            };
        let prefix = prefix
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        Ok(Remote {
            store,
            prefix,
            cas: AtomicBool::new(cas),
            kind,
            base_parent,
            base_ready: tokio::sync::Mutex::new(false),
            big: tokio::sync::Mutex::new(()),
        })
    }

    /// WebDAV: creates the configured folder (and its parents) if it doesn't
    /// exist yet. Returns whether it exists now (so a failed write is worth retrying).
    async fn ensure_base(&self) -> bool {
        let Some((parent, name)) = &self.base_parent else {
            return false;
        };
        // Concurrent uploads that all failed wait for one attempt.
        let mut ready = self.base_ready.lock().await;
        if *ready {
            return true;
        }
        let Ok(probe) = Path::parse(format!("{name}/.notter-folder-check")) else {
            return false;
        };
        // A PUT into the folder makes object_store create the missing folders.
        let made = parent
            .put_opts(&probe, PutPayload::from(Vec::new()), PutOptions::default())
            .await
            .is_ok();
        let _ = parent
            .delete_stream(futures_util::stream::once(async move { Ok(probe) }).boxed())
            .collect::<Vec<_>>()
            .await;
        *ready = made;
        made
    }

    async fn put_plain(&self, path: &Path, bytes: Vec<u8>) -> Result<PutResult> {
        self.put_retrying(path, &PutPayload::from(bytes), PutOptions::default())
            .await
            .map_err(|e| store_error(e, "uploading"))
    }

    /// A PUT, tried again a few times (briefly) when it lost a race with a
    /// parallel upload creating the same folder (see [`folder_race`]).
    async fn put_retrying(
        &self,
        path: &Path,
        payload: &PutPayload,
        opts: PutOptions,
    ) -> object_store::Result<PutResult> {
        let mut waits = FOLDER_RACE_WAITS_MS.iter();
        loop {
            match self
                .store
                .put_opts(path, payload.clone(), opts.clone())
                .await
            {
                Err(e) if folder_race(&e) => match waits.next() {
                    Some(ms) => {
                        // A little different per file, so parallel uploads spread out.
                        let jitter =
                            u64::from(blake3::hash(path.as_ref().as_bytes()).as_bytes()[0]) % 50;
                        tokio::time::sleep(Duration::from_millis(ms + jitter)).await;
                    }
                    None => return Err(e),
                },
                r => return r,
            }
        }
    }

    /// Whether conditional writes (If-Match / If-None-Match) are used.
    pub fn cas(&self) -> bool {
        self.cas.load(Ordering::Relaxed)
    }

    /// Whether "a.md" and "A.md" may be the same object (file-system backed storage).
    pub fn case_insensitive(&self) -> bool {
        matches!(self.kind, "WebDAV" | "folder")
    }

    fn path(&self, key: &str) -> Result<Path> {
        let full = if self.prefix.is_empty() {
            key.to_string()
        } else {
            format!("{}/{key}", self.prefix)
        };
        Path::parse(&full).map_err(|e| Error::Invalid(format!("can't store {key:?} remotely: {e}")))
    }

    /// Whether the storage can take `key` as a name (no `.`/`..` or empty
    /// parts, no control characters).
    pub fn valid_key(&self, key: &str) -> bool {
        self.path(key).is_ok()
    }

    /// GET of at most `limit` bytes; a bigger object is an error.
    pub async fn get(&self, key: &str, limit: usize) -> Result<Option<Got>> {
        match self.fetch(key, None, limit).await? {
            Fetch::Got(g) => Ok(Some(g)),
            Fetch::TooBig => Err(too_big(key, limit)),
            Fetch::Missing | Fetch::NotModified => Ok(None),
        }
    }

    /// GET, optionally only if the ETag differs from `if_none_match`. Reads at
    /// most `limit` bytes: checked against the announced size first, then while
    /// reading, so a server that lies about the size can't fill the memory.
    pub async fn fetch(
        &self,
        key: &str,
        if_none_match: Option<&str>,
        limit: usize,
    ) -> Result<Fetch> {
        let path = self.path(key)?;
        let opts = GetOptions {
            if_none_match: if_none_match.map(str::to_string),
            ..Default::default()
        };
        let res = match self.store.get_opts(&path, opts).await {
            Ok(r) => r,
            Err(object_store::Error::NotFound { .. }) => return Ok(Fetch::Missing),
            Err(object_store::Error::NotModified { .. }) => return Ok(Fetch::NotModified),
            Err(e) => return Err(store_error(e, "downloading")),
        };
        let meta = res.meta.clone();
        if meta.size > limit as u64 {
            return Ok(Fetch::TooBig);
        }
        // Never more than announced either.
        let limit = limit.min(usize::try_from(meta.size).unwrap_or(usize::MAX));
        // Big bodies are read one at a time, so parallel downloads can't add up
        // to several times the limit in memory.
        let _one_big = if limit > BIG_BODY {
            Some(self.big.lock().await)
        } else {
            None
        };
        let mut bytes: Vec<u8> = Vec::with_capacity(limit);
        let mut stream = res.into_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(object_store::Error::NotFound { .. }) => return Ok(Fetch::Missing),
                Err(e) => return Err(store_error(e, "downloading")),
            };
            if bytes.len() + chunk.len() > limit {
                return Ok(Fetch::TooBig);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Fetch::Got(Got {
            bytes,
            e_tag: meta.e_tag,
            version: meta.version,
            last_modified: meta.last_modified,
        }))
    }

    pub async fn head(&self, key: &str) -> Result<Option<ObjectMeta>> {
        let path = self.path(key)?;
        let opts = GetOptions {
            head: true,
            ..Default::default()
        };
        match self.store.get_opts(&path, opts).await {
            Ok(r) => Ok(Some(r.meta)),
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(e) => Err(store_error(e, "checking")),
        }
    }

    /// Writes an object. Conditional modes are downgraded to a plain overwrite
    /// on backends without conditional writes.
    pub async fn put(
        &self,
        key: &str,
        bytes: Vec<u8>,
        mode: PutMode,
    ) -> Result<std::result::Result<PutResult, Refused>> {
        let path = self.path(key)?;
        let mode = if self.cas() { mode } else { PutMode::Overwrite };
        let conditional = mode != PutMode::Overwrite;
        let opts = PutOptions {
            mode: mode.clone(),
            ..Default::default()
        };
        let payload = PutPayload::from(bytes.clone());
        match self.put_retrying(&path, &payload, opts).await {
            Ok(r) => Ok(Ok(r)),
            Err(object_store::Error::AlreadyExists { .. }) if conditional => {
                Ok(Err(Refused::Exists))
            }
            Err(object_store::Error::Precondition { .. }) if conditional => Ok(Err(match mode {
                PutMode::Create => Refused::Exists,
                _ => Refused::Changed,
            })),
            Err(e)
                if conditional
                    && (matches!(e, object_store::Error::NotImplemented { .. })
                        || e.to_string().contains("501 Not Implemented")) =>
            {
                // The backend can't do conditional writes after all: overwrite from now on.
                self.cas.store(false, Ordering::Relaxed);
                Ok(Ok(self.put_plain(&path, bytes).await?))
            }
            Err(
                e @ (object_store::Error::AlreadyExists { .. }
                | object_store::Error::NotFound { .. }),
            ) if !conditional => {
                // WebDAV: the configured folder may not exist yet.
                if self.ensure_base().await {
                    return Ok(Ok(self.put_plain(&path, bytes).await?));
                }
                Err(store_error(e, "uploading"))
            }
            Err(e) => Err(store_error(e, "uploading")),
        }
    }

    /// Deletes an object; a missing object is fine.
    pub async fn delete(&self, key: &str) -> Result<()> {
        let path = self.path(key)?;
        let mut results = self
            .store
            .delete_stream(futures_util::stream::once(async move { Ok(path) }).boxed());
        while let Some(r) = results.next().await {
            match r {
                Ok(_) | Err(object_store::Error::NotFound { .. }) => {}
                Err(e) => return Err(store_error(e, "deleting")),
            }
        }
        Ok(())
    }

    /// Lists one level under `dir` (used by the connection test).
    pub async fn list_dir(&self, dir: &str) -> Result<()> {
        let path = self.path(dir)?;
        match self.store.list_with_delimiter(Some(&path)).await {
            Ok(_) => Ok(()),
            // A folder that doesn't exist yet is fine; a missing bucket isn't.
            Err(e @ object_store::Error::NotFound { .. })
                if !e.to_string().contains("NoSuchBucket") =>
            {
                Ok(())
            }
            Err(e) => Err(store_error(e, "listing")),
        }
    }
}

/// The error for an object over its size limit.
pub fn too_big(key: &str, limit: usize) -> Error {
    let what = if key.ends_with("manifest.json") || key.ends_with("manifest.enc") {
        "the index of your notes"
    } else if key.ends_with("crypto.json") {
        "the encryption settings"
    } else {
        "a file"
    };
    Error::Remote(format!(
        "The sync storage sent {what} that is far too big (over {} MB), so sync stopped to protect this device. Check that the sync settings point at your own storage.",
        limit.div_ceil(1024 * 1024)
    ))
}

fn source_chain<'a>(
    e: &'a (dyn std::error::Error + 'static),
) -> impl Iterator<Item = &'a (dyn std::error::Error + 'static)> {
    std::iter::successors(Some(e), |e| e.source())
}

/// The TLS failure (bad certificate, …) somewhere in the chain, if any. rustls
/// errors usually travel inside nested `io::Error`s, whose `source()` skips them.
fn tls_error(e: &(dyn std::error::Error + 'static)) -> Option<String> {
    source_chain(e).find_map(|s| {
        let mut cur: &(dyn std::error::Error + 'static) = s;
        loop {
            if let Some(t) = cur.downcast_ref::<rustls::Error>() {
                return Some(t.to_string());
            }
            cur = cur
                .downcast_ref::<std::io::Error>()
                .and_then(|io| io.get_ref())?;
        }
    })
}

fn is_offline(e: &(dyn std::error::Error + 'static)) -> bool {
    tls_error(e).is_none()
        && source_chain(e).any(|s| {
            if let Some(h) = s.downcast_ref::<object_store::client::HttpError>() {
                use object_store::client::HttpErrorKind as K;
                return matches!(h.kind(), K::Connect | K::Timeout | K::Interrupted);
            }
            if let Some(r) = s.downcast_ref::<reqwest::Error>() {
                return r.is_connect() || r.is_timeout();
            }
            false
        })
}

/// Turns a storage error into a message the app can show.
pub fn store_error(e: object_store::Error, what: &str) -> Error {
    let text = e.to_string();
    let has = |needle: &str| text.contains(needle);
    if has("SignatureDoesNotMatch") || has("InvalidAccessKeyId") || has("InvalidAccessKey") {
        return Error::Auth("The access key ID or secret access key is wrong.".into());
    }
    match &e {
        object_store::Error::Unauthenticated { .. } => {
            return Error::Auth(
                "The sync storage didn't accept the login. Check the access key and secret (S3) or the username and password (WebDAV)."
                    .into(),
            );
        }
        object_store::Error::PermissionDenied { .. } => {
            return Error::Auth(
                "Access denied by the sync storage: check that the key / account may read and write this bucket or folder."
                    .into(),
            );
        }
        _ => {}
    }
    if has("NoSuchBucket") {
        return Error::Remote(
            "The bucket doesn't exist. Check the bucket name (and the account ID in the endpoint)."
                .into(),
        );
    }
    if is_offline(&e) {
        return Error::Offline(format!("Can't reach the sync storage (offline?): {text}"));
    }
    if let Some(tls) = tls_error(&e) {
        return Error::Remote(format!(
            "Secure connection to the sync storage failed: {tls}"
        ));
    }
    Error::Remote(format!("Sync storage error while {what}: {text}"))
}

/// The error for a download bigger than it may be.
fn too_big_download(max_bytes: u64) -> Error {
    Error::Other(format!(
        "the download is bigger than expected (more than {max_bytes} bytes), so it was stopped"
    ))
}

/// Downloads a file over HTTPS (follows redirects, e.g. GitHub release
/// downloads), using the same TLS setup as sync (works on desktop and
/// Android). Stops with an error once more than `max_bytes` arrive, so a
/// hostile server can't use up the memory.
pub async fn http_get_bytes(base_url: &str, path: &str, max_bytes: u64) -> Result<Vec<u8>> {
    use object_store::ObjectStoreExt;
    install_tls_provider();
    let store = object_store::http::HttpBuilder::new()
        .with_url(base_url)
        .with_client_options(client_options(base_url)?)
        .with_retry(retry_config())
        .build()
        .map_err(|e| store_error(e, "download"))?;
    let got = store
        .get(&Path::from(path))
        .await
        .map_err(|e| store_error(e, "download"))?;
    if got.meta.size > max_bytes {
        return Err(too_big_download(max_bytes));
    }
    let mut out = Vec::with_capacity(got.meta.size as usize);
    let mut stream = got.into_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| store_error(e, "download"))?;
        if (out.len() + chunk.len()) as u64 > max_bytes {
            return Err(too_big_download(max_bytes));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Downloads a whole file from an `https://` URL with a plain GET (follows
/// redirects, retries briefly). Unlike [`http_get_bytes`] it doesn't need a
/// `Content-Length` header, which CDNs such as jsDelivr sometimes leave out
/// when they stream a large file. Same TLS setup as sync. Stops with an error
/// once more than `max_bytes` arrive.
pub async fn http_download(url: &str, max_bytes: u64) -> Result<Vec<u8>> {
    install_tls_provider();
    if !url.starts_with("https://") {
        return Err(Error::Invalid(format!("not an https:// URL: {url}")));
    }
    #[allow(unused_mut)]
    let mut builder = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(300))
        .connect_timeout(Duration::from_secs(15))
        .user_agent("notter");
    #[cfg(target_os = "android")]
    {
        let certs = webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .map(|der| reqwest::tls::Certificate::from_der(der.as_ref()))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| Error::Other(format!("bad built-in certificate: {e}")))?;
        builder = builder.tls_certs_only(certs);
    }
    let client = builder
        .build()
        .map_err(|e| Error::Other(format!("download: {e}")))?;
    let mut last = String::new();
    for attempt in 0..3u64 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(800 * attempt)).await;
        }
        let response = match client.get(url).send().await {
            Ok(r) => r,
            Err(e) => {
                last = e.to_string();
                continue;
            }
        };
        let status = response.status();
        if status.is_server_error() || status.as_u16() == 429 {
            last = format!("the server answered {status}");
            continue;
        }
        if !status.is_success() {
            return Err(Error::Other(format!("the server answered {status}")));
        }
        if response.content_length().is_some_and(|n| n > max_bytes) {
            return Err(too_big_download(max_bytes));
        }
        let mut response = response;
        let mut out = Vec::new();
        let read = loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if (out.len() + chunk.len()) as u64 > max_bytes {
                        return Err(too_big_download(max_bytes));
                    }
                    out.extend_from_slice(&chunk);
                }
                Ok(None) => break Ok(()),
                Err(e) => break Err(e),
            }
        };
        match read {
            Ok(()) => return Ok(out),
            Err(e) => last = e.to_string(),
        }
    }
    Err(Error::Other(last))
}

/// Downloads a small text resource over HTTPS (e.g. daily exchange rates),
/// at most 4 MB.
pub async fn http_get_text(base_url: &str, path: &str) -> Result<String> {
    let bytes = http_get_bytes(base_url, path, 4 * 1024 * 1024).await?;
    String::from_utf8(bytes).map_err(|e| Error::Other(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::stream::BoxStream;
    use object_store::memory::InMemory;
    use object_store::{CopyOptions, GetResult, ListResult, MultipartUpload, PutMultipartOptions};
    use std::sync::atomic::AtomicUsize;

    /// Like a WebDAV server busy with parallel uploads: the first `busy` PUTs
    /// fail with `error`.
    #[derive(Debug)]
    struct Busy {
        inner: InMemory,
        busy: AtomicUsize,
        error: &'static str,
        puts: AtomicUsize,
    }

    impl std::fmt::Display for Busy {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Busy")
        }
    }

    #[async_trait::async_trait]
    impl ObjectStore for Busy {
        async fn put_opts(
            &self,
            location: &Path,
            payload: PutPayload,
            opts: PutOptions,
        ) -> object_store::Result<PutResult> {
            self.puts.fetch_add(1, Ordering::SeqCst);
            let busy = self.busy.load(Ordering::SeqCst);
            if busy > 0 {
                // (One upload at a time in these tests.)
                self.busy.store(busy - 1, Ordering::SeqCst);
                return Err(object_store::Error::Generic {
                    store: "HTTP",
                    source: self.error.into(),
                });
            }
            self.inner.put_opts(location, payload, opts).await
        }
        async fn put_multipart_opts(
            &self,
            location: &Path,
            opts: PutMultipartOptions,
        ) -> object_store::Result<Box<dyn MultipartUpload>> {
            self.inner.put_multipart_opts(location, opts).await
        }
        async fn get_opts(
            &self,
            location: &Path,
            options: GetOptions,
        ) -> object_store::Result<GetResult> {
            self.inner.get_opts(location, options).await
        }
        fn delete_stream(
            &self,
            locations: BoxStream<'static, object_store::Result<Path>>,
        ) -> BoxStream<'static, object_store::Result<Path>> {
            self.inner.delete_stream(locations)
        }
        fn list(
            &self,
            prefix: Option<&Path>,
        ) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
            self.inner.list(prefix)
        }
        async fn list_with_delimiter(
            &self,
            prefix: Option<&Path>,
        ) -> object_store::Result<ListResult> {
            self.inner.list_with_delimiter(prefix).await
        }
        async fn copy_opts(
            &self,
            from: &Path,
            to: &Path,
            options: CopyOptions,
        ) -> object_store::Result<()> {
            self.inner.copy_opts(from, to, options).await
        }
    }

    const LOCKED: &str = "Error performing MKCOL http://10.0.2.2:8091/notes/.notter/e in 2ms - Server returned non-2xx status code: 423 Locked: Locked";

    fn remote(busy: usize, error: &'static str) -> (Arc<Busy>, Remote) {
        let store = Arc::new(Busy {
            inner: InMemory::new(),
            busy: AtomicUsize::new(busy),
            error,
            puts: AtomicUsize::new(0),
        });
        let r = Remote::new(&BackendConfig::Custom {
            store: store.clone(),
            conditional_writes: false,
        })
        .unwrap();
        (store, r)
    }

    #[tokio::test]
    async fn uploads_try_again_when_a_parallel_upload_is_creating_the_folder() {
        // 423 Locked from the folder creation, twice: the third try works.
        let (store, r) = remote(2, LOCKED);
        let res = r
            .put(".notter/e/N1", b"x".to_vec(), PutMode::Overwrite)
            .await
            .unwrap();
        assert!(res.is_ok());
        assert_eq!(store.puts.load(Ordering::SeqCst), 3);
        assert_eq!(
            r.get(".notter/e/N1", 10).await.unwrap().unwrap().bytes,
            b"x"
        );

        // "Exists now" (405 on MKCOL) is the same race.
        let (store, r) = remote(
            1,
            "Error performing MKCOL http://nas/dav/.notter/e - Server returned non-2xx status code: 405 Method Not Allowed: ",
        );
        r.put(".notter/e/N2", b"y".to_vec(), PutMode::Overwrite)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(store.puts.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn folder_race_retries_are_bounded_and_other_errors_are_not_retried() {
        // Still locked after every retry: an error after a short while.
        let (store, r) = remote(usize::MAX, LOCKED);
        let started = std::time::Instant::now();
        let err = r
            .put(".notter/e/N1", b"x".to_vec(), PutMode::Overwrite)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("423"), "{err}");
        assert_eq!(
            store.puts.load(Ordering::SeqCst),
            1 + FOLDER_RACE_WAITS_MS.len()
        );
        assert!(started.elapsed() < Duration::from_secs(5));

        // Any other failure is reported right away.
        let (store, r) = remote(
            1,
            "Error performing PUT http://nas/dav/a.md - Server returned non-2xx status code: 507 Insufficient Storage: ",
        );
        assert!(
            r.put("a.md", b"x".to_vec(), PutMode::Overwrite)
                .await
                .is_err()
        );
        assert_eq!(store.puts.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn s3_endpoint_normalisation() {
        assert_eq!(
            normalize_s3("abc.r2.cloudflarestorage.com/", "notes"),
            (
                "https://abc.r2.cloudflarestorage.com".into(),
                "notes".into()
            )
        );
        assert_eq!(
            normalize_s3("https://abc.r2.cloudflarestorage.com/my-bucket", ""),
            (
                "https://abc.r2.cloudflarestorage.com".into(),
                "my-bucket".into()
            )
        );
        assert_eq!(
            normalize_s3("http://localhost:9000", "b"),
            ("http://localhost:9000".into(), "b".into())
        );
    }
}
