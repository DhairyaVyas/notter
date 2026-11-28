//! Safe, readable file and folder names derived from note titles.

/// Longest file stem we create (in characters), keeping paths well under OS limits.
const MAX_STEM_CHARS: usize = 80;

const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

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
    let s = s.trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() {
        return "Untitled".to_string();
    }
    let base = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    if WINDOWS_RESERVED.contains(&base.as_str()) {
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
