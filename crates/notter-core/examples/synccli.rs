//! A command-line "second device" for testing sync against a real server.
//!
//!   cargo run -p notter-core --example synccli -- <notes-dir> <state-dir> s3 <endpoint> <bucket> <key> <secret> [actions…]
//!   cargo run -p notter-core --example synccli -- <notes-dir> <state-dir> webdav <url> <user> <password> [actions…]
//!
//! Actions (run after a first sync, each followed by another sync):
//!   --create "<markdown>"             create a note
//!   --append "<title>" "<text>"       append a line to the note with that title
//!   --trash "<title>"                 move a note to Recently Deleted
//!
//! With end-to-end encryption: NOTTER_PASSPHRASE=… before the command.

use std::path::PathBuf;
use std::sync::Mutex;

use notter_core::Library;
use notter_core::sync::{BackendConfig, SyncConfig, SyncEngine};

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "see the comment at the top of examples/synccli.rs";
    let notes = PathBuf::from(args.first().expect(usage));
    let state = PathBuf::from(args.get(1).expect(usage));
    let (backend, rest) = match args.get(2).map(String::as_str) {
        Some("s3") => (
            BackendConfig::S3 {
                endpoint: args[3].clone(),
                bucket: args[4].clone(),
                region: "auto".into(),
                access_key: args[5].clone(),
                secret_key: args[6].clone(),
                prefix: String::new(),
            },
            &args[7..],
        ),
        Some("webdav") => (
            BackendConfig::WebDav {
                url: args[3].clone(),
                username: args[4].clone(),
                password: args[5].clone(),
            },
            &args[6..],
        ),
        _ => panic!("{usage}"),
    };

    let mut lib = Library::open_in_memory(&notes).expect("open notes");
    lib.rescan().expect("scan");
    let lib = Mutex::new(lib);
    let engine = SyncEngine::new(
        SyncConfig {
            backend,
            device_name: "CLI".into(),
            // End-to-end encryption: set NOTTER_PASSPHRASE.
            passphrase: std::env::var("NOTTER_PASSPHRASE").ok(),
        },
        state,
    )
    .expect("engine");

    engine.test_connection().await.expect("connection test");
    println!("connection ok");
    let r = engine.sync(&lib).await.expect("sync");
    println!(
        "sync: up {} down {} merged {} conflicts {:?}",
        r.uploaded, r.downloaded, r.merged, r.conflicts
    );

    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--create" => {
                lib.lock()
                    .unwrap()
                    .create("", &rest[i + 1])
                    .expect("create");
                i += 2;
            }
            "--append" => {
                let mut l = lib.lock().unwrap();
                let id = l
                    .list()
                    .into_iter()
                    .find(|m| m.title == rest[i + 1])
                    .expect("no such note")
                    .id;
                let body = l.read(&id).unwrap().body;
                l.save_body(&id, &format!("{}\n{}\n", body.trim_end(), rest[i + 2]))
                    .expect("save");
                i += 3;
            }
            "--trash" => {
                let mut l = lib.lock().unwrap();
                let id = l
                    .list()
                    .into_iter()
                    .find(|m| m.title == rest[i + 1])
                    .expect("no such note")
                    .id;
                l.trash(&id).expect("trash");
                i += 2;
            }
            other => panic!("unknown action {other}"),
        }
        let r = engine.sync(&lib).await.expect("sync");
        println!(
            "sync: up {} down {} merged {} conflicts {:?}",
            r.uploaded, r.downloaded, r.merged, r.conflicts
        );
    }
    let mut titles: Vec<String> = lib
        .lock()
        .unwrap()
        .list()
        .into_iter()
        .map(|m| {
            format!(
                "{}{}",
                m.title,
                if m.deleted.is_some() {
                    " (deleted)"
                } else {
                    ""
                }
            )
        })
        .collect();
    titles.sort();
    println!("notes: {titles:?}");
}
