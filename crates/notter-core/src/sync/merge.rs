//! 3-way merge of whole note files (front matter + body).
//!
//! * body: line-based 3-way merge (diffy);
//! * `created` = earliest, `updated` = latest;
//! * `pinned`, `math`, unknown front matter lines, folder: the side that
//!   changed it since the base wins, the remote side if both did;
//! * trash: a note stays in Recently Deleted only if both sides have it
//!   there; "edited on one device, deleted on the other" ends up restored;
//! * locked notes (encrypted bodies) are never merged line by line: if both
//!   sides changed the body, it's a conflict and both versions are kept.

use crate::TRASH_DIR;
use crate::library::rewrite_attachment_links;
use crate::note::{self, FrontMatter, ParsedNote};

/// One version of a note: its full file text and the path it has on that side.
#[derive(Debug, Clone, Copy)]
pub struct Side<'a> {
    pub text: &'a str,
    pub path: &'a str,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Merged {
    /// The merged file text and the folder it belongs in (`.trash` when deleted).
    Clean { text: String, dir: String },
    /// The bodies changed in overlapping places.
    Conflict,
}

/// Bodies bigger than this (bytes, or lines) aren't merged line by line: the
/// line diff's cost grows with the square of the lines that differ, so one
/// big note could hold up sync for minutes or hours. Both versions are kept.
const MAX_MERGE_BYTES: usize = 1024 * 1024;
const MAX_MERGE_LINES: usize = 20_000;

fn too_big_to_merge(body: &str) -> bool {
    body.len() > MAX_MERGE_BYTES || body.lines().count() > MAX_MERGE_LINES
}

pub fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

fn depth(dir: &str) -> usize {
    if dir.is_empty() {
        0
    } else {
        dir.split('/').count()
    }
}

/// (in trash, folder shown in the app / to restore to)
fn location(p: &ParsedNote, path: &str) -> (bool, String) {
    if p.fm.deleted.is_some() {
        (true, p.fm.folder.clone().unwrap_or_default())
    } else {
        let dir = dir_of(path);
        (
            false,
            if dir == TRASH_DIR {
                String::new()
            } else {
                dir.to_string()
            },
        )
    }
}

/// Field-wise pick: the side that changed wins; remote if both (or no base).
fn pick<T: PartialEq + Clone>(base: Option<&T>, local: &T, remote: &T) -> T {
    match base {
        Some(b) if local != b && remote == b => local.clone(),
        _ => remote.clone(),
    }
}

fn min_opt(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, y) => x.or(y),
    }
}

fn max_opt(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, y) => x.or(y),
    }
}

/// Merges `local` and `remote`, which both descend from `base` (`None` = no
/// common ancestor known: everything both sides have differently conflicts).
pub fn merge_notes(base: Option<Side>, local: Side, remote: Side) -> Merged {
    let pb = base.map(|b| note::parse(b.text));
    let pl = note::parse(local.text);
    let pr = note::parse(remote.text);

    // Location (trash state + folder).
    let lb = pb.as_ref().zip(base).map(|(p, s)| location(p, s.path));
    let (l_del, l_folder) = location(&pl, local.path);
    let (r_del, r_folder) = location(&pr, remote.path);
    let deleted = l_del && r_del;
    let folder = pick(lb.as_ref().map(|(_, f)| f), &l_folder, &r_folder);
    let result_dir = if deleted {
        TRASH_DIR.to_string()
    } else {
        folder.clone()
    };

    // Body, with attachment links normalised if the sides live at different depths.
    let d_res = depth(&result_dir);
    let depths = [
        base.map(|b| depth(dir_of(b.path))).unwrap_or(d_res),
        depth(dir_of(local.path)),
        depth(dir_of(remote.path)),
    ];
    let normalise = depths.iter().any(|&d| d != d_res);
    let norm = |body: &str, d: usize| -> String {
        if normalise {
            rewrite_attachment_links(body, d, 0)
        } else {
            body.to_string()
        }
    };
    let bb = pb
        .as_ref()
        .map(|p| norm(&p.body, depths[0]))
        .unwrap_or_default();
    let lbody = norm(&pl.body, depths[1]);
    let rbody = norm(&pr.body, depths[2]);
    let has_base = pb.is_some();
    // Only one side changed (or, without a base, one side is empty): no real merge needed.
    let take_local = lbody == rbody
        || if has_base {
            rbody == bb
        } else {
            rbody.is_empty()
        };
    let take_remote = if has_base {
        lbody == bb
    } else {
        lbody.is_empty()
    };
    let fb = pb.as_ref().map(|p| &p.fm);
    // The lock state goes with the body it describes.
    let locked = if take_local && lbody == rbody {
        pick(fb.map(|f| &f.locked), &pl.fm.locked, &pr.fm.locked)
    } else if take_local {
        pl.fm.locked
    } else if take_remote {
        pr.fm.locked
    } else {
        false
    };
    let body = if take_local {
        lbody
    } else if take_remote {
        rbody
    } else if pl.fm.locked || pr.fm.locked || fb.is_some_and(|f| f.locked) {
        // Two different ciphertexts (or a lock on one side, an edit on the
        // other) can't be combined: keep both versions.
        return Merged::Conflict;
    } else if [&bb, &lbody, &rbody].iter().any(|b| too_big_to_merge(b)) {
        return Merged::Conflict;
    } else {
        match diffy::merge(&bb, &lbody, &rbody) {
            Ok(m) => m,
            Err(_) => return Merged::Conflict,
        }
    };
    let body = if normalise {
        rewrite_attachment_links(&body, 0, d_res)
    } else {
        body
    };

    // Front matter.
    let fm = FrontMatter {
        id: pr.fm.id.clone().or_else(|| pl.fm.id.clone()),
        created: min_opt(pl.fm.created, pr.fm.created),
        updated: max_opt(pl.fm.updated, pr.fm.updated),
        pinned: pick(fb.map(|f| &f.pinned), &pl.fm.pinned, &pr.fm.pinned),
        deleted: if deleted {
            max_opt(pl.fm.deleted, pr.fm.deleted)
        } else {
            None
        },
        folder: if deleted { Some(folder) } else { None },
        math: pick(fb.map(|f| &f.math), &pl.fm.math, &pr.fm.math),
        locked,
        extra: pick(fb.map(|f| &f.extra), &pl.fm.extra, &pr.fm.extra),
    };
    let lead = pick(pb.as_ref().map(|p| &p.lead), &pl.lead, &pr.lead);
    Merged::Clean {
        text: note::serialize(&fm, &lead, &body),
        dir: result_dir,
    }
}

/// Appends `suffix` to the note's first text line (the line its title comes from).
pub fn append_to_title_line(body: &str, suffix: &str) -> String {
    let mut out = String::with_capacity(body.len() + suffix.len() + 1);
    let mut done = false;
    for line in body.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        let t = content.trim_start();
        let is_fence = t.starts_with("```") || t.starts_with("~~~");
        if !done && !is_fence && !note::strip_line(content).is_empty() {
            out.push_str(content.trim_end());
            out.push(' ');
            out.push_str(suffix);
            out.push_str(&line[content.len()..]);
            done = true;
        } else {
            out.push_str(line);
        }
    }
    if !done {
        let mut first = suffix.to_string();
        first.push('\n');
        first.push_str(&out);
        return first;
    }
    out
}

/// A copy of `text` as a separate note: new id, " (conflict – Device – date)" on its title line.
pub fn conflict_copy(text: &str, new_id: &str, device: &str, date: &str) -> String {
    let p = note::parse(text);
    let mut fm = p.fm.clone();
    // A locked copy keeps the original's encrypted part: record whose it is.
    crate::lock::mark_copy(&mut fm, &p.body);
    fm.id = Some(new_id.to_string());
    fm.pinned = false;
    let device = if device.trim().is_empty() {
        "another device"
    } else {
        device.trim()
    };
    let suffix = format!("(conflict – {device} – {date})");
    let body = if p.fm.locked {
        // Only the visible title can change; the encrypted part stays as it is.
        crate::lock::append_to_visible_title(&p.body, &suffix)
    } else {
        append_to_title_line(&p.body, &suffix)
    };
    note::serialize(&fm, &p.lead, &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(fm: &str, body: &str) -> String {
        format!("---\nid: A\ncreated: 2026-01-01T00:00:00Z\n{fm}---\n{body}")
    }

    #[test]
    fn huge_bodies_are_kept_both_not_merged() {
        // Edits far apart would merge, but the note is over the line cap.
        let lines: Vec<String> = (0..MAX_MERGE_LINES + 1)
            .map(|i| format!("line {i}"))
            .collect();
        let base = format!("# T\n{}\n", lines.join("\n"));
        let l = base.replacen("line 1\n", "line ONE\n", 1);
        let r = base.replace(&format!("line {}\n", MAX_MERGE_LINES), "last\n");
        fn side(text: &str) -> Side<'_> {
            Side { text, path: "T.md" }
        }
        let started = std::time::Instant::now();
        assert_eq!(
            merge_notes(
                Some(side(&n("", &base))),
                side(&n("", &l)),
                side(&n("", &r))
            ),
            Merged::Conflict
        );
        // Over the size cap in a few lines (one side mostly new: the slow case).
        let big = format!("# T\n{}\n", "x".repeat(MAX_MERGE_BYTES));
        assert_eq!(
            merge_notes(
                Some(side(&n("", "# T\n"))),
                side(&n("", "# T\nmine\n")),
                side(&n("", &big))
            ),
            Merged::Conflict
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        // Just under the caps it still merges.
        let small: Vec<String> = (0..1000).map(|i| format!("line {i}")).collect();
        let base = format!("# T\n{}\n", small.join("\n"));
        let l = base.replacen("line 1\n", "line ONE\n", 1);
        let r = base.replace("line 999\n", "last\n");
        assert!(matches!(
            merge_notes(
                Some(side(&n("", &base))),
                side(&n("", &l)),
                side(&n("", &r))
            ),
            Merged::Clean { .. }
        ));
    }

    #[test]
    fn diffy_behaviour_we_rely_on() {
        let base = "# T\n\none\n\ntwo\n\nthree\n";
        // Non-adjacent edits merge.
        let l = "# T\n\nONE\n\ntwo\n\nthree\n";
        let r = "# T\n\none\n\ntwo\n\nTHREE\n";
        assert_eq!(
            diffy::merge(base, l, r).unwrap(),
            "# T\n\nONE\n\ntwo\n\nTHREE\n"
        );
        // Identical changes on both sides merge.
        assert_eq!(diffy::merge(base, l, l).unwrap(), l);
        // A side that already contains the other's change merges to itself.
        let both = "# T\n\nONE\n\ntwo\n\nTHREE\n";
        assert_eq!(diffy::merge(base, both, r).unwrap(), both);
        // Same line changed differently conflicts.
        assert!(diffy::merge(base, l, "# T\n\nuno\n\ntwo\n\nthree\n").is_err());
        // Without a base, different content conflicts.
        assert!(diffy::merge("", "a\n", "b\n").is_err());
    }

    #[test]
    fn merges_body_and_front_matter() {
        let b = n(
            "updated: 2026-01-01T00:00:00Z\npinned: false\n",
            "# T\n\none\n\ntwo\n\nthree\n",
        );
        let l = n(
            "updated: 2026-01-02T00:00:00Z\npinned: true\n",
            "# T\n\nONE\n\ntwo\n\nthree\n",
        );
        let r = n(
            "updated: 2026-01-03T00:00:00Z\npinned: false\nmath: false\n",
            "# T\n\none\n\ntwo\n\nTHREE\n",
        );
        let m = merge_notes(
            Some(Side {
                text: &b,
                path: "W/T.md",
            }),
            Side {
                text: &l,
                path: "W/T.md",
            },
            Side {
                text: &r,
                path: "W/T.md",
            },
        );
        let Merged::Clean { text, dir } = m else {
            panic!("conflict")
        };
        assert_eq!(dir, "W");
        let p = note::parse(&text);
        assert!(p.fm.pinned, "local pin change kept");
        assert_eq!(p.fm.math, Some(false), "remote math change kept");
        assert_eq!(
            note::format_time(p.fm.updated.unwrap()),
            "2026-01-03T00:00:00Z"
        );
        assert_eq!(p.body, "# T\n\nONE\n\ntwo\n\nTHREE\n");
    }

    #[test]
    fn edit_beats_delete_and_moves_are_kept() {
        let b = n(
            "updated: 2026-01-01T00:00:00Z\npinned: false\n",
            "# T\n\n![i](_attachments/x.png)\n\nbody\n",
        );
        let l = n(
            "updated: 2026-01-02T00:00:00Z\npinned: false\n",
            "# T\n\n![i](_attachments/x.png)\n\nbody edited\n",
        );
        let r = n(
            "updated: 2026-01-01T00:00:00Z\npinned: false\ndeleted: 2026-01-02T00:00:00Z\nfolder: \"\"\n",
            "# T\n\n![i](../_attachments/x.png)\n\nbody\n",
        );
        let Merged::Clean { text, dir } = merge_notes(
            Some(Side {
                text: &b,
                path: "T.md",
            }),
            Side {
                text: &l,
                path: "T.md",
            },
            Side {
                text: &r,
                path: ".trash/T.md",
            },
        ) else {
            panic!()
        };
        assert_eq!(dir, "");
        let p = note::parse(&text);
        assert!(p.fm.deleted.is_none() && p.fm.folder.is_none());
        assert_eq!(p.body, "# T\n\n![i](_attachments/x.png)\n\nbody edited\n");

        // Moved remotely, edited locally: new folder + edit.
        let r = n(
            "updated: 2026-01-01T00:00:00Z\npinned: false\n",
            "# T\n\n![i](../_attachments/x.png)\n\nbody\n",
        );
        let Merged::Clean { text, dir } = merge_notes(
            Some(Side {
                text: &b,
                path: "T.md",
            }),
            Side {
                text: &l,
                path: "T.md",
            },
            Side {
                text: &r,
                path: "Work/T.md",
            },
        ) else {
            panic!()
        };
        assert_eq!(dir, "Work");
        assert!(text.ends_with("# T\n\n![i](../_attachments/x.png)\n\nbody edited\n"));
    }

    #[test]
    fn locked_bodies_are_never_merged_line_by_line() {
        // Lines far apart, so a plain 3-way merge would combine them.
        let payload = |a: &str, z: &str| {
            format!(
                "# T\n\n{}\n\n~~~notter-locked\nv1\n{a}\nBBBB\nCCCC\nDDDD\nEEEE\nFFFF\n{z}\n~~~\n",
                crate::lock::NOTICE
            )
        };
        let fm = "updated: 2026-01-01T00:00:00Z\npinned: false\nlocked: true\n";
        let b = n(fm, &payload("AAAA", "ZZZZ"));
        let l = n(fm, &payload("A1A1", "ZZZZ"));
        let r = n(fm, &payload("AAAA", "Z2Z2"));
        let side = |t| Side {
            text: t,
            path: "T.md",
        };
        assert!(
            diffy::merge(
                &payload("AAAA", "ZZZZ"),
                &payload("A1A1", "ZZZZ"),
                &payload("AAAA", "Z2Z2")
            )
            .is_ok(),
            "diffy alone would merge these"
        );
        assert_eq!(
            merge_notes(Some(side(&b)), side(&l), side(&r)),
            Merged::Conflict
        );
        assert_eq!(merge_notes(None, side(&l), side(&r)), Merged::Conflict);

        // Locked on one side, edited on the other: conflict too.
        let plain_b = n(
            "updated: 2026-01-01T00:00:00Z\npinned: false\n",
            "# T\n\none\n",
        );
        let plain_r = n(
            "updated: 2026-01-02T00:00:00Z\npinned: false\n",
            "# T\n\none\ntwo\n",
        );
        assert_eq!(
            merge_notes(Some(side(&plain_b)), side(&l), side(&plain_r)),
            Merged::Conflict
        );

        // Only one side changed the body: its lock state comes with it.
        let pinned_r = n(
            "updated: 2026-01-01T00:00:00Z\npinned: true\n",
            "# T\n\none\n",
        );
        let Merged::Clean { text, .. } =
            merge_notes(Some(side(&plain_b)), side(&l), side(&pinned_r))
        else {
            panic!("conflict")
        };
        let p = note::parse(&text);
        assert!(p.fm.locked && p.fm.pinned);
        assert_eq!(p.body, payload("A1A1", "ZZZZ"));
        // Lock removed on one side, pin changed on the other.
        let pinned_l = n(
            "updated: 2026-01-01T00:00:00Z\npinned: true\nlocked: true\n",
            &payload("AAAA", "ZZZZ"),
        );
        let Merged::Clean { text, .. } =
            merge_notes(Some(side(&b)), side(&pinned_l), side(&plain_r))
        else {
            panic!("conflict")
        };
        let p = note::parse(&text);
        assert!(!p.fm.locked && p.fm.pinned);
        assert_eq!(p.body, "# T\n\none\ntwo\n");

        // Conflict copies of locked notes only change the visible title.
        let copy = conflict_copy(&l, "B", "Laptop", "2026-11-28");
        let p = note::parse(&copy);
        assert!(p.fm.locked);
        assert_eq!(
            p.body,
            payload("A1A1", "ZZZZ").replacen("# T\n", "# T (conflict – Laptop – 2026-11-28)\n", 1)
        );
    }

    #[test]
    fn conflict_copy_titles() {
        assert_eq!(
            append_to_title_line("# Plan\n\nx\n", "(c)"),
            "# Plan (c)\n\nx\n"
        );
        assert_eq!(
            append_to_title_line("\n```\ncode\n```\n", "(c)"),
            "\n```\ncode (c)\n```\n"
        );
        assert_eq!(append_to_title_line("", "(c)"), "(c)\n");
        let text = conflict_copy(
            &n("updated: 2026-01-01T00:00:00Z\npinned: true\n", "# Plan\nx"),
            "B",
            "Laptop",
            "2026-11-28",
        );
        let p = note::parse(&text);
        assert_eq!(p.fm.id.as_deref(), Some("B"));
        assert!(!p.fm.pinned);
        assert_eq!(
            note::derive_title(&p.body),
            "Plan (conflict – Laptop – 2026-11-28)"
        );
    }
}
