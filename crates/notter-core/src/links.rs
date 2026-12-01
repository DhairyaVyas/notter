//! Links between notes (`[[Title]]`) and `#tags`.
//!
//! Both are plain text in the Markdown, so the files stay portable (it is the
//! same syntax as Obsidian):
//!
//! * `[[Note title]]` links to the note with that title, `[[Note title|shown
//!   text]]` shows other text. The title is the text between `[[` and `|` or
//!   `]]`, on one line, without `[` or `]`. Titles match case- and
//!   accent-insensitively, with runs of spaces counting as one
//!   ([`title_key`]). Backslash escapes count as the character they escape
//!   (`a\_b` is `a_b`), and `\|` also separates the shown text (that's how a
//!   `|` is written inside a table). Links to notes that don't exist are
//!   allowed. If several notes have the title, the most recently edited one
//!   is the target.
//! * `#tag`: letters, digits, `_` and `-`, with `/` between parts for nested
//!   tags (`#work/meetings`). A tag starts at the start of a line or after
//!   whitespace or one of `( [ { " ' “ ‘ « , ; * _ ~ > |` (so `C#`, `a#b` and
//!   URL fragments aren't tags), and needs at least one letter (`#1` and
//!   `#2024` aren't tags). `# Title` (with a space) is a heading. Unicode
//!   letters are fine (`#café`). Tags match case- and accent-insensitively
//!   ([`tag_key`]); the spelling seen first is kept for display.
//!
//! Nothing counts inside code (fenced and indented code blocks, `code
//! spans`), inline HTML tags, `<autolinks>`, bare URLs or Markdown links and
//! images (`[text](url)`). Locked notes are never scanned ([`of_note`]).
//!
//! The editor (src/lib/editor/linkscan.ts) applies the same rules to the
//! text it shows, so what is highlighted there is what the index finds here.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use serde::Serialize;
use unicode_normalization::char::is_combining_mark;

use crate::fold::fold;
use crate::library::Library;
use crate::note::{self, FrontMatter};
use crate::{Error, Result};

/// Characters that may come right before the `#` of a tag (besides whitespace
/// and the start of a line).
const TAG_PREFIXES: &[char] = &[
    '(', '[', '{', '"', '\'', '“', '‘', '«', ',', ';', '*', '_', '~', '>', '|', '\u{fffc}',
];

/// Longest `[[…]]` content looked at (a runaway `[[` on a long line isn't a link).
const MAX_LINK_BYTES: usize = 1000;

/// Most distinct links kept for one note (the first ones; no real note
/// comes close, and each costs a snippet and a row in the index).
const MAX_LINKS: usize = 10_000;

/// Lines longer than this (in bytes) get link snippets from the text around
/// each link rather than from the whole line, which would be slow with many
/// links on it. No real note has lines that long.
const LONG_LINE: usize = 10_000;

/// How much text on each side of a link on a long line its snippet comes from (bytes).
const SNIPPET_REACH: usize = 400;

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// A `[[Title]]` or `[[Title|shown text]]` link found in Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiLink {
    /// Byte range of the whole `[[…]]`.
    pub range: Range<usize>,
    /// Byte range of the title as written (spaces around it excluded).
    pub target_range: Range<usize>,
    /// The title: escapes removed, whitespace collapsed.
    pub target: String,
    /// The text after `|`, if any.
    pub alias: Option<String>,
}

/// A `#tag` found in Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagRef {
    /// Byte range including the `#`.
    pub range: Range<usize>,
    /// The tag as written, without `#` ("Work/Meetings").
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Link(WikiLink),
    Tag(TagRef),
}

/// A distinct tag of a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteTag {
    /// Normalised for matching ([`tag_key`]).
    pub key: String,
    /// As first written in the note, without `#`.
    pub name: String,
}

/// A distinct link target of a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkTarget {
    /// Normalised title ([`title_key`]).
    pub key: String,
    /// The title as first written.
    pub target: String,
    /// The line holding the first link to it, as plain text.
    pub snippet: String,
}

/// What a note links to and is tagged with (each distinct, in order of appearance).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoteLinks {
    pub tags: Vec<NoteTag>,
    pub links: Vec<LinkTarget>,
}

/// A tag and how many notes use it (see [`crate::Library::tags`]).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TagCount {
    /// Display form, without `#` ("Work/Meetings").
    pub tag: String,
    /// Notes tagged with it or with a tag nested under it.
    pub count: usize,
}

/// A note linking to another one (see [`crate::Library::backlinks`]).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Backlink {
    pub id: String,
    pub title: String,
    pub folder: String,
    /// The line with the link, as plain text.
    pub snippet: String,
}

/// A link in a note (see [`crate::Library::outgoing_links`]).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingLink {
    /// The title as written in the link.
    pub target: String,
    /// The note it opens; `None` if there is no note with that title.
    pub id: Option<String>,
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

/// The key a note title or link target is matched by: whitespace collapsed,
/// case and accents folded ("  Café   Plans " -> "cafe plans").
pub fn title_key(title: &str) -> String {
    fold(&collapse_ws(title))
}

/// The key a tag is matched by: without `#`, case and accents folded
/// ("#Work/Café" -> "work/cafe").
pub fn tag_key(tag: &str) -> String {
    fold(tag.trim().trim_start_matches('#').trim_matches('/'))
}

/// The tags plus the parents of nested tags (`work/meetings` also gives
/// `work`), each once, with their display names.
pub fn with_parents(tags: &[NoteTag]) -> Vec<NoteTag> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for t in tags {
        let keys: Vec<&str> = t.key.split('/').collect();
        let names: Vec<&str> = t.name.split('/').collect();
        // Folding never adds or removes a '/', but stay safe.
        let parts = if keys.len() == names.len() {
            keys.len()
        } else {
            1
        };
        for n in 1..=parts {
            let (key, name) = if parts == 1 {
                (t.key.clone(), t.name.clone())
            } else {
                (keys[..n].join("/"), names[..n].join("/"))
            };
            if seen.insert(key.clone()) {
                out.push(NoteTag { key, name });
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------

/// Tags and link targets of a note. Locked notes have none: their body is
/// encrypted and must never be read.
pub fn of_note(fm: &FrontMatter, body: &str) -> NoteLinks {
    if fm.locked {
        NoteLinks::default()
    } else {
        extract(body)
    }
}

/// Distinct tags and link targets of a Markdown body, in order of appearance.
pub fn extract(md: &str) -> NoteLinks {
    let mut out = NoteLinks::default();
    let mut tags = HashSet::new();
    let mut links = HashSet::new();
    // The text of the last snippet (a line with many links is read once).
    let mut last = None;
    for found in scan(md) {
        match found {
            Found::Tag(t) => {
                let key = tag_key(&t.name);
                if tags.insert(key.clone()) {
                    out.tags.push(NoteTag { key, name: t.name });
                }
            }
            Found::Link(l) => {
                if out.links.len() >= MAX_LINKS {
                    continue;
                }
                let key = title_key(&l.target);
                if links.insert(key.clone()) {
                    out.links.push(LinkTarget {
                        key,
                        snippet: snippet_at(md, &l, &mut last),
                        target: l.target,
                    });
                }
            }
        }
    }
    out
}

/// Every link and tag in a Markdown body, in order, with byte ranges.
pub fn scan(md: &str) -> Vec<Found> {
    let mut out = Vec::new();
    text_chunks(md, |r| scan_inline(md, r, &mut out));
    out
}

/// Calls `f` with the byte range of every piece of inline text in a Markdown
/// body, in order: paragraphs (lines without blank lines between them) and
/// headings. Code blocks (fenced and indented) are left out. Also used for
/// reminders (crate::reminders).
pub(crate) fn text_chunks(md: &str, mut f: impl FnMut(Range<usize>)) {
    let mut fence: Option<(u8, usize)> = None;
    let mut chunk: Option<Range<usize>> = None;
    let mut para_open = false;
    let mut prev_blank = true;
    let mut in_list = false;
    let mut pos = 0;

    for line in md.split_inclusive('\n') {
        let start = pos;
        pos += line.len();
        let content = line.trim_end_matches(['\n', '\r']);
        let end = start + content.len();

        if let Some((ch, len)) = fence {
            if is_fence_close(content, ch, len) {
                fence = None;
            }
            continue;
        }
        let t = strip_quote(content);
        if let Some(open) = fence_open(t) {
            if let Some(r) = chunk.take() {
                f(r);
            }
            fence = Some(open);
            para_open = false;
            prev_blank = false;
            continue;
        }
        if content.trim().is_empty() {
            if let Some(r) = chunk.take() {
                f(r);
            }
            para_open = false;
            prev_blank = true;
            continue;
        }
        let indent = indent_columns(content);
        if indent >= 4 && !para_open && !in_list {
            // Indented code block.
            if let Some(r) = chunk.take() {
                f(r);
            }
            continue;
        }
        let trimmed = content.trim_start();
        if indent < 4 && is_list_item(trimmed) {
            in_list = true;
        } else if indent == 0 && prev_blank {
            in_list = false;
        }
        prev_blank = false;
        if indent < 4 && is_atx_heading(t) {
            // A heading is a line of its own (code spans can't cross it).
            if let Some(r) = chunk.take() {
                f(r);
            }
            f(start..end);
            para_open = false;
            continue;
        }
        para_open = true;
        match &mut chunk {
            Some(r) => r.end = end,
            None => chunk = Some(start..end),
        }
    }
    if let Some(r) = chunk.take() {
        f(r);
    }
}

/// Scans the inline text in `range` (a paragraph: lines without blank lines).
fn scan_inline(md: &str, range: Range<usize>, out: &mut Vec<Found>) {
    let b = md.as_bytes();
    let end = range.end;
    let mut skips = Skips::new(md, range.clone());
    let mut i = range.start;
    while i < end {
        match b[i] {
            b'\\' => {
                // An escaped punctuation character is plain text.
                i += if i + 1 < end && b[i + 1].is_ascii_punctuation() {
                    2
                } else {
                    1
                };
            }
            b'`' => i = skips.code_span_end(i),
            b'<' => i = skips.html_end(i).unwrap_or(i + 1),
            b'!' if b.get(i + 1) == Some(&b'[') && b.get(i + 2) != Some(&b'[') => {
                // Image: alt text and src are skipped.
                i = skips.markdown_link_end(i + 1).unwrap_or(i + 1);
            }
            b'[' => {
                if b.get(i + 1) == Some(&b'[')
                    && let Some(link) = parse_wiki_link(md, i, end)
                {
                    i = link.range.end;
                    out.push(Found::Link(link));
                } else {
                    // A Markdown link: its text and URL are skipped (the
                    // editor shows them as a link, not as text).
                    i = skips.markdown_link_end(i).unwrap_or(i + 1);
                }
            }
            b'#' => match parse_tag(md, i, end) {
                Some(tag) => {
                    i = tag.range.end;
                    out.push(Found::Tag(tag));
                }
                None => i += 1,
            },
            c if c.is_ascii_alphabetic() => i = url_end(md, i, end).unwrap_or(i + 1),
            // Bytes of multi-byte characters never match the ASCII cases above.
            _ => i += 1,
        }
    }
}

/// Parses `[[…]]` at `i` (which starts with "[[").
fn parse_wiki_link(md: &str, i: usize, end: usize) -> Option<WikiLink> {
    let b = md.as_bytes();
    let start = i + 2;
    let limit = end.min(start + MAX_LINK_BYTES);
    let mut j = start;
    let mut separator: Option<Range<usize>> = None;
    loop {
        if j >= limit {
            return None;
        }
        match b[j] {
            b']' if b.get(j + 1) == Some(&b']') && j + 1 < end => break,
            b'[' | b']' | b'\n' => return None,
            b'\\' if j + 1 < end && b[j + 1].is_ascii_punctuation() => {
                match b[j + 1] {
                    b'[' | b']' => return None,
                    b'|' if separator.is_none() => separator = Some(j..j + 2),
                    _ => {}
                }
                j += 2;
                continue;
            }
            b'|' if separator.is_none() => separator = Some(j..j + 1),
            _ => {}
        }
        j += 1;
    }
    let close = j;
    let raw_target = match &separator {
        Some(s) => start..s.start,
        None => start..close,
    };
    let raw = &md[raw_target.clone()];
    let lead = raw.len() - raw.trim_start().len();
    let target_range = raw_target.start + lead..raw_target.start + lead + raw.trim().len();
    let target = collapse_ws(&unescape(&md[target_range.clone()]));
    if target.is_empty() {
        return None;
    }
    let alias = separator
        .map(|s| collapse_ws(&unescape(&md[s.end..close])))
        .filter(|a| !a.is_empty());
    Some(WikiLink {
        range: i..close + 2,
        target_range,
        target,
        alias,
    })
}

fn is_tag_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-' || is_combining_mark(c)
}

/// Parses `#tag` at `i` (which is a '#').
fn parse_tag(md: &str, i: usize, end: usize) -> Option<TagRef> {
    let allowed_before = match md[..i].chars().next_back() {
        None => true,
        Some(c) => c.is_whitespace() || TAG_PREFIXES.contains(&c),
    };
    if !allowed_before {
        return None;
    }
    let segment = |from: usize| -> usize {
        let len: usize = md[from..end]
            .chars()
            .take_while(|&c| is_tag_char(c))
            .map(char::len_utf8)
            .sum();
        from + len
    };
    let mut k = segment(i + 1);
    if k == i + 1 {
        return None;
    }
    // Nested parts: "/" only between non-empty parts.
    while md[k..end].starts_with('/') {
        let next = segment(k + 1);
        if next == k + 1 {
            break;
        }
        k = next;
    }
    let name = &md[i + 1..k];
    if !name.chars().any(char::is_alphabetic) {
        return None;
    }
    Some(TagRef {
        range: i..k,
        name: name.to_string(),
    })
}

/// End of the Markdown link or image text + destination starting with the
/// `[` at `i`: `[text](url)`. `None` if it isn't one.
pub(crate) fn markdown_link_end(md: &str, i: usize, end: usize) -> Option<usize> {
    let b = md.as_bytes();
    let mut depth = 0usize;
    let mut j = i;
    let close = loop {
        if j >= end || b[j] == b'\n' {
            return None;
        }
        match b[j] {
            b'\\' => j += 1,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break j;
                }
            }
            _ => {}
        }
        j += 1;
    };
    if b.get(close + 1) != Some(&b'(') || close + 1 >= end {
        return None;
    }
    let mut depth = 0usize;
    let mut j = close + 1;
    let mut angle = false;
    loop {
        if j >= end || b[j] == b'\n' {
            return None;
        }
        match b[j] {
            b'\\' => j += 1,
            b'<' if j == close + 2 => angle = true,
            b'>' if angle => angle = false,
            b'(' if !angle => depth += 1,
            b')' if !angle => {
                depth -= 1;
                if depth == 0 {
                    return Some(j + 1);
                }
            }
            _ => {}
        }
        j += 1;
    }
}

/// Where the code spans, inline HTML and Markdown links that start in one
/// chunk of inline text end, for the scanners here and in crate::reminders.
/// A scanner only moves forward, so rather than searching ahead from every
/// `` ` ``, `<` and `[` (slow on a line full of them), each answer comes
/// from one pass over the chunk.
pub(crate) struct Skips<'a> {
    md: &'a str,
    range: Range<usize>,
    /// The last search for the end of an HTML tag: where it started and the
    /// `>` or line break it found.
    html_stop: Option<(usize, Option<usize>)>,
    /// The starts of the runs of backticks, by length (made when first needed).
    ticks: Option<HashMap<usize, Vec<usize>>>,
    /// The Markdown links (made when first needed; None inside: a chunk too
    /// long for them, see [`LinkEnds::new`]).
    links: Option<Option<LinkEnds>>,
}

impl<'a> Skips<'a> {
    pub(crate) fn new(md: &'a str, range: Range<usize>) -> Self {
        Skips {
            md,
            range,
            html_stop: None,
            ticks: None,
            links: None,
        }
    }

    /// Where the code span opened by the backticks at `i` ends; if nothing
    /// closes it, where those backticks end (they are plain text then).
    pub(crate) fn code_span_end(&mut self, i: usize) -> usize {
        let b = self.md.as_bytes();
        let n = run_length(b, i, self.range.end, b'`');
        let range = self.range.clone();
        let ticks = self.ticks.get_or_insert_with(|| backtick_runs(b, range));
        // It closes at the next run of exactly as many backticks.
        let close = ticks.get(&n).and_then(|starts| {
            let k = starts.partition_point(|&s| s < i + n);
            starts.get(k).copied()
        });
        match close {
            Some(close) => close + n,
            None => i + n,
        }
    }

    /// End of an inline HTML tag or `<autolink>` starting at `i`.
    pub(crate) fn html_end(&mut self, i: usize) -> Option<usize> {
        let b = self.md.as_bytes();
        let next = *b.get(i + 1)?;
        if !(next.is_ascii_alphabetic() || matches!(next, b'/' | b'!' | b'?')) {
            return None;
        }
        // The first '>' or line break from `i` (found once, used by every
        // `<` before it).
        let stop = match self.html_stop {
            Some((from, found)) if from <= i && found.is_none_or(|s| s >= i) => found,
            _ => {
                let found = self.md[i..self.range.end].find(['>', '\n']).map(|p| i + p);
                self.html_stop = Some((i, found));
                found
            }
        }?;
        (b[stop] == b'>').then_some(stop + 1)
    }

    /// End of the Markdown link or image text + destination starting with
    /// the `[` at `i` (as [`markdown_link_end`] finds it).
    pub(crate) fn markdown_link_end(&mut self, i: usize) -> Option<usize> {
        let (md, range) = (self.md, self.range.clone());
        let links = self
            .links
            .get_or_insert_with(|| LinkEnds::new(md, range.clone()));
        match links.as_ref().and_then(|l| l.end_of(md, i)) {
            Some(end) => end,
            None => markdown_link_end(md, i, range.end),
        }
    }
}

/// The starts of the runs of backticks in `range`, by run length.
fn backtick_runs(b: &[u8], range: Range<usize>) -> HashMap<usize, Vec<usize>> {
    let mut runs: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut j = range.start;
    while j < range.end {
        if b[j] == b'`' {
            let n = run_length(b, j, range.end, b'`');
            runs.entry(n).or_default().push(j);
            j += n;
        } else {
            j += 1;
        }
    }
    runs
}

/// The Markdown links of a chunk, found in one pass that matches brackets
/// and parentheses with stacks the way [`markdown_link_end`] matches them:
/// a backslash hides the next byte and a line break ends whatever is open.
/// Offsets are from the start of the chunk.
struct LinkEnds {
    start: usize,
    len: usize,
    /// Each `[` that starts a link and where the link ends (after its `)`),
    /// in order.
    ends: Vec<(u32, u32)>,
}

/// Not closed.
const OPEN: u32 = u32::MAX;
/// Marks a `>` among the `(` waiting for their `)`.
const ANGLE: u32 = 1 << 31;
/// A `(` whose `)` doesn't matter (it doesn't follow a `]`).
const NO_SLOT: u32 = ANGLE - 1;

impl LinkEnds {
    /// None for a chunk of 2 GB or more (the offsets are 31-bit).
    fn new(md: &str, range: Range<usize>) -> Option<LinkEnds> {
        let b = md.as_bytes().get(range.clone())?;
        if b.len() >= NO_SLOT as usize {
            return None;
        }
        // `[`s closed by a `]` that a `(` follows: (offset of `[`, of `]`).
        let mut closed: Vec<(u32, u32)> = Vec::new();
        // The `(` right after a `]` and the `)` closing it.
        let mut parens: Vec<(u32, u32)> = Vec::new();
        // The first `>` after "](<" and the first `)` after it that closes a
        // `(` opened before it: where the destination `(<a b>…)` ends.
        let mut angles: Vec<(u32, u32)> = Vec::new();
        let mut breaks: Vec<u32> = Vec::new();
        // Open `[`s, and the `(`s and `>`s waiting for a `)` (slots in
        // `parens`, or ANGLE + slot in `angles`).
        let mut open: Vec<u32> = Vec::new();
        let mut waiting: Vec<u32> = Vec::new();
        let mut want_angle = false;
        let mut j = 0;
        while j < b.len() {
            let at = j as u32;
            match b[j] {
                b'\\' => j += 1,
                b'\n' => {
                    breaks.push(at);
                    open.clear();
                    waiting.clear();
                    want_angle = false;
                }
                b'[' => open.push(at),
                b']' => {
                    if let Some(o) = open.pop()
                        && b.get(j + 1) == Some(&b'(')
                    {
                        closed.push((o, at));
                    }
                }
                b'(' => {
                    if j > 0 && b[j - 1] == b']' {
                        waiting.push(parens.len() as u32);
                        parens.push((at, OPEN));
                    } else {
                        waiting.push(NO_SLOT);
                    }
                }
                b'<' if j >= 2 && b[j - 1] == b'(' && b[j - 2] == b']' => want_angle = true,
                b'>' if want_angle => {
                    want_angle = false;
                    waiting.push(ANGLE | angles.len() as u32);
                    angles.push((at, OPEN));
                }
                b')' => {
                    // Closes the `>`s waiting on top, then one `(`.
                    while let Some(&w) = waiting.last()
                        && w & ANGLE != 0
                    {
                        angles[(w & !ANGLE) as usize].1 = at;
                        waiting.pop();
                    }
                    if let Some(w) = waiting.pop()
                        && w != NO_SLOT
                    {
                        parens[w as usize].1 = at;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        let len = b.len();
        let mut ends: Vec<(u32, u32)> = Vec::new();
        for (o, c) in closed {
            let paren = c + 1;
            let close = if paren as usize + 1 < len && b[paren as usize + 1] == b'<' {
                // "(<…>…)": the `)` counts from the first `>` on (same line).
                let k = angles.partition_point(|a| a.0 <= paren + 1);
                let next_break = breaks.get(breaks.partition_point(|&n| n <= paren + 1));
                match angles.get(k) {
                    Some(&(gt, close)) if next_break.is_none_or(|&n| n > gt) => close,
                    _ => OPEN,
                }
            } else {
                parens
                    .binary_search_by_key(&paren, |p| p.0)
                    .map_or(OPEN, |k| parens[k].1)
            };
            if close != OPEN {
                ends.push((o, close + 1));
            }
        }
        ends.sort_unstable();
        Some(LinkEnds {
            start: range.start,
            len,
            ends,
        })
    }

    /// Where the link starting with the `[` at `i` ends (None inside: not a
    /// link). None when this pass can't tell: the `[` is escaped as seen
    /// from the start of the chunk.
    fn end_of(&self, md: &str, i: usize) -> Option<Option<usize>> {
        let rel = i.checked_sub(self.start)?;
        if rel >= self.len {
            return Some(None);
        }
        let backslashes = md.as_bytes()[self.start..i]
            .iter()
            .rev()
            .take_while(|&&c| c == b'\\')
            .count();
        if backslashes % 2 == 1 {
            return None;
        }
        let rel = rel as u32;
        Some(
            self.ends
                .binary_search_by_key(&rel, |e| e.0)
                .ok()
                .map(|k| self.start + self.ends[k].1 as usize),
        )
    }
}

/// End of a bare URL ("https://…", "www.…") starting at `i`.
fn url_end(md: &str, i: usize, end: usize) -> Option<usize> {
    if md[..i]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
    {
        return None;
    }
    let rest = &md[i..end];
    let scheme = rest
        .bytes()
        .take(32)
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'.' | b'-'))
        .count();
    let is_url = (scheme >= 2 && rest[scheme..].starts_with("://"))
        || rest
            .get(..4)
            .is_some_and(|p| p.eq_ignore_ascii_case("www."));
    if !is_url {
        return None;
    }
    let len = rest
        .find(|c: char| c.is_whitespace() || c == '<')
        .unwrap_or(rest.len());
    Some(i + len)
}

pub(crate) fn run_length(b: &[u8], i: usize, end: usize, c: u8) -> usize {
    b[i..end].iter().take_while(|&&x| x == c).count()
}

// ---------------------------------------------------------------------------
// Block structure (just enough to skip code)
// ---------------------------------------------------------------------------

/// The line without its indentation and blockquote markers.
pub(crate) fn strip_quote(line: &str) -> &str {
    let mut t = line.trim_start();
    while let Some(rest) = t.strip_prefix('>') {
        t = rest.trim_start();
    }
    t
}

/// A code fence opening (```` ``` ```` or `~~~`, 3 or more): its character and length.
fn fence_open(t: &str) -> Option<(u8, usize)> {
    let c = *t.as_bytes().first()?;
    if c != b'`' && c != b'~' {
        return None;
    }
    let n = run_length(t.as_bytes(), 0, t.len(), c);
    if n < 3 || (c == b'`' && t[n..].contains('`')) {
        return None;
    }
    Some((c, n))
}

fn is_fence_close(line: &str, c: u8, len: usize) -> bool {
    let t = strip_quote(line);
    let n = run_length(t.as_bytes(), 0, t.len(), c);
    n >= len && t[n..].trim().is_empty()
}

fn indent_columns(line: &str) -> usize {
    let mut col = 0;
    for c in line.chars() {
        match c {
            ' ' => col += 1,
            '\t' => col += 4 - col % 4,
            _ => break,
        }
    }
    col
}

pub(crate) fn is_list_item(t: &str) -> bool {
    let b = t.as_bytes();
    let spaced = |i: usize| b.get(i).is_none_or(|c| *c == b' ' || *c == b'\t');
    match b.first() {
        Some(b'*' | b'-' | b'+') => spaced(1),
        Some(c) if c.is_ascii_digit() => {
            let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
            digits <= 9 && matches!(b.get(digits), Some(b'.' | b')')) && spaced(digits + 1)
        }
        _ => false,
    }
}

fn is_atx_heading(t: &str) -> bool {
    let n = t.bytes().take_while(|&c| c == b'#').count();
    (1..=6).contains(&n) && t[n..].chars().next().is_none_or(|c| c == ' ' || c == '\t')
}

// ---------------------------------------------------------------------------
// Text helpers
// ---------------------------------------------------------------------------

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Removes Markdown backslash escapes (`\*` -> `*`).
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && next.is_ascii_punctuation()
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

/// The Markdown with every link (not those in code) replaced by the text it
/// shows: `[[Title|shown]]` -> `shown`, `[[Title]]` -> `Title`.
pub fn shown_text(md: &str) -> std::borrow::Cow<'_, str> {
    if !md.contains("[[") {
        return std::borrow::Cow::Borrowed(md);
    }
    let mut out = String::with_capacity(md.len());
    let mut last = 0;
    for found in scan(md) {
        if let Found::Link(l) = found {
            out.push_str(&md[last..l.range.start]);
            out.push_str(l.alias.as_deref().unwrap_or(&l.target));
            last = l.range.end;
        }
    }
    out.push_str(&md[last..]);
    std::borrow::Cow::Owned(out)
}

/// `[[Title|shown]]` -> `shown`, `[[Title]]` -> `Title`, in one line of Markdown.
fn links_as_text(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut last = 0;
    let mut i = 0;
    while let Some(off) = line[i..].find("[[") {
        let at = i + off;
        match parse_wiki_link(line, at, line.len()) {
            Some(l) => {
                out.push_str(&line[last..at]);
                out.push_str(l.alias.as_deref().unwrap_or(&l.target));
                last = l.range.end;
                i = l.range.end;
            }
            None => i = at + 1,
        }
    }
    out.push_str(&line[last..]);
    out
}

/// The text link snippets come from: a line of Markdown, as plain text.
struct SnippetText {
    /// Byte range of the line.
    line: Range<usize>,
    /// The part of it read: all of it, unless it's a [`LONG_LINE`].
    part: Range<usize>,
    /// That part as plain text, also by character.
    plain: String,
    chars: Vec<char>,
}

/// The line holding `link`, as plain text, cut to about 160 characters
/// around it. `last`: the text of the previous snippet, reused when it is
/// the same (a line with many links is read once).
fn snippet_at(md: &str, link: &WikiLink, last: &mut Option<SnippetText>) -> String {
    let at = link.range.start;
    let line = match last {
        Some(t) if t.line.contains(&at) => t.line.clone(),
        _ => {
            let start = md[..at].rfind('\n').map_or(0, |p| p + 1);
            let end = md[link.range.end..]
                .find('\n')
                .map_or(md.len(), |p| link.range.end + p);
            start..end
        }
    };
    let part = if line.len() <= LONG_LINE {
        line.clone()
    } else {
        // A very long line: only the text around the link, in steps so
        // that links close together share it.
        let step = SNIPPET_REACH;
        let from = (at.saturating_sub(step).max(line.start) - line.start) / step * step;
        let to = (link.range.end + step - line.start).div_ceil(step) * step;
        let mut from = line.start + from;
        let mut to = (line.start + to).min(line.end);
        while !md.is_char_boundary(from) {
            from -= 1;
        }
        while !md.is_char_boundary(to) {
            to += 1;
        }
        from..to
    };
    let text = match last.take() {
        Some(t) if t.part == part => last.insert(t),
        _ => {
            let plain = note::strip_line(&links_as_text(&md[part.clone()]));
            last.insert(SnippetText {
                chars: plain.chars().collect(),
                plain,
                line,
                part,
            })
        }
    };
    let shown = link.alias.as_deref().unwrap_or(&link.target);
    let before = text.part.start > text.line.start;
    let after = text.part.end < text.line.end;
    cut_around(&text.plain, &text.chars, shown, before, after)
}

/// `plain` (`chars`: the same by character) cut to 160 characters starting a
/// little before the first `shown` in it, with "…" where text is left out
/// (`before`, `after`: text was left out already).
fn cut_around(plain: &str, chars: &[char], shown: &str, before: bool, after: bool) -> String {
    const MAX: usize = 160;
    let (from, to) = if chars.len() <= MAX {
        (0, chars.len())
    } else {
        // Start a little before the link's text.
        let at = plain
            .find(shown)
            .map(|byte| plain[..byte].chars().count())
            .unwrap_or(0);
        let from = at.saturating_sub(40).min(chars.len() - MAX);
        (from, from + MAX)
    };
    let mut s = String::new();
    if from > 0 || before {
        s.push('…');
    }
    s.extend(&chars[from..to]);
    if to < chars.len() || after {
        s.push('…');
    }
    s
}

// ---------------------------------------------------------------------------
// Renaming
// ---------------------------------------------------------------------------

/// Can `title` be written as `[[title]]` and still mean that title?
pub fn is_linkable_title(title: &str) -> bool {
    let title = title.trim();
    if title.is_empty() {
        return false;
    }
    let probe = format!("[[{title}]]");
    parse_wiki_link(&probe, 0, probe.len()).is_some_and(|l| {
        l.range == (0..probe.len()) && l.alias.is_none() && l.target == collapse_ws(title)
    })
}

/// Rewrites the links to `old_title` (matched like any link, see
/// [`title_key`]) so they point to `new_title`, keeping their shown text
/// (`[[Old|see this]]` -> `[[New|see this]]`). Only the title part of each
/// link changes. `None` when nothing changed, or when `new_title` can't be
/// written as a link (empty, or holding `[`, `]`, `|`).
pub fn rename_in(md: &str, old_title: &str, new_title: &str) -> Option<String> {
    let old_key = title_key(old_title);
    if old_key.is_empty() || !is_linkable_title(new_title) {
        return None;
    }
    let new_title = collapse_ws(new_title);
    let mut out = String::with_capacity(md.len() + 16);
    let mut last = 0;
    for found in scan(md) {
        if let Found::Link(l) = found
            && title_key(&l.target) == old_key
        {
            out.push_str(&md[last..l.target_range.start]);
            out.push_str(&new_title);
            last = l.target_range.end;
        }
    }
    out.push_str(&md[last..]);
    (out != md).then_some(out)
}

// ---------------------------------------------------------------------------
// Library API
// ---------------------------------------------------------------------------

/// Links and tags, answered from the search index (kept up to date on every
/// save and scan). Notes in Recently Deleted and locked notes have no tags or
/// links; notes in Recently Deleted are never link targets.
impl Library {
    /// Every tag with the number of notes using it. A nested tag also counts
    /// for its parents: a note tagged `#work/meetings` is counted (once) under
    /// "work/meetings" and under "work", so the app can show a tree, even when
    /// no note uses `#work` on its own. Ordered like a tree: "work",
    /// "work/meetings", "work-x". The display name is the spelling most notes
    /// use (ties: the first in Unicode order).
    pub fn tags(&self) -> Result<Vec<TagCount>> {
        self.index.tags()
    }

    /// Ids of the notes tagged `tag` (with or without `#`, any case or
    /// accents) or with a tag nested under it, most recently edited first.
    pub fn notes_with_tag(&self, tag: &str) -> Result<Vec<String>> {
        let key = tag_key(tag);
        if key.is_empty() {
            return Ok(Vec::new());
        }
        self.index.notes_with_tag(&key)
    }

    /// The note `[[title]]` opens: the note with exactly that title (case,
    /// accents and runs of spaces don't matter), the most recently edited one
    /// if several notes have it. `None` when there's no such note.
    pub fn resolve_link(&self, title: &str) -> Result<Option<String>> {
        self.index.resolve_title(&title_key(title))
    }

    /// The notes with a link that opens note `id` ([`Library::resolve_link`]),
    /// each with the line holding the first such link as plain text. Most
    /// recently edited first; the note itself is left out. Empty when another
    /// note with the same title was edited more recently (the links open that
    /// one).
    pub fn backlinks(&self, id: &str) -> Result<Vec<Backlink>> {
        self.index.backlinks(id)
    }

    /// The distinct links in note `id`, in order, each with the note it opens
    /// (`None`: no note has that title yet).
    pub fn outgoing_links(&self, id: &str) -> Result<Vec<OutgoingLink>> {
        self.index.outgoing_links(id)
    }

    /// Call after a note was renamed from `old_title` to `new_title` (once the
    /// rename is saved): rewrites the links to the old title in all notes so
    /// they point to the new one, keeping their shown text (`[[Old|see this]]`
    /// becomes `[[New|see this]]`). Returns the ids of the notes changed; each
    /// is saved like an edit (`updated` moves on, sync sends it). The renamed
    /// note is among them if it links to itself.
    ///
    /// To stay safe it changes nothing when another note still has the old
    /// title (the links now open that note, and there's no telling which one
    /// they meant), when only case, accents or spacing changed (the links
    /// still work), or when the new title can't be written as a link (empty,
    /// or holding `[`, `]` or `|`). Only links matching the old title change
    /// (as in [`title_key`]); links in code, locked notes and notes in
    /// Recently Deleted are left alone. There's no single undo step: each
    /// note is saved on its own (renaming back runs this with the titles
    /// swapped).
    pub fn rename_links(&mut self, old_title: &str, new_title: &str) -> Result<Vec<String>> {
        let old_key = title_key(old_title);
        if old_key.is_empty() || old_key == title_key(new_title) || !is_linkable_title(new_title) {
            return Ok(Vec::new());
        }
        if self.index.resolve_title(&old_key)?.is_some() {
            return Ok(Vec::new());
        }
        let ids = self.index.linking_to(&old_key)?;
        let mut changed = Vec::new();
        self.index.begin()?;
        let result = (|| -> Result<()> {
            for id in ids {
                match self.get(&id) {
                    Some(m) if !m.locked && m.deleted.is_none() => {}
                    _ => continue,
                }
                let body = match self.read(&id) {
                    Ok(doc) => doc.body,
                    // The file vanished: the next scan will forget it.
                    Err(Error::Io(_)) => continue,
                    Err(e) => return Err(e),
                };
                if let Some(body) = rename_in(&body, old_title, new_title) {
                    self.save_body(&id, &body)?;
                    changed.push(id);
                }
            }
            Ok(())
        })();
        self.index.commit()?;
        result.map(|()| changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(md: &str) -> Vec<String> {
        scan(md)
            .into_iter()
            .filter_map(|f| match f {
                Found::Tag(t) => Some(t.name),
                Found::Link(_) => None,
            })
            .collect()
    }

    fn links(md: &str) -> Vec<(String, Option<String>)> {
        scan(md)
            .into_iter()
            .filter_map(|f| match f {
                Found::Link(l) => Some((l.target, l.alias)),
                Found::Tag(_) => None,
            })
            .collect()
    }

    fn targets(md: &str) -> Vec<String> {
        links(md).into_iter().map(|(t, _)| t).collect()
    }

    fn link(target: &str, alias: Option<&str>) -> (String, Option<String>) {
        (target.to_string(), alias.map(str::to_string))
    }

    #[test]
    fn finds_tags() {
        assert_eq!(tags("#tag"), ["tag"]);
        assert_eq!(
            tags("a #one, #two; (#three) [#four] \"#five\""),
            ["one", "two", "three", "four", "five"]
        );
        assert_eq!(
            tags("#work/meetings and #a/b/c"),
            ["work/meetings", "a/b/c"]
        );
        assert_eq!(
            tags("#café #日本 #naïve_ok #to-do"),
            ["café", "日本", "naïve_ok", "to-do"]
        );
        assert_eq!(tags("end of sentence #done."), ["done"]);
        assert_eq!(
            tags("*#bold* **#strong** ~~#gone~~"),
            ["bold", "strong", "gone"]
        );
        assert_eq!(
            tags("- #in-list\n> #quoted\n| #cell |"),
            ["in-list", "quoted", "cell"]
        );
        // Trailing or doubled slashes aren't part of the tag.
        assert_eq!(tags("#work/ #a//b"), ["work", "a"]);
        // Decomposed accents (NFD) are part of the tag.
        assert_eq!(tags("#cafe\u{301}"), ["cafe\u{301}"]);
    }

    #[test]
    fn things_that_are_not_tags() {
        assert!(tags("# Heading").is_empty());
        assert!(tags("## Sub heading").is_empty());
        assert!(tags("#1 #2024 #12-34 #_ #-").is_empty());
        assert!(tags("C# and F#, a#b, x.#y").is_empty());
        assert!(tags("##double").is_empty());
        assert!(tags("\\#escaped").is_empty());
        assert!(tags("&#x27; &#39;").is_empty());
        assert!(tags("# ").is_empty());
        assert!(tags("#").is_empty());
        assert!(tags("emoji #🎉").is_empty());
    }

    #[test]
    fn headings_can_hold_tags() {
        assert_eq!(tags("# Title #tag\n\n#body"), ["tag", "body"]);
        assert_eq!(tags("#tag as the first line"), ["tag"]);
    }

    #[test]
    fn skips_code() {
        assert!(tags("`#notatag` and ``x #nope ` y``").is_empty());
        assert_eq!(tags("`code` #yes"), ["yes"]);
        assert!(tags("```\n#include <stdio.h>\n[[Not a link]]\n```").is_empty());
        assert!(tags("~~~python\n# comment\n#x\n~~~\n").is_empty());
        assert_eq!(tags("```\n#a\n```\n#after"), ["after"]);
        // A longer fence isn't closed by a shorter one.
        assert_eq!(tags("````\n```\n#in\n```\n````\n#out"), ["out"]);
        // Inside a list item and a quote.
        assert!(tags("* item\n\n  ```\n  #code\n  ```\n").is_empty());
        assert!(tags("> ```\n> #code\n> ```\n").is_empty());
        // Indented code block (after a blank line, not in a list).
        assert!(tags("text\n\n    #include x\n    [[nope]]\n").is_empty());
        // ... but an indented line continuing a paragraph or a list is text.
        assert_eq!(tags("text\n    #more"), ["more"]);
        assert_eq!(tags("* a\n\n    #nested"), ["nested"]);
        // An unclosed backtick is literal.
        assert_eq!(tags("a ` b #c"), ["c"]);
        // Code spans can continue on the next line of a paragraph.
        assert!(tags("`a\n#b` c").is_empty());
        // "```foo```" on one line is a code span, not a fence.
        assert_eq!(tags("```foo #x```\n#y"), ["y"]);
    }

    #[test]
    fn skips_urls_html_and_markdown_links() {
        assert!(tags("https://example.com/#anchor and www.site.org/(#x)").is_empty());
        assert!(tags("<https://example.com/#x> <a href=\"#top\">top</a>").is_empty());
        assert!(tags("[#label](https://x.com) ![#alt](img.png#frag)").is_empty());
        assert!(tags("[text](<a b.md#sec>) [x](a(b)#c)").is_empty());
        assert_eq!(
            tags("[#not-a-link] #after-link"),
            ["not-a-link", "after-link"]
        );
        assert_eq!(tags("<b>#bold</b>"), ["bold"]);
        assert!(targets("[label [[Inner]]](url)").is_empty());
        assert!(targets("`[[Code]]` <x [[y]]>").is_empty());
    }

    #[test]
    fn markdown_links_code_and_html_end_where_they_did() {
        let cases: [(&str, &[&str]); 9] = [
            // Nested brackets and parentheses, `<…>` destinations.
            ("[a [b] c](u #x) #y", &["y"]),
            ("[a](<b)c> #x) #y", &["y"]),
            ("[a](b (c) #x) #y", &["y"]),
            ("![i](<x y> #a) #b [l](u \"t #c\") #d", &["b", "d"]),
            // A line break or an escape: not a link.
            ("[a](b\n#c) #d", &["c", "d"]),
            ("\\[a](b #c) #d", &["c", "d"]),
            // Code spans close at a run of as many backticks.
            ("`` a ` #b `` #c", &["c"]),
            ("``` #a `` #b", &["a", "b"]),
            ("<b>#x</b> <#y> a<b #z", &["x", "z"]),
        ];
        for (md, want) in cases {
            assert_eq!(tags(md), want, "{md:?}");
        }
    }

    #[test]
    fn finds_links() {
        assert_eq!(targets("[[Note]]"), ["Note"]);
        assert_eq!(
            links("See [[Groceries|my list]] and [[ Trip  to   Lisbon ]]."),
            vec![
                link("Groceries", Some("my list")),
                link("Trip to Lisbon", None)
            ]
        );
        assert_eq!(links("[[A|]]"), vec![link("A", None)]);
        assert_eq!(
            links("| [[Table\\|alias]] |"),
            vec![link("Table", Some("alias"))]
        );
        assert_eq!(targets("[[a\\_b]] [[C:\\Users]]"), ["a_b", "C:\\Users"]);
        assert_eq!(targets("[[Café]] [[#hash]] [[x]]]"), ["Café", "#hash", "x"]);
        assert_eq!(targets("![[Embed]]"), ["Embed"]);
        assert_eq!(targets("[[[Nested]]]"), ["Nested"]);
        // Tags inside a link are part of its title.
        assert!(tags("[[Note #1]] [[a #b]]").is_empty());
        // Both in a heading.
        assert_eq!(targets("# [[Title link]] #t"), ["Title link"]);
    }

    #[test]
    fn things_that_are_not_links() {
        assert!(targets("[[]] [[ ]] [[|alias]]").is_empty());
        assert!(targets("[[a\nb]]").is_empty());
        assert!(targets("[[a]b]] [[a[b]]").is_empty());
        assert!(targets("[[open only").is_empty());
        assert!(targets("\\[[escaped]]").is_empty());
        assert!(targets("[[a\\]b]]").is_empty());
        assert!(targets("[single]").is_empty());
        assert!(targets(&format!("[[{}]]", "x".repeat(2000))).is_empty());
    }

    #[test]
    fn ranges_point_into_the_text() {
        let md = "Go to [[ Plan |the plan]] #now";
        let found = scan(md);
        let Found::Link(l) = &found[0] else { panic!() };
        assert_eq!(&md[l.range.clone()], "[[ Plan |the plan]]");
        assert_eq!(&md[l.target_range.clone()], "Plan");
        let Found::Tag(t) = &found[1] else { panic!() };
        assert_eq!(&md[t.range.clone()], "#now");
    }

    #[test]
    fn extract_dedupes_and_normalises() {
        let x = extract(
            "# Plan\n\n#Work and #work and #WORK/Meetings\n\nSee [[Trip]], [[trip|again]] and **[[Café]]** here.\n",
        );
        assert_eq!(
            x.tags,
            vec![
                NoteTag {
                    key: "work".into(),
                    name: "Work".into()
                },
                NoteTag {
                    key: "work/meetings".into(),
                    name: "WORK/Meetings".into()
                },
            ]
        );
        assert_eq!(
            x.links
                .iter()
                .map(|l| (l.key.as_str(), l.target.as_str(), l.snippet.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("trip", "Trip", "See Trip, again and Café here."),
                ("cafe", "Café", "See Trip, again and Café here."),
            ]
        );
    }

    #[test]
    fn previews_show_links_as_their_text() {
        assert_eq!(
            note::derive_preview(
                "# [[Title]] line\n\nsee [[Plan|the plan]] and [[ X ]], not `[[code]]`\n"
            ),
            "see the plan and X, not [[code]]"
        );
        // Titles keep what's written.
        assert_eq!(note::derive_title("[[A]] c"), "[[A]] c");
        assert_eq!(shown_text("no links"), "no links");
    }

    #[test]
    fn locked_notes_have_nothing() {
        let fm = FrontMatter {
            locked: true,
            ..Default::default()
        };
        assert_eq!(of_note(&fm, "# T #tag [[x]]"), NoteLinks::default());
        assert_eq!(of_note(&FrontMatter::default(), "#tag").tags.len(), 1);
    }

    #[test]
    fn links_on_one_line_share_its_snippet() {
        let x = extract("# T\n\nSee [[A]], [[B]] and [[C|cee]] here.\n\n[[D]] too\n");
        assert_eq!(
            x.links
                .iter()
                .map(|l| (l.target.as_str(), l.snippet.as_str()))
                .collect::<Vec<_>>(),
            [
                ("A", "See A, B and cee here."),
                ("B", "See A, B and cee here."),
                ("C", "See A, B and cee here."),
                ("D", "D too"),
            ]
        );
    }

    #[test]
    fn long_snippets_are_cut_around_the_link() {
        let line = format!("{} [[Target]] {}", "a".repeat(300), "b".repeat(300));
        let x = extract(&line);
        let s = &x.links[0].snippet;
        assert!(s.starts_with('…') && s.ends_with('…'), "{s}");
        assert!(s.contains("Target"));
        assert!(s.chars().count() <= 162);
    }

    #[test]
    fn keys() {
        assert_eq!(title_key("  Café   Plans "), "cafe plans");
        assert_eq!(tag_key("#Work/Café/"), "work/cafe");
        assert_eq!(
            with_parents(&[NoteTag {
                key: "a/b/c".into(),
                name: "A/B/c".into()
            }])
            .into_iter()
            .map(|t| format!("{}={}", t.key, t.name))
            .collect::<Vec<_>>(),
            ["a=A", "a/b=A/B", "a/b/c=A/B/c"]
        );
    }

    #[test]
    fn renames_links() {
        let md = "# Index\n\n[[Old note]] and [[old  NOTE|alias]] and [[ Old note ]].\n`[[Old note]]` [[Old note 2]]\n";
        assert_eq!(
            rename_in(md, "Old note", "New note").as_deref(),
            Some(
                "# Index\n\n[[New note]] and [[New note|alias]] and [[ New note ]].\n`[[Old note]]` [[Old note 2]]\n"
            )
        );
        assert_eq!(
            rename_in("| [[Old\\|x]] |", "old", "New").as_deref(),
            Some("| [[New\\|x]] |")
        );
        assert_eq!(rename_in("nothing here", "Old", "New"), None);
        assert_eq!(rename_in("[[Old]]", "Old", "Bad [title]"), None);
        assert_eq!(rename_in("[[Old]]", "Old", "a|b"), None);
        assert_eq!(rename_in("[[Old]]", "Old", "  "), None);
        assert_eq!(rename_in("[[Old]]", "", "New"), None);
        assert_eq!(rename_in("[[Old]]", "Old", "Old"), None);
        assert!(is_linkable_title("C# notes (2026)"));
        assert!(!is_linkable_title("a\\]b"));
    }
}
