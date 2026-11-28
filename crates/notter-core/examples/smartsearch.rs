//! Smart search from the command line: indexes a notes folder with the
//! embedding model and runs queries, next to the normal keyword search.
//!
//!   cargo run --release -p notter-core --example smartsearch -- <model dir> <notes folder> "query" ["query" …]
//!
//! Without queries it reads one query per line from stdin. Options (before the
//! folders): `--index <file>` keeps the vectors in that file (a second run only
//! embeds changed notes), `--limit <n>` (default 10).
//!
//! Like the app, opening a folder adds missing front matter to its notes.

use std::io::BufRead;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use notter_core::Library;
use notter_core::note::plain_text;
use notter_core::semantic::{MIN_SCORE, MODEL_ID, Model, VectorIndex, content_key, may_embed};

fn ms(d: Duration) -> String {
    format!("{:.2} ms", d.as_secs_f64() * 1000.0)
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take_opt = |name: &str| -> Option<String> {
        let i = args.iter().position(|a| a == name)?;
        args.remove(i);
        (i < args.len()).then(|| args.remove(i))
    };
    let index_path = take_opt("--index").map(PathBuf::from);
    let limit: usize = take_opt("--limit")
        .and_then(|s| s.parse().ok())
        .unwrap_or(10);
    if args.len() < 2 {
        eprintln!(
            "usage: smartsearch [--index <file>] [--limit <n>] <model dir> <notes folder> [query …]"
        );
        std::process::exit(2);
    }
    let model_dir = PathBuf::from(&args[0]);
    let notes_dir = PathBuf::from(&args[1]);
    let queries: Vec<String> = args[2..].to_vec();

    let t = Instant::now();
    let model = Model::load(&model_dir).expect("load the model");
    println!("model loaded in {} (dim {})", ms(t.elapsed()), model.dim());

    let t = Instant::now();
    let mut lib = Library::open_in_memory(&notes_dir).expect("open the notes folder");
    lib.rescan().expect("scan the notes folder");
    println!("{} notes scanned in {}", lib.len(), ms(t.elapsed()));

    let t = Instant::now();
    let mut vectors = match &index_path {
        Some(p) => VectorIndex::open(p, MODEL_ID, model.dim()),
        None => VectorIndex::open_in_memory(MODEL_ID, model.dim()),
    }
    .expect("open the vector index");
    println!(
        "vector index opened in {} ({} notes in it)",
        ms(t.elapsed()),
        vectors.len()
    );

    // Embed new/changed notes.
    let (mut read_time, mut embed_time, mut store_time) =
        (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let (mut embedded, mut chunks, mut skipped_locked) = (0usize, 0usize, 0usize);
    let total = Instant::now();
    vectors.begin().unwrap();
    for meta in lib.metas() {
        let t = Instant::now();
        let Ok(doc) = lib.read(&meta.id) else {
            continue;
        };
        if !may_embed(meta, &doc.body) {
            skipped_locked += 1;
            vectors.remove(&meta.id).unwrap();
            continue;
        }
        let key = content_key(meta);
        if !vectors.needs_update(&meta.id, &key) {
            continue;
        }
        let plain = plain_text(&doc.body);
        read_time += t.elapsed();
        let t = Instant::now();
        let v = model.embed_note(&meta.title, &meta.folder, &plain);
        embed_time += t.elapsed();
        let t = Instant::now();
        vectors.upsert(&meta.id, &key, &v).unwrap();
        store_time += t.elapsed();
        embedded += 1;
        chunks += v.len() / model.dim();
    }
    let gone = vectors.retain(|id| lib.get(id).is_some()).unwrap();
    vectors.commit().unwrap();
    println!(
        "embedded {embedded} notes ({chunks} chunks) in {}: read {} + embed {} + store {}; \
         {skipped_locked} locked notes skipped, {} removed",
        ms(total.elapsed()),
        ms(read_time),
        ms(embed_time),
        ms(store_time),
        gone.len()
    );
    if embedded > 0 {
        println!(
            "  per note: embed {:.3} ms",
            embed_time.as_secs_f64() * 1000.0 / embedded as f64
        );
    }
    println!(
        "vector index: {} notes, {} vectors, {:.1} MB in memory (int8)",
        vectors.len(),
        vectors.vector_count(),
        (vectors.vector_count() * (model.dim() + 4)) as f64 / 1e6
    );
    if let Some(p) = &index_path {
        let size: u64 = ["", "-wal"]
            .iter()
            .filter_map(|s| std::fs::metadata(format!("{}{s}", p.display())).ok())
            .map(|m| m.len())
            .sum();
        println!("vector index file: {:.1} MB", size as f64 / 1e6);
    }

    let run = |q: &str| {
        let t = Instant::now();
        let qv = model.embed(q);
        let embed = t.elapsed();
        let t = Instant::now();
        let hits = vectors.search(&qv, limit);
        let search = t.elapsed();
        let t = Instant::now();
        let keyword = lib.search(q).unwrap_or_default();
        let kw_time = t.elapsed();
        println!("\n» {q}");
        println!(
            "  (embed query {}, search {} notes {})",
            ms(embed),
            vectors.len(),
            ms(search)
        );
        for (i, h) in hits.iter().enumerate() {
            let m = lib.get(&h.id).expect("indexed note");
            let mark = if h.score < MIN_SCORE { "  (weak)" } else { "" };
            let folder = if m.folder.is_empty() {
                String::new()
            } else {
                format!("  [{}]", m.folder)
            };
            println!("  {:>2}. {:.3}  {}{folder}{mark}", i + 1, h.score, m.title);
        }
        let kw: Vec<String> = keyword
            .iter()
            .take(5)
            .map(|h| lib.get(&h.id).map(|m| m.title.clone()).unwrap_or_default())
            .collect();
        println!(
            "  keyword search: {} hits ({}){}",
            keyword.len(),
            ms(kw_time),
            if kw.is_empty() {
                String::new()
            } else {
                format!(": {}", kw.join(" | "))
            }
        );
    };
    if queries.is_empty() {
        println!("\ntype a query per line (Ctrl+D to quit)");
        for line in std::io::stdin().lock().lines() {
            let line = line.unwrap();
            if !line.trim().is_empty() {
                run(line.trim());
            }
        }
    } else {
        for q in &queries {
            run(q);
        }
    }
}
