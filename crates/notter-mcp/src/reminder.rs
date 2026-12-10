//! Setting reminders the way Notter reads them (`⏰ 2026-12-09 12:00` on a
//! line, see notter_core::reminders). A model writing "by Wed Dec 9, 12:00 pm"
//! in words gets no notification, so `set_reminder` writes the marker itself
//! and checks that Notter sees it before saving.

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime};
use notter_core::reminders::{self, COUNTDOWN, DUE_FORMAT, Kind, REMINDER, REPEAT, Repeat};

/// Longest reminder text taken (characters); the index keeps 200.
const MAX_TEXT: usize = 200;

/// When a reminder goes off (or the day a countdown counts to), as written
/// in the note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct When {
    pub date: NaiveDate,
    /// `None`: Notter's default hour (9:00), or a countdown to the start of
    /// the day.
    pub time: Option<NaiveTime>,
    /// A countdown (`⏳`, a live "16d 4h 23m 10s") instead of a reminder.
    pub countdown: bool,
    /// A reminder's repeat rule (`🔁 every week`).
    pub repeat: Option<Repeat>,
}

impl When {
    pub fn due(self) -> NaiveDateTime {
        let hour = if self.countdown {
            0
        } else {
            reminders::DEFAULT_HOUR
        };
        let default = NaiveTime::from_hms_opt(hour, 0, 0).unwrap_or(NaiveTime::MIN);
        self.date.and_time(self.time.unwrap_or(default))
    }

    /// The marker as Notter writes it: `⏰ 2026-12-09 12:00`, `⏰ 2026-12-09`,
    /// `⏰ 2026-12-09 12:00 🔁 every week`, `⏳ 2026-12-25 18:00` or `⏳ 2026-12-25`.
    pub fn marker(self) -> String {
        let symbol = if self.countdown { COUNTDOWN } else { REMINDER };
        let mut out = match self.time {
            Some(_) => format!("{symbol} {}", self.due().format(DUE_FORMAT)),
            None => format!("{symbol} {}", self.date.format("%Y-%m-%d")),
        };
        if let (false, Some(rule)) = (self.countdown, self.repeat) {
            out.push_str(&format!(" {REPEAT} {}", rule.text()));
        }
        out
    }

    fn kind(self) -> Kind {
        if self.countdown {
            Kind::Countdown
        } else {
            Kind::Reminder
        }
    }

    /// Markers of this kind for this moment in `md` (what Notter reads).
    fn count_in(self, md: &str) -> usize {
        reminders::scan(md)
            .iter()
            .filter(|m| m.kind == self.kind() && m.due() == self.due() && m.repeat == self.repeat)
            .count()
    }
}

const WHEN_HELP: &str = "`when` must be the user's local date and time like \"2026-12-09 14:30\" \
                         (24-hour clock) or just a date like \"2026-12-09\" (goes off at 09:00).";

/// Reads `when`: "2026-12-09 14:30", "2026-12-09T14:30(:00)", "2026-12-09 2:30 pm",
/// "2026-12-09", or a full RFC 3339 time with an offset (turned into local time).
pub fn parse_when(s: &str) -> Result<When, String> {
    let s = s.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        let local = t.with_timezone(&Local).naive_local();
        return Ok(When {
            date: local.date(),
            time: Some(local.time().with_nanosecond_zero()),
            countdown: false,
            repeat: None,
        });
    }
    let (date, time) = match s.find([' ', 'T']) {
        Some(at) => (&s[..at], Some(s[at + 1..].trim())),
        None => (s, None),
    };
    let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").map_err(|_| WHEN_HELP.to_string())?;
    let time = match time {
        None | Some("") => None,
        Some(t) => {
            let mut t = t.to_ascii_uppercase().replace('.', "");
            // "12pm", "9 AM", "14": no minutes (chrono needs them).
            if !t.contains(':') {
                let digits = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
                t.insert_str(digits, ":00");
            }
            let parsed = ["%H:%M", "%H:%M:%S", "%I:%M %p", "%I:%M%p", "%I %p", "%I%p"]
                .iter()
                .find_map(|f| NaiveTime::parse_from_str(&t, f).ok())
                .ok_or_else(|| WHEN_HELP.to_string())?;
            Some(parsed.with_nanosecond_zero())
        }
    };
    Ok(When {
        date,
        time,
        countdown: false,
        repeat: None,
    })
}

trait NoSeconds {
    fn with_nanosecond_zero(self) -> Self;
}

impl NoSeconds for NaiveTime {
    /// Notter's reminders are to the minute.
    fn with_nanosecond_zero(self) -> Self {
        use chrono::Timelike;
        NaiveTime::from_hms_opt(self.hour(), self.minute(), 0).unwrap_or(self)
    }
}

/// Where the reminder goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Place<'a> {
    /// A new line with this text: under the title (`top`) or at the end, as a
    /// "- [ ] " checklist item (`checklist`: ticking it marks it done) or not.
    New {
        text: &'a str,
        top: bool,
        checklist: bool,
    },
    /// On the existing line that contains `find` (exactly once in the note).
    /// A reminder (countdown) already on that line is moved to the new time.
    /// `remove`: text on that line the marker replaces, e.g. the date written
    /// in words ("by Wed Dec 9, 12:00 pm").
    Line {
        find: &'a str,
        remove: Option<&'a str>,
    },
}

/// The note's text with the reminder in it, and the reminder's line as Notter
/// shows it. Fails with a message for the model.
pub fn with_reminder(body: &str, when: When, place: &Place) -> Result<(String, String), String> {
    let marker = when.marker();
    let new_body = match place {
        Place::New {
            text,
            top,
            checklist,
        } => {
            let text: String = text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .replace([REMINDER, COUNTDOWN], "")
                .trim()
                .chars()
                .take(MAX_TEXT)
                .collect();
            if text.is_empty() {
                return Err("`text` is empty: say what the reminder is about.".into());
            }
            let line = if *checklist {
                format!("- [ ] {text} {marker}")
            } else {
                format!("{text} {marker}")
            };
            if *top {
                under_title(body, &line)
            } else {
                at_end(body, &line, *checklist)
            }
        }
        Place::Line { find, remove } => on_line(body, find, *remove, when)?,
    };
    // Only what Notter itself reads counts (not in code, not in a link's text,
    // a real date).
    let moved = matches!(place, Place::Line { .. }) && when.count_in(body) > 0;
    if when.count_in(&new_body) <= when.count_in(body) && !moved {
        return Err(
            "Notter wouldn't read it there: that line is inside code or a link. \
                    Use a new line (`text`) instead."
                .into(),
        );
    }
    let line = changed_line(&new_body, place);
    Ok((new_body, line))
}

/// The reminder's line as plain text, for the result.
fn changed_line(body: &str, place: &Place) -> String {
    let wanted = match place {
        Place::New { text, .. } => text.split_whitespace().next().unwrap_or(""),
        Place::Line { find, .. } => find.trim(),
    };
    body.lines()
        .find(|l| l.contains(wanted) && l.contains([REMINDER, COUNTDOWN]))
        .map(|l| {
            let l = l.trim_start();
            let l = ["- [ ] ", "- [x] ", "- ", "* "]
                .iter()
                .find_map(|m| l.strip_prefix(m))
                .unwrap_or(l);
            l.split([REMINDER, COUNTDOWN])
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .unwrap_or_default()
}

/// Right below the title (the first line), before everything else.
fn under_title(body: &str, line: &str) -> String {
    let (title, rest) = body.split_once('\n').unwrap_or((body, ""));
    let rest = rest.trim_start_matches(['\n', '\r']);
    let mut out = format!("{title}\n\n{line}\n");
    if !rest.trim().is_empty() {
        out.push('\n');
        out.push_str(rest);
        if !out.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

/// At the end. A checklist item right after a list joins that list.
fn at_end(body: &str, line: &str, checklist: bool) -> String {
    let mut out = body.trim_end().to_string();
    let last = out.lines().last().unwrap_or("").trim_start();
    let in_list = ["- ", "* ", "+ "].iter().any(|m| last.starts_with(m));
    if !out.is_empty() {
        out.push_str(if checklist && in_list { "\n" } else { "\n\n" });
    }
    out.push_str(line);
    out.push('\n');
    out
}

/// Puts the marker at the end of the line containing `find`, or in place of a
/// reminder (countdown) already on it, or of `remove`.
fn on_line(body: &str, find: &str, remove: Option<&str>, when: When) -> Result<String, String> {
    let marker = when.marker();
    let marker = marker.as_str();
    let find = find.trim();
    if find.is_empty() {
        return Err("`line` is empty: copy part of the line from read_note.".into());
    }
    if find.contains('\n') {
        return Err("`line` must be text from one line of the note.".into());
    }
    let mut hits = body.match_indices(find);
    let Some((at, _)) = hits.next() else {
        return Err(
            "`line` doesn't occur in the note. Call read_note and copy part of the line exactly."
                .into(),
        );
    };
    if hits.next().is_some() {
        return Err("`line` occurs more than once in the note. Include more of the line so it matches one place.".into());
    }
    let start = body[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = body[at..].find('\n').map_or(body.len(), |i| at + i);
    if start == 0 {
        return Err("That's the note's first line, its title. Put the reminder on another line, or as a new line with `text`.".into());
    }
    let line = &body[start..end];
    // What the marker takes the place of: `remove` (once on the line), else a
    // marker of the same kind already there, else nothing (added at the end).
    let target = match remove.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => {
            let mut on = line.match_indices(r);
            match (on.next(), on.next()) {
                (Some((i, _)), None) => Some(start + i..start + i + r.len()),
                (None, _) => {
                    return Err(format!(
                        "`remove` (\"{r}\") isn't on that line. Copy it exactly from read_note."
                    ));
                }
                _ => {
                    return Err(format!(
                        "`remove` (\"{r}\") occurs more than once on that line."
                    ));
                }
            }
        }
        None => reminders::scan(body)
            .into_iter()
            .find(|m| m.kind == when.kind() && m.range.start >= start && m.range.end <= end)
            .map(|m| m.range),
    };
    let mut out = String::with_capacity(body.len() + marker.len() + 1);
    match target {
        Some(r) => {
            out.push_str(&body[..r.start]);
            out.push_str(marker);
            out.push_str(&body[r.end..]);
        }
        None => {
            out.push_str(body[..end].trim_end_matches([' ', '\t']));
            out.push(' ');
            out.push_str(marker);
            out.push_str(&body[end..]);
        }
    }
    Ok(out)
}

/// "Wed 9 Dec 2026, 12:00 (in 21 hours)", from `now`.
pub fn describe(when: When, now: NaiveDateTime) -> String {
    let due = when.due();
    if when.countdown {
        let days = (when.date - now.date()).num_days();
        let rel = match days {
            0 => "today".to_string(),
            1 => "tomorrow".to_string(),
            d if d < 0 => format!("{} days ago", -d),
            d => format!("in {d} days"),
        };
        let at = match when.time {
            Some(t) => format!(
                "{}, {}",
                when.date.format("%a %-d %b %Y"),
                t.format("%H:%M")
            ),
            None => when.date.format("%a %-d %b %Y").to_string(),
        };
        return format!("{at} ({rel})");
    }
    let mut out = due.format("%a %-d %b %Y, %H:%M").to_string();
    if when.time.is_none() {
        out.push_str(" (no time given: Notter's default)");
    }
    let mins = (due - now).num_minutes();
    let rel = if mins < 60 {
        format!(
            "in {} minute{}",
            mins.max(1),
            if mins == 1 { "" } else { "s" }
        )
    } else if mins < 48 * 60 {
        let h = (mins + 30) / 60;
        format!("in {h} hour{}", if h == 1 { "" } else { "s" })
    } else {
        format!("in {} days", (mins + 12 * 60) / (24 * 60))
    };
    match when.repeat {
        Some(rule) => format!("{out} ({rel}), then {}", rule.text()),
        None => format!("{out} ({rel})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn when(s: &str) -> When {
        parse_when(s).unwrap()
    }

    #[test]
    fn reads_the_ways_models_write_times() {
        let noon = When {
            date: NaiveDate::from_ymd_opt(2026, 12, 9).unwrap(),
            time: NaiveTime::from_hms_opt(12, 0, 0),
            countdown: false,
            repeat: None,
        };
        for s in [
            "2026-12-09 12:00",
            "2026-12-09T12:00",
            "2026-12-09T12:00:00",
            "2026-12-09 12:00 pm",
            "2026-12-09 12pm",
            " 2026-12-09 12:00 ",
        ] {
            assert_eq!(when(s), noon, "{s}");
        }
        assert_eq!(
            when("2026-12-09 2:30 PM").time,
            NaiveTime::from_hms_opt(14, 30, 0)
        );
        assert_eq!(when("2026-12-09").time, None);
        assert_eq!(when("2026-12-09").marker(), "⏰ 2026-12-09");
        assert_eq!(noon.marker(), "⏰ 2026-12-09 12:00");
        for bad in [
            "Wed Dec 9, 12:00 pm",
            "2026-02-30 10:00",
            "2026-12-09 25:00",
            "tomorrow",
            "",
        ] {
            assert!(parse_when(bad).is_err(), "{bad}");
        }
        // With an offset: turned into this computer's local time.
        let t = when("2026-12-09T12:00:00Z");
        let expected = DateTime::parse_from_rfc3339("2026-12-09T12:00:00Z")
            .unwrap()
            .with_timezone(&Local)
            .naive_local();
        assert_eq!(t.due(), expected);
    }

    const NOTE: &str =
        "# CPO\n\nOnboarding:\n\n- [ ] Upgrade the node versions\n- [ ] Meet with Zala\n";

    #[test]
    fn a_new_checklist_line_under_the_title() {
        let place = Place::New {
            text: "Review the \"My duties\" sections",
            top: true,
            checklist: true,
        };
        let (body, line) = with_reminder(NOTE, when("2026-12-09 12:00"), &place).unwrap();
        assert_eq!(
            body,
            "# CPO\n\n- [ ] Review the \"My duties\" sections ⏰ 2026-12-09 12:00\n\nOnboarding:\n\n- [ ] Upgrade the node versions\n- [ ] Meet with Zala\n"
        );
        assert_eq!(line, "Review the \"My duties\" sections");
        let r = &reminders::extract(&body)[0];
        assert_eq!((r.due.as_str(), r.done), ("2026-12-09 12:00", false));
    }

    #[test]
    fn a_new_line_at_the_end_joins_a_checklist() {
        let place = Place::New {
            text: "Call\nthe dentist ⏰",
            top: false,
            checklist: true,
        };
        let (body, _) = with_reminder(NOTE, when("2026-12-10"), &place).unwrap();
        assert!(
            body.ends_with("- [ ] Meet with Zala\n- [ ] Call the dentist ⏰ 2026-12-10\n"),
            "{body}"
        );
        let plain = Place::New {
            text: "Call the dentist",
            top: false,
            checklist: false,
        };
        let (body, _) =
            with_reminder("# Errands\n\nSome text.", when("2026-12-10 08:15"), &plain).unwrap();
        assert_eq!(
            body,
            "# Errands\n\nSome text.\n\nCall the dentist ⏰ 2026-12-10 08:15\n"
        );
    }

    #[test]
    fn on_an_existing_line_or_moved() {
        let (body, line) = with_reminder(
            NOTE,
            when("2026-12-09 09:30"),
            &Place::Line {
                find: "Meet with Zala",
                remove: None,
            },
        )
        .unwrap();
        assert!(
            body.contains("- [ ] Meet with Zala ⏰ 2026-12-09 09:30\n"),
            "{body}"
        );
        assert_eq!(line, "Meet with Zala");
        // Again: the reminder moves, no second one.
        let (again, _) = with_reminder(
            &body,
            when("2026-12-11 10:00"),
            &Place::Line {
                find: "Meet with Zala",
                remove: None,
            },
        )
        .unwrap();
        assert!(
            again.contains("- [ ] Meet with Zala ⏰ 2026-12-11 10:00\n"),
            "{again}"
        );
        assert_eq!(reminders::extract(&again).len(), 1);
        for (find, says) in [
            ("Nobody", "doesn't occur"),
            ("- [ ]", "more than once"),
            ("CPO", "title"),
            ("", "empty"),
        ] {
            let e = with_reminder(
                NOTE,
                when("2026-12-09"),
                &Place::Line { find, remove: None },
            )
            .unwrap_err();
            assert!(e.contains(says), "{find}: {e}");
        }
    }

    #[test]
    fn a_date_in_words_becomes_the_reminder() {
        let note =
            "# CPO\n\n- [ ] Reminder: review the sections by Wed Dec 9, 12:00 pm\n\nOnboarding:\n";
        let place = Place::Line {
            find: "Reminder: review the sections",
            remove: Some("Wed Dec 9, 12:00 pm"),
        };
        let (body, line) = with_reminder(note, when("2026-12-09 12:00"), &place).unwrap();
        assert!(
            body.contains("- [ ] Reminder: review the sections by ⏰ 2026-12-09 12:00\n"),
            "{body}"
        );
        assert_eq!(line, "Reminder: review the sections by");
        let missing = Place::Line {
            find: "Reminder: review",
            remove: Some("Thursday"),
        };
        assert!(
            with_reminder(note, when("2026-12-09 12:00"), &missing)
                .unwrap_err()
                .contains("isn't on that line")
        );
    }

    #[test]
    fn countdowns() {
        let mut day = when("2026-12-25");
        day.countdown = true;
        assert_eq!(day.marker(), "⏳ 2026-12-25");
        let place = Place::New {
            text: "Christmas",
            top: false,
            checklist: false,
        };
        let (body, _) = with_reminder("# Plans\n", day, &place).unwrap();
        assert_eq!(body, "# Plans\n\nChristmas ⏳ 2026-12-25\n");
        let found = reminders::extract(&body);
        assert!(
            found.len() == 1 && found[0].countdown,
            "a countdown notifies when it reaches zero"
        );
        let now = NaiveDate::from_ymd_opt(2026, 12, 8)
            .unwrap()
            .and_hms_opt(14, 42, 0)
            .unwrap();
        assert_eq!(describe(day, now), "Fri 25 Dec 2026 (in 17 days)");
        // With a time, like a reminder's.
        let mut evening = when("2026-12-25 6 pm");
        evening.countdown = true;
        assert_eq!(evening.marker(), "⏳ 2026-12-25 18:00");
        let (body, _) = with_reminder("# Plans\n", evening, &place).unwrap();
        assert_eq!(body, "# Plans\n\nChristmas ⏳ 2026-12-25 18:00\n");
        assert_eq!(reminders::scan(&body)[0].due(), evening.due());
        assert_eq!(
            describe(evening, now),
            "Fri 25 Dec 2026, 18:00 (in 17 days)"
        );
    }

    #[test]
    fn refused_where_notter_wouldnt_see_it() {
        let note = "# Code\n\n```\nrun the job\n```\n";
        let e = with_reminder(
            note,
            when("2026-12-09"),
            &Place::Line {
                find: "run the job",
                remove: None,
            },
        )
        .unwrap_err();
        assert!(e.contains("inside code"), "{e}");
        let empty = Place::New {
            text: "  ⏰ ",
            top: false,
            checklist: true,
        };
        assert!(with_reminder(note, when("2026-12-09"), &empty).is_err());
    }

    #[test]
    fn says_when_in_words() {
        let now = NaiveDate::from_ymd_opt(2026, 12, 8)
            .unwrap()
            .and_hms_opt(14, 42, 0)
            .unwrap();
        assert_eq!(
            describe(when("2026-12-09 12:00"), now),
            "Wed 9 Dec 2026, 12:00 (in 21 hours)"
        );
        assert_eq!(
            describe(when("2026-12-08 15:00"), now),
            "Tue 8 Dec 2026, 15:00 (in 18 minutes)"
        );
        assert_eq!(
            describe(when("2026-12-15"), now),
            "Tue 15 Dec 2026, 09:00 (no time given: Notter's default) (in 7 days)"
        );
    }
}
