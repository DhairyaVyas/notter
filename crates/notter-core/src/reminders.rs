//! Reminders (`⏰ 2026-12-01 09:00`), countdowns (`⏳ 2026-12-25 18:00`) and
//! "days since" counters (`⏱ 2026-01-01`).
//!
//! All are plain text in the note, so they sync like any other text and stay
//! readable in other apps:
//!
//! * `⏰ 2026-12-01 09:00` anywhere on a line: a reminder at that local date
//!   and time (24-hour clock, `9:00` works too). Without a time
//!   (`⏰ 2026-12-01`) it goes off at 09:00 ([`DEFAULT_HOUR`]).
//! * `⏰ 2026-12-01 09:00 🔁 every week`: a repeating reminder ([`Repeat`]:
//!   every day, weekday, week, month or year, or every 2 weeks …), first at
//!   the date written. On a plain line it goes off every time. On a checklist
//!   line it's a to-do: it goes off at the date written, and ticking the box
//!   (in the editor) writes the next time and unticks it.
//! * `⏳ 2026-12-25 18:00`: a countdown to that moment, the time read like a
//!   reminder's; without one (`⏳ 2026-12-25`) to the start of the day. The
//!   editor shows it ticking ("16d 4h 23m 10s"); it notifies when it reaches
//!   zero (one without a time at 09:00 that day), if the app lets it.
//! * `⏱ 2026-01-01`: counts the days since then ("342 days"); a date only.
//!
//! Spaces between the symbol and the date are optional, and the emoji
//! variation selector some keyboards add after the symbol (U+FE0F) is
//! allowed. Dates and times that don't exist (2026-02-30, 24:00) don't count,
//! and nothing counts in code (code blocks, `code spans`) or in the text of
//! Markdown links. A reminder on a checklist line (`- [ ] Call ⏰ …`) is done
//! once the box is ticked. Locked notes have no reminders ([`of_note`]).
//!
//! The editor (src/lib/editor/reminders.ts) applies the same rules to what it
//! shows. Notifications are the app's business: [`Planner`] decides which
//! reminders a device shows, given what it showed (or, on a phone, handed to
//! its alarms) before ([`NotifyLog`]).

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::library::Library;
use crate::links;
use crate::note::{self, FrontMatter};

/// Starts a reminder.
pub const REMINDER: char = '\u{23F0}';
/// Starts a countdown.
pub const COUNTDOWN: char = '\u{23F3}';
/// Starts a "days since" counter.
pub const SINCE: char = '\u{23F1}';
/// Starts a reminder's repeat rule (`🔁 every week`).
pub const REPEAT: char = '\u{1F501}';
/// The hour a reminder without a time goes off.
pub const DEFAULT_HOUR: u32 = 9;
/// How a due time is written in notes and in the index ("2026-12-01 09:00").
/// Sorts like the time it stands for.
pub const DUE_FORMAT: &str = "%Y-%m-%d %H:%M";
/// Reminders that came due while Notter wasn't running, or before this device
/// knew about them (they came by sync later), are still shown when they are
/// at most this old.
pub const MISSED_HOURS: i64 = 24;
/// A reminder shown later than this after its time is "missed".
const LATE_MINUTES: i64 = 2;

/// Longest line text kept for a reminder (characters).
const MAX_TEXT: usize = 200;
/// Most reminders kept for one note (the first ones; no real note has that
/// many, and each is a row in the index and maybe a notification).
const MAX_REMINDERS: usize = 1000;
/// The emoji variation selector, which may follow the symbol.
const VS16: char = '\u{FE0F}';
/// Most times of one repeating reminder worked out at a time.
pub const MAX_TIMES: usize = 100;

// ---------------------------------------------------------------------------
// Scanning
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Reminder,
    Countdown,
    /// "Days since" (`⏱`).
    Since,
}

/// A reminder, countdown or "days since" found in Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    pub kind: Kind,
    /// Byte range from the symbol to the end of the date, time or repeat rule.
    pub range: Range<usize>,
    pub date: NaiveDate,
    /// The time written after the date (not for `⏱`).
    pub time: Option<NaiveTime>,
    /// A reminder's repeat rule.
    pub repeat: Option<Repeat>,
}

impl Marker {
    /// When a reminder goes off (the first time), or the start of a
    /// countdown's or counter's day.
    pub fn due(&self) -> NaiveDateTime {
        let default = match self.kind {
            Kind::Reminder => NaiveTime::from_hms_opt(DEFAULT_HOUR, 0, 0),
            Kind::Countdown | Kind::Since => NaiveTime::from_hms_opt(0, 0, 0),
        };
        self.date
            .and_time(self.time.or(default).unwrap_or(NaiveTime::MIN))
    }

    /// When it notifies: a reminder's (first) time, a countdown's end (or
    /// 09:00 on its day without a time). Counters never do.
    pub fn alert_at(&self) -> Option<NaiveDateTime> {
        match (self.kind, self.time) {
            (Kind::Reminder, _) | (Kind::Countdown, Some(_)) => Some(self.due()),
            (Kind::Countdown, None) => self.date.and_hms_opt(DEFAULT_HOUR, 0, 0),
            (Kind::Since, _) => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Repeating
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Day,
    Week,
    Month,
    Year,
}

/// How a reminder repeats, as written after `🔁`: "every day", "every
/// weekday" (Monday to Friday), "every week", "every month" (on the same day;
/// the last one in shorter months), "every year", or every few of them
/// ("every 2 weeks", 1 to 999).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Every(u32, Unit),
    Weekdays,
}

impl Repeat {
    /// Reads a rule at the start of `s` ("every week …"); returns it and its
    /// length in bytes. Letters may be upper or lower case; a letter or digit
    /// right after spoils it.
    pub fn parse(s: &str) -> Option<(Repeat, usize)> {
        let word = |at: usize| -> (usize, &str) {
            let rest = &s[at..];
            let len = rest
                .find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(rest.len());
            (len, &rest[..len])
        };
        let spaces = |at: usize| s[at..].len() - s[at..].trim_start_matches([' ', '\t']).len();
        let (len, every) = word(0);
        if !every.eq_ignore_ascii_case("every") {
            return None;
        }
        let mut at = len;
        let gap = spaces(at);
        if gap == 0 {
            return None;
        }
        at += gap;
        let (len, first) = word(at);
        let lower = first.to_ascii_lowercase();
        if lower == "weekday" || lower == "weekdays" {
            return Some((Repeat::Weekdays, at + len));
        }
        let mut n = 1;
        let (mut len, mut unit) = (len, lower);
        if unit.bytes().all(|b| b.is_ascii_digit()) {
            n = unit.parse().ok().filter(|n| (1..1000).contains(n))?;
            at += len;
            let gap = spaces(at);
            if gap == 0 {
                return None;
            }
            at += gap;
            let w = word(at);
            len = w.0;
            unit = w.1.to_ascii_lowercase();
        }
        let unit = match unit.trim_end_matches('s') {
            "day" => Unit::Day,
            "week" => Unit::Week,
            "month" => Unit::Month,
            "year" => Unit::Year,
            _ => return None,
        };
        // "every days" is fine; "every dayss" isn't.
        let plural = len - unit_name(unit).len();
        if plural > 1 {
            return None;
        }
        Some((Repeat::Every(n, unit), at + len))
    }

    /// As written in notes: "every week", "every 2 weeks", "every weekday".
    pub fn text(self) -> String {
        match self {
            Repeat::Weekdays => "every weekday".into(),
            Repeat::Every(1, unit) => format!("every {}", unit_name(unit)),
            Repeat::Every(n, unit) => format!("every {n} {}s", unit_name(unit)),
        }
    }

    /// The `k`th time (0: `first` itself), for [`Repeat::Every`].
    fn nth(self, first: NaiveDateTime, k: u32) -> Option<NaiveDateTime> {
        let Repeat::Every(n, unit) = self else {
            return None;
        };
        let steps = n.checked_mul(k)?;
        let date = match unit {
            Unit::Day => first
                .date()
                .checked_add_days(chrono::Days::new(steps.into()))?,
            Unit::Week => first
                .date()
                .checked_add_days(chrono::Days::new(u64::from(steps) * 7))?,
            Unit::Month => first
                .date()
                .checked_add_months(chrono::Months::new(steps))?,
            Unit::Year => first
                .date()
                .checked_add_months(chrono::Months::new(steps.checked_mul(12)?))?,
        };
        Some(date.and_time(first.time()))
    }

    /// Its times from `first` on that fall within `from..=to`, at most `cap`.
    pub fn times(
        self,
        first: NaiveDateTime,
        from: NaiveDateTime,
        to: NaiveDateTime,
        cap: usize,
    ) -> Vec<NaiveDateTime> {
        let mut out = Vec::new();
        if to < first || to < from || cap == 0 {
            return out;
        }
        match self {
            Repeat::Weekdays => {
                use chrono::Datelike;
                let mut day = first.date().max(from.date());
                while out.len() < cap && day <= to.date() {
                    let t = day.and_time(first.time());
                    let weekday = day.weekday().number_from_monday() <= 5;
                    if weekday && t >= first && t >= from && t <= to {
                        out.push(t);
                    }
                    match day.succ_opt() {
                        Some(next) => day = next,
                        None => break,
                    }
                }
            }
            Repeat::Every(n, unit) => {
                // Start near `from` rather than counting up from `first`.
                let mut k: u32 = if from <= first {
                    0
                } else {
                    use chrono::Datelike;
                    let n = i64::from(n);
                    let guess = match unit {
                        Unit::Day => (from - first).num_days() / n,
                        Unit::Week => (from - first).num_days() / (7 * n),
                        Unit::Month | Unit::Year => {
                            let months = (i64::from(from.year()) - i64::from(first.year())) * 12
                                + i64::from(from.month())
                                - i64::from(first.month());
                            let per = if unit == Unit::Year { 12 * n } else { n };
                            months / per
                        }
                    };
                    u32::try_from((guess - 1).max(0)).unwrap_or(u32::MAX)
                };
                while out.len() < cap {
                    let Some(t) = self.nth(first, k) else { break };
                    if t > to {
                        break;
                    }
                    if t >= from {
                        out.push(t);
                    }
                    k = match k.checked_add(1) {
                        Some(k) => k,
                        None => break,
                    };
                }
            }
        }
        out
    }

    /// Its first time after the minute of `after`.
    pub fn next_after(self, first: NaiveDateTime, after: NaiveDateTime) -> Option<NaiveDateTime> {
        let from = minute_of(after) + Duration::minutes(1);
        self.times(first, from, NaiveDateTime::MAX, 1)
            .into_iter()
            .next()
    }
}

fn unit_name(unit: Unit) -> &'static str {
    match unit {
        Unit::Day => "day",
        Unit::Week => "week",
        Unit::Month => "month",
        Unit::Year => "year",
    }
}

/// `t` without its seconds.
fn minute_of(t: NaiveDateTime) -> NaiveDateTime {
    use chrono::Timelike;
    t.with_second(0)
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(t)
}

/// Every reminder, countdown and counter in a Markdown body, in order.
pub fn scan(md: &str) -> Vec<Marker> {
    let mut out = Vec::new();
    if !md.contains([REMINDER, COUNTDOWN, SINCE]) {
        return out;
    }
    links::text_chunks(md, |r| scan_inline(md, r, &mut out));
    out
}

/// Scans the inline text in `range`, skipping code spans, escapes, inline
/// HTML and Markdown links (like crate::links does).
fn scan_inline(md: &str, range: Range<usize>, out: &mut Vec<Marker>) {
    let b = md.as_bytes();
    let end = range.end;
    let mut skips = links::Skips::new(md, range.clone());
    let mut i = range.start;
    while i < end {
        match b[i] {
            b'\\' => {
                i += if i + 1 < end && b[i + 1].is_ascii_punctuation() {
                    2
                } else {
                    1
                };
            }
            b'`' => i = skips.code_span_end(i),
            b'<' => i = skips.html_end(i).unwrap_or(i + 1),
            b'!' if b.get(i + 1) == Some(&b'[') && b.get(i + 2) != Some(&b'[') => {
                i = skips.markdown_link_end(i + 1).unwrap_or(i + 1);
            }
            b'[' if b.get(i + 1) != Some(&b'[') => {
                i = skips.markdown_link_end(i).unwrap_or(i + 1);
            }
            // The first byte of ⏰, ⏳ and ⏱ (a char boundary: other bytes
            // of multi-byte characters are never 0xE2).
            0xE2 => match parse_marker(md, i, end) {
                Some(m) => {
                    i = m.range.end;
                    out.push(m);
                }
                None => i += 1,
            },
            _ => i += 1,
        }
    }
}

/// `n` ASCII digits at `at` (and not more), as a number.
fn digits(md: &str, at: usize, n: usize, end: usize) -> Option<u32> {
    let s = md.get(at..at + n).filter(|_| at + n <= end)?;
    if !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// No letter or digit right after a date or time ("2026-12-011" isn't a date).
fn ends_word(md: &str, at: usize, end: usize) -> bool {
    md[at..end]
        .chars()
        .next()
        .is_none_or(|c| !c.is_alphanumeric())
}

/// Parses a reminder, countdown or counter starting at byte `i`.
fn parse_marker(md: &str, i: usize, end: usize) -> Option<Marker> {
    let rest = &md[i..end];
    let kind = if rest.starts_with(REMINDER) {
        Kind::Reminder
    } else if rest.starts_with(COUNTDOWN) {
        Kind::Countdown
    } else if rest.starts_with(SINCE) {
        Kind::Since
    } else {
        return None;
    };
    let b = md.as_bytes();
    let mut j = i + REMINDER.len_utf8();
    if md[j..end].starts_with(VS16) {
        j += VS16.len_utf8();
    }
    while j < end && matches!(b[j], b' ' | b'\t') {
        j += 1;
    }
    // YYYY-MM-DD
    let year = digits(md, j, 4, end)?;
    if b.get(j + 4) != Some(&b'-') || b.get(j + 7) != Some(&b'-') {
        return None;
    }
    let month = digits(md, j + 5, 2, end)?;
    let day = digits(md, j + 8, 2, end)?;
    let date = NaiveDate::from_ymd_opt(year as i32, month, day)?;
    let mut k = j + 10;
    if k > end || !ends_word(md, k, end) {
        return None;
    }
    let mut time = None;
    if kind != Kind::Since {
        // " 9:00" / " 09:00" (at least one space after the date).
        let mut t = k;
        while t < end && matches!(b[t], b' ' | b'\t') {
            t += 1;
        }
        if t > k {
            let hour_len = if b.get(t + 1) == Some(&b':') { 1 } else { 2 };
            let parsed = digits(md, t, hour_len, end).and_then(|h| {
                (b.get(t + hour_len) == Some(&b':')).then_some(())?;
                let m = digits(md, t + hour_len + 1, 2, end)?;
                let after = t + hour_len + 3;
                // "09:00:30" or "09:005" isn't a time we read.
                let clean = ends_word(md, after, end) && b.get(after) != Some(&b':');
                clean.then(|| NaiveTime::from_hms_opt(h, m, 0).map(|tm| (tm, after)))?
            });
            if let Some((tm, after)) = parsed {
                time = Some(tm);
                k = after;
            }
        }
    }
    let mut repeat = None;
    if kind == Kind::Reminder {
        // " 🔁 every week" (spaces optional before the symbol).
        let mut t = k;
        while t < end && matches!(b[t], b' ' | b'\t') {
            t += 1;
        }
        if md[t..end].starts_with(REPEAT) {
            t += REPEAT.len_utf8();
            if md[t..end].starts_with(VS16) {
                t += VS16.len_utf8();
            }
            while t < end && matches!(b[t], b' ' | b'\t') {
                t += 1;
            }
            if let Some((rule, len)) = Repeat::parse(&md[t..end]) {
                repeat = Some(rule);
                k = t + len;
            }
        }
    }
    Some(Marker {
        kind,
        range: i..k,
        date,
        time,
        repeat,
    })
}

// ---------------------------------------------------------------------------
// Extraction (what the index stores)
// ---------------------------------------------------------------------------

/// A reminder (or countdown) of a note, as stored in the search index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteReminder {
    /// Local date and time it goes off ([`DUE_FORMAT`]; a repeating one: the
    /// first time; a countdown: when it notifies, see [`Marker::alert_at`]).
    pub due: String,
    /// A time was written (otherwise it goes off at [`DEFAULT_HOUR`]).
    pub timed: bool,
    /// Its line as plain text, without the reminders and countdowns on it.
    pub text: String,
    /// On a checklist line whose box is ticked.
    pub done: bool,
    /// A countdown reaching zero rather than a reminder.
    pub countdown: bool,
    /// Its repeat rule as written ([`Repeat::text`]), or "".
    pub repeat: String,
    /// On a checklist line (ticked or not): a repeating one goes off only at
    /// the time written, which ticking moves on.
    pub todo: bool,
}

/// The reminders of a note, in order. Locked notes have none: their body is
/// encrypted and must never be read.
pub fn of_note(fm: &FrontMatter, body: &str) -> Vec<NoteReminder> {
    if fm.locked { Vec::new() } else { extract(body) }
}

/// The reminders and countdowns in a Markdown body, in order (counters left out).
pub fn extract(md: &str) -> Vec<NoteReminder> {
    let markers = scan(md);
    let mut out = Vec::new();
    // The line of the last reminder: its range, its text and whether it's
    // ticked (worked out once for all the reminders on it).
    let mut line: Option<(Range<usize>, String, bool, bool)> = None;
    // The first marker that may be on the line (they come in order).
    let mut first = 0;
    let notifying = markers.iter().filter(|m| m.kind != Kind::Since);
    for m in notifying.take(MAX_REMINDERS) {
        let Some(due) = m.alert_at() else { continue };
        let (_, text, done, todo) = match line.take() {
            Some(l) if l.0.contains(&m.range.start) => line.insert(l),
            _ => {
                let (start, end) = line_bounds(md, m.range.start);
                while markers[first].range.start < start {
                    first += 1;
                }
                // The line's text without any of the markers on it.
                let mut text = String::with_capacity(end - start);
                let mut last = start;
                for other in markers[first..]
                    .iter()
                    .take_while(|o| o.range.start < end)
                    .filter(|o| o.range.end <= end)
                {
                    text.push_str(&md[last..other.range.start]);
                    last = other.range.end;
                }
                text.push_str(&md[last..end]);
                let (todo, done) = checkbox(&md[start..end]);
                line.insert((start..end, plain_line(&text), done, todo))
            }
        };
        out.push(NoteReminder {
            due: due.format(DUE_FORMAT).to_string(),
            timed: m.time.is_some(),
            text: text.clone(),
            done: *done,
            countdown: m.kind == Kind::Countdown,
            repeat: m.repeat.map(Repeat::text).unwrap_or_default(),
            todo: *todo,
        });
    }
    out
}

/// Byte range of the line holding byte `at`.
fn line_bounds(md: &str, at: usize) -> (usize, usize) {
    let start = md[..at].rfind('\n').map_or(0, |p| p + 1);
    let end = md[at..].find('\n').map_or(md.len(), |p| at + p);
    let end = if md[..end].ends_with('\r') {
        end - 1
    } else {
        end
    };
    (start, end)
}

/// A line of Markdown as short plain text ([[links]] shown as their text).
pub(crate) fn plain_line(line: &str) -> String {
    let plain = note::strip_line(&links::shown_text(line));
    let words = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= MAX_TEXT {
        return words;
    }
    let mut cut: String = words.chars().take(MAX_TEXT).collect();
    cut.push('…');
    cut
}

/// Whether a line is a checklist item ("- [ ] …", also in quotes and
/// numbered lists), and whether its box is ticked.
pub(crate) fn checkbox(line: &str) -> (bool, bool) {
    let t = links::strip_quote(line);
    if !links::is_list_item(t) {
        return (false, false);
    }
    let after_marker = t.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = after_marker
        .get(1..)
        .unwrap_or("")
        .trim_start_matches([' ', '\t']);
    let ticked = rest.starts_with("[x]") || rest.starts_with("[X]");
    (ticked || rest.starts_with("[ ]"), ticked)
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

/// A reminder with its note (see [`Library::reminders`]).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    /// The note's id.
    pub id: String,
    pub title: String,
    pub folder: String,
    /// Local date and time ([`DUE_FORMAT`]).
    pub due: String,
    pub timed: bool,
    /// Its line as plain text.
    pub text: String,
    pub done: bool,
    /// A countdown reaching zero.
    pub countdown: bool,
    /// Its repeat rule ("every week"), or "".
    pub repeat: String,
    /// On a checklist line.
    pub todo: bool,
    /// When its note was last changed (local time; `updated` in the note, so
    /// the time on the device that changed it).
    #[serde(skip)]
    pub edited: Option<NaiveDateTime>,
}

impl Reminder {
    pub fn due_at(&self) -> Option<NaiveDateTime> {
        parse_due(&self.due)
    }

    /// The rule it goes off by every time (repeating, not a to-do).
    fn repeats(&self) -> Option<Repeat> {
        if self.todo || self.repeat.is_empty() {
            return None;
        }
        Repeat::parse(&self.repeat).map(|(rule, _)| rule)
    }
}

/// `rows` (from the index) with each repeating one (not a to-do) turned into
/// its times within `from..=to` (at most `cap` each), soonest first.
fn with_times(
    rows: Vec<Reminder>,
    from: NaiveDateTime,
    to: NaiveDateTime,
    cap: usize,
) -> Vec<Reminder> {
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let (Some(rule), Some(first)) = (r.repeats(), r.due_at()) else {
            out.push(r);
            continue;
        };
        for t in rule.times(first, from, to, cap) {
            out.push(Reminder {
                due: t.format(DUE_FORMAT).to_string(),
                ..r.clone()
            });
        }
    }
    out.sort_by(|a, b| a.due.cmp(&b.due).then_with(|| a.id.cmp(&b.id)));
    out
}

/// A note's `updated` (milliseconds since 1970) as local time.
pub fn local_time(ms: i64) -> Option<NaiveDateTime> {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.naive_local())
}

pub fn parse_due(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, DUE_FORMAT).ok()
}

/// Answered from the search index, which is kept up to date on every save,
/// scan and sync. Notes in Recently Deleted and locked notes have none.
impl Library {
    /// Reminders not ticked off yet (no countdowns), soonest first; a
    /// repeating one at its next time from the minute of `now`.
    pub fn reminders(&self, now: NaiveDateTime) -> Result<Vec<Reminder>> {
        let rows = self.index.reminders(None, false)?;
        Ok(with_times(rows, minute_of(now), NaiveDateTime::MAX, 1))
    }

    /// Reminders (and with `countdowns`, countdowns reaching zero) not ticked
    /// off that go off from `from` to `to` (both included; minutes, the
    /// seconds don't count), soonest first. A repeating one comes once for
    /// each of its times (at most [`MAX_TIMES`]).
    pub fn reminders_due(
        &self,
        from: NaiveDateTime,
        to: NaiveDateTime,
        countdowns: bool,
    ) -> Result<Vec<Reminder>> {
        let rows = self.index.reminders(
            Some((
                from.format(DUE_FORMAT).to_string(),
                to.format(DUE_FORMAT).to_string(),
            )),
            countdowns,
        )?;
        Ok(with_times(rows, minute_of(from), to, MAX_TIMES))
    }

    /// When the next reminder (or countdown) not ticked off goes off, after
    /// the minute of `after`.
    pub fn next_reminder_after(
        &self,
        after: NaiveDateTime,
        countdowns: bool,
    ) -> Result<Option<NaiveDateTime>> {
        let next = self
            .index
            .next_reminder_after(&after.format(DUE_FORMAT).to_string(), countdowns)?
            .and_then(|s| parse_due(&s));
        let repeating = self
            .index
            .repeating_reminders()?
            .iter()
            .filter_map(|r| r.repeats()?.next_after(r.due_at()?, after))
            .min();
        Ok(next.into_iter().chain(repeating).min())
    }
}

// ---------------------------------------------------------------------------
// Notifications on a device that runs Notter
// ---------------------------------------------------------------------------

/// What a device remembers about reminder notifications: kept in the app's
/// data folder, never synced, so each device notifies on its own.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct NotifyLog {
    /// Local time ("2026-12-01 09:00:30") of the last look at the reminders.
    pub checked: Option<String>,
    /// Local time since when this device has been looking, with notifications
    /// on: reminders that went off before weren't its business. (Logs from
    /// before it was kept: `checked`.)
    pub since: Option<String>,
    /// Notifications shown, and on a phone also the alarms handed to it (the
    /// phone shows those itself): "note id|due" -> local time.
    pub shown: BTreeMap<String, String>,
    /// Notifications snoozed on this computer (a phone keeps its own).
    pub snoozed: Vec<Snoozed>,
}

/// A notification snoozed with one of its buttons: shown again at `at`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Snoozed {
    pub note: String,
    pub title: String,
    pub body: String,
    /// Local time ([`DUE_FORMAT`]).
    pub at: String,
}

/// The notification buttons: (id, label).
pub const SNOOZE_CHOICES: [(&str, &str); 3] = [
    ("snooze-10", "10 min"),
    ("snooze-60", "1 hour"),
    ("snooze-tomorrow", "Tomorrow"),
];

/// When a notification snoozed `now` with button `choice` comes back: in 10
/// minutes, in an hour, or tomorrow at 09:00.
pub fn snooze_until(choice: &str, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let now = minute_of(now);
    match choice {
        "snooze-10" => Some(now + Duration::minutes(10)),
        "snooze-60" => Some(now + Duration::hours(1)),
        "snooze-tomorrow" => now.date().succ_opt()?.and_hms_opt(DEFAULT_HOUR, 0, 0),
        _ => None,
    }
}

const CHECKED_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

/// A notification to show now: one per note and time (several reminders of a
/// note going off together share one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub note: String,
    pub title: String,
    /// The reminders' lines (one per line; may be empty).
    pub texts: Vec<String>,
    pub due: NaiveDateTime,
    /// It went off a while ago (Notter wasn't running, the computer slept, or
    /// it came by sync after its time).
    pub missed: bool,
}

impl Alert {
    /// Remembers it was shown (see [`NotifyLog::shown`]).
    pub fn key(&self) -> String {
        alert_key(&self.note, self.due)
    }
}

fn alert_key(note: &str, due: NaiveDateTime) -> String {
    format!("{note}|{}", due.format(DUE_FORMAT))
}

/// One notification per note and time for the reminders `due` that `keep`
/// accepts (not ticked off), soonest first.
fn alerts_of(
    due: &[Reminder],
    now: NaiveDateTime,
    mut keep: impl FnMut(&Reminder, NaiveDateTime) -> bool,
) -> Vec<Alert> {
    let mut alerts: Vec<Alert> = Vec::new();
    // Where the alert of each note and time is in `alerts`.
    let mut at_index: HashMap<(&str, NaiveDateTime), usize> = HashMap::new();
    for r in due {
        let Some(at) = r.due_at() else { continue };
        if r.done || !keep(r, at) {
            continue;
        }
        // A countdown says so (it may share a notification with reminders).
        let text = if r.countdown {
            let what = r.text.trim();
            if what.is_empty() {
                format!("{COUNTDOWN} Countdown finished")
            } else {
                format!("{COUNTDOWN} {what}: countdown finished")
            }
        } else {
            r.text.clone()
        };
        match at_index.entry((r.id.as_str(), at)) {
            Entry::Occupied(e) => alerts[*e.get()].texts.push(text),
            Entry::Vacant(e) => {
                e.insert(alerts.len());
                alerts.push(Alert {
                    note: r.id.clone(),
                    title: r.title.clone(),
                    texts: vec![text],
                    due: at,
                    missed: now - at > Duration::minutes(LATE_MINUTES),
                });
            }
        }
    }
    alerts.sort_by(|a, b| a.due.cmp(&b.due).then_with(|| a.note.cmp(&b.note)));
    alerts
}

/// The reminders in `due` going off after `now`, one alarm per note and time,
/// soonest first (a phone sets alarms for them).
pub fn upcoming(due: &[Reminder], now: NaiveDateTime) -> Vec<Alert> {
    alerts_of(due, now, |_, at| at > now)
}

/// Decides which reminders to show. Each reminder that went off pops up once:
/// on time, or later when this device wasn't running then (or asleep) or only
/// learned about it afterwards from sync, if it's at most [`MISSED_HOURS`] old
/// and its note wasn't changed after it went off (it was there in time). So a
/// reminder written with a time in the past doesn't pop up, and nothing from
/// before the device started looking does.
#[derive(Debug, Clone)]
pub struct Planner {
    log: NotifyLog,
    since: NaiveDateTime,
}

impl Planner {
    /// `now`: the local time. Without a log (first run) nothing before `now` shows.
    pub fn new(log: NotifyLog, now: NaiveDateTime) -> Self {
        let since = log
            .since
            .as_deref()
            .or(log.checked.as_deref())
            .and_then(|c| NaiveDateTime::parse_from_str(c, CHECKED_FORMAT).ok())
            .map_or(now, |c| c.min(now));
        Self { log, since }
    }

    /// Reminders going off after this (and up to `now`) may be due to be shown.
    pub fn window_start(&self, now: NaiveDateTime) -> NaiveDateTime {
        self.since.max(now - Duration::hours(MISSED_HOURS))
    }

    pub fn log(&self) -> &NotifyLog {
        &self.log
    }

    /// The notifications to show now, from `due` (reminders such as
    /// [`Library::reminders_due`] returns for `window_start(now)..=now`;
    /// others are ignored), and remembers them as shown.
    pub fn take(&mut self, due: &[Reminder], now: NaiveDateTime) -> Vec<Alert> {
        let start = self.window_start(now);
        let shown = &self.log.shown;
        let alerts = alerts_of(due, now, |r, at| {
            if at <= start || at > now || shown.contains_key(&alert_key(&r.id, at)) {
                return false;
            }
            // A while ago: only if it was there then.
            now - at <= Duration::minutes(LATE_MINUTES) || r.edited.is_some_and(|e| e <= at)
        });
        self.remember(&alerts, now);
        self.moved_on(now);
        alerts
    }

    /// Remembers alarms handed to a phone, which shows them itself (so they
    /// don't come up again as missed).
    pub fn remember(&mut self, alerts: &[Alert], now: NaiveDateTime) {
        let at = now.format(CHECKED_FORMAT).to_string();
        for a in alerts {
            self.log.shown.insert(a.key(), at.clone());
        }
    }

    /// Keeps a snoozed notification until its time.
    pub fn snooze(&mut self, s: Snoozed) {
        self.log
            .snoozed
            .retain(|o| !(o.note == s.note && o.body == s.body));
        self.log.snoozed.push(s);
    }

    /// The snoozed notifications due by `now` (taken out). Ones more than
    /// [`MISSED_HOURS`] late are dropped.
    pub fn take_snoozed(&mut self, now: NaiveDateTime) -> Vec<Snoozed> {
        let oldest = now - Duration::hours(MISSED_HOURS);
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.log.snoozed)
            .into_iter()
            .partition(|s| parse_due(&s.at).is_none_or(|t| t <= now));
        self.log.snoozed = later;
        due.into_iter()
            .filter(|s| parse_due(&s.at).is_some_and(|t| t >= oldest))
            .collect()
    }

    /// Forgets the snoozed notifications (notifications were turned off).
    pub fn clear_snoozed(&mut self) {
        self.log.snoozed.clear();
    }

    /// When the next snoozed notification comes back.
    pub fn next_snoozed(&self) -> Option<NaiveDateTime> {
        self.log
            .snoozed
            .iter()
            .filter_map(|s| parse_due(&s.at))
            .min()
    }

    /// Moves on to `now` without showing anything (notifications are off):
    /// what goes off meanwhile is never shown.
    pub fn skip(&mut self, now: NaiveDateTime) {
        self.since = self.since.max(now);
        self.moved_on(now);
    }

    fn moved_on(&mut self, now: NaiveDateTime) {
        self.log.since = Some(self.since.format(CHECKED_FORMAT).to_string());
        self.log.checked = Some(now.format(CHECKED_FORMAT).to_string());
        // Older entries can't come up again (the window never reaches back that far).
        let oldest = (now - Duration::hours(MISSED_HOURS * 2))
            .format(DUE_FORMAT)
            .to_string();
        self.log
            .shown
            .retain(|key, _| key.rsplit('|').next().is_some_and(|due| due >= &oldest[..]));
    }
}

/// How long to wait before the next pass: until the next reminder, but at
/// most `cap` (the computer may sleep, or its clock change, meanwhile).
/// `None`: no reminder coming up, wait until the notes change.
pub fn wait_until_next(
    next: Option<NaiveDateTime>,
    now: NaiveDateTime,
    cap: std::time::Duration,
) -> Option<std::time::Duration> {
    let next = next?;
    let left = (next - now).to_std().unwrap_or_default();
    Some(left.min(cap))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    fn found(md: &str) -> Vec<(Kind, String, &str)> {
        scan(md)
            .into_iter()
            .map(|m| {
                let due = m.due().format(DUE_FORMAT).to_string();
                (m.kind, due, &md[m.range])
            })
            .collect()
    }

    fn dues(md: &str) -> Vec<String> {
        extract(md).into_iter().map(|r| r.due).collect()
    }

    #[test]
    fn finds_reminders_and_countdowns() {
        assert_eq!(
            found("Call the dentist ⏰ 2026-12-01 09:00 please"),
            [(
                Kind::Reminder,
                "2026-12-01 09:00".into(),
                "⏰ 2026-12-01 09:00"
            )]
        );
        assert_eq!(
            found("⏳ 2026-12-25"),
            [(Kind::Countdown, "2026-12-25 00:00".into(), "⏳ 2026-12-25")]
        );
        // One-digit hours, no space after the symbol, the emoji selector.
        assert_eq!(dues("⏰2026-12-01 9:05"), ["2026-12-01 09:05"]);
        assert_eq!(dues("⏰\u{FE0F} 2026-12-01 18:30"), ["2026-12-01 18:30"]);
        // Without a time: at 09:00.
        let r = &extract("Bins ⏰ 2026-12-01")[0];
        assert_eq!((r.due.as_str(), r.timed), ("2026-12-01 09:00", false));
        assert!(extract("⏰ 2026-12-01 07:15")[0].timed);
        // A countdown reads a time like a reminder.
        assert_eq!(
            found("⏳ 2026-12-25 18:00"),
            [(
                Kind::Countdown,
                "2026-12-25 18:00".into(),
                "⏳ 2026-12-25 18:00"
            )]
        );
        assert_eq!(
            found("⏳2026-12-25 9:05:30"),
            [(Kind::Countdown, "2026-12-25 00:00".into(), "⏳2026-12-25")]
        );
        // Punctuation right after is fine.
        assert_eq!(dues("(⏰ 2026-12-01 09:00), then"), ["2026-12-01 09:00"]);
        assert_eq!(dues("**⏰ 2026-12-01**"), ["2026-12-01 09:00"]);
        // Several on a line, in a heading, a quote, a table.
        assert_eq!(
            dues(
                "# Plan ⏰ 2026-01-02 10:00\n> ⏰ 2026-01-03 11:00 ⏰ 2026-01-04\n| a | ⏰ 2026-01-05 12:00 |"
            ),
            [
                "2026-01-02 10:00",
                "2026-01-03 11:00",
                "2026-01-04 09:00",
                "2026-01-05 12:00"
            ]
        );
    }

    #[test]
    fn invalid_dates_and_times() {
        assert!(scan("⏰ 2026-02-30 09:00").is_empty());
        assert!(scan("⏰ 2026-13-01").is_empty());
        assert!(scan("⏰ 26-12-01").is_empty());
        assert!(scan("⏰ 2026-12-1").is_empty());
        assert!(scan("⏰ 2026/12/01").is_empty());
        assert!(scan("⏰ 2026-12-011").is_empty());
        assert!(scan("⏰ tomorrow").is_empty());
        assert!(scan("⏰").is_empty());
        assert!(scan("⌚ 2026-12-01").is_empty());
        // A time that isn't one: the date alone counts (09:00).
        assert_eq!(dues("⏰ 2026-12-01 24:00"), ["2026-12-01 09:00"]);
        assert_eq!(dues("⏰ 2026-12-01 9:60"), ["2026-12-01 09:00"]);
        assert_eq!(dues("⏰ 2026-12-01 9am"), ["2026-12-01 09:00"]);
        assert_eq!(dues("⏰ 2026-12-01 09:00:30"), ["2026-12-01 09:00"]);
        assert_eq!(dues("⏰ 2026-12-01 09:000"), ["2026-12-01 09:00"]);
        // 2028 is a leap year.
        assert_eq!(dues("⏰ 2028-02-29 23:59"), ["2028-02-29 23:59"]);
    }

    #[test]
    fn skips_code_and_links() {
        assert!(scan("`⏰ 2026-12-01 09:00`").is_empty());
        assert!(scan("```\n⏰ 2026-12-01 09:00\n```").is_empty());
        assert!(scan("~~~\n⏳ 2026-12-25\n~~~").is_empty());
        assert!(scan("text\n\n    ⏰ 2026-12-01 09:00\n").is_empty());
        assert!(scan("[⏰ 2026-12-01](https://x.com) ![⏳ 2026-12-25](a.png)").is_empty());
        assert!(scan("<a title=\"⏰ 2026-12-01\">").is_empty());
        assert!(scan("\\⏰ 2026-12-01").len() == 1); // not an escapable character
        assert_eq!(
            dues("```\n⏰ 2026-01-01 08:00\n```\n`x` ⏰ 2026-01-02 08:00"),
            ["2026-01-02 08:00"]
        );
        // An indented line inside a list is text.
        assert_eq!(dues("- a\n\n    ⏰ 2026-01-02 08:00"), ["2026-01-02 08:00"]);
    }

    #[test]
    fn line_text_and_checklists() {
        let r = extract(
            "# Todo\n\n- [ ] Call the **dentist** ⏰ 2026-12-01 09:00\n- [x] Pay [[Rent|the rent]] ⏰ 2026-12-02 10:00 ⏳ 2026-12-24\n* [X] Upper ⏰ 2026-12-03\n1. [x] Numbered ⏰ 2026-12-04\n> - [x] Quoted ⏰ 2026-12-05\n\nPlain line ⏰ 2026-12-06\r\n",
        );
        let got: Vec<(&str, &str, bool)> = r
            .iter()
            .map(|x| (x.due.as_str(), x.text.as_str(), x.done))
            .collect();
        assert_eq!(
            got,
            [
                ("2026-12-01 09:00", "Call the dentist", false),
                ("2026-12-02 10:00", "Pay the rent", true),
                // The countdown on that line (it notifies at 09:00).
                ("2026-12-24 09:00", "Pay the rent", true),
                ("2026-12-03 09:00", "Upper", true),
                ("2026-12-04 09:00", "Numbered", true),
                ("2026-12-05 09:00", "Quoted", true),
                ("2026-12-06 09:00", "Plain line", false),
            ]
        );
        // A line with only the reminder.
        assert_eq!(extract("⏰ 2026-12-01 09:00")[0].text, "");
        // "[x]" that isn't a checkbox.
        assert!(!extract("[x] marks ⏰ 2026-12-01")[0].done);
        // Long lines are cut.
        let long = format!("{} ⏰ 2026-12-01", "word ".repeat(100));
        assert!(extract(&long)[0].text.chars().count() <= MAX_TEXT + 1);
    }

    #[test]
    fn locked_notes_have_none() {
        let fm = FrontMatter {
            locked: true,
            ..Default::default()
        };
        assert!(of_note(&fm, "⏰ 2026-12-01 09:00").is_empty());
        assert_eq!(of_note(&FrontMatter::default(), "⏰ 2026-12-01").len(), 1);
    }

    fn reminder(note: &str, due: &str, text: &str) -> Reminder {
        Reminder {
            id: note.into(),
            title: format!("Note {note}"),
            folder: String::new(),
            due: due.into(),
            timed: true,
            text: text.into(),
            done: false,
            countdown: false,
            repeat: String::new(),
            todo: false,
            // Written well before.
            edited: Some(at("2026-11-01 00:00:00")),
        }
    }

    #[test]
    fn planner_shows_each_reminder_once_on_time() {
        let now = at("2026-12-01 08:00:00");
        let mut p = Planner::new(NotifyLog::default(), now);
        // First run ever: nothing from before now.
        assert_eq!(p.window_start(now), now);
        let list = [
            reminder("a", "2026-12-01 07:00", "before this device looked"),
            reminder("b", "2026-12-01 09:00", "dentist"),
            reminder("c", "2026-12-01 09:00", "bins"),
            reminder("b", "2026-12-01 09:00", "and floss"),
            reminder("d", "2026-12-01 10:00", "later"),
        ];
        assert!(p.take(&list, now).is_empty());
        // 09:00:05: b and c, b's two lines in one notification.
        let alerts = p.take(&list, at("2026-12-01 09:00:05"));
        let got: Vec<(&str, Vec<&str>, bool)> = alerts
            .iter()
            .map(|a| {
                (
                    a.note.as_str(),
                    a.texts.iter().map(String::as_str).collect(),
                    a.missed,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("b", vec!["dentist", "and floss"], false),
                ("c", vec!["bins"], false)
            ]
        );
        assert_eq!(alerts[0].title, "Note b");
        // No double firing, also when asked again with the same time.
        assert!(p.take(&list, at("2026-12-01 09:00:05")).is_empty());
        assert!(p.take(&list, at("2026-12-01 09:30:00")).is_empty());
        // Done reminders never show.
        let mut done = reminder("d", "2026-12-01 10:00", "later");
        done.done = true;
        assert!(p.take(&[done], at("2026-12-01 10:00:00")).is_empty());
    }

    #[test]
    fn planner_shows_missed_reminders_once_at_the_next_start() {
        // The last run looked from 07:00 to 08:00 and then quit.
        let mut p = Planner::new(NotifyLog::default(), at("2026-12-01 07:00:00"));
        assert!(p.take(&[], at("2026-12-01 08:00:00")).is_empty());
        let log = p.log().clone();
        let list = [
            reminder("a", "2026-12-01 07:59", "came by sync after the last look"),
            reminder("b", "2026-12-01 09:00", "while closed"),
            reminder("c", "2026-12-01 13:00", "not yet"),
            reminder("z", "2026-12-01 06:00", "before this device looked"),
        ];
        // Started again at 12:00.
        let now = at("2026-12-01 12:00:00");
        let mut p = Planner::new(log.clone(), now);
        assert_eq!(p.window_start(now), at("2026-12-01 07:00:00"));
        let alerts = p.take(&list, now);
        let got: Vec<(&str, bool)> = alerts.iter().map(|a| (a.note.as_str(), a.missed)).collect();
        assert_eq!(got, [("a", true), ("b", true)]);
        // Started yet again: still not twice.
        let mut again = Planner::new(p.log().clone(), now);
        assert!(again.take(&list, now).is_empty());
        // Closed for days: only the last 24 hours count.
        let later = at("2026-12-05 12:00:00");
        assert_eq!(
            Planner::new(log, later).window_start(later),
            at("2026-12-04 12:00:00")
        );
    }

    #[test]
    fn planner_shows_reminders_that_came_by_sync_after_their_time() {
        let mut p = Planner::new(NotifyLog::default(), at("2026-12-01 12:00:00"));
        assert!(p.take(&[], at("2026-12-01 13:00:00")).is_empty());
        let mut written_before = reminder("x", "2026-12-01 14:00", "call the CPO");
        written_before.edited = Some(at("2026-12-01 13:10:00"));
        // Written (or changed) after its time: it wasn't there in time.
        let mut written_after = reminder("y", "2026-12-01 14:00", "past when written");
        written_after.edited = Some(at("2026-12-01 14:20:00"));
        let mut unknown = reminder("u", "2026-12-01 14:00", "edit time unknown");
        unknown.edited = None;
        // Just now: shown as usual, whenever it was written.
        let mut just_now = reminder("n", "2026-12-01 14:29", "just now");
        just_now.edited = Some(at("2026-12-01 14:29:30"));
        let list = [written_before, written_after, unknown, just_now];
        // They all arrive by sync at 14:30.
        let alerts = p.take(&list, at("2026-12-01 14:30:00"));
        let got: Vec<(&str, bool)> = alerts.iter().map(|a| (a.note.as_str(), a.missed)).collect();
        assert_eq!(got, [("x", true), ("n", false)]);
        assert!(p.take(&list, at("2026-12-01 14:31:00")).is_empty());
        // A device that started after the reminder went off never shows it.
        let mut fresh = Planner::new(NotifyLog::default(), at("2026-12-01 14:30:00"));
        assert!(fresh.take(&list, at("2026-12-01 14:30:00")).is_empty());
    }

    #[test]
    fn alarms_handed_to_a_phone_dont_come_up_as_missed() {
        let now = at("2026-12-01 08:00:00");
        let mut p = Planner::new(NotifyLog::default(), now);
        let list = [
            reminder("a", "2026-12-01 07:00", "past"),
            reminder("b", "2026-12-01 09:00", "one"),
            reminder("b", "2026-12-01 09:00", "two"),
            reminder("c", "2026-12-01 10:00", ""),
        ];
        let alarms = upcoming(&list, now);
        let got: Vec<(&str, usize, bool)> = alarms
            .iter()
            .map(|a| (a.note.as_str(), a.texts.len(), a.missed))
            .collect();
        assert_eq!(got, [("b", 2, false), ("c", 1, false)]);
        p.remember(&alarms, now);
        // The phone showed them itself.
        assert!(p.take(&list, at("2026-12-01 11:00:00")).is_empty());
    }

    #[test]
    fn planner_skips_while_notifications_are_off() {
        let mut p = Planner::new(NotifyLog::default(), at("2026-12-01 08:00:00"));
        p.skip(at("2026-12-01 10:00:00"));
        let list = [reminder("a", "2026-12-01 09:00", "")];
        assert!(p.take(&list, at("2026-12-01 10:00:01")).is_empty());
        // Also not when notifications come back on later.
        let mut p = Planner::new(p.log().clone(), at("2026-12-01 11:00:00"));
        assert!(p.take(&list, at("2026-12-01 11:00:00")).is_empty());
        // The clock going back doesn't bring old ones back.
        p.skip(at("2026-12-01 05:00:00"));
        assert_eq!(
            p.window_start(at("2026-12-01 05:00:00")),
            at("2026-12-01 10:00:00")
        );
    }

    #[test]
    fn a_log_from_before_since_was_kept_starts_at_its_last_look() {
        let log = NotifyLog {
            checked: Some("2026-12-01 08:00:00".into()),
            ..Default::default()
        };
        let now = at("2026-12-01 12:00:00");
        assert_eq!(
            Planner::new(log, now).window_start(now),
            at("2026-12-01 08:00:00")
        );
    }

    #[test]
    fn planner_forgets_old_notifications() {
        let mut p = Planner::new(NotifyLog::default(), at("2026-12-01 08:00:00"));
        p.take(
            &[reminder("a", "2026-12-01 09:00", "")],
            at("2026-12-01 09:00:00"),
        );
        assert_eq!(p.log().shown.len(), 1);
        p.skip(at("2026-12-04 09:00:00"));
        assert!(p.log().shown.is_empty());
        // The log survives a round trip through JSON.
        let json = serde_json::to_string(p.log()).unwrap();
        assert_eq!(&serde_json::from_str::<NotifyLog>(&json).unwrap(), p.log());
    }

    #[test]
    fn waits_until_the_next_reminder() {
        let now = at("2026-12-01 08:59:30");
        let cap = std::time::Duration::from_secs(60);
        assert_eq!(wait_until_next(None, now, cap), None);
        assert_eq!(
            wait_until_next(Some(at("2026-12-01 09:00:00")), now, cap),
            Some(std::time::Duration::from_secs(30))
        );
        assert_eq!(
            wait_until_next(Some(at("2026-12-02 09:00:00")), now, cap),
            Some(cap)
        );
        assert_eq!(
            wait_until_next(Some(at("2026-12-01 08:00:00")), now, cap),
            Some(std::time::Duration::ZERO)
        );
    }

    #[test]
    fn reads_repeat_rules() {
        fn rule(s: &str) -> Option<(String, &str)> {
            Repeat::parse(s).map(|(r, len)| (r.text(), &s[..len]))
        }
        assert_eq!(
            rule("every week"),
            Some(("every week".into(), "every week"))
        );
        assert_eq!(
            rule("Every Day, then"),
            Some(("every day".into(), "Every Day"))
        );
        assert_eq!(
            rule("every weekday"),
            Some(("every weekday".into(), "every weekday"))
        );
        assert_eq!(
            rule("every weekdays"),
            Some(("every weekday".into(), "every weekdays"))
        );
        assert_eq!(
            rule("every 2 weeks"),
            Some(("every 2 weeks".into(), "every 2 weeks"))
        );
        assert_eq!(
            rule("every  3\tmonths."),
            Some(("every 3 months".into(), "every  3\tmonths"))
        );
        assert_eq!(
            rule("every 1 year"),
            Some(("every year".into(), "every 1 year"))
        );
        for bad in [
            "every",
            "everyday",
            "every fortnight",
            "every 0 days",
            "every 1000 days",
            "every 2",
            "every weeks2",
            "every dayss",
            "each week",
        ] {
            assert_eq!(rule(bad), None, "{bad}");
        }
    }

    #[test]
    fn finds_repeating_reminders_and_counters() {
        let m = &scan("Stretch ⏰ 2026-12-01 08:00 🔁 every day, ok")[0];
        assert_eq!(m.repeat, Some(Repeat::Every(1, Unit::Day)));
        assert_eq!(
            &"Stretch ⏰ 2026-12-01 08:00 🔁 every day, ok"[m.range.clone()],
            "⏰ 2026-12-01 08:00 🔁 every day"
        );
        // Without a time, the emoji selector, no space before the symbol.
        let m = &scan("⏰ 2026-12-01🔁\u{FE0F} every 2 weeks")[0];
        assert_eq!(
            (m.repeat, m.time),
            (Some(Repeat::Every(2, Unit::Week)), None)
        );
        // Not a rule: the reminder alone.
        let m = &scan("⏰ 2026-12-01 09:00 🔁 sometimes")[0];
        assert_eq!(
            (m.repeat, m.range.len()),
            (None, "⏰ 2026-12-01 09:00".len())
        );
        // Only reminders repeat.
        assert_eq!(scan("⏳ 2026-12-25 🔁 every year")[0].repeat, None);
        // Days since: a date only.
        assert_eq!(
            found("Sober ⏱ 2026-01-01 08:00"),
            [(Kind::Since, "2026-01-01 00:00".into(), "⏱ 2026-01-01")]
        );
        assert_eq!(scan("⏱\u{FE0F}2026-01-01")[0].kind, Kind::Since);
        // Counters don't notify, and leave the line's text.
        let r = extract(
            "- [ ] Pay ⏰ 2026-12-01 10:00 🔁 every month ⏱ 2026-01-01\nStretch ⏰ 2026-12-01 08:00 🔁 every weekday",
        );
        let got: Vec<(&str, &str, &str, bool)> = r
            .iter()
            .map(|x| (x.due.as_str(), x.text.as_str(), x.repeat.as_str(), x.todo))
            .collect();
        assert_eq!(
            got,
            [
                ("2026-12-01 10:00", "Pay", "every month", true),
                ("2026-12-01 08:00", "Stretch", "every weekday", false),
            ]
        );
    }

    #[test]
    fn works_out_the_times() {
        let first = at("2026-01-31 09:00:00");
        let times = |rule: Repeat, from: &str, to: &str| -> Vec<String> {
            rule.times(first, at(from), at(to), 10)
                .iter()
                .map(|t| t.format("%a %Y-%m-%d %H:%M").to_string())
                .collect()
        };
        // Months: the last day when there's no 31st, always from the first time.
        assert_eq!(
            times(
                Repeat::Every(1, Unit::Month),
                "2026-01-01 00:00:00",
                "2026-05-01 00:00:00"
            ),
            [
                "Sat 2026-01-31 09:00",
                "Sat 2026-02-28 09:00",
                "Tue 2026-03-31 09:00",
                "Thu 2026-04-30 09:00"
            ]
        );
        // From the middle, `from` and `to` included.
        assert_eq!(
            times(
                Repeat::Every(2, Unit::Week),
                "2026-02-28 09:00:00",
                "2026-03-28 09:00:00"
            ),
            [
                "Sat 2026-02-28 09:00",
                "Sat 2026-03-14 09:00",
                "Sat 2026-03-28 09:00"
            ]
        );
        // Weekdays (31 Jan 2026 is a Saturday).
        assert_eq!(
            times(
                Repeat::Weekdays,
                "2026-01-01 00:00:00",
                "2026-02-04 00:00:00"
            ),
            ["Mon 2026-02-02 09:00", "Tue 2026-02-03 09:00"]
        );
        assert_eq!(
            times(
                Repeat::Every(1, Unit::Year),
                "2027-12-01 00:00:00",
                "2032-12-01 00:00:00"
            ),
            [
                "Mon 2028-01-31 09:00",
                "Wed 2029-01-31 09:00",
                "Thu 2030-01-31 09:00",
                "Fri 2031-01-31 09:00",
                "Sat 2032-01-31 09:00"
            ]
        );
        // Far away: found without counting up from the start; at most `cap`.
        assert_eq!(
            times(
                Repeat::Every(1, Unit::Day),
                "2126-01-01 09:00:00",
                "2126-01-02 09:00:00"
            ),
            ["Tue 2126-01-01 09:00", "Wed 2126-01-02 09:00"]
        );
        assert_eq!(
            Repeat::Every(1, Unit::Day)
                .times(first, first, NaiveDateTime::MAX, 3)
                .len(),
            3
        );
        assert!(
            times(
                Repeat::Every(1, Unit::Day),
                "2025-01-01 00:00:00",
                "2026-01-31 08:59:00"
            )
            .is_empty()
        );
        // Next: after the minute of `after`.
        let daily = Repeat::Every(1, Unit::Day);
        assert_eq!(
            daily.next_after(first, at("2026-01-01 00:00:00")),
            Some(first)
        );
        assert_eq!(
            daily.next_after(first, at("2026-02-03 09:00:40")),
            Some(at("2026-02-04 09:00:00"))
        );
    }

    #[test]
    fn countdowns_notify_at_zero_or_at_nine() {
        let r = extract("Launch ⏳ 2026-12-02 18:00\nNew year ⏳ 2027-01-01\nSober ⏱ 2026-01-01");
        let got: Vec<(&str, bool, bool)> = r
            .iter()
            .map(|x| (x.due.as_str(), x.countdown, x.timed))
            .collect();
        assert_eq!(
            got,
            [
                ("2026-12-02 18:00", true, true),
                ("2027-01-01 09:00", true, false)
            ]
        );
        let mut cd = reminder("a", "2026-12-02 18:00", "Launch");
        cd.countdown = true;
        let mut empty = reminder("b", "2026-12-02 18:00", "");
        empty.countdown = true;
        let alerts = upcoming(&[cd, empty], at("2026-12-02 17:00:00"));
        assert_eq!(alerts[0].texts, ["⏳ Launch: countdown finished"]);
        assert_eq!(alerts[1].texts, ["⏳ Countdown finished"]);
    }

    #[test]
    fn snoozed_notifications_come_back_once() {
        let now = at("2026-12-01 09:00:30");
        assert_eq!(
            snooze_until("snooze-10", now),
            Some(at("2026-12-01 09:10:00"))
        );
        assert_eq!(
            snooze_until("snooze-60", now),
            Some(at("2026-12-01 10:00:00"))
        );
        assert_eq!(
            snooze_until("snooze-tomorrow", now),
            Some(at("2026-12-02 09:00:00"))
        );
        assert_eq!(snooze_until("tap", now), None);
        let mut p = Planner::new(NotifyLog::default(), now);
        let s = |body: &str, at: &str| Snoozed {
            note: "a".into(),
            title: "Errands".into(),
            body: body.into(),
            at: at.into(),
        };
        p.snooze(s("Call", "2026-12-01 09:10"));
        p.snooze(s("Bins", "2026-12-01 10:00"));
        // Snoozed again: the later time replaces the first.
        p.snooze(s("Call", "2026-12-01 09:20"));
        assert_eq!(p.next_snoozed(), Some(at("2026-12-01 09:20:00")));
        assert!(p.take_snoozed(at("2026-12-01 09:15:00")).is_empty());
        assert_eq!(
            p.take_snoozed(at("2026-12-01 09:20:00")),
            [s("Call", "2026-12-01 09:20")]
        );
        assert!(p.take_snoozed(at("2026-12-01 09:21:00")).is_empty());
        // Kept in the log; more than a day late: dropped.
        let mut again = Planner::new(p.log().clone(), now);
        assert_eq!(again.next_snoozed(), Some(at("2026-12-01 10:00:00")));
        assert!(again.take_snoozed(at("2026-12-03 10:00:00")).is_empty());
        assert_eq!(again.next_snoozed(), None);
    }
}
