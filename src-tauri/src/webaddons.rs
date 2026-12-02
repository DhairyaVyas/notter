//! Formulas and Diagrams: optional add-ons that draw LaTeX formulas (KaTeX)
//! and Mermaid diagrams in notes. Downloaded only when the user turns them on
//! (≈ 0.56 MB and ≈ 3.6 MB), so the app itself stays small.
//!
//! Every file has a pinned URL (an exact version on jsDelivr, byte-for-byte the
//! file in the npm package), size and hashes. Files are checked after the
//! download and again every time they're handed to the web view, so only
//! these exact files can ever run.
//!
//! How the web view gets them:
//! - Scripts through the `addon:` URI scheme (`addon://localhost/katex/katex.min.js`,
//!   `http://addon.localhost/…` on Windows and Android). It serves the pinned
//!   `.js` files and nothing else (no other paths, no notes, no folders). The
//!   app's CSP allows scripts from this scheme (`script-src 'self' addon:
//!   http://addon.localhost`); no other rule changed.
//! - KaTeX's stylesheet through `addon_css`, with its fonts inlined as
//!   `data:` URLs, so the existing `style-src 'unsafe-inline'` and
//!   `font-src data:` rules cover it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use base64::Engine;
use notter_core::semantic::ModelFile as PinnedFile;
use serde::Serialize;
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{AppHandle, Emitter, Manager, Runtime, UriSchemeContext, UriSchemeResponder};

use crate::state::AppState;

/// The URI scheme the web view loads add-on scripts from.
pub const SCHEME: &str = "addon";
const STATUS_EVENT: &str = "addons-status";
/// Files downloaded at the same time.
const PARALLEL: usize = 6;

pub struct WebAddon {
    /// Folder name, and the first part of its `addon:` URLs.
    pub id: &'static str,
    /// Shown in Settings.
    pub name: &'static str,
    pub version: &'static str,
    pub license: &'static str,
    pub files: &'static [PinnedFile],
}

pub const KATEX: WebAddon = WebAddon {
    id: "katex",
    name: "Formulas",
    version: "0.19.1",
    license: "MIT",
    files: &KATEX_FILES,
};

pub const MERMAID: WebAddon = WebAddon {
    id: "mermaid",
    name: "Diagrams",
    version: "11.17.2",
    license: "MIT",
    files: &MERMAID_FILES,
};

pub const ADDONS: [&WebAddon; 2] = [&KATEX, &MERMAID];

// Pinned files. jsDelivr serves the npm package's files unchanged; the sizes
// and hashes below were computed from both the npm tarballs
// (registry.npmjs.org/katex/-/katex-0.19.1.tgz, …/mermaid/-/mermaid-11.17.2.tgz)
// and the jsDelivr downloads, which matched. BLAKE3 is what's checked (the app
// already has it); SHA-256 is listed for reference.

pub const KATEX_FILES: [PinnedFile; 22] = [
    PinnedFile {
        name: "katex.min.js",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/katex.min.js",
        size: 273_081,
        blake3: "89efed37ccb0303384ee46cc1ed963fd1694c2ed18d0d86523ccd8545d73900f",
        sha256: "fa140498b8cfc8302cbe5e7cb1bdbc1f952bc38b3fa258ede09e73edbf9a74bc",
    },
    PinnedFile {
        name: "katex.min.css",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/katex.min.css",
        size: 24_793,
        blake3: "86f5f0cd283dc522f9e31cbef1294c1ce8089e904d4b05db65ead88b58f3c707",
        sha256: "00e0b094171b07f58422075f469b4feac2b2f7bce1aeec943c08da4d697f4dcf",
    },
    PinnedFile {
        name: "fonts/KaTeX_AMS-Regular.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_AMS-Regular.woff2",
        size: 28_076,
        blake3: "d6591f77408a0de1a2207f1ee245578658252d909c856b2e89d3e6f8e09d30cb",
        sha256: "0cdd387c9590a1a9f9794560022dbb59654a7d86f187aa0c81495ad42d3a7308",
    },
    PinnedFile {
        name: "fonts/KaTeX_Caligraphic-Bold.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Caligraphic-Bold.woff2",
        size: 6_912,
        blake3: "2e45f8f1356559fbcb01d313bb348c73b1e837a57a6c373a4a0275781d7cb186",
        sha256: "de7701e42cf1f4cf0b766c03fb27977207eee2f4fd5d76fa82188406da43ea4c",
    },
    PinnedFile {
        name: "fonts/KaTeX_Caligraphic-Regular.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Caligraphic-Regular.woff2",
        size: 6_908,
        blake3: "e8c64a7e67f31e1548316767855b42b1a95afeb1c1fd75383a429fc3edf6aacb",
        sha256: "5d53e70ad607c2352162dec9e0923fb54ecdafaccbf604cd8dcf7d00facb989b",
    },
    PinnedFile {
        name: "fonts/KaTeX_Fraktur-Bold.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Fraktur-Bold.woff2",
        size: 11_348,
        blake3: "d519b49de6eabb9f23a2e5882edb647701f5a32371bb4a749c8f0b0538be4fea",
        sha256: "74444efd593c005e3f4573b44524704c0af0a937fe911cca9e94068d0d140d3f",
    },
    PinnedFile {
        name: "fonts/KaTeX_Fraktur-Regular.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Fraktur-Regular.woff2",
        size: 11_316,
        blake3: "3365fd6aaae9deece1b00351a0222b35e25265f8f8f5c1785859bd51a7015d3b",
        sha256: "51814d270d06ff0255dba0799994fa4d8c84d11f09951d47595f4abb1f3602dc",
    },
    PinnedFile {
        name: "fonts/KaTeX_Main-Bold.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Main-Bold.woff2",
        size: 25_324,
        blake3: "bf84c9e9e6f09704cf1328d6c3101d07e532578ee1379d602f5e12ff6cd4e261",
        sha256: "0f60d1b897938ec918c8ce073092411baf9438f6739465693ff18b0f9d20b021",
    },
    PinnedFile {
        name: "fonts/KaTeX_Main-BoldItalic.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Main-BoldItalic.woff2",
        size: 16_780,
        blake3: "c0d409fb57c8ab202530a4ff28eda927121d531a0a8e0e54b529234c5d3d32b4",
        sha256: "99cd42a3c072d918f2f44984a807cf7aa16e13545fd0875fc07c6c65f99e715b",
    },
    PinnedFile {
        name: "fonts/KaTeX_Main-Italic.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Main-Italic.woff2",
        size: 16_988,
        blake3: "81397eb59910f084716618642f5f50bd9c5790dd44ddaf735a341cb5f2165419",
        sha256: "97479ca6cce906abc961ecac96faa5f9ca2e61b8e7670d475826bcdee9a7c267",
    },
    PinnedFile {
        name: "fonts/KaTeX_Main-Regular.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Main-Regular.woff2",
        size: 26_272,
        blake3: "4a769208106db9db724b6b6e1367cd567a0fe28ddee419ebdf2840b6d46f6492",
        sha256: "c2342cd8b869e01752a9321dc17213fc40d4d04c79688c1d43f2cf316abd7866",
    },
    PinnedFile {
        name: "fonts/KaTeX_Math-BoldItalic.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Math-BoldItalic.woff2",
        size: 16_400,
        blake3: "9221f1ea5efbcb63c8f123155991aac34509ca3feb4131ebf2aae8e47474c9fd",
        sha256: "dc47344dbb6cb5b655c8460d561f4df5f501b90c804ad3c6cec65fe322351ab1",
    },
    PinnedFile {
        name: "fonts/KaTeX_Math-Italic.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Math-Italic.woff2",
        size: 16_440,
        blake3: "ab39efc951f138c3e4cfd86b836517ad7be54c03db4e2e4f93562d05e6e45938",
        sha256: "7af58c5ec8f132a2ddde9027c6d7814decce4d3b822a11192a42a20e2e973264",
    },
    PinnedFile {
        name: "fonts/KaTeX_SansSerif-Bold.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_SansSerif-Bold.woff2",
        size: 12_216,
        blake3: "0217f0be099e2a66784bbab908faae7dad5885b50bb3630484490f9d42976fcf",
        sha256: "e99ae51144bf1232efcc1bfe5add36262c6866b0faab24fa75740e1b98577a62",
    },
    PinnedFile {
        name: "fonts/KaTeX_SansSerif-Italic.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_SansSerif-Italic.woff2",
        size: 12_028,
        blake3: "ebee32259752115406641b37ff30d40ef00a667871799629c1a385ffdeb78942",
        sha256: "00b26ac825e2095056396e0553b8ac26d3f8ad158c3826e28b4c45b385c4714a",
    },
    PinnedFile {
        name: "fonts/KaTeX_SansSerif-Regular.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_SansSerif-Regular.woff2",
        size: 10_344,
        blake3: "b16538c560e7e3c2e7a356eaf417a28adc2af74774d822253f1343430c34487b",
        sha256: "68e8c73ef42afd3ccec58bf0fba302cce448938e7fc020a5e31f8a952eee1342",
    },
    PinnedFile {
        name: "fonts/KaTeX_Script-Regular.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Script-Regular.woff2",
        size: 9_644,
        blake3: "5a96bc9456d2766e3d2998c3e6d52a11a18c80834b83814520c06f5f5eabf51a",
        sha256: "036d4e95149b69ff9bcc0cd55771efeb25ffa3947293e69acd78d5ac328c684b",
    },
    PinnedFile {
        name: "fonts/KaTeX_Size1-Regular.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Size1-Regular.woff2",
        size: 5_468,
        blake3: "9d40292d08e6fe6d5d05771bf63e86deb152c0edfb47a2407f4a7aa7ac4f748c",
        sha256: "6b47c40166b6dbe21a5dfca7718413f2147fd2399be1ba605d8ad39cedf25dfe",
    },
    PinnedFile {
        name: "fonts/KaTeX_Size2-Regular.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Size2-Regular.woff2",
        size: 5_208,
        blake3: "759d2ddcd5b8d0235d0ae86ddbaf886a2c7d1811996b35aab5a94f2f4b2f6d7f",
        sha256: "d04c54219f9eaec6d4d4fd42dfb28785975a4794d6b2fc71e566b9cd6db842dd",
    },
    PinnedFile {
        name: "fonts/KaTeX_Size3-Regular.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Size3-Regular.woff2",
        size: 3_624,
        blake3: "b379f59b1c29e06f6de29355bde327cf3e8ae9cb5750c138b1859d93af314289",
        sha256: "73d591271b1604960cb10bb90fee021670af7297017e0e98480b332d11f51995",
    },
    PinnedFile {
        name: "fonts/KaTeX_Size4-Regular.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Size4-Regular.woff2",
        size: 4_928,
        blake3: "75ec7669f0dbc37ae4378db24fca63a2ab769aa77f71aa1150db4e2b8e133631",
        sha256: "a4af7d414440a1c1790825cfb700cf9cf43b0f2c4b04f0ebc523011ad9853ec0",
    },
    PinnedFile {
        name: "fonts/KaTeX_Typewriter-Regular.woff2",
        url: "https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/fonts/KaTeX_Typewriter-Regular.woff2",
        size: 13_568,
        blake3: "101b46cdd62a36c8adba7c3ae508fc83ee6e46ff1c3a436e8d9d608a54c9a21f",
        sha256: "71d517d67827787cfabdf186914cc3358eda539e37931941f2b2fd4a21f68c0b",
    },
];

pub const MERMAID_FILES: [PinnedFile; 1] = [PinnedFile {
    name: "mermaid.min.js",
    url: "https://cdn.jsdelivr.net/npm/mermaid@11.17.2/dist/mermaid.min.js",
    size: 3_572_661,
    blake3: "d961df607bb048a4cb4d7526ccaa328d4043a907280b3963f9d68c2bcf5c10b9",
    sha256: "581ed7d74bd9048d0e3a91363927d72ef22942d7722546b27f7cc29e35390eb8",
}];

impl WebAddon {
    fn dir(&self, data_dir: &Path) -> PathBuf {
        data_dir.join("addons").join(self.id)
    }

    /// Download size in bytes.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// All files are there (checked by size; the hash is checked when loading).
    fn installed(&self, data_dir: &Path) -> bool {
        let dir = self.dir(data_dir);
        self.files
            .iter()
            .all(|f| f.verify_file(&dir, false).is_ok())
    }

    /// A file's bytes, checked against its pinned size and hash.
    fn read(&self, data_dir: &Path, name: &str) -> Result<Vec<u8>, String> {
        let f = self
            .files
            .iter()
            .find(|f| f.name == name)
            .ok_or("Not part of the add-on")?;
        let bytes = std::fs::read(self.dir(data_dir).join(f.name))
            .map_err(|_| format!("The {} add-on isn't installed.", self.name))?;
        f.verify(&bytes).map_err(|_| {
            format!(
                "The {} add-on's files were changed. Remove it and install it again in Settings → Add-ons.",
                self.name
            )
        })?;
        Ok(bytes)
    }
}

fn find(id: &str) -> Result<&'static WebAddon, String> {
    ADDONS
        .iter()
        .copied()
        .find(|a| a.id == id)
        .ok_or_else(|| format!("There's no add-on called “{id}”."))
}

// ---- status -------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub license: &'static str,
    /// Download size in bytes.
    pub size: u64,
    pub installed: bool,
    /// Downloading right now.
    pub busy: bool,
    /// Bytes downloaded so far (while busy).
    pub done: u64,
    pub error: Option<String>,
}

#[derive(Default, Clone)]
struct Progress {
    busy: bool,
    done: u64,
    error: Option<String>,
}

fn progress() -> &'static Mutex<HashMap<&'static str, Progress>> {
    static P: OnceLock<Mutex<HashMap<&'static str, Progress>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

pub fn status_all(data_dir: &Path) -> Vec<AddonStatus> {
    let p = progress().lock().expect("progress");
    ADDONS
        .iter()
        .map(|a| {
            let pr = p.get(a.id).cloned().unwrap_or_default();
            AddonStatus {
                id: a.id,
                name: a.name,
                version: a.version,
                license: a.license,
                size: a.size(),
                installed: !pr.busy && a.installed(data_dir),
                busy: pr.busy,
                done: pr.done,
                error: pr.error,
            }
        })
        .collect()
}

fn set(app: &AppHandle, id: &'static str, f: impl FnOnce(&mut Progress)) {
    f(progress().lock().expect("progress").entry(id).or_default());
    let data_dir = app.state::<AppState>().data_dir.clone();
    let _ = app.emit(STATUS_EVENT, status_all(&data_dir));
}

// ---- install / remove --------------------------------------------------------

async fn download(f: &'static PinnedFile) -> Result<Vec<u8>, String> {
    notter_core::sync::http_download(f.url, f.size)
        .await
        .map_err(|e| e.to_string())
}

/// Downloads the add-on's files (skipping ones already there), checking each.
pub async fn install(app: &AppHandle, id: &str) -> Result<(), String> {
    let addon = find(id)?;
    let data_dir = app.state::<AppState>().data_dir.clone();
    let dir = addon.dir(&data_dir);
    // Checked and marked busy in one step, so two requests can't both start.
    {
        let mut all = progress().lock().expect("progress");
        let p = all.entry(addon.id).or_default();
        if p.busy {
            return Err(format!("The {} add-on is already downloading.", addon.name));
        }
        *p = Progress {
            busy: true,
            ..Default::default()
        };
    }
    set(app, addon.id, |_| {});
    let result = async {
        let mut done = 0u64;
        let mut todo = Vec::new();
        for f in addon.files {
            if f.verify_file(&dir, true).is_ok() {
                done += f.size;
            } else {
                todo.push(f);
            }
        }
        set(app, addon.id, |p| p.done = done);
        for chunk in todo.chunks(PARALLEL) {
            let jobs: Vec<_> = chunk
                .iter()
                .map(|f| {
                    let f: &'static PinnedFile = f;
                    tauri::async_runtime::spawn(async move { (f, download(f).await) })
                })
                .collect();
            for job in jobs {
                let (f, bytes) = job.await.map_err(|e| e.to_string())?;
                let bytes = bytes.map_err(|e| {
                    format!(
                        "Couldn't download the {} add-on. Check the internet connection and try again. ({e})",
                        addon.name
                    )
                })?;
                f.verify(&bytes).map_err(|_| {
                    format!(
                        "The {} add-on didn't download correctly (a file wasn't the expected one). Try again later.",
                        addon.name
                    )
                })?;
                let path = dir.join(f.name);
                tauri::async_runtime::spawn_blocking(move || {
                    notter_core::library::atomic_write(&path, &bytes)
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| format!("Couldn't save the {} add-on: {e}", addon.name))?;
                done += f.size;
                set(app, addon.id, |p| p.done = done);
            }
        }
        Ok::<(), String>(())
    }
    .await;
    set(app, addon.id, |p| {
        *p = Progress {
            busy: false,
            done: 0,
            error: result.as_ref().err().cloned(),
        }
    });
    result
}

pub fn remove(app: &AppHandle, id: &str) -> Result<(), String> {
    let addon = find(id)?;
    let data_dir = app.state::<AppState>().data_dir.clone();
    if progress()
        .lock()
        .expect("progress")
        .get(addon.id)
        .is_some_and(|p| p.busy)
    {
        return Err(format!(
            "The {} add-on is still downloading. Try again when it's done.",
            addon.name
        ));
    }
    match std::fs::remove_dir_all(addon.dir(&data_dir)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Couldn't remove the {} add-on: {e}", addon.name)),
    }
    set(app, addon.id, |p| *p = Progress::default());
    Ok(())
}

// ---- handing the files to the web view ---------------------------------------

/// KaTeX's stylesheet with its fonts inlined: each `src:` list of font files
/// becomes its woff2 file as a `data:` URL (every web view the app runs in
/// reads woff2; the woff / ttf entries are only fallbacks for old browsers).
fn inline_fonts(css: &str, mut font: impl FnMut(&str) -> Option<Vec<u8>>) -> String {
    let mut out = String::with_capacity(css.len() * 2);
    let mut rest = css;
    while let Some(i) = rest.find("src:") {
        out.push_str(&rest[..i + 4]);
        rest = &rest[i + 4..];
        let end = rest.find([';', '}']).unwrap_or(rest.len());
        let value = &rest[..end];
        let woff2 = value.split(',').find_map(|part| {
            let url = part.trim().strip_prefix("url(")?.split(')').next()?;
            url.ends_with(".woff2").then_some(url)
        });
        match woff2.and_then(&mut font) {
            Some(bytes) => out.push_str(&format!(
                "url(data:font/woff2;base64,{}) format(\"woff2\")",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            )),
            None => out.push_str(value),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The add-on's stylesheet (KaTeX), ready to put in a `<style>` element.
fn css(data_dir: &Path, addon: &WebAddon) -> Result<String, String> {
    let name = addon
        .files
        .iter()
        .find(|f| f.name.ends_with(".css"))
        .ok_or("This add-on has no stylesheet")?
        .name;
    let text = String::from_utf8(addon.read(data_dir, name)?).map_err(|e| e.to_string())?;
    let mut missing = None;
    let out = inline_fonts(&text, |font| match addon.read(data_dir, font) {
        Ok(b) => Some(b),
        Err(e) => {
            missing.get_or_insert(e);
            None
        }
    });
    match missing {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

fn respond(status: StatusCode, content_type: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-cache")
        .header("X-Content-Type-Options", "nosniff")
        .body(body)
        .unwrap_or_default()
}

/// `addon:` requests: `/<add-on>/<file>.js`, only pinned scripts of installed
/// add-ons, checked before they're served.
fn serve(data_dir: &Path, path: &str) -> Response<Vec<u8>> {
    let not_found = || respond(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec());
    let Some((id, name)) = path.trim_start_matches('/').split_once('/') else {
        return not_found();
    };
    let Ok(addon) = find(id) else {
        return not_found();
    };
    if !name.ends_with(".js") || !addon.files.iter().any(|f| f.name == name) {
        return not_found();
    }
    match addon.read(data_dir, name) {
        Ok(bytes) => respond(StatusCode::OK, "text/javascript; charset=utf-8", bytes),
        Err(e) => {
            log::warn!("add-on file {path} not served: {e}");
            respond(
                StatusCode::INTERNAL_SERVER_ERROR,
                "text/plain",
                e.into_bytes(),
            )
        }
    }
}

/// The `addon:` URI scheme handler (registered in lib.rs).
pub fn protocol<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let Some(state) = ctx.app_handle().try_state::<AppState>() else {
        responder.respond(respond(
            StatusCode::SERVICE_UNAVAILABLE,
            "text/plain",
            Vec::new(),
        ));
        return;
    };
    let data_dir = state.data_dir.clone();
    let path = request.uri().path().to_string();
    // Reading and hashing a few MB: off the web view's thread.
    tauri::async_runtime::spawn_blocking(move || responder.respond(serve(&data_dir, &path)));
}

// ---- commands -------------------------------------------------------------------

#[tauri::command]
pub async fn addons_status(app: AppHandle) -> Result<Vec<AddonStatus>, String> {
    Ok(status_all(&app.state::<AppState>().data_dir))
}

#[tauri::command]
pub async fn addon_install(app: AppHandle, id: String) -> Result<Vec<AddonStatus>, String> {
    install(&app, &id).await?;
    Ok(status_all(&app.state::<AppState>().data_dir))
}

#[tauri::command]
pub async fn addon_remove(app: AppHandle, id: String) -> Result<Vec<AddonStatus>, String> {
    remove(&app, &id)?;
    Ok(status_all(&app.state::<AppState>().data_dir))
}

/// The add-on's stylesheet with its fonts inlined (for a `<style>` element).
#[tauri::command]
pub async fn addon_css(app: AppHandle, id: String) -> Result<String, String> {
    let addon = find(&id)?;
    let data_dir = app.state::<AppState>().data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || css(&data_dir, addon))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_files_are_complete_and_consistent() {
        let hex = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
        for addon in ADDONS {
            assert!(!addon.files.is_empty());
            let mut names = std::collections::HashSet::new();
            for f in addon.files {
                assert!(names.insert(f.name), "{} listed twice", f.name);
                // An exact version on jsDelivr, ending in the file's own name.
                let prefix = format!(
                    "https://cdn.jsdelivr.net/npm/{}@{}/dist/",
                    addon.id, addon.version
                );
                assert_eq!(f.url, format!("{prefix}{}", f.name), "{}", f.name);
                assert!(f.size > 0, "{}", f.name);
                assert!(hex(f.blake3) && hex(f.sha256), "{}", f.name);
                assert!(!f.name.contains(".."), "{}", f.name);
            }
        }
        // KaTeX: the script, the stylesheet and the 20 woff2 fonts it uses.
        assert!(KATEX.files.iter().any(|f| f.name == "katex.min.js"));
        assert!(KATEX.files.iter().any(|f| f.name == "katex.min.css"));
        assert_eq!(
            KATEX
                .files
                .iter()
                .filter(|f| f.name.starts_with("fonts/") && f.name.ends_with(".woff2"))
                .count(),
            20
        );
        assert_eq!(MERMAID.files.len(), 1);
        assert_eq!(MERMAID.files[0].name, "mermaid.min.js");
        // The sizes shown in Settings.
        assert_eq!(KATEX.size(), 557_666);
        assert_eq!(MERMAID.size(), 3_572_661);
    }

    #[test]
    fn inlines_fonts_and_drops_fallbacks() {
        let css = "@font-face{font-family:A;src:url(fonts/A.woff2) format(\"woff2\"),url(fonts/A.woff) format(\"woff\"),url(fonts/A.ttf) format(\"truetype\")}.x{color:red}@font-face{font-family:B;src:url(fonts/B.woff2) format(\"woff2\")}";
        let out = inline_fonts(css, |name| Some(name.as_bytes().to_vec()));
        let a = base64::engine::general_purpose::STANDARD.encode("fonts/A.woff2");
        let b = base64::engine::general_purpose::STANDARD.encode("fonts/B.woff2");
        assert_eq!(
            out,
            format!(
                "@font-face{{font-family:A;src:url(data:font/woff2;base64,{a}) format(\"woff2\")}}.x{{color:red}}@font-face{{font-family:B;src:url(data:font/woff2;base64,{b}) format(\"woff2\")}}"
            )
        );
        // A font that can't be read keeps its URL.
        assert_eq!(inline_fonts(css, |_| None), css);
    }

    #[test]
    fn serves_only_checked_pinned_scripts() {
        let dir = std::env::temp_dir().join(format!("notter-addons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Nothing installed: nothing served.
        assert_eq!(serve(&dir, "/katex/katex.min.js").status(), 500);
        assert_eq!(serve(&dir, "/katex/katex.min.css").status(), 404);
        assert_eq!(serve(&dir, "/katex/../../secret.js").status(), 404);
        assert_eq!(serve(&dir, "/other/x.js").status(), 404);
        assert_eq!(serve(&dir, "/").status(), 404);
        // A file with the right name but other content is refused.
        let js = dir.join("addons").join("mermaid").join("mermaid.min.js");
        std::fs::create_dir_all(js.parent().unwrap()).unwrap();
        std::fs::write(&js, b"alert(1)").unwrap();
        assert_eq!(serve(&dir, "/mermaid/mermaid.min.js").status(), 500);
        assert!(!MERMAID.installed(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Downloads every pinned file and checks it (run by hand after changing
    /// versions: `cargo test -p notter --lib webaddons -- --ignored`).
    #[test]
    #[ignore = "downloads ~4 MB"]
    fn pinned_urls_download_the_pinned_files() {
        tauri::async_runtime::block_on(async {
            let mut katex = HashMap::new();
            for addon in ADDONS {
                for f in addon.files {
                    let bytes = download(f)
                        .await
                        .unwrap_or_else(|e| panic!("{}: {e}", f.url));
                    f.verify(&bytes)
                        .unwrap_or_else(|e| panic!("{}: {e}", f.url));
                    if addon.id == "katex" {
                        katex.insert(f.name, bytes);
                    }
                }
            }
            // Every font the stylesheet uses gets inlined.
            let css = String::from_utf8(katex["katex.min.css"].clone()).unwrap();
            let out = inline_fonts(&css, |name| katex.get(name).cloned());
            assert!(!out.contains("url(fonts/"));
            assert_eq!(out.matches("url(data:font/woff2;base64,").count(), 20);
        });
    }
}
