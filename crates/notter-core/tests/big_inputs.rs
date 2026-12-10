//! One huge or crafted note (notes can be 10 MB and arrive by sync) must not
//! freeze the app: every text scan stays linear. Each case would take
//! minutes if a scan went back over the line for every `[`, `<` or link.
//! The time limits are generous so that slow (debug) builds pass too.

use std::time::{Duration, Instant};

use notter_core::{Library, csvtext, links, note, reminders};

/// Far more than these take, far less than going back over the text would.
const LIMIT: Duration = Duration::from_secs(3);

/// Runs `f`, failing if it takes longer than LIMIT.
fn quick<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    let took = start.elapsed();
    assert!(took < LIMIT, "{what} took {took:?}");
    out
}

/// About 300 KB of `piece` on one line.
fn line_of(piece: &str) -> String {
    piece.repeat(300_000 / piece.len())
}

/// Everything that reads a note's text when it is indexed.
fn index_note(what: &str, body: &str) {
    quick(&format!("plain_text of {what}"), || note::plain_text(body));
    quick(&format!("derive_title of {what}"), || {
        note::derive_title(body)
    });
    quick(&format!("derive_preview of {what}"), || {
        note::derive_preview(body)
    });
    quick(&format!("flags of {what}"), || note::flags(body));
    quick(&format!("links of {what}"), || links::extract(body));
    quick(&format!("reminders of {what}"), || reminders::extract(body));
}

#[test]
fn unclosed_brackets_and_tags() {
    for piece in [
        "[", "<", "<!--", "<a ", "<a", "[a](", "[a](<>", "![a](", "[a]", "](", "(", "`",
    ] {
        // Also as the second line (titles skip nothing) and with a reminder,
        // so the reminder scan runs too.
        let body = format!("# Title\n{} ⏰ 2026-12-01 09:00\n", line_of(piece));
        index_note(&format!("{piece:?} x 300 KB"), &body);
    }
    // A tag closed only at the very end.
    let body = format!("{}>", line_of("<a "));
    index_note("\"<a \" then \">\"", &body);
    assert_eq!(note::derive_title("<a <a <a>"), "<a <a");
}

#[test]
fn many_links_on_one_line() {
    let mut line = String::new();
    for n in 1.. {
        if line.len() > 300_000 {
            break;
        }
        line.push_str(&format!("[[a{n}]]"));
    }
    let body = format!("# Index\n\n{line}\n");
    let found = quick("links of 300 KB of [[aN]]", || links::extract(&body));
    // The first ones are kept, each with a snippet around it.
    assert!(found.links.len() >= 1000, "{}", found.links.len());
    assert_eq!(found.links[0].target, "a1");
    let start: String = (1..100).map(|n| format!("a{n}")).collect();
    assert_eq!(found.links[0].snippet, format!("{}…", &start[..160]));
    let l = &found.links[500];
    assert_eq!(l.target, "a501");
    assert!(l.snippet.starts_with('…') && l.snippet.ends_with('…'));
    assert!(l.snippet.contains("a501"), "{}", l.snippet);
    quick("preview of 300 KB of [[aN]]", || {
        note::derive_preview(&body)
    });
    quick("shown text of 300 KB of [[aN]]", || {
        links::shown_text(&body)
    });
    quick("renaming in 300 KB of [[aN]]", || {
        links::rename_in(&body, "a7", "Seven")
    });
}

#[test]
fn backtick_runs_of_every_length() {
    // "` `` ``` …": no run is closed by a later one.
    let mut line = String::new();
    for n in 1.. {
        if line.len() > 300_000 {
            break;
        }
        line.push_str(&"`".repeat(n));
        line.push_str(" #t ");
    }
    index_note("backtick runs", &line);
}

#[test]
fn many_reminders_on_one_line() {
    let body = line_of("Bins ⏰ 2026-12-01 07:00 ");
    let found = quick("reminders on one line", || reminders::extract(&body));
    // The first thousand count, all with the line's text.
    assert_eq!(found.len(), 1000);
    assert!(
        found
            .iter()
            .all(|r| r.text.starts_with("Bins Bins") && !r.done)
    );
    assert_eq!(found[999].due, "2026-12-01 07:00");
    let flags = quick("flags of reminders on one line", || note::flags(&body));
    assert_eq!(flags, note::HAS_REMINDER);
    // A reminder per line works as before.
    let body = "- [x] Bins ⏰ 2026-12-01 07:00 ⏳ 2026-12-25\n- [ ] Call ⏰ 2026-12-02\n";
    let found = reminders::extract(body);
    // The countdown counts too (it notifies at zero).
    assert_eq!(found.len(), 3);
    assert_eq!((found[0].text.as_str(), found[0].done), ("Bins", true));
    assert!(found[1].countdown && found[1].done);
    assert_eq!(
        (found[2].text.as_str(), found[2].due.as_str()),
        ("Call", "2026-12-02 09:00")
    );
}

#[test]
fn many_linked_tables() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("t3.csv"), "name,qty\nApples,3\n").unwrap();
    let body: String = (0..30_000).map(|i| format!("[t](t{i}.csv) ")).collect();
    let mut text = String::new();
    let tables = quick("30,000 table links", || {
        csvtext::append_linked_tables(root, "n.md", &body, &mut text)
    });
    // The first 100 count, each once.
    assert_eq!(tables.len(), csvtext::MAX_TABLES);
    assert_eq!(tables[3].path, "t3.csv");
    assert!(tables[3].found && !tables[4].found);
    assert_eq!(text, "name · qty\nApples · 3\n");
}

#[test]
fn notes_with_one_name_in_other_cases() {
    // "same.md", "same 2.md", …: a note called "Same" tries "Same.md", "Same
    // 2.md", … (another file on Linux) and must not look through every note
    // for each.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("notes");
    std::fs::create_dir_all(&root).unwrap();
    let count = 3000;
    for n in 1..=count {
        let name = if n == 1 {
            "same.md".to_string()
        } else {
            format!("same {n}.md")
        };
        let text = format!(
            "---\nid: N{n:05}\ncreated: 2026-01-01T00:00:00Z\nupdated: 2026-01-01T00:00:00Z\npinned: false\n---\n# Same\n"
        );
        std::fs::write(root.join(name), text).unwrap();
    }
    let mut l = Library::open_in_memory(&root).unwrap();
    l.rescan().unwrap();
    assert_eq!(l.len(), count);
    let m = quick("choosing a free name", || l.create("", "# Same\n").unwrap());
    assert_eq!(m.path, format!("Same {}.md", count + 1));
}

#[test]
fn too_big_notes_are_not_written() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = Library::open_in_memory(tmp.path().join("notes")).unwrap();
    let text = format!(
        "---\nid: BIG\npinned: false\n---\n{}",
        "x".repeat(10 * 1024 * 1024)
    );
    assert!(l.write_raw("Big.md", &text).is_err());
    assert!(l.get("BIG").is_none());
    let m = l
        .write_raw("Small.md", "---\nid: SMALL\npinned: false\n---\n# Small\n")
        .unwrap();
    assert_eq!(m.path, "Small.md");
}

#[cfg(feature = "sync")]
mod link_titles {
    use super::quick;
    use notter_core::linktitle::{html_title, maps_place_name};
    use reqwest::Url;

    #[test]
    fn nested_cookie_notices_are_not_followed_far() {
        let place = "https://www.google.com/maps/place/Louvre/@48.86,2.33,17z";
        let mut url = place.to_string();
        for _ in 0..3 {
            url = Url::parse_with_params("https://consent.google.com/m", &[("continue", &url)])
                .unwrap()
                .to_string();
        }
        // Three notices deep: still read.
        assert_eq!(
            maps_place_name(&Url::parse(&url).unwrap()).as_deref(),
            Some("Louvre")
        );
        // Deeper, or a huge address: not read (and no stack overflow).
        let deeper =
            Url::parse_with_params("https://consent.google.com/m", &[("continue", &url)]).unwrap();
        assert_eq!(maps_place_name(&deeper), None);
        let mut url = place.to_string();
        while url.len() < 300_000 {
            url = format!("https://consent.google.com/m?continue={url}");
        }
        let url = Url::parse(&url).unwrap();
        assert_eq!(
            quick("huge consent address", || maps_place_name(&url)),
            None
        );
    }

    #[test]
    fn titles_full_of_ampersands() {
        let page = format!("<title>{}</title>", "&".repeat(300_000));
        let title = quick("300 KB of &", || html_title(&page)).unwrap();
        assert!(title.starts_with("&&&"));
        assert_eq!(
            html_title("<title>Caf&eacute; &amp; Bar &#8211; &bogus; &</title>").as_deref(),
            Some("Café & Bar – &bogus; &")
        );
    }
}
