//! Case- and accent-insensitive text folding for search ("Café" -> "cafe").

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Folds text for matching: decomposes accents, drops combining marks, lowercases.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfd() {
        if !is_combining_mark(c) {
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// Folds `s` and also returns, for every byte of the folded string, the byte
/// offset in `s` of the character it came from. Used to map matches found in
/// folded text back to the original text (for snippets and highlighting).
pub fn fold_with_map(s: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(s.len());
    let mut map = Vec::with_capacity(s.len());
    let mut buf = [0u8; 4];
    for (offset, ch) in s.char_indices() {
        for d in std::iter::once(ch).nfd() {
            if is_combining_mark(d) {
                continue;
            }
            for l in d.to_lowercase() {
                let encoded = l.encode_utf8(&mut buf);
                out.push_str(encoded);
                map.extend(std::iter::repeat_n(offset, encoded.len()));
            }
        }
    }
    (out, map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_accents_and_case() {
        assert_eq!(fold("Café CRÈME Ångström"), "cafe creme angstrom");
        assert_eq!(fold("naïve"), "naive");
        assert_eq!(fold("日本語"), "日本語");
    }

    #[test]
    fn map_points_back_to_original() {
        let original = "Un café crème";
        let (folded, map) = fold_with_map(original);
        let pos = folded.find("creme").unwrap();
        assert_eq!(&original[map[pos]..], "crème");
    }
}
