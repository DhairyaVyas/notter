//! Notter core library.
//!
//! Everything that is not UI lives here: note storage (plain Markdown files),
//! the search index, version history, sync and math. It has no dependency on Tauri, so it can be
//! tested on its own with `cargo test -p notter-core`.
//!
//! Cargo features (all on by default): `sync` (remote sync and its network /
//! crypto stack), `math` (inline math results) and `semantic` (smart search
//! with a downloaded embedding model). Without them the crate is just notes +
//! search, which is all small tools like `notter-mcp` need.

pub mod archive;
pub mod csvtext;
pub mod fold;
pub mod folder_colors;
pub mod hidden_folders;
pub mod history;
pub mod index;
pub mod library;
pub mod links;
// Titles for pasted web links (uses the sync feature's HTTP stack).
#[cfg(feature = "sync")]
pub mod linktitle;
pub mod lock;
#[cfg(feature = "math")]
pub mod math;
pub mod names;
pub mod note;
pub mod reminders;
#[cfg(feature = "semantic")]
pub mod semantic;
#[cfg(feature = "sync")]
pub mod sync;
pub mod todos;

pub use history::HistoryStore;
pub use index::SearchHit;
pub use library::{Changes, Library, NoteDoc, NoteMeta};
pub use links::{Backlink, OutgoingLink, TagCount};
pub use reminders::Reminder;

/// Version of the core library (same as the app version).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Folder (inside the notes folder) for images and other attachments.
pub const ATTACHMENTS_DIR: &str = "_attachments";
/// Folder (inside the notes folder) for Recently Deleted notes.
pub const TRASH_DIR: &str = ".trash";

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Db(rusqlite::Error),
    NotFound(String),
    Invalid(String),
    Other(String),
    /// Sync: the storage can't be reached (no network, DNS, timeout).
    Offline(String),
    /// Sync: credentials or the encryption passphrase were rejected.
    Auth(String),
    /// Sync: the storage answered with an error (bucket missing, server error, …).
    Remote(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "file error: {e}"),
            Error::Db(e) => write!(f, "index error: {e}"),
            Error::NotFound(what) => write!(f, "{what} not found"),
            Error::Invalid(msg)
            | Error::Other(msg)
            | Error::Offline(msg)
            | Error::Auth(msg)
            | Error::Remote(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Db(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
