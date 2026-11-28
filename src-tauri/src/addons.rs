//! Optional add-ons, downloaded only when the user turns them on (keeps the
//! app itself small). Today there's one: the AI connection, a small program
//! (`notter-mcp`) that lets AI apps such as Claude search and read your notes
//! using the Model Context Protocol.
//!
//! Downloads come from this app's GitHub Releases and are checked against the
//! same signing key as app updates before they're used.

use std::path::{Path, PathBuf};

use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

const RELEASES: &str = "https://github.com/DhairyaVyas/notter/releases/download";
const SERVER_NAME: &str = "notter";

fn file_name() -> &'static str {
    if cfg!(windows) {
        "notter-mcp.exe"
    } else {
        "notter-mcp"
    }
}

/// Name of the download for this computer, if there is one.
fn asset_name() -> Option<&'static str> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("notter-mcp-windows-x64.exe")
    } else if cfg!(target_os = "macos") {
        Some("notter-mcp-macos-universal")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("notter-mcp-linux-x64")
    } else {
        None
    }
}

pub fn mcp_path(data_dir: &Path) -> PathBuf {
    data_dir.join("addons").join(file_name())
}

fn version_path(data_dir: &Path) -> PathBuf {
    data_dir.join("addons").join("notter-mcp.version")
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    /// A download exists for this computer.
    supported: bool,
    installed: bool,
    /// Version of the installed add-on.
    version: Option<String>,
    /// App version (the add-on version that would be installed).
    app_version: String,
    path: String,
    /// Claude desktop app found on this computer.
    claude_desktop_found: bool,
    /// Notter is listed in its settings.
    claude_desktop_connected: bool,
    /// Command that adds the connection to Claude Code.
    claude_code_command: String,
    /// Windows: the same command for Claude Code running inside WSL (Linux).
    wsl_command: Option<String>,
}

pub fn status(app: &AppHandle) -> AiStatus {
    let data_dir = &app.state::<AppState>().data_dir;
    let path = mcp_path(data_dir);
    let installed = path.is_file();
    let configs = claude_desktop_configs();
    let connected = configs.iter().any(|p| config_has_server(p));
    let quoted = quote(&path.to_string_lossy());
    AiStatus {
        supported: asset_name().is_some(),
        installed,
        version: std::fs::read_to_string(version_path(data_dir))
            .ok()
            .map(|v| v.trim().to_string()),
        app_version: app.package_info().version.to_string(),
        path: path.to_string_lossy().into_owned(),
        claude_desktop_found: !configs.is_empty() || claude_desktop_dir_guess().is_some(),
        claude_desktop_connected: connected,
        claude_code_command: format!("claude mcp add --scope user {SERVER_NAME} -- {quoted}"),
        wsl_command: cfg!(windows)
            .then(|| wsl_path(&path.to_string_lossy()))
            .flatten()
            .map(|p| format!("claude mcp add --scope user {SERVER_NAME} -- {}", quote(&p))),
    }
}

fn quote(p: &str) -> String {
    if p.contains(' ') {
        format!("\"{p}\"")
    } else {
        p.to_string()
    }
}

/// C:\Users\me\x -> /mnt/c/Users/me/x
fn wsl_path(p: &str) -> Option<String> {
    let mut chars = p.chars();
    let drive = chars.next()?.to_ascii_lowercase();
    if !drive.is_ascii_alphabetic() || chars.next()? != ':' {
        return None;
    }
    Some(format!("/mnt/{drive}{}", chars.as_str().replace('\\', "/")))
}

/// Downloads the add-on for this app version, checks its signature, installs it.
pub async fn install(app: &AppHandle) -> Result<(), String> {
    let asset = asset_name().ok_or("The AI add-on isn't available for this computer yet.")?;
    let version = app.package_info().version.to_string();
    let base = format!("{RELEASES}/v{version}");
    let fetch = |name: String| {
        let base = base.clone();
        async move { notter_core::sync::http_get_bytes(&base, &name).await }
    };
    let bytes = fetch(asset.to_string()).await.map_err(|e| {
        let e = e.to_string();
        if e.contains("404") || e.to_lowercase().contains("not found") {
            format!("The AI add-on for version {version} isn't published yet. Try again after the next update.")
        } else {
            format!("Couldn't download the AI add-on: {e}")
        }
    })?;
    let sig = fetch(format!("{asset}.sig"))
        .await
        .map_err(|e| format!("Couldn't download the add-on's signature: {e}"))?;
    verify(app, &bytes, &sig)?;

    let data_dir = app.state::<AppState>().data_dir.clone();
    let dest = mcp_path(&data_dir);
    std::fs::create_dir_all(dest.parent().expect("addons dir")).map_err(|e| e.to_string())?;
    let tmp = dest.with_extension("download");
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    // On Windows a running copy (Claude has it open) can't be replaced.
    std::fs::rename(&tmp, &dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Couldn't install the add-on (is Claude running? Quit it and try again): {e}")
    })?;
    let _ = std::fs::write(version_path(&data_dir), &version);
    log::info!("AI add-on {version} installed");
    Ok(())
}

/// Checks a download against the updater's public key (minisign, like app updates).
fn verify(app: &AppHandle, data: &[u8], sig_file: &[u8]) -> Result<(), String> {
    let pubkey_b64 = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("pubkey"))
        .and_then(|k| k.as_str())
        .ok_or("No signing key configured")?;
    verify_with_key(pubkey_b64, data, sig_file)
}

fn verify_with_key(pubkey_b64: &str, data: &[u8], sig_file: &[u8]) -> Result<(), String> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let pubkey_text = String::from_utf8(b64.decode(pubkey_b64.trim()).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let key = minisign_verify::PublicKey::decode(&pubkey_text)
        .map_err(|e| format!("bad signing key: {e}"))?;
    let sig_text = String::from_utf8_lossy(sig_file);
    let sig_text = match b64.decode(sig_text.trim()) {
        Ok(decoded) => String::from_utf8(decoded).map_err(|e| e.to_string())?,
        Err(_) => sig_text.into_owned(),
    };
    let sig = minisign_verify::Signature::decode(&sig_text)
        .map_err(|e| format!("bad signature file: {e}"))?;
    key.verify(data, &sig, true).map_err(|_| {
        "The download didn't pass the security check, so it wasn't installed.".to_string()
    })
}

pub fn remove(app: &AppHandle) -> Result<(), String> {
    for p in claude_desktop_configs() {
        set_server(&p, None)?;
    }
    let data_dir = app.state::<AppState>().data_dir.clone();
    let _ = std::fs::remove_file(version_path(&data_dir));
    match std::fs::remove_file(mcp_path(&data_dir)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!(
            "Couldn't remove the add-on (quit Claude first): {e}"
        )),
    }
}

// ---- Claude desktop app -------------------------------------------------------

/// Existing `claude_desktop_config.json` files (the Windows Store version of
/// Claude keeps its settings in a different place than the regular installer).
fn claude_desktop_configs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push = |p: PathBuf| {
        if p.is_file() && !out.contains(&p) {
            out.push(p);
        }
    };
    if let Some(dir) = standard_claude_dir() {
        push(dir.join("claude_desktop_config.json"));
    }
    if cfg!(windows) {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let local = PathBuf::from(local);
            for parent in [local.join("Claude-Data"), local.join("Packages")] {
                let Ok(entries) = std::fs::read_dir(&parent) else {
                    continue;
                };
                for e in entries.flatten() {
                    let name = e.file_name().to_string_lossy().to_lowercase();
                    if !name.starts_with("claude") {
                        continue;
                    }
                    push(e.path().join("claude_desktop_config.json"));
                    push(
                        e.path()
                            .join("LocalCache/Roaming/Claude/claude_desktop_config.json"),
                    );
                }
            }
        }
    }
    out
}

/// %APPDATA%\Claude (Windows) or ~/Library/Application Support/Claude (Mac).
fn standard_claude_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var("APPDATA")
            .ok()
            .map(|a| PathBuf::from(a).join("Claude"))
    } else if cfg!(target_os = "macos") {
        std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join("Library/Application Support/Claude"))
    } else {
        None
    }
}

/// Where to create the config file when Claude is installed but has none yet.
fn claude_desktop_dir_guess() -> Option<PathBuf> {
    let dir = standard_claude_dir()?;
    if dir.is_dir() {
        return Some(dir);
    }
    if cfg!(windows) {
        let local = PathBuf::from(std::env::var("LOCALAPPDATA").ok()?);
        let installed = local.join("AnthropicClaude").is_dir()
            || std::fs::read_dir(local.join("Packages"))
                .ok()?
                .flatten()
                .any(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .to_lowercase()
                        .starts_with("claude_")
                });
        if installed {
            return Some(dir);
        }
    }
    None
}

fn config_has_server(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .is_some_and(|v| {
            v.get("mcpServers")
                .and_then(|m| m.get(SERVER_NAME))
                .is_some()
        })
}

/// Adds (Some) or removes (None) Notter in a Claude config file, keeping everything else.
fn set_server(path: &Path, command: Option<&str>) -> Result<(), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if command.is_none() {
                return Ok(());
            }
            "{}".into()
        }
        Err(e) => return Err(e.to_string()),
    };
    let mut v: serde_json::Value = if text.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(&text).map_err(|e| {
            format!("Claude's settings file couldn't be read ({e}), so it wasn't changed.")
        })?
    };
    let obj = v
        .as_object_mut()
        .ok_or("Claude's settings file has an unexpected format.")?;
    match command {
        Some(cmd) => {
            let servers = obj
                .entry("mcpServers")
                .or_insert_with(|| serde_json::json!({}));
            let servers = servers
                .as_object_mut()
                .ok_or("Claude's settings file has an unexpected format.")?;
            servers.insert(
                SERVER_NAME.into(),
                serde_json::json!({ "command": cmd, "args": [] }),
            );
        }
        None => {
            let Some(servers) = obj.get_mut("mcpServers").and_then(|s| s.as_object_mut()) else {
                return Ok(());
            };
            if servers.remove(SERVER_NAME).is_none() {
                return Ok(());
            }
        }
    }
    // Keep one backup of the original, just in case.
    let backup = path.with_extension("json.before-notter");
    if path.exists() && !backup.exists() {
        let _ = std::fs::copy(path, &backup);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let out = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    notter_core::library::atomic_write(path, out.as_bytes()).map_err(|e| e.to_string())
}

/// Adds Notter to the Claude desktop app's settings. Returns how many settings files were updated.
pub fn connect_claude_desktop(app: &AppHandle) -> Result<usize, String> {
    let data_dir = app.state::<AppState>().data_dir.clone();
    let exe = mcp_path(&data_dir);
    if !exe.is_file() {
        return Err("Install the AI add-on first.".into());
    }
    let mut targets = claude_desktop_configs();
    if targets.is_empty() {
        let dir = claude_desktop_dir_guess()
            .ok_or("The Claude desktop app wasn't found on this computer.")?;
        targets.push(dir.join("claude_desktop_config.json"));
    }
    for t in &targets {
        set_server(t, Some(&exe.to_string_lossy()))?;
    }
    Ok(targets.len())
}

pub fn connect_claude_desktop_if_connected(app: &AppHandle) -> Result<(), String> {
    if claude_desktop_configs()
        .iter()
        .any(|p| config_has_server(p))
    {
        connect_claude_desktop(app)?;
    }
    Ok(())
}

pub fn disconnect_claude_desktop() -> Result<(), String> {
    for p in claude_desktop_configs() {
        set_server(&p, None)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wsl_paths() {
        assert_eq!(
            wsl_path(r"C:\Users\me\AppData\Roaming\x\addons\notter-mcp.exe").as_deref(),
            Some("/mnt/c/Users/me/AppData/Roaming/x/addons/notter-mcp.exe")
        );
        assert_eq!(wsl_path("/home/me"), None);
    }

    #[test]
    fn config_edit_keeps_other_settings() {
        let dir = tempfile_dir();
        let p = dir.join("claude_desktop_config.json");
        std::fs::write(
            &p,
            r#"{"preferences":{"a":true},"mcpServers":{"other":{"command":"x"}}}"#,
        )
        .unwrap();
        set_server(&p, Some("C:/n/notter-mcp.exe")).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["preferences"]["a"], true);
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["mcpServers"]["notter"]["command"], "C:/n/notter-mcp.exe");
        assert!(config_has_server(&p));
        assert!(p.with_extension("json.before-notter").exists());
        set_server(&p, None).unwrap();
        assert!(!config_has_server(&p));
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        // A broken file is left alone.
        std::fs::write(&p, "{ not json").unwrap();
        assert!(set_server(&p, Some("x")).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{ not json");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Checks a real published add-on: NOTTER_ADDON=<file> (with <file>.sig next to it).
    #[test]
    #[ignore]
    fn published_addon_signature() {
        let file = std::env::var("NOTTER_ADDON").expect("set NOTTER_ADDON");
        let conf: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tauri.conf.json"))
                .unwrap(),
        )
        .unwrap();
        let key = conf["plugins"]["updater"]["pubkey"].as_str().unwrap();
        let data = std::fs::read(&file).unwrap();
        let sig = std::fs::read(format!("{file}.sig")).unwrap();
        verify_with_key(key, &data, &sig).unwrap();
        let mut tampered = data.clone();
        tampered[100] ^= 1;
        assert!(verify_with_key(key, &tampered, &sig).is_err());
    }

    fn tempfile_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("notter-addon-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
