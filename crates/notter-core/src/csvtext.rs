//! The text of CSV and TSV files linked from notes, for the search index.
//!
//! A note links a table file with an ordinary Markdown link relative to its
//! own folder, like any attachment: `[sales.csv](../_attachments/01jabc.csv)`
//! or `[my file.csv](<_attachments/my file.csv> "title")`. So that search
//! finds the note by what's in the table, the index gets the rows of every
//! such file after the note's own text: one line per record, cells joined by
//! " · " (which also reads well as a search snippet).
//!
//! * Only links to a `.csv` / `.tsv` file (any case) inside the notes folder
//!   count: no URLs, absolute paths, `..` past the notes folder or plain
//!   `#anchors`. Images (`![..](..)`) and code blocks are skipped.
//! * Each file is read up to [`MAX_FILE_BYTES`] and a note's files up to
//!   [`MAX_NOTE_BYTES`] together, cut at the last line break inside the cap.
//!   Only the first [`MAX_TABLES`] files a note links count.
//! * Text is UTF-8 (a byte order mark is skipped), or UTF-16 when the file
//!   starts with its byte order mark. Files that look binary are skipped.
//! * Records follow RFC 4180: quoted fields may hold the delimiter, line
//!   breaks (indexed as spaces) and `""` (a quote). The delimiter is a tab
//!   for `.tsv`, otherwise whichever of `,` `;` tab `|` the first record uses
//!   most (outside quotes), `,` if none.
//!
//! Locked notes never get any of this (see `library::index_text`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Most bytes read from one file.
pub const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
/// Most bytes read from all the files one note links.
pub const MAX_NOTE_BYTES: usize = 8 * 1024 * 1024;
/// Most table files looked at for one note (the first ones it links).
pub const MAX_TABLES: usize = 100;
/// Between the cells of a record.
const CELL_SEPARATOR: &str = " · ";
/// Delimiters a `.csv` file may use, most likely first (wins ties).
const DELIMITERS: [char; 4] = [',', ';', '\t', '|'];

/// A CSV/TSV file a note links to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedTable {
    /// Path relative to the notes folder, with `/`.
    pub path: String,
    /// Whether the file was there when the note was indexed.
    pub found: bool,
}

/// Is this the name (or path) of a file whose text is indexed?
pub fn is_table_name(name: &str) -> bool {
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    ext.eq_ignore_ascii_case("csv") || ext.eq_ignore_ascii_case("tsv")
}

/// Quick check before looking for links: does `text` contain ".csv" or
/// ".tsv" (any case) at all? Most notes don't and skip the rest.
pub fn may_link_tables(text: &str) -> bool {
    let b = text.as_bytes();
    text.match_indices('.').any(|(i, _)| {
        // `| 0x20` lowercases ASCII letters and maps no other byte to these.
        b.get(i + 1..i + 4).is_some_and(|ext| {
            matches!(ext[0] | 0x20, b'c' | b't') && ext[1] | 0x20 == b's' && ext[2] | 0x20 == b'v'
        })
    })
}

/// Appends the records of the CSV/TSV files linked from the note at
/// `note_path` (relative to `root`) to `out`, and returns the files it links
/// (missing ones included, each once).
pub fn append_linked_tables(
    root: &Path,
    note_path: &str,
    body: &str,
    out: &mut String,
) -> Vec<LinkedTable> {
    if !may_link_tables(body) {
        return Vec::new();
    }
    let dir = note_path.rsplit_once('/').map_or("", |(d, _)| d);
    let mut tables: Vec<LinkedTable> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut read: HashSet<PathBuf> = HashSet::new();
    let mut real_root: Option<PathBuf> = None;
    let mut budget = MAX_NOTE_BYTES;
    for dest in table_links(body) {
        if tables.len() >= MAX_TABLES {
            break;
        }
        let Some(rel) = resolve(dir, &dest) else {
            continue;
        };
        if !is_table_name(&rel) || !seen.insert(rel.clone()) {
            continue;
        }
        let abs = rel.split('/').fold(root.to_path_buf(), |p, s| p.join(s));
        let found = abs.is_file();
        tables.push(LinkedTable {
            path: rel.clone(),
            found,
        });
        if !found || budget == 0 {
            continue;
        }
        // Only files really inside the notes folder (a symlink could point
        // elsewhere), each read once (two spellings can be the same file).
        let Ok(real) = abs.canonicalize() else {
            continue;
        };
        if real_root.is_none() {
            real_root = root.canonicalize().ok();
        }
        if !real_root.as_ref().is_some_and(|r| real.starts_with(r)) || read.contains(&real) {
            continue;
        }
        let Some((text, used)) = read_capped(&real, budget.min(MAX_FILE_BYTES)) else {
            continue;
        };
        budget -= used;
        read.insert(real);
        let delimiter = if rel
            .rsplit_once('.')
            .is_some_and(|(_, e)| e.eq_ignore_ascii_case("tsv"))
        {
            '\t'
        } else {
            detect_delimiter(&text)
        };
        append_records(&text, delimiter, out);
    }
    tables
}

// ---------------------------------------------------------------------------
// Links
// ---------------------------------------------------------------------------

/// Destinations of the Markdown links (not images) to `.csv` / `.tsv` files in
/// `body`, in order, as written (backslash escapes removed, still
/// percent-encoded). Fenced code blocks are skipped.
pub fn table_links(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    scan_links(body, may_link_tables, |dest, image| {
        let path = dest.split(['?', '#']).next().unwrap_or("");
        if !image && is_table_name(path) {
            out.push(dest);
        }
    });
    out
}

/// Destinations of every Markdown link and image in `body`, in order, as
/// written (backslash escapes removed, still percent-encoded; resolve them
/// with [`resolve`]). Fenced code blocks are skipped.
pub fn link_destinations(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    scan_links(body, |line| line.contains("]("), |dest, _| out.push(dest));
    out
}

/// Calls `found(destination, is_image)` for each link on the lines that pass
/// `may_link` (a quick check), outside fenced code blocks.
fn scan_links(body: &str, may_link: impl Fn(&str) -> bool, mut found: impl FnMut(String, bool)) {
    let mut fence = false;
    for line in body.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence || !may_link(line) {
            continue;
        }
        let bytes = line.as_bytes();
        let mut from = 0;
        // A link's text can't reach back into the link before it (this also
        // keeps long lines with many links linear).
        let mut last_end = 0;
        while let Some(p) = line[from..].find("](") {
            let close = from + p;
            let Some((dest, end)) = link_destination(line, close + 2) else {
                from = close + 2;
                continue;
            };
            let open = label_start(&bytes[last_end..close]).map(|o| last_end + o);
            from = end;
            last_end = end;
            let Some(open) = open else {
                continue; // "text](x)" without "[": not a link
            };
            let image = open > 0 && bytes[open - 1] == b'!';
            found(dest, image);
        }
    }
}

/// Where the `[` that matches the `]` right after `text` is.
fn label_start(text: &[u8]) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = text.len();
    while i > 0 {
        i -= 1;
        if i > 0 && text[i - 1] == b'\\' {
            continue;
        }
        match text[i] {
            b']' => depth += 1,
            b'[' if depth == 0 => return Some(i),
            b'[' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Parses the destination of a link (and its optional title) starting right
/// after `(`: `<dest with spaces>` or `dest(with)(balanced)parens`. Returns
/// the destination with backslash escapes removed, and where the link ends
/// (after its `)`).
fn link_destination(line: &str, start: usize) -> Option<(String, usize)> {
    let b = line.as_bytes();
    let skip_spaces = |mut i: usize| {
        while matches!(b.get(i), Some(b' ' | b'\t')) {
            i += 1;
        }
        i
    };
    let escaped = |i: usize| b[i] == b'\\' && b.get(i + 1).is_some_and(u8::is_ascii_punctuation);
    let mut i = skip_spaces(start);
    // Only ASCII bytes are looked at, so the bytes copied stay valid UTF-8.
    let mut dest: Vec<u8> = Vec::new();
    if b.get(i) == Some(&b'<') {
        i += 1;
        loop {
            match *b.get(i)? {
                b'>' => {
                    i += 1;
                    break;
                }
                b'<' => return None,
                _ if escaped(i) => {
                    dest.push(b[i + 1]);
                    i += 2;
                }
                c => {
                    dest.push(c);
                    i += 1;
                }
            }
        }
    } else {
        let mut depth = 0usize;
        while let Some(&c) = b.get(i) {
            match c {
                b' ' | b'\t' => break,
                b')' if depth == 0 => break,
                _ if escaped(i) => {
                    dest.push(b[i + 1]);
                    i += 2;
                    continue;
                }
                // Nesting is limited like CommonMark parsers do (cmark: 32),
                // which also keeps runs of "](" from being scanned again and again.
                b'(' if depth == 32 => return None,
                b'(' => depth += 1,
                b')' => depth -= 1,
                c if c.is_ascii_control() => return None,
                _ => {}
            }
            dest.push(c);
            i += 1;
        }
    }
    i = skip_spaces(i);
    if let Some(&q) = b.get(i).filter(|q| matches!(q, b'"' | b'\'' | b'(')) {
        // A title: "…", '…' or (…).
        let end = if q == b'(' { b')' } else { q };
        i += 1;
        loop {
            match *b.get(i)? {
                b'\\' => i += 2,
                c if c == end => break,
                b'(' if q == b'(' => return None,
                _ => i += 1,
            }
        }
        i = skip_spaces(i + 1);
    }
    if b.get(i) != Some(&b')') {
        return None;
    }
    Some((String::from_utf8(dest).ok()?, i + 1))
}

/// The file a link destination points to, relative to the notes folder, for a
/// note in folder `dir` ("" = top level). `None` for anything that isn't a
/// path inside the notes folder: URLs, absolute paths, `..` past the notes
/// folder, a plain `#anchor`.
pub fn resolve(dir: &str, dest: &str) -> Option<String> {
    let path = dest.split(['?', '#']).next().unwrap_or("");
    if path.is_empty() {
        return None;
    }
    let path = percent_decode(path);
    if path.starts_with(['/', '\\']) {
        return None;
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            // "https:", "C:", "file:" …
            p if p.contains([':', '\0']) => return None,
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(h), Some(l)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------

/// Reads up to `cap` bytes of a file as text, cut at the last line break if
/// the file is longer. Also returns how many bytes it read. `None` if it
/// can't be read or looks binary.
fn read_capped(path: &Path, cap: usize) -> Option<(String, usize)> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(cap as u64 + 1).read_to_end(&mut bytes).ok()?;
    let more = bytes.len() > cap;
    bytes.truncate(cap);
    let mut text = decode(&bytes);
    if more {
        text.truncate(text.rfind('\n').map_or(0, |i| i + 1));
    }
    // Text files don't contain NUL characters; spreadsheets (.xlsx) and the like do.
    if text.as_bytes()[..text.len().min(8192)].contains(&0) {
        return None;
    }
    Some((text, bytes.len()))
}

/// Bytes -> text: UTF-16 when the file starts with its byte order mark,
/// otherwise UTF-8 (invalid bytes become U+FFFD).
pub fn decode(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], le: bool| -> String {
        // An odd last byte (a file cut short) is dropped.
        let units = rest.as_chunks::<2>().0.iter().map(|&pair| {
            if le {
                u16::from_le_bytes(pair)
            } else {
                u16::from_be_bytes(pair)
            }
        });
        char::decode_utf16(units)
            .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    };
    let text = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(rest).into_owned()
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        utf16(rest, true)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        utf16(rest, false)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_string(),
        None => text,
    }
}

// ---------------------------------------------------------------------------
// CSV
// ---------------------------------------------------------------------------

/// The delimiter a CSV file uses: whichever of `,` `;` tab `|` appears most
/// often in its first record (outside quotes); `,` if none does.
pub fn detect_delimiter(text: &str) -> char {
    let mut counts = [0usize; DELIMITERS.len()];
    let mut quoted = false;
    for c in text.trim_start_matches(['\r', '\n']).chars() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '\r' | '\n' => break,
            c => {
                if let Some(i) = DELIMITERS.iter().position(|&d| d == c) {
                    counts[i] += 1;
                }
            }
        }
    }
    let mut best = 0;
    for i in 1..DELIMITERS.len() {
        if counts[i] > counts[best] {
            best = i;
        }
    }
    DELIMITERS[best]
}

/// Appends the records of CSV `text` to `out`, one line each: the non-empty
/// cells (trimmed) joined by " · ". Line breaks inside quoted cells become
/// spaces; blank records are left out.
pub fn append_records(text: &str, delimiter: char, out: &mut String) {
    fn end_cell(cell: &mut String, out: &mut String, cells: &mut usize) {
        let t = cell.trim();
        if !t.is_empty() {
            if *cells > 0 {
                out.push_str(CELL_SEPARATOR);
            }
            out.push_str(t);
            *cells += 1;
        }
        cell.clear();
    }
    let mut cell = String::new();
    let mut cells = 0usize; // non-empty cells written for this record
    let mut quoted = false;
    let mut field_start = true;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => quoted = false,
                '\r' | '\n' => {
                    if c == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    cell.push(' ');
                }
                c => cell.push(c),
            }
            continue;
        }
        match c {
            // A quote only starts a quoted field at its very start; elsewhere it's a character.
            '"' if field_start => {
                quoted = true;
                field_start = false;
            }
            c if c == delimiter => {
                end_cell(&mut cell, out, &mut cells);
                field_start = true;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                end_cell(&mut cell, out, &mut cells);
                if cells > 0 {
                    out.push('\n');
                }
                cells = 0;
                field_start = true;
            }
            c => {
                cell.push(c);
                field_start = false;
            }
        }
    }
    end_cell(&mut cell, out, &mut cells);
    if cells > 0 {
        out.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records(text: &str, delimiter: char) -> String {
        let mut out = String::new();
        append_records(text, delimiter, &mut out);
        out
    }

    #[test]
    fn records_become_lines() {
        assert_eq!(
            records("Name,Amount\nAlice,10\r\nBob,20", ','),
            "Name · Amount\nAlice · 10\nBob · 20\n"
        );
        // Quoted fields: delimiters, line breaks and doubled quotes inside.
        assert_eq!(
            records(
                "id,note\n1,\"Hello, world\"\n2,\"two\nlines\"\n3,\"say \"\"hi\"\"\"\n",
                ','
            ),
            "id · note\n1 · Hello, world\n2 · two lines\n3 · say \"hi\"\n"
        );
        // CRLF inside quotes is one space; a quote inside an unquoted field is a character.
        assert_eq!(records("\"a\r\nb\",5\"x\n", ','), "a b · 5\"x\n");
        // Blank records and empty cells are left out, cells are trimmed.
        assert_eq!(records("\n\na, ,c\n,,\n\r\n  x  ;\n", ','), "a · c\nx  ;\n");
        assert_eq!(records("a\tb c\td", '\t'), "a · b c · d\n");
        assert_eq!(records("", ','), "");
        // An unterminated quote runs to the end.
        assert_eq!(records("a,\"b\nc", ','), "a · b c\n");
    }

    #[test]
    fn delimiter_is_detected_from_the_first_record() {
        assert_eq!(detect_delimiter("a;b;c\n1,5;2,5;3"), ';');
        assert_eq!(detect_delimiter("a\tb\tc"), '\t');
        assert_eq!(detect_delimiter("a|b|c,d"), '|');
        assert_eq!(detect_delimiter("\n\n\"x;y;z\",b,c\n;;;;;;"), ',');
        assert_eq!(detect_delimiter("single column\n1"), ',');
        assert_eq!(detect_delimiter("a;b,c"), ','); // tie: comma first
    }

    #[test]
    fn decodes_bom_and_utf16() {
        assert_eq!(decode(b"\xEF\xBB\xBFcaf\xC3\xA9"), "café");
        let le: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("a,é\n".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        assert_eq!(decode(&le), "a,é\n");
        let be: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain("x;y".encode_utf16().flat_map(u16::to_be_bytes))
            .collect();
        assert_eq!(decode(&be), "x;y");
        assert_eq!(decode(b"ok\xFF"), "ok\u{FFFD}");
    }

    #[test]
    fn finds_links_to_table_files() {
        let body = "# Data\n\
            [sales.csv](../_attachments/01jabc.csv) and [b](<_attachments/my file.TSV> \"Title\")\n\
            ![chart](_attachments/chart.csv)\n\
            [my_file [1].csv](<_attachments/my file [1].csv>)\n\
            [web](https://example.com/x.csv) [x](a\\(1\\).csv) [y](p(q).csv 'title')\n\
            [doc](_attachments/a.pdf) [frag](t.csv#row) [nolabel](no-close.csv\n\
            ```\n[code](_attachments/code.csv)\n```\n\
            not a link](x.csv)\n";
        assert_eq!(
            table_links(body),
            vec![
                "../_attachments/01jabc.csv",
                "_attachments/my file.TSV",
                "_attachments/my file [1].csv",
                "https://example.com/x.csv",
                "a(1).csv",
                "p(q).csv",
                "t.csv#row",
            ]
        );
        assert!(!may_link_tables("# Plain\n\nnothing to see. csv"));
        assert!(may_link_tables("x.CsV"));
    }

    #[test]
    fn long_odd_lines_stay_fast() {
        // Each would take minutes if every "](" scanned the rest of the line.
        for unit in [
            "](",
            "](x (a",
            "](a) ",
            "[a](b.csv) ",
            "](a",
            "[[[[",
            "](<a",
        ] {
            let line = format!("{}[t](t.csv)", unit.repeat(400_000 / unit.len()));
            let start = std::time::Instant::now();
            let links = table_links(&line);
            assert!(links.len() <= 40_000, "{unit:?}");
            assert!(
                start.elapsed().as_secs() < 5,
                "{unit:?} took {:?}",
                start.elapsed()
            );
        }
    }

    #[test]
    fn links_resolve_inside_the_notes_folder_only() {
        assert_eq!(
            resolve("Work", "../_attachments/a.csv").as_deref(),
            Some("_attachments/a.csv")
        );
        assert_eq!(
            resolve("", "_attachments/my%20file.csv").as_deref(),
            Some("_attachments/my file.csv")
        );
        assert_eq!(
            resolve("A/B", "./data/x.csv?raw#top").as_deref(),
            Some("A/B/data/x.csv")
        );
        assert_eq!(resolve("Work", "../../outside.csv"), None);
        assert_eq!(resolve("", "../outside.csv"), None);
        assert_eq!(resolve("", "%2E%2E/outside.csv"), None);
        assert_eq!(resolve("", "/etc/x.csv"), None);
        assert_eq!(resolve("", "\\\\server\\share\\x.csv"), None);
        assert_eq!(resolve("", "C:\\data\\x.csv"), None);
        assert_eq!(resolve("", "https://example.com/x.csv"), None);
        assert_eq!(resolve("", "file:///x.csv"), None);
        assert_eq!(resolve("", "#section"), None);
        assert_eq!(resolve("", ""), None);
    }

    #[test]
    fn each_file_once_missing_ones_listed() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("_attachments")).unwrap();
        std::fs::write(root.join("_attachments/a.csv"), "x,y\n").unwrap();
        std::fs::write(root.join("_attachments/bin.csv"), b"PK\x03\x04\0\0\0").unwrap();
        let utf16: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain(
                "name;city\r\nÅsa;Malmö\r\n"
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes),
            )
            .collect();
        std::fs::write(root.join("_attachments/excel.csv"), utf16).unwrap();
        let body = "[1](../_attachments/a.csv) [2](<../_attachments/a.csv>)\n\
            [3](../_attachments/../_attachments/a.csv) [gone](../_attachments/gone.tsv)\n\
            [pdf](../_attachments/a.pdf) [bin](../_attachments/bin.csv)\n\
            [unicode](../_attachments/excel.csv)\n";
        let mut out = String::from("Note\n");
        let tables = append_linked_tables(root, "Work/Note.md", body, &mut out);
        assert_eq!(out, "Note\nx · y\nname · city\nÅsa · Malmö\n");
        let listed: Vec<(&str, bool)> = tables.iter().map(|t| (t.path.as_str(), t.found)).collect();
        assert_eq!(
            listed,
            vec![
                ("_attachments/a.csv", true),
                ("_attachments/gone.tsv", false),
                ("_attachments/bin.csv", true),
                ("_attachments/excel.csv", true),
            ]
        );
        // Notes without such links don't look any further.
        let mut out = String::new();
        assert!(append_linked_tables(root, "N.md", "[a](_attachments/a.pdf)", &mut out).is_empty());
        assert!(out.is_empty());
    }

    /// `n` lines of exactly 100 bytes: "<tag>-<i>,value" padded with spaces.
    fn rows(tag: &str, n: usize) -> String {
        (0..n)
            .map(|i| format!("{:<99}\n", format!("{tag}-{i:07},value")))
            .collect()
    }

    #[test]
    fn reads_are_capped_per_file_and_per_note() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("_attachments")).unwrap();

        // 3 MB file: the whole lines in its first 2 MB.
        std::fs::write(root.join("_attachments/big.csv"), rows("big", 30_000)).unwrap();
        let mut out = String::new();
        append_linked_tables(root, "N.md", "[b](_attachments/big.csv)", &mut out);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), MAX_FILE_BYTES / 100);
        assert_eq!(lines[0], "big-0000000 · value");
        assert_eq!(
            *lines.last().unwrap(),
            format!("big-{:07} · value", MAX_FILE_BYTES / 100 - 1)
        );

        // Six 2,000,000-byte files: four whole ones fit in 8 MB, then the
        // first whole lines of the fifth; nothing of the sixth.
        let mut body = String::new();
        for f in 1..=6 {
            std::fs::write(
                root.join(format!("_attachments/f{f}.csv")),
                rows(&format!("f{f}"), 20_000),
            )
            .unwrap();
            body.push_str(&format!("[f{f}](_attachments/f{f}.csv)\n"));
        }
        let mut out = String::new();
        let tables = append_linked_tables(root, "N.md", &body, &mut out);
        assert_eq!(tables.len(), 6);
        assert!(tables.iter().all(|t| t.found));
        let fifth = (MAX_NOTE_BYTES - 4 * 2_000_000) / 100;
        assert_eq!(out.lines().count(), 4 * 20_000 + fifth);
        assert!(out.contains("f4-0019999 · value\n"));
        assert!(out.ends_with(&format!("f5-{:07} · value\n", fifth - 1)));
        assert!(!out.contains("f6-"));
    }
}
