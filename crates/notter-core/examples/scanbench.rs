//! How long the first open of a notes folder takes (fresh index):
//!
//!   cargo run --release -p notter-core --example scanbench -- <notes folder> [--sequential]
use std::time::Instant;

use notter_core::Library;
use notter_core::library::plan_scan;

fn main() {
    let dir = std::env::args().nth(1).expect("notes folder");
    let t = Instant::now();
    let mut lib = Library::open_in_memory(&dir).expect("open");
    let mut plan = plan_scan(lib.root(), &lib.stat_snapshot());
    let walked = t.elapsed();
    let total = plan.total();
    let mut first = None;
    while let Some(batch) = plan.next_batch(400) {
        lib.apply_scan(batch).expect("apply");
        first.get_or_insert(t.elapsed());
    }
    lib.apply_scan(plan.finish()).expect("apply");
    println!(
        "{total} notes: walk {} ms, first 400 shown after {} ms, all indexed after {} ms",
        walked.as_millis(),
        first.map_or(0, |d| d.as_millis()),
        t.elapsed().as_millis()
    );
}
