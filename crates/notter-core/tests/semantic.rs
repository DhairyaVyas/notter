//! Smart search with the real model. These tests are ignored by default
//! because the model is a separate download; run them with:
//!
//!   NOTTER_MODEL_DIR=/path/to/potion-base-8M cargo test -p notter-core --test semantic -- --ignored
//!
//! (the folder holds the files listed in `semantic::MODEL_FILES`).

use std::path::{Path, PathBuf};

use notter_core::Library;
use notter_core::note::plain_text;
use notter_core::semantic::{MODEL_FILES, MODEL_ID, Model, VectorIndex, content_key, may_embed};

fn model_dir() -> PathBuf {
    PathBuf::from(
        std::env::var("NOTTER_MODEL_DIR")
            .expect("set NOTTER_MODEL_DIR to the folder with the downloaded model files"),
    )
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/semantic")
}

#[test]
#[ignore = "needs the downloaded model (NOTTER_MODEL_DIR)"]
fn downloaded_files_match_the_pins() {
    let dir = model_dir();
    for f in MODEL_FILES {
        f.verify_file(&dir, true)
            .unwrap_or_else(|e| panic!("{}: {e}", f.name));
    }
}

/// Token ids must equal Hugging Face `tokenizers`' and vectors Model2Vec's
/// (reference values made with the Python packages; see parity.json).
#[test]
#[ignore = "needs the downloaded model (NOTTER_MODEL_DIR)"]
fn same_tokens_and_vectors_as_model2vec() {
    let model = Model::load(&model_dir()).unwrap();
    assert_eq!(model.dim(), 256);
    let parity: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixtures().join("parity.json")).unwrap()).unwrap();
    let cases = parity["cases"].as_array().unwrap();
    assert!(cases.len() > 20);
    for case in cases {
        let text = case["text"].as_str().unwrap();
        let ids: Vec<u32> = case["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as u32)
            .collect();
        assert_eq!(model.token_ids(text), ids, "token ids of {text:?}");
        let v = model.embed(text);
        let head: Vec<f32> = case["embedding_head"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap() as f32)
            .collect();
        for (i, (a, b)) in v.iter().zip(&head).enumerate() {
            assert!(
                (a - b).abs() < 2e-5,
                "vector of {text:?} differs at {i}: {a} vs {b}"
            );
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        let expected = case["norm"].as_f64().unwrap() as f32;
        assert!(
            (norm - expected).abs() < 1e-4,
            "norm of {text:?}: {norm} vs {expected}"
        );
    }
}

/// Indexes the sample notes and checks that meaning-based queries find the
/// right note near the top, including ones keyword search can't find.
#[test]
#[ignore = "needs the downloaded model (NOTTER_MODEL_DIR)"]
fn finds_notes_by_meaning() {
    let model = Model::load(&model_dir()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let notes = tmp.path().join("notes");
    copy_dir(&fixtures().join("notes"), &notes);
    let mut lib = Library::open_in_memory(&notes).unwrap();
    lib.rescan().unwrap();
    assert!(lib.len() >= 20);

    let mut vectors =
        VectorIndex::open(&tmp.path().join("vectors.sqlite"), MODEL_ID, model.dim()).unwrap();
    for meta in lib.list() {
        let doc = lib.read(&meta.id).unwrap();
        if may_embed(&meta, &doc.body) && vectors.needs_update(&meta.id, &content_key(&meta)) {
            let v = model.embed_note(&meta.title, &meta.folder, &plain_text(&doc.body));
            vectors.upsert(&meta.id, &content_key(&meta), &v).unwrap();
        }
    }
    // The locked sample note is never embedded.
    let locked = lib
        .list()
        .into_iter()
        .find(|m| m.title == "Bank details")
        .unwrap();
    assert!(vectors.needs_update(&locked.id, &content_key(&locked)));

    let title_of = |id: &str| lib.get(id).unwrap().title.clone();
    // (query, a note title that must be in the top 3)
    let expectations = [
        ("ideas for the trip", "Lisbon plans"),
        ("what should I cook for dinner", "Weeknight pasta"),
        ("how much money did we spend", "November budget"),
        ("sleep problems", "Doctor visit"),
        ("novels to read", "Books to read"),
        (
            "catch up with the team about the launch",
            "Product launch sync",
        ),
    ];
    for (query, title) in expectations {
        let hits = vectors.search(&model.embed(query), 3);
        let titles: Vec<String> = hits.iter().map(|h| title_of(&h.id)).collect();
        assert!(
            titles.iter().any(|t| t == title),
            "{query:?}: expected {title:?} in {titles:?}"
        );
        // Keyword search alone doesn't find it (every word must match).
        let keyword: Vec<String> = lib
            .search(query)
            .unwrap()
            .iter()
            .map(|h| title_of(&h.id))
            .collect();
        assert!(
            !keyword.contains(&title.to_string()),
            "{query:?} also matched by keywords"
        );
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}
