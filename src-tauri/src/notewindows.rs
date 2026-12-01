//! Notes in their own windows (desktop): "Open in New Window" and "Open Side
//! by Side". Each window loads the app as `index.html?note=<id>`, which shows
//! only that note. One window per note: opening it again brings it to the front.

/// Labels of note windows start with this (the capabilities allow `note-*`).
pub const PREFIX: &str = "note-";

/// The window label for a note. Ids are ULIDs; anything else is hashed, as
/// labels may only use letters, digits, `-`, `/`, `:` and `_`.
pub fn label_for(id: &str) -> String {
    if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        format!("{PREFIX}{id}")
    } else {
        // FNV-1a: stable between runs (unlike std's hasher).
        let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        format!("{PREFIX}h{hash:016x}")
    }
}

/// Opens `id` in its own window, or brings its window to the front. `side`:
/// put the main window on the left half of its screen and the note on the right.
#[tauri::command]
pub async fn open_note_window(
    app: tauri::AppHandle,
    id: String,
    title: String,
    side: bool,
) -> Result<(), String> {
    #[cfg(desktop)]
    return desktop::open(&app, &id, &title, side).map_err(|e| e.to_string());
    #[cfg(not(desktop))]
    {
        let _ = (app, id, title, side);
        Err("Notes open in their own window on computers only.".into())
    }
}

#[cfg(desktop)]
pub use desktop::close_all;

#[cfg(desktop)]
mod desktop {
    use std::time::{Duration, Instant};

    use tauri::{
        AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
        WebviewWindowBuilder,
    };

    use super::{PREFIX, label_for};

    const WIDTH: f64 = 760.0;
    const HEIGHT: f64 = 820.0;
    /// How far each new window sits from the one it opened from.
    const CASCADE: f64 = 32.0;
    /// When the app quits, how long note windows may take to save.
    const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

    pub fn open(app: &AppHandle, id: &str, title: &str, side: bool) -> tauri::Result<()> {
        let label = label_for(id);
        if let Some(w) = app.get_webview_window(&label) {
            if side {
                tile(app, &w)?;
            }
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
            return Ok(());
        }
        let url = WebviewUrl::App(format!("index.html?note={}", encode(id)).into());
        let title = if title.trim().is_empty() {
            "Note"
        } else {
            title.trim()
        };
        let mut builder = WebviewWindowBuilder::new(app, &label, url)
            .title(title)
            .inner_size(WIDTH, HEIGHT)
            .min_inner_size(380.0, 320.0)
            .resizable(true)
            // Shown by its page once it has drawn (no white flash), like the main window.
            .visible(false)
            // Lets pictures and files be dropped into the note (like the main window).
            .disable_drag_drop_handler();
        if let Some((x, y)) = cascade_from(app) {
            builder = builder.position(x, y);
        } else {
            builder = builder.center();
        }
        let w = builder.build()?;
        if side {
            tile(app, &w)?;
        }
        // Safety net: show the window even if its page never says it's ready.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2500));
            if !w.is_visible().unwrap_or(true) {
                let _ = w.show();
            }
        });
        Ok(())
    }

    /// Below and to the right of the focused Notter window (or the main one).
    fn cascade_from(app: &AppHandle) -> Option<(f64, f64)> {
        let from = app
            .webview_windows()
            .into_values()
            .find(|w| w.is_focused().unwrap_or(false))
            .or_else(|| app.get_webview_window("main"))?;
        let scale = from.scale_factor().ok()?;
        let pos = from.outer_position().ok()?.to_logical::<f64>(scale);
        let mut x = pos.x + CASCADE;
        let mut y = pos.y + CASCADE;
        // Keep it on the screen.
        if let Ok(Some(m)) = from.current_monitor() {
            let area = m.work_area();
            let left = area.position.x as f64 / scale;
            let top = area.position.y as f64 / scale;
            let right = left + area.size.width as f64 / scale;
            let bottom = top + area.size.height as f64 / scale;
            if x + WIDTH > right {
                x = (right - WIDTH).max(left);
            }
            if y + HEIGHT > bottom {
                y = top + CASCADE;
            }
        }
        Some((x, y))
    }

    /// Main window on the left half of its screen, `note` on the right half.
    fn tile(app: &AppHandle, note: &WebviewWindow) -> tauri::Result<()> {
        let main = app.get_webview_window("main");
        let Some(monitor) = main
            .as_ref()
            .and_then(|m| m.current_monitor().ok().flatten())
            .or_else(|| note.current_monitor().ok().flatten())
        else {
            return Ok(());
        };
        let area = monitor.work_area();
        let half = area.size.width / 2;
        let place = |w: &WebviewWindow, x: i32, width: u32| -> tauri::Result<()> {
            if w.is_maximized().unwrap_or(false) {
                w.unmaximize()?;
            }
            if w.is_minimized().unwrap_or(false) {
                w.unminimize()?;
            }
            w.set_position(PhysicalPosition::new(x, area.position.y))?;
            // The outer size includes the frame; set the inner size so the
            // window fills its half (frames are thin on Windows 11 and Mac).
            let frame = frame_size(w);
            w.set_size(PhysicalSize::new(
                width.saturating_sub(frame.width),
                area.size.height.saturating_sub(frame.height),
            ))?;
            Ok(())
        };
        if let Some(main) = &main {
            main.show()?;
            place(main, area.position.x, half)?;
        }
        place(note, area.position.x + half as i32, area.size.width - half)?;
        Ok(())
    }

    /// Outer size minus inner size: the window's frame and title bar.
    fn frame_size(w: &WebviewWindow) -> PhysicalSize<u32> {
        match (w.outer_size(), w.inner_size()) {
            (Ok(o), Ok(i)) => PhysicalSize::new(
                o.width.saturating_sub(i.width),
                o.height.saturating_sub(i.height),
            ),
            _ => PhysicalSize::new(0, 0),
        }
    }

    /// The app is quitting: asks every note window to close (each saves its
    /// note first, then closes itself), and waits until they're gone.
    pub async fn close_all(app: &AppHandle) {
        let windows: Vec<WebviewWindow> = app
            .webview_windows()
            .into_iter()
            .filter(|(label, _)| label.starts_with(PREFIX))
            .map(|(_, w)| w)
            .collect();
        if windows.is_empty() {
            return;
        }
        for w in &windows {
            let _ = w.close();
        }
        let started = Instant::now();
        while started.elapsed() < CLOSE_TIMEOUT
            && app.webview_windows().keys().any(|l| l.starts_with(PREFIX))
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        for (label, w) in app.webview_windows() {
            if label.starts_with(PREFIX) {
                log::warn!("note window {label} didn't close in time");
                let _ = w.destroy();
            }
        }
    }

    /// Percent-encodes a note id for the page's address.
    fn encode(id: &str) -> String {
        let mut out = String::with_capacity(id.len());
        for b in id.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_valid_and_stable() {
        assert_eq!(label_for("01JABCDEF"), "note-01JABCDEF");
        let odd = label_for("my note/with spaces");
        assert!(odd.starts_with("note-h"));
        assert_eq!(odd, label_for("my note/with spaces"));
        assert_ne!(odd, label_for("my note/with spaces!"));
        assert!(
            odd.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }
}
