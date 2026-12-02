//! Safe, readable file and folder names derived from note titles.

/// Longest file stem we create (in characters), keeping paths well under OS limits.
const MAX_STEM_CHARS: usize = 80;
/// Longest file stem in bytes (UTF-8). A file name may have at most 255 bytes
/// on Linux and Android: this leaves room for a " 99" de-duplication suffix
/// and the extension (80 emoji alone would be 320 bytes).
const MAX_STEM_BYTES: usize = 240;

/// Is `name` (a file or folder name, any case, with or without an extension)
/// a Windows device name? Such a file can't be made on Windows: "nul.md" is
/// the null device, "COM1.txt" a serial port. The full list, with the
/// superscript-digit ports and the console names.
pub fn is_windows_device_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches([' ', '.'])
        .to_ascii_uppercase();
    match stem.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" => true,
        _ => {
            let mut chars = stem.chars();
            let port: String = chars.by_ref().take(3).collect();
            let digit = chars.next();
            (port == "COM" || port == "LPT")
                && chars.next().is_none()
                && digit.is_some_and(|c| c.is_ascii_digit() || "¹²³".contains(c))
        }
    }
}

/// Turns any title into a name that is valid on Windows, macOS, Linux and Android.
/// Returns "Untitled" if nothing usable is left.
pub fn safe_name(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.chars() {
        let c = match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        };
        if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        out.push(c);
    }
    // No leading dots (hidden files) or trailing dots/spaces (invalid on Windows).
    let mut s = out.trim_start_matches(['.', ' ']).to_string();
    if let Some((idx, _)) = s.char_indices().nth(MAX_STEM_CHARS) {
        s.truncate(idx);
    }
    if s.len() > MAX_STEM_BYTES {
        // At a character boundary.
        let idx = (0..=MAX_STEM_BYTES)
            .rev()
            .find(|&i| s.is_char_boundary(i))
            .unwrap_or(0);
        s.truncate(idx);
    }
    let s = s.trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() {
        return "Untitled".to_string();
    }
    if is_windows_device_name(&s) {
        return format!("{s}_");
    }
    s
}

/// Names the app reserves inside the notes folder.
pub fn is_reserved_dir_name(name: &str) -> bool {
    name.starts_with('.') || name.eq_ignore_ascii_case(crate::ATTACHMENTS_DIR)
}

/// Picks `stem.ext`, or `stem 2.ext`, `stem 3.ext`, … — the first name for which
/// `taken` returns false. Comparison should be case-insensitive in `taken`
/// because Windows and macOS file systems are.
pub fn unique_file_name(stem: &str, ext: &str, taken: impl Fn(&str) -> bool) -> String {
    let first = format!("{stem}.{ext}");
    if !taken(&first) {
        return first;
    }
    (2..)
        .map(|n| format!("{stem} {n}.{ext}"))
        .find(|name| !taken(name))
        .expect("infinite iterator")
}

/// Same as [`unique_file_name`] but for folder names (no extension).
pub fn unique_dir_name(stem: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(stem) {
        return stem.to_string();
    }
    (2..)
        .map(|n| format!("{stem} {n}"))
        .find(|name| !taken(name))
        .expect("infinite iterator")
}

/// Strips a " 2"/" 3" de-duplication suffix: "Groceries 2" -> "Groceries".
pub fn strip_dedup_suffix(stem: &str) -> &str {
    if let Some((base, n)) = stem.rsplit_once(' ')
        && !base.is_empty()
        && !n.is_empty()
        && n.chars().all(|c| c.is_ascii_digit())
    {
        return base;
    }
    stem
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes() {
        assert_eq!(safe_name("Shopping list"), "Shopping list");
        assert_eq!(safe_name("a/b\\c:d*e?f\"g<h>i|j"), "a b c d e f g h i j");
        assert_eq!(safe_name("  ..hidden"), "hidden");
        assert_eq!(safe_name("ends with dots..."), "ends with dots");
        assert_eq!(safe_name(""), "Untitled");
        assert_eq!(safe_name("???"), "Untitled");
        assert_eq!(safe_name("con"), "con_");
        assert_eq!(safe_name("LPT1.txt"), "LPT1.txt_");
        assert_eq!(safe_name("Café ☕ 日本語"), "Café ☕ 日本語");
        assert_eq!(safe_name("tab\there"), "tab here");
        let long = "x".repeat(300);
        assert_eq!(safe_name(&long).chars().count(), MAX_STEM_CHARS);
    }

    #[test]
    fn long_names_fit_in_255_bytes() {
        // 80 four-byte emoji are 320 bytes: cut to whole characters within 240.
        let s = safe_name(&"😀".repeat(80));
        assert_eq!(s, "😀".repeat(60));
        // 80 three-byte characters are 240 bytes, which still fits.
        assert_eq!(safe_name(&"日".repeat(100)), "日".repeat(80));
        // Mixed widths: never splits a character.
        let s = safe_name(&format!("ab{}", "😀".repeat(78)));
        assert!(s.len() <= MAX_STEM_BYTES);
        assert!(s.starts_with("ab") && s.ends_with('😀'));
        // With a long suffix and the extension it's still a valid file name.
        assert!(format!("{s} 99.md").len() <= 255);
    }

    #[test]
    fn windows_device_names() {
        for name in [
            "CON",
            "con",
            "nul.md",
            "Aux.txt",
            "COM1",
            "com9.md",
            "LPT3",
            "COM¹",
            "lpt²",
            "LPT³.md",
            "CONIN$",
            "conout$.md",
            "COM0",
            "nul .md",
        ] {
            assert!(is_windows_device_name(name), "{name}");
            assert!(
                safe_name(name).ends_with('_'),
                "{name} -> {}",
                safe_name(name)
            );
        }
        for name in [
            "CONSOLE", "COM10", "COMA", "LPT", "NULL", "my con", "Com1x", "COM⁴", "",
        ] {
            assert!(!is_windows_device_name(name), "{name}");
        }
        assert_eq!(safe_name("COM¹"), "COM¹_");
        assert_eq!(safe_name("conin$"), "conin$_");
    }

    #[test]
    fn dedups_case_insensitively() {
        let existing = ["notes.md", "Notes 2.md"];
        let taken = |n: &str| existing.iter().any(|e| e.eq_ignore_ascii_case(n));
        assert_eq!(unique_file_name("Notes", "md", taken), "Notes 3.md");
        assert_eq!(unique_file_name("Other", "md", taken), "Other.md");
    }

    #[test]
    fn strips_suffix() {
        assert_eq!(strip_dedup_suffix("Groceries 2"), "Groceries");
        assert_eq!(strip_dedup_suffix("Plan 2026"), "Plan");
        assert_eq!(strip_dedup_suffix("Plan"), "Plan");
        assert_eq!(strip_dedup_suffix("2"), "2");
    }
}
