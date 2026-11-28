//! Speed test: generates 10,000 fake notes and measures the core operations.
//!
//!   cargo run --release -p notter-core --example bench -- <empty-folder> [count]
//!   cargo run --release -p notter-core --example bench -- <empty-folder> 10000 --generate-only
//!
//! Targets (from the spec): open a note < 50 ms, search < 30 ms; tag and
//! link lists in a few ms.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use notter_core::Library;
use notter_core::library::scan;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

const WORDS: &[&str] = &[
    "meeting",
    "project",
    "garden",
    "recipe",
    "budget",
    "travel",
    "idea",
    "reading",
    "music",
    "coffee",
    "weekend",
    "family",
    "doctor",
    "invoice",
    "design",
    "kitchen",
    "bicycle",
    "holiday",
    "café",
    "naïve",
    "résumé",
    "Zürich",
    "København",
    "plan",
    "draft",
    "review",
    "launch",
    "groceries",
    "workout",
    "lecture",
    "chapter",
    "summary",
    "question",
    "answer",
    "deadline",
    "morning",
    "evening",
    "letter",
    "photo",
    "museum",
    "the",
    "and",
    "with",
    "for",
    "about",
    "from",
    "into",
    "over",
    "after",
    "before",
    "under",
    "between",
];
const FOLDERS: &[&str] = &[
    "",
    "",
    "",
    "Work",
    "Work/Meetings",
    "Personal",
    "Recipes",
    "Travel",
    "Ideas",
    "Archive/2024",
    "Archive/2025",
];

fn sentence(r: &mut Rng, words: usize) -> String {
    let mut s = String::new();
    for i in 0..words {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(r.pick(WORDS));
    }
    s
}

fn fake_note(r: &mut Rng, i: usize) -> String {
    let title = format!("{} {} {}", r.pick(WORDS), r.pick(WORDS), i);
    let mut body = format!("# {}\n\n", title[..1].to_uppercase() + &title[1..]);
    for _ in 0..(2 + r.below(8)) {
        match r.below(6) {
            0 => {
                for _ in 0..(1 + r.below(5)) {
                    body.push_str(&format!(
                        "- [{}] {}\n",
                        if r.below(2) == 0 { " " } else { "x" },
                        sentence(r, 4)
                    ));
                }
                body.push('\n');
            }
            1 => {
                for _ in 0..(1 + r.below(5)) {
                    body.push_str(&format!("* {}\n", sentence(r, 5)));
                }
                body.push('\n');
            }
            2 => body.push_str(&format!("## {}\n\n", sentence(r, 3))),
            3 => body.push_str(&format!(
                "rent = {}\nfood = {}\nrent + food =\n\n",
                r.below(3000),
                r.below(900)
            )),
            _ => {
                let n = 12 + r.below(60);
                body.push_str(&format!("{}.\n\n", sentence(r, n)))
            }
        }
    }
    body
}

const TAGS: &[&str] = &[
    "work",
    "work/meetings",
    "work/projects/alpha",
    "Work/Projects/Beta",
    "personal",
    "ideas",
    "recipes",
    "travel/japan",
    "travel/portugal",
    "reading",
    "todo",
    "café",
    "health",
];

/// Tags and [[links]] to earlier notes for about half the notes. Uses its own
/// random stream, so the rest of each note is the same as without it.
fn links_part(r: &mut Rng, titles: &[String]) -> String {
    let mut s = String::new();
    if r.below(2) == 0 {
        for _ in 0..(1 + r.below(3)) {
            s.push_str(&format!("#{} ", r.pick(TAGS)));
        }
        s.push('\n');
    }
    if !titles.is_empty() && r.below(3) == 0 {
        for _ in 0..(1 + r.below(3)) {
            // Earlier notes get more links, like real notes.
            let j = r.below(titles.len()).min(r.below(titles.len()));
            s.push_str(&format!("See [[{}]] for more. ", titles[j]));
        }
        s.push('\n');
    }
    if r.below(25) == 0 {
        s.push_str("A link to [[Something not written yet]].\n");
    }
    if s.is_empty() { s } else { format!("\n{s}") }
}

fn ms(d: Duration) -> String {
    format!("{:.2} ms", d.as_secs_f64() * 1000.0)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(
        args.next()
            .expect("usage: bench <empty-folder> [count] [--generate-only]"),
    );
    let count: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(10_000);
    let generate_only = std::env::args().any(|a| a == "--generate-only");
    let notes_dir = dir.join("notes");
    let index_path = dir.join("index.sqlite");
    let _ = std::fs::remove_file(&index_path);

    // 1. Generate files (as another program would write them, then adopted by the app).
    let t = Instant::now();
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let mut lr = Rng(0x2545_F491_4F6C_DD1D);
    let mut titles: Vec<String> = Vec::with_capacity(count);
    let mut bodies: Vec<String> = Vec::with_capacity(count);
    let now = notter_core::note::now_ms();
    for i in 0..count {
        let folder = r.pick(FOLDERS);
        let dir = notes_dir.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        let age = (r.below(800) as i64) * 86_400_000 + r.below(86_400_000) as i64;
        let ts = notter_core::note::format_time(now - age);
        let mut body = fake_note(&mut r, i);
        body.push_str(&links_part(&mut lr, &titles));
        titles.push(
            body.lines()
                .next()
                .unwrap_or("")
                .trim_start_matches("# ")
                .to_string(),
        );
        let text = format!(
            "---\nid: {}\ncreated: {ts}\nupdated: {ts}\npinned: {}\n---\n{}",
            ulid::Ulid::generate(),
            i % 400 == 0,
            body
        );
        std::fs::write(dir.join(format!("note {i}.md")), text).unwrap();
        bodies.push(body);
    }
    println!("generated {count} notes in {}", ms(t.elapsed()));
    // CPU cost of finding links and tags (part of indexing every note).
    let t = Instant::now();
    let found: usize = bodies
        .iter()
        .map(|b| {
            let x = notter_core::links::extract(b);
            x.tags.len() + x.links.len()
        })
        .sum();
    println!(
        "links + tags extraction, all notes: {} ({found} distinct per-note tags/links)",
        ms(t.elapsed())
    );
    drop(bodies);
    if generate_only {
        println!("notes folder: {}", notes_dir.display());
        return;
    }

    // 2. First start: build the index from scratch.
    let t = Instant::now();
    let mut lib = Library::open(&notes_dir, &index_path).unwrap();
    let ch = lib
        .apply_scan(scan(&notes_dir, &lib.stat_snapshot()))
        .unwrap();
    println!(
        "first index build: {} ({} notes)",
        ms(t.elapsed()),
        ch.changed.len()
    );
    drop(lib);

    // 3. Cold start: open from the index (what the app does before showing the window).
    let t = Instant::now();
    let mut lib = Library::open(&notes_dir, &index_path).unwrap();
    let list = lib.list();
    println!(
        "cold open from index + list: {} ({} notes)",
        ms(t.elapsed()),
        list.len()
    );

    // 4. Background rescan with nothing changed.
    let t = Instant::now();
    let ch = lib
        .apply_scan(scan(&notes_dir, &lib.stat_snapshot()))
        .unwrap();
    println!(
        "rescan, no changes: {} (changes: {})",
        ms(t.elapsed()),
        ch.changed.len() + ch.removed.len()
    );

    // 5. Open notes.
    let mut worst = Duration::ZERO;
    let t = Instant::now();
    for m in list.iter().take(500) {
        let t1 = Instant::now();
        let _ = lib.read(&m.id).unwrap();
        worst = worst.max(t1.elapsed());
    }
    println!(
        "open note: avg {} / worst {}",
        ms(t.elapsed() / 500),
        ms(worst)
    );

    // 6. Search.
    for q in [
        "meeting",
        "cafe",
        "zur",
        "groceries workout",
        "garden 12",
        "x",
        "ab",
        "nothing-matches-this",
        "résumé",
    ] {
        let mut worst = Duration::ZERO;
        let mut total = Duration::ZERO;
        let mut hits = 0;
        for _ in 0..20 {
            let t1 = Instant::now();
            hits = lib.search(q).unwrap().len();
            let e = t1.elapsed();
            total += e;
            worst = worst.max(e);
        }
        println!(
            "search {q:>22}: avg {} / worst {} ({hits} hits)",
            ms(total / 20),
            ms(worst)
        );
    }

    // 7. Autosave.
    let id = list[0].id.clone();
    let body = lib.read(&id).unwrap().body;
    let t = Instant::now();
    for i in 0..50 {
        lib.save_body(&id, &format!("{body}\nedit {i}")).unwrap();
    }
    println!("save note: avg {}", ms(t.elapsed() / 50));

    // 8. Version history: autosave cost, listing, tidying up.
    let history_dir = dir.join("history");
    let _ = std::fs::remove_dir_all(&history_dir);
    lib.set_history(Some(
        notter_core::HistoryStore::open_for_folder(&history_dir, &notes_dir).unwrap(),
    ));
    let mut save_times = Vec::new();
    for (k, m) in list.iter().skip(1).take(50).enumerate() {
        let body = lib.read(&m.id).unwrap().body;
        let t = Instant::now();
        lib.save_body(&m.id, &format!("{body}\nedit {k}")).unwrap();
        save_times.push(t.elapsed());
    }
    let first: Duration = save_times.iter().sum::<Duration>() / save_times.len() as u32;
    let t = Instant::now();
    for i in 0..50 {
        lib.save_body(&id, &format!("{body}\nedit again {i}"))
            .unwrap();
    }
    println!(
        "save note with history: avg {} (first save of a note, which also keeps its old text: avg {})",
        ms(t.elapsed() / 50),
        ms(first)
    );
    {
        // The history part of an autosave on its own.
        let h = lib.history().unwrap();
        let mut prev = lib.read_raw(&id).unwrap();
        let t = Instant::now();
        for i in 0..200 {
            let next = format!("{prev}x{i}");
            h.record_change(
                &id,
                "x.md",
                notter_core::history::Prev::Text(&prev),
                &next,
                notter_core::history::Reason::Edit,
            )
            .unwrap();
            prev = next;
        }
        println!("  of which history: avg {}", ms(t.elapsed() / 200));
    }

    // A note with the most versions history keeps (200).
    let busy = list[60].id.clone();
    let start = notter_core::note::now_ms() - 20 * 3_600_000;
    {
        let mut h = notter_core::HistoryStore::open_for_folder(&history_dir, &notes_dir).unwrap();
        let clock = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(start));
        let c = clock.clone();
        h.set_clock(move || c.load(std::sync::atomic::Ordering::SeqCst));
        let text = lib.read_raw(&busy).unwrap();
        for i in 0..200 {
            clock.store(start + i * 6 * 60_000, std::sync::atomic::Ordering::SeqCst);
            h.snapshot(
                &busy,
                &format!("{text}\nversion {i}\n"),
                notter_core::history::Reason::Sync,
            )
            .unwrap();
        }
    }
    let mut worst = Duration::ZERO;
    let t = Instant::now();
    let mut n = 0;
    for _ in 0..50 {
        let t1 = Instant::now();
        n = lib.versions(&busy).unwrap().len();
        worst = worst.max(t1.elapsed());
    }
    println!(
        "list versions ({n}): avg {} / worst {}",
        ms(t.elapsed() / 50),
        ms(worst)
    );
    let v = lib.versions(&busy).unwrap();
    let t = Instant::now();
    for v in v.iter().take(50) {
        let _ = lib.read_version(&busy, v.ts).unwrap();
    }
    println!("read version: avg {}", ms(t.elapsed() / 50));

    // Startup tidy-up with versions for many notes.
    {
        let h = notter_core::HistoryStore::open_for_folder(&history_dir, &notes_dir).unwrap();
        for m in list.iter().take(5000) {
            let _ = h.snapshot(
                &m.id,
                &format!("old text of {}\n", m.id),
                notter_core::history::Reason::Sync,
            );
        }
    }
    let t = Instant::now();
    let pruned = lib.prune_history().unwrap();
    println!(
        "tidy history (5000+ notes): {} ({pruned} removed)",
        ms(t.elapsed())
    );
    let size: u64 = std::fs::read_dir(&history_dir)
        .unwrap()
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum();
    println!("history folder: {} KB", size / 1024);

    // 9. Links and tags.
    let time = |label: &str, runs: u32, f: &mut dyn FnMut() -> usize| {
        let mut worst = Duration::ZERO;
        let t = Instant::now();
        let mut n = 0;
        for _ in 0..runs {
            let t1 = Instant::now();
            n = f();
            worst = worst.max(t1.elapsed());
        }
        println!(
            "{label}: avg {} / worst {} ({n} results)",
            ms(t.elapsed() / runs),
            ms(worst)
        );
    };
    time("tags()", 20, &mut || lib.tags().unwrap().len());
    time("notes_with_tag(\"work\")", 20, &mut || {
        lib.notes_with_tag("work").unwrap().len()
    });
    time("notes_with_tag(\"travel/japan\")", 20, &mut || {
        lib.notes_with_tag("travel/japan").unwrap().len()
    });
    let ids: Vec<String> = titles
        .iter()
        .take(200)
        .filter_map(|t| lib.resolve_link(t).unwrap())
        .collect();
    let mut k = 0;
    time(
        "backlinks() of an early (much linked) note",
        200,
        &mut || {
            k += 1;
            lib.backlinks(&ids[k % ids.len()]).unwrap().len()
        },
    );
    let mut k = 0;
    time("resolve_link()", 200, &mut || {
        k += 1;
        usize::from(
            lib.resolve_link(&titles[(k * 7919) % titles.len()])
                .unwrap()
                .is_some(),
        )
    });
    let mut k = 0;
    time("outgoing_links()", 200, &mut || {
        k += 1;
        lib.outgoing_links(&list[(k * 31) % list.len()].id)
            .unwrap()
            .len()
    });
}
