//! Notter core library.
//!
//! Everything that is not UI lives here: note storage (plain Markdown files),
//! the search index, sync and math. It has no dependency on Tauri, so it can be
//! tested on its own with `cargo test -p notter-core`.

pub mod math;

/// Version of the core library (same as the app version).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_set() {
        assert!(!VERSION.is_empty());
    }
}
