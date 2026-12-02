//! Downloads and checks the smart search model like the app does:
//!   cargo run --release -p notter-core --example modelfetch -- <empty dir>
use notter_core::semantic::{MODEL_FILES, Model};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("dir"));
    let t = std::time::Instant::now();
    for f in MODEL_FILES.iter() {
        let (base, name) = f.url.rsplit_once('/').unwrap();
        let bytes = notter_core::sync::http_get_bytes(base, name, f.size)
            .await
            .expect("download");
        f.verify(&bytes).expect("verify");
        std::fs::write(dir.join(f.name), &bytes).unwrap();
        println!("{} ok ({} bytes)", f.name, bytes.len());
    }
    let m = Model::load(&dir).expect("load");
    println!(
        "loaded, dim {} — {} ms total",
        m.dim(),
        t.elapsed().as_millis()
    );
}
