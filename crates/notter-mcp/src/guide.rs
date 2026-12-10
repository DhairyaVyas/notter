//! The writing guide (`notter_guide`): how each of Notter's slash commands is
//! written in a note's Markdown, so a model editing notes can do anything the
//! user can do by typing "/" (see src/lib/editor/slash.ts and
//! src/lib/editor/markdown/serialize.ts, which define these formats).
//!
//! It includes the user's own date and time formats (today's date in them) and
//! their snippets, read from Notter's settings.

use chrono::{Datelike, Local, NaiveDateTime, Timelike};

use crate::config::Prefs;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
/// Longer tokens first, as in dateformat.ts.
const TOKENS: [&str; 18] = [
    "YYYY", "YY", "MMMM", "MMM", "MM", "M", "DD", "D", "dddd", "ddd", "HH", "H", "hh", "h", "mm",
    "ss", "A", "a",
];

/// A date in one of Notter's patterns (the same tokens as the app's
/// dateformat.ts: YYYY, MMM, D, dddd, HH, h, mm, A, … and [literal text]).
pub fn format_date(t: NaiveDateTime, pattern: &str) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while !rest.is_empty() {
        if let Some(lit) = rest.strip_prefix('[')
            && let Some(end) = lit.find(']')
        {
            out.push_str(&lit[..end]);
            rest = &lit[end + 1..];
            continue;
        }
        let Some(token) = TOKENS.iter().find(|tok| rest.starts_with(**tok)) else {
            let c = rest.chars().next().unwrap_or(' ');
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        };
        let h = t.hour();
        let h12 = if h.is_multiple_of(12) { 12 } else { h % 12 };
        let piece = match *token {
            "YYYY" => format!("{:04}", t.year()),
            "YY" => format!("{:02}", t.year() % 100),
            "MMMM" => MONTHS[t.month0() as usize].to_string(),
            "MMM" => MONTHS[t.month0() as usize][..3].to_string(),
            "MM" => format!("{:02}", t.month()),
            "M" => t.month().to_string(),
            "DD" => format!("{:02}", t.day()),
            "D" => t.day().to_string(),
            "dddd" => DAYS[t.weekday().num_days_from_sunday() as usize].to_string(),
            "ddd" => DAYS[t.weekday().num_days_from_sunday() as usize][..3].to_string(),
            "HH" => format!("{h:02}"),
            "H" => h.to_string(),
            "hh" => format!("{h12:02}"),
            "h" => h12.to_string(),
            "mm" => format!("{:02}", t.minute()),
            "ss" => format!("{:02}", t.second()),
            "A" => (if h < 12 { "AM" } else { "PM" }).to_string(),
            _ => (if h < 12 { "am" } else { "pm" }).to_string(),
        };
        out.push_str(&piece);
        rest = &rest[token.len()..];
    }
    out
}

/// The guide, for the user's preferences, at `now` (local time).
pub fn guide(prefs: &Prefs, now: NaiveDateTime) -> String {
    let date = format_date(now, &prefs.date_format);
    let time = format_date(now, &prefs.time_format);
    let tomorrow = format_date(now + chrono::Duration::days(1), &prefs.date_format);
    let mut out = format!(
        "# Writing in Notter\n\n\
Notes are Markdown files; the first line is the note's title. Everything the user can add by typing \"/\" in a \
note is plain text in that Markdown, so you can write all of it with create_note, append_to_note and edit_note. \
Write exactly these forms: Notter shows them as the user knows them.\n\n\
Now: {now_words} (the user's local time). In the user's formats: today = \"{date}\", now = \"{time}\".\n\n\
## Text\n\
- /title `# Text` · /heading `## Text` · /subheading `### Text` · /body plain text.\n\
- /monospaced, /code: a fenced code block (```), with a language after the fence if it is code.\n\
- **bold**, *italic*, <u>underline</u>, ~~strikethrough~~, `code`.\n\
- /highlight: `==text==` (yellow). /color, other highlights: `<mark style=\"background: #BBFABBA6;\">text</mark>` with \
green #BBFABBA6, blue #ADCCFFA6, pink #FFB8EBA6, purple #D2B3FFA6, red #FF5582A6.\n\
- Text colour: `<span style=\"color: #E5484D;\">text</span>` with red #E5484D, orange #F76B15, green #30A46C, \
blue #0090FF, purple #8E4EC6, grey #8B8D98.\n\
- An empty line in the editor is a line with just `&nbsp;`.\n\n\
## Lists\n\
- /checklist `- [ ] item` (ticked: `- [x] item`) · /bulleted `* item` · /dashed `- item` · /numbered `1. item`.\n\
- Nested items are indented by the width of the parent's marker (2 spaces under `- `/`* `, 3 under `1. `, \
6 under `- [ ] `).\n\
- /movechecked, /uncheckall, /checkall, /deletechecked: edit the checklist lines yourself (move the `- [x]` \
lines to the end, change `[x]` to `[ ]`, …).\n\n\
## Blocks\n\
- /table: a GFM pipe table: `| A | B |` then `| --- | --- |` then rows. /row, /rowabove, /column, /columnleft, \
/deleterow, /deletecolumn, /deletetable, /sortaz, /sortza: edit the table text the same way.\n\
- /quote `> text` · /divider `---` on its own line (with empty lines around it).\n\
- Callouts (/callout, /tip, /important, /warning, /caution): `> [!NOTE] Optional title` then `> body` lines. \
`[!TIP]-` starts folded, `[!TIP]+` open. Obsidian types (info, todo, success, question, bug, …) work too.\n\
- /columns, /columns3, /thirdcolumn: `<div class=\"columns\">`, empty line, column 1, empty line, `<!-- column -->`, \
empty line, column 2 (and another `<!-- column -->` and column 3), empty line, `</div>`. Removing columns = \
removing those three kinds of lines (/removecolumns).\n\
- Blocks are separated by one empty line.\n\n\
## Links\n\
- /link `[text](https://…)`; a web address on its own works too.\n\
- /note (link to note): `[[Exact title of another note]]` (use search_notes to get the title right).\n\
- Tags: `#word` in the text (e.g. `#work`, `#work/meetings`).\n\n\
## Dates, reminders and countdowns\n\
- /today, /tomorrow, /yesterday, /date: the date as plain text in the user's format, e.g. \"{date}\" \
(tomorrow: \"{tomorrow}\"). /time \"{time}\" · /datetime \"{date} {time}\".\n\
- /remind: use the set_reminder tool. It writes `⏰ 2026-12-09 14:30` (24-hour, local time; a date alone goes \
off at 09:00), which Notter shows as a date pill, keeps up to date (\"Tomorrow, 14:30\") and notifies at that \
time. On a checklist line, ticking the box marks it done. Never write a reminder's date in words: it would be \
plain text, with no pill and no notification.\n\
- Repeating reminders: set_reminder with `repeat` (\"every day\", \"every weekday\", \"every week\", \"every 2 \
weeks\", \"every month\", \"every year\") writes `⏰ 2026-12-09 08:00 🔁 every day`. On a plain line it goes off \
every time; on a checklist line it's a to-do: it goes off once, and ticking it moves it to the next time.\n\
- /countdown: use the add_countdown tool. It writes `⏳ 2026-12-25 18:00` (or `⏳ 2026-12-25`: to the start \
of the day), shown as a pill with the date that counts down live (\"16d 4h 23m 10s\"). It notifies when it \
reaches zero (one without a time at 09:00 that day).\n\
- /since (days since): write `⏱ 2026-01-01` (a date only) on the line, e.g. `No sugar ⏱ 2026-11-01`; Notter \
shows it as a pill \"since 1 Nov · 38 days\".\n\
- To see reminders already set: list_reminders.\n\n\
## Math, formulas and diagrams\n\
- Math notes: a line ending in `=` shows its answer: `rent = 1450`, `food = 600`, then `rent + food =`. Units \
(`5 km to miles =`), percentages (`15% of 80 =`) and currencies (`100 USD to EUR =`) work. Write the answer \
after the `=` to keep it in the text.\n\
- /formula: LaTeX between dollar signs, `$\\frac{{1}}{{2}}$` in a line, or `$$` on its own line, the formula, \
and `$$` again (shown as real math with the Formulas add-on).\n\
- /diagram: a fenced code block with the language `mermaid`, e.g. \"flowchart TD\" and its lines (shown as a \
picture with the Diagrams add-on).\n\n\
## What only the user can do in Notter\n\
- Pictures, files, PDFs and CSV tables (/image, /csv, File or PDF): they need a file from the user's computer. \
/sketch: drawing.\n\
- Folding sections (/fold, /foldall, /unfoldall): remembered per device, not in the text.\n\
- Locked notes: their text is encrypted and can't be read or changed here.\n\
- /emoji: just write the emoji character.\n",
        now_words = now.format("%A %-d %B %Y, %H:%M"),
    );
    if prefs.snippets.is_empty() {
        out.push_str("\n## The user's snippets\nNone set up (Settings → Snippets in Notter).\n");
    } else {
        out.push_str(
            "\n## The user's snippets\nTheir own slash commands. When the user names one (\"/meeting\"), write its \
text, with {date}, {time} and {datetime} replaced as above and {cursor} left out:\n",
        );
        for (trigger, text) in &prefs.snippets {
            let text: String = text.chars().take(500).collect();
            out.push_str(&format!("- /{trigger}:\n```\n{text}\n```\n"));
        }
    }
    out
}

/// The guide for now.
pub fn current(prefs: &Prefs) -> String {
    guide(prefs, Local::now().naive_local())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 7)
            .unwrap()
    }

    #[test]
    fn dates_like_the_app_writes_them() {
        let t = at(2026, 12, 8, 14, 5);
        assert_eq!(format_date(t, "D MMM YYYY"), "8 Dec 2026");
        assert_eq!(
            format_date(t, "dddd, D MMMM YYYY"),
            "Tuesday, 8 December 2026"
        );
        assert_eq!(format_date(t, "YYYY-MM-DD"), "2026-12-08");
        assert_eq!(format_date(t, "HH:mm"), "14:05");
        assert_eq!(format_date(t, "h:mm a"), "2:05 pm");
        assert_eq!(format_date(t, "hh:mm:ss A"), "02:05:07 PM");
        assert_eq!(
            format_date(t, "[Week of] ddd D/M/YY"),
            "Week of Tue 8/12/26"
        );
        assert_eq!(format_date(at(2026, 1, 4, 0, 0), "h A"), "12 AM");
    }

    #[test]
    fn the_guide_covers_every_slash_command_and_the_users_snippets() {
        let prefs = Prefs {
            date_format: "D MMM YYYY".into(),
            time_format: "HH:mm".into(),
            reminder_notifications: true,
            countdown_notifications: true,
            snippets: vec![("meeting".into(), "## Meeting – {date}\n\n- {cursor}".into())],
        };
        let g = guide(&prefs, at(2026, 12, 8, 14, 42));
        assert!(g.contains("today = \"8 Dec 2026\", now = \"14:42\""));
        assert!(g.contains("tomorrow: \"9 Dec 2026\""));
        assert!(g.contains("/meeting:\n```\n## Meeting – {date}"));
        // Every slash command the editor offers is explained (src/lib/editor/slash.ts).
        for cmd in [
            "/title",
            "/heading",
            "/subheading",
            "/body",
            "/monospaced",
            "/code",
            "/checklist",
            "/bulleted",
            "/dashed",
            "/numbered",
            "/movechecked",
            "/uncheckall",
            "/checkall",
            "/deletechecked",
            "/table",
            "/row",
            "/rowabove",
            "/column",
            "/columnleft",
            "/deleterow",
            "/deletecolumn",
            "/deletetable",
            "/sortaz",
            "/sortza",
            "/quote",
            "/divider",
            "/callout",
            "/tip",
            "/important",
            "/warning",
            "/caution",
            "/columns",
            "/columns3",
            "/thirdcolumn",
            "/removecolumns",
            "/link",
            "/note",
            "/today",
            "/tomorrow",
            "/yesterday",
            "/date",
            "/time",
            "/datetime",
            "/remind",
            "/countdown",
            "/since",
            "/formula",
            "/diagram",
            "/highlight",
            "/color",
            "/image",
            "/csv",
            "/sketch",
            "/fold",
            "/foldall",
            "/unfoldall",
            "/emoji",
        ] {
            assert!(g.contains(cmd), "{cmd} missing");
        }
        assert!(guide(&Prefs::default(), at(2026, 12, 8, 9, 0)).contains("None set up"));
    }
}
