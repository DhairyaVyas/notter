//! The on-disk note format: a Markdown file with a small YAML front matter block.
//!
//! ```text
//! ---
//! id: 01JDX3Z5V6K8M9N0P1Q2R3S4T5
//! created: 2026-11-28T09:30:12Z
//! updated: 2026-11-28T09:31:00Z
//! pinned: false
//! ---
//! # Shopping
//!
//! * Milk
//! ```
//!
//! Only the keys the app manages are parsed. Any other front matter lines (for
//! example tags written by another tool) are kept exactly as they were.

use chrono::{DateTime, NaiveDate, SecondsFormat, TimeZone, Utc};

/// Milliseconds since the Unix epoch (UTC).
pub type Millis = i64;

pub fn now_ms() -> Millis {
    Utc::now().timestamp_millis()
}

/// Formats a timestamp the way it is written into front matter (seconds precision, UTC).
pub fn format_time(ms: Millis) -> String {
    match Utc.timestamp_millis_opt(ms).single() {
        Some(t) => t.to_rfc3339_opts(SecondsFormat::Secs, true),
        None => String::new(),
    }
}

/// Parses an RFC 3339 timestamp or a plain `YYYY-MM-DD` date.
pub fn parse_time(s: &str) -> Option<Millis> {
    let s = s.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.timestamp_millis());
    }
    if let Ok(t) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S") {
        return Some(t.and_utc().timestamp_millis());
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return d
            .and_hms_opt(0, 0, 0)
            .map(|t| t.and_utc().timestamp_millis());
    }
    None
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrontMatter {
    pub id: Option<String>,
    pub created: Option<Millis>,
    pub updated: Option<Millis>,
    pub pinned: bool,
    /// Set while the note is in Recently Deleted: when it was deleted.
    pub deleted: Option<Millis>,
    /// Set while the note is in Recently Deleted: the folder to restore it to.
    pub folder: Option<String>,
    /// Per-note math toggle (`math: false` turns math results off for this note).
    pub math: Option<bool>,
    /// The body is encrypted (see [`crate::lock`]). Written only when true.
    pub locked: bool,
    /// Front matter lines this app doesn't manage, preserved verbatim and in order.
    pub extra: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedNote {
    pub fm: FrontMatter,
    /// Whether the file had a front matter block at all.
    pub has_front_matter: bool,
    /// Blank lines between the front matter and the body, preserved on save.
    pub lead: String,
    /// The Markdown body (what the editor shows), with `\n` line endings.
    pub body: String,
}

const MANAGED_KEYS: &[&str] = &[
    "id", "created", "updated", "pinned", "deleted", "folder", "math", "locked",
];

fn unquote(v: &str) -> &str {
    let v = v.trim();
    if v.len() >= 2
        && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')))
    {
        &v[1..v.len() - 1]
    } else {
        v
    }
}

fn parse_bool(v: &str) -> Option<bool> {
    match unquote(v).to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" => Some(true),
        "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Quotes a folder name if YAML would otherwise misread it. Line breaks and
/// other control characters become spaces: a folder named "a\nid: X" (possible
/// on Linux) would otherwise add lines of its own to the front matter. Such a
/// folder can't be restored to anyway (folder names are made safe first).
fn yaml_string(s: &str) -> String {
    let cleaned;
    let s = if s
        .chars()
        .any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}')
    {
        cleaned = s
            .chars()
            .map(|c| {
                if c.is_control() || c == '\u{2028}' || c == '\u{2029}' {
                    ' '
                } else {
                    c
                }
            })
            .collect::<String>();
        cleaned.as_str()
    } else {
        s
    };
    let needs_quotes = s.is_empty()
        || s.starts_with(|c: char| " -?:,[]{}#&*!|>'\"%@`".contains(c))
        || s.ends_with(' ')
        || s.contains(": ")
        || s.contains(" #")
        || parse_bool(s).is_some()
        || s.parse::<f64>().is_ok();
    if needs_quotes {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

fn unescape_double_quoted(raw: &str) -> String {
    let v = raw.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        v[1..v.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else {
        unquote(v).to_string()
    }
}

/// Splits a note file into front matter and body. Never fails: anything that
/// doesn't look like front matter is treated as body text.
pub fn parse(text: &str) -> ParsedNote {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized;
    let text = if text.contains('\r') {
        normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        normalized.as_str()
    } else {
        text
    };

    let no_fm = |text: &str| ParsedNote {
        fm: FrontMatter::default(),
        has_front_matter: false,
        lead: String::new(),
        body: text.to_string(),
    };

    let Some(rest) = text.strip_prefix("---\n") else {
        return no_fm(text);
    };
    // Find the closing line: "---" or "..." on its own line.
    let mut offset = 0;
    let mut close: Option<(usize, usize)> = None; // (fm_end, body_start)
    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim_end_matches('\n').trim_end();
        if trimmed == "---" || trimmed == "..." {
            close = Some((offset, offset + line.len()));
            break;
        }
        offset += line.len();
    }
    let Some((fm_end, body_start)) = close else {
        return no_fm(text);
    };

    let mut fm = FrontMatter::default();
    for line in rest[..fm_end].lines() {
        let managed = line
            .split_once(':')
            .filter(|(k, _)| !k.starts_with(char::is_whitespace))
            .and_then(|(k, v)| {
                let key = k.trim();
                MANAGED_KEYS.contains(&key).then_some((key, v))
            });
        let Some((key, value)) = managed else {
            fm.extra.push(line.to_string());
            continue;
        };
        let ok = match key {
            "id" => {
                let v = unquote(value);
                if v.is_empty() {
                    false
                } else {
                    fm.id = Some(v.to_string());
                    true
                }
            }
            "created" => parse_time(unquote(value))
                .map(|t| fm.created = Some(t))
                .is_some(),
            "updated" => parse_time(unquote(value))
                .map(|t| fm.updated = Some(t))
                .is_some(),
            "deleted" => parse_time(unquote(value))
                .map(|t| fm.deleted = Some(t))
                .is_some(),
            "pinned" => parse_bool(value).map(|b| fm.pinned = b).is_some(),
            "math" => parse_bool(value).map(|b| fm.math = Some(b)).is_some(),
            "locked" => parse_bool(value).map(|b| fm.locked = b).is_some(),
            "folder" => {
                fm.folder = Some(unescape_double_quoted(value));
                true
            }
            _ => false,
        };
        if !ok {
            // Unparseable value for a managed key: keep the line as-is.
            fm.extra.push(line.to_string());
        }
    }

    let after = &rest[body_start..];
    let body_offset = after.len() - after.trim_start_matches('\n').len();
    ParsedNote {
        fm,
        has_front_matter: true,
        lead: after[..body_offset].to_string(),
        body: after[body_offset..].to_string(),
    }
}

/// Builds the full file text from front matter and body.
pub fn serialize(fm: &FrontMatter, lead: &str, body: &str) -> String {
    let mut out = String::with_capacity(body.len() + 160);
    out.push_str("---\n");
    if let Some(id) = &fm.id {
        out.push_str(&format!("id: {id}\n"));
    }
    if let Some(t) = fm.created {
        out.push_str(&format!("created: {}\n", format_time(t)));
    }
    if let Some(t) = fm.updated {
        out.push_str(&format!("updated: {}\n", format_time(t)));
    }
    out.push_str(&format!("pinned: {}\n", fm.pinned));
    if let Some(t) = fm.deleted {
        out.push_str(&format!("deleted: {}\n", format_time(t)));
    }
    if let Some(f) = &fm.folder {
        out.push_str(&format!("folder: {}\n", yaml_string(f)));
    }
    if let Some(m) = fm.math {
        out.push_str(&format!("math: {m}\n"));
    }
    if fm.locked {
        out.push_str("locked: true\n");
    }
    for line in &fm.extra {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("---\n");
    out.push_str(lead);
    out.push_str(body);
    out
}

// ---------------------------------------------------------------------------
// Titles, previews and plain text
// ---------------------------------------------------------------------------

/// Removes Markdown syntax from a single line, leaving the readable text.
pub fn strip_line(line: &str) -> String {
    let mut s = line.trim();
    // Block-level prefixes (may be nested, e.g. "> - [ ] ").
    loop {
        let before = s;
        s = s.trim_start_matches('>').trim_start();
        let hashes = s.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && s[hashes..].starts_with([' ', '\t']) {
            s = s[hashes..].trim_start();
        } else if hashes > 0 && hashes <= 6 && s.len() == hashes {
            s = "";
        }
        for marker in ["- ", "* ", "+ "] {
            if let Some(r) = s.strip_prefix(marker) {
                s = r.trim_start();
            }
        }
        let digits = s.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 && digits <= 9 {
            let r = &s[digits..];
            if let Some(r) = r.strip_prefix(". ").or_else(|| r.strip_prefix(") ")) {
                s = r.trim_start();
            }
        }
        for marker in ["[ ] ", "[x] ", "[X] "] {
            if let Some(r) = s.strip_prefix(marker) {
                s = r.trim_start();
            }
        }
        if s == before {
            break;
        }
    }
    // An empty list item or checkbox ("- ", "- [ ] ": the line was trimmed).
    if matches!(s, "-" | "*" | "+" | "[ ]" | "[x]" | "[X]") {
        return String::new();
    }
    if s.starts_with("```") || s.starts_with("~~~") {
        return String::new();
    }
    // A callout ("> [!NOTE] Title", "> [!tip]- Title"): just its title.
    if let Some(rest) = s.strip_prefix("[!")
        && let Some(close) = rest.find(']')
        && close > 0
        && rest[..close]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        s = rest[close + 1..]
            .trim_start_matches(['-', '+'])
            .trim_start();
    }
    // Table rows: drop separator rows, turn pipes into spaces.
    if s.starts_with('|') {
        let is_separator = s.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'));
        if is_separator {
            return String::new();
        }
    }
    strip_inline(s)
}

/// Removes inline Markdown (emphasis, links, images, code ticks, simple HTML tags).
pub fn strip_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    // Where the next `]`, `)`, `>` and `-->` are (each searched for once per
    // stretch of text, not once per `[` or `<`).
    let mut next_bracket = Seek::new(&chars, &[']']);
    let mut next_paren = Seek::new(&chars, &[')']);
    let mut next_angle = Seek::new(&chars, &['>']);
    let mut next_comment_end = Seek::new(&chars, &['-', '-', '>']);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '!' if chars.get(i + 1) == Some(&'[') => {
                i += 1; // image: keep alt text, drop "!"
            }
            '[' => {
                // [text](url) -> text
                if let Some(close) = next_bracket.at_or_after(i + 1)
                    && chars.get(close + 1) == Some(&'(')
                    && let Some(end) = next_paren.at_or_after(close + 2)
                {
                    let text = &chars[i + 1..close];
                    // An image's size ("![Cat|300](…)") is not text.
                    let image = i > 0 && chars[i - 1] == '!';
                    out.extend(if image {
                        without_image_size(text)
                    } else {
                        text
                    });
                    i = end + 1;
                    continue;
                }
                out.push(c);
                i += 1;
            }
            '*' | '~' | '`' => i += 1,
            '_' => {
                // Only strip underscores used as emphasis delimiters, not inside words (a_b_c).
                let prev_word = i > 0 && chars[i - 1].is_alphanumeric();
                let next_word = chars.get(i + 1).is_some_and(|c| c.is_alphanumeric());
                if prev_word && next_word {
                    out.push(c);
                }
                i += 1;
            }
            '<' if chars[i + 1..].starts_with(&['!', '-', '-']) => {
                // An HTML comment (e.g. the "<!-- column -->" between columns) is not text.
                match next_comment_end.at_or_after(i + 4) {
                    Some(j) => i = j + 3,
                    None => {
                        out.push(c);
                        i += 1;
                    }
                }
            }
            '<' => {
                // Drop simple tags like <u>, </u>, <br>, <br/>, and the tags of
                // highlights, coloured text and columns (<mark style="…">,
                // <span style="…">, <div class="columns">).
                if let Some(end) = next_angle.at_or_after(i + 1)
                    && is_dropped_tag(&chars[i + 1..end])
                {
                    i = end + 1;
                    continue;
                }
                out.push(c);
                i += 1;
            }
            '=' if chars.get(i + 1) == Some(&'=') => {
                // "==highlight==" delimiters (but not "a == b" or "a === b").
                let prev = i.checked_sub(1).map(|p| chars[p]);
                let next = chars.get(i + 2).copied();
                let opens = prev
                    .is_none_or(|p| p.is_whitespace() || (p.is_ascii_punctuation() && p != '='))
                    && next.is_some_and(|n| !n.is_whitespace() && n != '=');
                let closes = prev.is_some_and(|p| !p.is_whitespace() && p != '=')
                    && next.is_none_or(|n| {
                        n.is_whitespace() || (n.is_ascii_punctuation() && n != '=')
                    });
                if !(opens || closes) {
                    out.push_str("==");
                }
                i += 2;
            }
            '|' => {
                out.push(' ');
                i += 1;
            }
            '\\' if chars.get(i + 1).is_some_and(|c| c.is_ascii_punctuation()) => {
                out.push(chars[i + 1]);
                i += 2;
            }
            '&' => {
                let rest: String = chars[i..chars.len().min(i + 7)].iter().collect();
                if rest.starts_with("&nbsp;") {
                    out.push(' ');
                    i += 6;
                } else if rest.starts_with("&amp;") {
                    out.push('&');
                    i += 5;
                } else if rest.starts_with("&lt;") {
                    out.push('<');
                    i += 4;
                } else if rest.starts_with("&gt;") {
                    out.push('>');
                    i += 4;
                } else if rest.starts_with("&quot;") {
                    out.push('"');
                    i += 6;
                } else if let Some((ch, len)) = numeric_reference(&chars[i..]) {
                    // "&#32;", "&#160;", "&#x1F600;": the editor writes a space at the
                    // start or end of a line like this so it isn't lost.
                    out.push(ch);
                    i += len;
                } else {
                    out.push(c);
                    i += 1;
                }
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    collapse_ws(&out)
}

/// An image's description without the width the app saves after it, the way
/// Obsidian writes it: "Cat|300" or "Cat|300x200" -> "Cat" (in a table the
/// "|" is written "\|"). Any other "|" stays.
fn without_image_size(alt: &[char]) -> &[char] {
    let mut end = alt.len();
    let digits = |end: usize| {
        alt[..end]
            .iter()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    // "x200": a height (optional).
    let n = digits(end);
    if n > 0 && n <= 5 && end > n && alt[end - n - 1] == 'x' {
        end -= n + 1;
    }
    let n = digits(end);
    if n == 0 || n > 5 || end == n || alt[end - n] == '0' || alt[end - n - 1] != '|' {
        return alt;
    }
    end -= n + 1;
    if end > 0 && alt[end - 1] == '\\' {
        end -= 1;
    }
    &alt[..end]
}

/// A numeric character reference at the start of `chars` ("&#32;", "&#x1F600;"):
/// the character and how many chars it takes up.
fn numeric_reference(chars: &[char]) -> Option<(char, usize)> {
    let hex = matches!(chars.get(2), Some('x' | 'X'));
    let start = if hex { 3 } else { 2 };
    if chars.get(1) != Some(&'#') {
        return None;
    }
    let digits = chars
        .iter()
        .skip(start)
        .take_while(|c| c.is_ascii_hexdigit() && (hex || c.is_ascii_digit()))
        .count();
    if digits == 0 || digits > 7 || chars.get(start + digits) != Some(&';') {
        return None;
    }
    let text: String = chars[start..start + digits].iter().collect();
    let code = u32::from_str_radix(&text, if hex { 16 } else { 10 }).ok()?;
    let ch = char::from_u32(code).filter(|&c| c != '\0')?;
    Some((ch, start + digits + 1))
}

/// Whether [`strip_inline`] drops the tag `<inner>`: a simple tag (`u`, `/u`,
/// `br/`, `br /`: up to 10 letters and digits) or the opening tag of a
/// highlight, coloured text or columns (`mark style="…"`, `span …`, `div …`).
/// Only the start of `inner` is read (it stops at the first character that
/// can't belong there, such as another `<`), so a line full of `<` stays fast.
fn is_dropped_tag(inner: &[char]) -> bool {
    let skip = |mut k: usize, wanted: fn(char) -> bool| {
        while inner.get(k).is_some_and(|&c| wanted(c)) {
            k += 1;
        }
        k
    };
    // "/" (a closing tag) and spaces, then the name.
    let start = skip(skip(0, |c| c == '/'), char::is_whitespace);
    let end = skip(start, |c| c.is_ascii_alphanumeric());
    let name = &inner[start..end];
    if name.is_empty() {
        return false;
    }
    let styled = matches!(
        name,
        ['m', 'a', 'r', 'k'] | ['s', 'p', 'a', 'n'] | ['d', 'i', 'v']
    );
    if styled && inner.get(end).is_some_and(|c| c.is_whitespace()) {
        return true;
    }
    // A simple tag: only spaces, then "/", may follow the name.
    name.len() <= 10 && skip(skip(end, char::is_whitespace), |c| c == '/') == inner.len()
}

/// Finds where `pat` next occurs in `chars`, at or after a position. The
/// positions asked about only move forward, so a match is reused until it is
/// passed, and "none left" is remembered: a line of thousands of `[` without
/// a `]` is scanned once, not once per `[`.
struct Seek<'a> {
    chars: &'a [char],
    pat: &'a [char],
    /// The last search: where it started and what it found.
    last: Option<(usize, Option<usize>)>,
}

impl<'a> Seek<'a> {
    fn new(chars: &'a [char], pat: &'a [char]) -> Self {
        Seek {
            chars,
            pat,
            last: None,
        }
    }

    fn at_or_after(&mut self, start: usize) -> Option<usize> {
        if let Some((from, found)) = self.last
            && from <= start
            && found.is_none_or(|at| at >= start)
        {
            return found;
        }
        let found = (start..self.chars.len()).find(|&j| self.chars[j..].starts_with(self.pat));
        self.last = Some((start, found));
        found
    }
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for c in s.chars() {
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(c);
            last_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn truncate_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((idx, _)) => format!("{}…", s[..idx].trim_end()),
        None => s.to_string(),
    }
}

/// Plain-text lines of the body (Markdown removed, empty lines skipped).
fn text_lines(body: &str) -> impl Iterator<Item = String> + '_ {
    let mut in_fence = false;
    body.lines().filter_map(move |line| {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
            return None;
        }
        let s = if in_fence {
            line.trim().to_string()
        } else {
            strip_line(line)
        };
        (!s.is_empty()).then_some(s)
    })
}

/// The note's title: its first non-empty line, without Markdown.
pub fn derive_title(body: &str) -> String {
    text_lines(body)
        .next()
        .map(|t| truncate_chars(&t, 200))
        .unwrap_or_default()
}

/// One line of preview text: the first text after the title line.
pub fn derive_preview(body: &str) -> String {
    // [[Note links]] read as their text ("see [[Plan|the plan]]" -> "see the plan").
    let body = crate::links::shown_text(body);
    let mut lines = text_lines(&body).skip(1);
    let mut out = String::new();
    for l in lines.by_ref() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&l);
        if out.chars().count() >= 160 {
            break;
        }
    }
    truncate_chars(&out, 160)
}

/// The whole body as plain text (for the search index).
pub fn plain_text(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    for l in text_lines(body) {
        out.push_str(&l);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_cant_add_front_matter_lines() {
        let fm = FrontMatter {
            id: Some("01REAL".into()),
            deleted: Some(1_800_000_000_000),
            folder: Some("a\nid: 01FAKE\n---\nlocked: true\r\nz\u{2028}w\u{85}".into()),
            ..Default::default()
        };
        let text = serialize(&fm, "", "Body\n");
        let p = parse(&text);
        assert_eq!(p.fm.id.as_deref(), Some("01REAL"));
        assert!(!p.fm.locked);
        assert!(p.fm.extra.is_empty(), "{:?}", p.fm.extra);
        assert_eq!(p.body, "Body\n");
        assert_eq!(
            p.fm.folder.as_deref(),
            Some("a id: 01FAKE --- locked: true  z w ")
        );
        // Every front matter line is one of ours.
        let fm_text = text.split("---\n").nth(1).unwrap();
        assert_eq!(fm_text.lines().count(), 4, "{fm_text}");
        // Ordinary names are unchanged.
        let fm = FrontMatter {
            folder: Some("Work/Projects".into()),
            ..Default::default()
        };
        assert_eq!(
            parse(&serialize(&fm, "", "")).fm.folder.as_deref(),
            Some("Work/Projects")
        );
    }

    #[test]
    fn parses_and_reserializes_exactly() {
        let text = "---\nid: 01ABC\ncreated: 2026-11-28T09:30:12Z\nupdated: 2026-11-28T09:31:00Z\npinned: true\n---\n# Hello\n\nWorld\n";
        let p = parse(text);
        assert!(p.has_front_matter);
        assert_eq!(p.fm.id.as_deref(), Some("01ABC"));
        assert!(p.fm.pinned);
        assert_eq!(p.body, "# Hello\n\nWorld\n");
        assert_eq!(serialize(&p.fm, &p.lead, &p.body), text);
    }

    #[test]
    fn previews_decode_character_references() {
        // The editor keeps a space at the end of a line as "&#32;" (templates
        // like "**Attendees:** {cursor}" leave one).
        assert_eq!(
            derive_preview("# Meeting\n\n**Attendees:**&#32;\n\n## Notes\n"),
            "Attendees: Notes"
        );
        assert_eq!(strip_inline("&#160;"), "");
        assert_eq!(
            strip_inline("caf&#233; &#x1F600; &quot;hi&quot;"),
            "café 😀 \"hi\""
        );
        // Not references: left as typed.
        assert_eq!(
            strip_inline("a &# b &#; c &#12x; d &#0;"),
            "a &# b &#; c &#12x; d &#0;"
        );
        assert_eq!(strip_inline("&#99999999;"), "&#99999999;");
        // Empty list items and checkboxes aren't text.
        assert_eq!(
            derive_preview("# Meeting\n\n## Notes\n\n- \n\n## Action items\n\n- [ ] \n* \n"),
            "Notes Action items"
        );
        assert_eq!(strip_line("- [ ] buy milk"), "buy milk");
        assert_eq!(strip_line("---"), "---");
    }

    #[test]
    fn locked_flag_is_written_only_when_set() {
        let fm = FrontMatter {
            id: Some("A".into()),
            ..Default::default()
        };
        assert!(!serialize(&fm, "", "x").contains("locked"));
        let fm = FrontMatter { locked: true, ..fm };
        let text = serialize(&fm, "", "x");
        assert!(text.contains("\nlocked: true\n"));
        assert!(parse(&text).fm.locked);
        assert!(parse(&text).fm.extra.is_empty());
    }

    #[test]
    fn keeps_unknown_keys_and_blank_lead() {
        let text = "---\nid: X\ntags:\n  - a\n  - b\ncreated: 2026-01-01T00:00:00Z\nupdated: 2026-01-02T00:00:00Z\npinned: false\n---\n\n# T\n";
        let p = parse(text);
        assert_eq!(p.fm.extra, vec!["tags:", "  - a", "  - b"]);
        assert_eq!(p.lead, "\n");
        assert_eq!(p.body, "# T\n");
        let out = serialize(&p.fm, &p.lead, &p.body);
        assert!(out.contains("tags:\n  - a\n  - b\n"));
        assert!(out.ends_with("---\n\n# T\n"));
    }

    #[test]
    fn no_front_matter() {
        let p = parse("# Just markdown\n\ntext");
        assert!(!p.has_front_matter);
        assert_eq!(p.body, "# Just markdown\n\ntext");
        // A lone --- line is a horizontal rule, not front matter.
        let p = parse("---\nno closing fence");
        assert!(!p.has_front_matter);
    }

    #[test]
    fn crlf_and_bom() {
        let p = parse("\u{feff}---\r\nid: A\r\npinned: false\r\n---\r\nHi\r\n");
        assert_eq!(p.fm.id.as_deref(), Some("A"));
        assert_eq!(p.body, "Hi\n");
    }

    #[test]
    fn folder_roundtrips_with_quotes() {
        for f in [
            "Work",
            "a: b",
            "true",
            "123",
            " spaced",
            "#tag",
            "Quote \"x\"",
        ] {
            let fm = FrontMatter {
                id: Some("A".into()),
                folder: Some(f.into()),
                ..Default::default()
            };
            let p = parse(&serialize(&fm, "", "body"));
            assert_eq!(p.fm.folder.as_deref(), Some(f), "folder {f:?}");
        }
    }

    #[test]
    fn times() {
        let t = parse_time("2026-11-28T09:30:12Z").unwrap();
        assert_eq!(format_time(t), "2026-11-28T09:30:12Z");
        assert!(parse_time("2026-11-28").is_some());
        assert!(parse_time("2026-11-28T10:30:12+01:00").is_some());
        assert!(parse_time("nope").is_none());
    }

    #[test]
    fn titles_and_previews() {
        assert_eq!(
            derive_title("# Shopping list\n\n* Milk\n* Eggs"),
            "Shopping list"
        );
        assert_eq!(
            derive_preview("# Shopping list\n\n* Milk\n* Eggs"),
            "Milk Eggs"
        );
        assert_eq!(
            derive_title("\n\n  **Bold** _title_ here\nnext"),
            "Bold title here"
        );
        assert_eq!(derive_title("- [ ] Buy [milk](http://x)"), "Buy milk");
        assert_eq!(derive_title(""), "");
        assert_eq!(derive_title("#hashtag start"), "#hashtag start");
        assert_eq!(derive_title("a_b_c = 5"), "a_b_c = 5");
        assert_eq!(derive_title("<u>Under</u> line"), "Under line");
        assert_eq!(derive_title("```\ncode line\n```"), "code line");
        assert_eq!(derive_title("| a | b |\n|---|---|\n| 1 | 2 |"), "a b");
    }

    #[test]
    fn plain_text_strips_syntax() {
        let t = plain_text(
            "# Title\n\n* **one**\n- two\n1. three\n> quote\n\n![cat](_attachments/c.png)",
        );
        assert_eq!(t, "Title\none\ntwo\nthree\nquote\ncat\n");
    }

    #[test]
    fn image_sizes_are_not_text() {
        // A resized picture: "![Cat|300](…)" (Obsidian's way of writing a width).
        let body = "# Pets\n\n![Cat|300](_attachments/c.png) and ![Dog|120x80](d.png)\n\n| a |\n| --- |\n| ![Sketch\\|250](s.svg) |\n";
        assert_eq!(plain_text(body), "Pets\nCat and Dog\na\nSketch\n");
        assert_eq!(derive_preview(body), "Cat and Dog a Sketch");
        assert_eq!(derive_title("![Sketch|400](_attachments/s.svg)"), "Sketch");
        assert_eq!(derive_title("![|400](_attachments/s.svg)"), "");
        // Other "|" in a description stay.
        assert_eq!(strip_inline("![a|b](x.png)"), "a|b");
        assert_eq!(strip_inline("![Score|0](x.png)"), "Score|0");
        assert_eq!(strip_inline("![v|123456](x.png)"), "v|123456");
        assert_eq!(strip_inline("![Catx200](x.png)"), "Catx200");
        // Links aren't images: their text is kept as written.
        assert_eq!(strip_inline("[Cat|300](x.png)"), "Cat|300");
        // Still an image, still a has:image note, and its file is still found
        // (e.g. for a folder's zip).
        assert_eq!(flags("![Cat|300](_attachments/c.png)"), HAS_IMAGE);
        assert_eq!(
            crate::csvtext::link_destinations(body),
            vec!["_attachments/c.png", "d.png", "s.svg"]
        );
    }

    #[test]
    fn tags_links_and_comments_in_plain_text() {
        // Which tags are dropped (simple ones, and the opening tags of
        // highlights, coloured text and columns), which links become their text.
        let cases = [
            (
                "<u>Under</u> </ u> <br /> <br/ > < /u> x",
                "Under <br/ > < /u> x",
            ),
            (
                "<mark style=\"a\">m</mark> <mark>n</mark> <span\tclass=\"c\">s</span> <div>d</div>",
                "m n s d",
            ),
            (
                "<abcdefghij>ten <abcdefghijk>eleven <a <b> <a href=\"x\">link</a>",
                "ten <abcdefghijk>eleven <a <a href=\"x\">link",
            ),
            ("[a] [b](c) [d [e](f) g] [h](i [j](k)", "[a] b d [e g] h"),
            ("x <!-- c --> y <!-- open", "x y <!-- open"),
            ("a < b > c", "a c"),
        ];
        for (md, text) in cases {
            assert_eq!(strip_inline(md), text, "{md:?}");
        }
    }

    #[test]
    fn plain_text_of_callouts_columns_and_highlights() {
        let body = "# T\n\n> [!WARNING] Careful\n> Body\n\n> [!tip]-\n> Folded\n\n<div class=\"columns\">\n\nLeft\n\n<!-- column -->\n\nRight\n\n</div>\n\nSome ==marked== and <mark style=\"background: #BBFABBA6;\">green</mark> <span style=\"color: #E5484D;\">red</span> text\n\na == b, x==y==z, a === b\n";
        assert_eq!(
            plain_text(body),
            "T\nCareful\nBody\nFolded\nLeft\nRight\nSome marked and green red text\na == b, x==y==z, a === b\n"
        );
        assert_eq!(
            derive_preview(body),
            "Careful Body Folded Left Right Some marked and green red text a == b, x==y==z, a === b"
        );
    }
}

/// [`flags`]: has a checklist.
pub const HAS_CHECKLIST: u8 = 1;
/// [`flags`]: has an unticked checklist item.
pub const HAS_TODO: u8 = 2;
/// [`flags`]: has an image.
pub const HAS_IMAGE: u8 = 4;
/// [`flags`]: has a web link.
pub const HAS_LINK: u8 = 8;
/// [`flags`]: has an attached file (other than an image).
pub const HAS_ATTACHMENT: u8 = 16;
/// [`flags`]: has a reminder that isn't ticked off (see crate::reminders).
pub const HAS_REMINDER: u8 = 32;

/// Cheap content markers of a Markdown body (for `has:` search filters).
/// Code blocks are skipped.
pub fn flags(body: &str) -> u8 {
    let mut f = 0;
    let mut fence = false;
    for line in body.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        let item = t
            .strip_prefix("- ")
            .or_else(|| t.strip_prefix("* "))
            .or_else(|| t.strip_prefix("+ "));
        if let Some(rest) = item {
            if rest.starts_with("[ ]") {
                f |= HAS_CHECKLIST | HAS_TODO;
            } else if rest.starts_with("[x]") || rest.starts_with("[X]") {
                f |= HAS_CHECKLIST;
            }
        }
        if t.contains("<img") {
            f |= HAS_IMAGE;
        }
        if t.contains("http://") || t.contains("https://") || t.contains("www.") {
            f |= HAS_LINK;
        }
        // Markdown links and images: [text](target) / ![alt](target).
        let mut rest = t;
        while let Some(close) = rest.find("](") {
            let image = rest[..close]
                .rfind('[')
                .is_some_and(|o| o > 0 && rest.as_bytes()[o - 1] == b'!');
            let after = &rest[close + 2..];
            let end = after.find(')').unwrap_or(after.len());
            let target = &after[..end];
            if image {
                f |= HAS_IMAGE;
            } else if target.contains(crate::ATTACHMENTS_DIR) {
                f |= HAS_ATTACHMENT;
            }
            rest = &after[end..];
        }
    }
    if body.contains(crate::reminders::REMINDER)
        && crate::reminders::extract(body)
            .iter()
            .any(|r| !r.done && !r.countdown)
    {
        f |= HAS_REMINDER;
    }
    f
}

#[cfg(test)]
mod flag_tests {
    use super::*;

    #[test]
    fn content_flags() {
        assert_eq!(
            flags("# A\n\n- [ ] milk\n- [x] eggs"),
            HAS_CHECKLIST | HAS_TODO
        );
        assert_eq!(flags("- [x] done"), HAS_CHECKLIST);
        assert_eq!(flags("![pic](_attachments/a.png)"), HAS_IMAGE);
        assert_eq!(flags("[report.pdf](_attachments/b.pdf)"), HAS_ATTACHMENT);
        assert_eq!(flags("see https://example.com"), HAS_LINK);
        assert_eq!(flags("```\n- [ ] not a todo\n```"), 0);
        assert_eq!(flags("Bins ⏰ 2026-12-01 07:00"), HAS_REMINDER);
        assert_eq!(flags("- [x] Bins ⏰ 2026-12-01 07:00"), HAS_CHECKLIST);
        assert_eq!(flags("`⏰ 2026-12-01 07:00`"), 0);
        assert_eq!(flags("plain"), 0);
    }
}
