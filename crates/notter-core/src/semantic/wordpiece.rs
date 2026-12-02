//! A small BERT WordPiece tokenizer: exactly the pipeline Model2Vec's
//! `tokenizer.json` describes (`BertNormalizer` → `BertPreTokenizer` →
//! `WordPiece`), giving the same token ids as Hugging Face `tokenizers` with
//! `add_special_tokens = false`, without pulling in that (large) crate.
//!
//! 1. Added tokens such as `[CLS]` are matched literally in the raw text.
//! 2. Normalize: drop control/format characters, decompose accents and drop
//!    the nonspacing marks (`é` → `e`), lowercase.
//! 3. Split into words on whitespace; every punctuation character and every
//!    CJK ideograph is a word of its own.
//! 4. Each word becomes the longest vocabulary pieces from the left
//!    (`playing` → `play`, `##ing`), or `[UNK]` when that fails.
//!
//! Known difference: unassigned code points (category Cn) are not removed by
//! `clean_text` (that needs a table of every assigned character; such words
//! become `[UNK]`, which Model2Vec ignores anyway).

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use super::unicode_tables::{FORMAT, PUNCTUATION, SPACING_MARKS};
use crate::{Error, Result};

#[derive(Deserialize)]
struct TokenizerJson {
    #[serde(default)]
    added_tokens: Vec<AddedTokenJson>,
    normalizer: Option<NormalizerJson>,
    pre_tokenizer: Option<TypeJson>,
    model: ModelJson,
}

#[derive(Deserialize)]
struct AddedTokenJson {
    id: u32,
    content: String,
}

#[derive(Deserialize)]
struct TypeJson {
    #[serde(rename = "type")]
    kind: String,
}

// Defaults are those of Hugging Face `tokenizers`.
#[derive(Deserialize)]
struct NormalizerJson {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default = "yes")]
    clean_text: bool,
    #[serde(default = "yes")]
    handle_chinese_chars: bool,
    /// `null` = same as `lowercase`.
    strip_accents: Option<bool>,
    #[serde(default = "yes")]
    lowercase: bool,
}

#[derive(Deserialize)]
struct ModelJson {
    #[serde(rename = "type")]
    kind: Option<String>,
    vocab: HashMap<String, u32>,
    #[serde(default = "unk")]
    unk_token: String,
    #[serde(default = "hashes")]
    continuing_subword_prefix: String,
    #[serde(default = "hundred")]
    max_input_chars_per_word: usize,
}

fn yes() -> bool {
    true
}
fn unk() -> String {
    "[UNK]".into()
}
fn hashes() -> String {
    "##".into()
}
fn hundred() -> usize {
    100
}

/// FxHash: much faster than the default SipHash for the many short vocabulary
/// lookups (the keys are the model's fixed vocabulary, so no DoS concern).
#[derive(Default, Clone, Copy)]
struct FxHasher(u64);

impl FxHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rest) = bytes.as_chunks::<8>();
        for c in chunks {
            self.add(u64::from_le_bytes(*c));
        }
        if !rest.is_empty() {
            let mut buf = [0u8; 8];
            buf[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(buf));
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

type Vocab = HashMap<Box<str>, u32, BuildHasherDefault<FxHasher>>;

#[derive(Debug, Clone, Copy)]
struct Normalize {
    clean_text: bool,
    chinese: bool,
    strip_accents: bool,
    lowercase: bool,
}

pub(crate) struct WordPiece {
    /// Pieces that may start a word.
    first: Vocab,
    /// Pieces that continue a word, stored without the `##` prefix.
    cont: Vocab,
    /// Longest key (bytes) in `first` / `cont`: no longer piece can match.
    first_max: usize,
    cont_max: usize,
    unk: u32,
    max_word_chars: usize,
    /// Added tokens, longest first, plus a quick "can a match start here" table.
    added: Vec<(Box<str>, u32)>,
    added_first_byte: [bool; 256],
    norm: Option<Normalize>,
    /// One past the largest token id.
    vocab_len: usize,
    /// Median token length in bytes (Model2Vec truncates long texts with it).
    median_token_len: usize,
}

impl WordPiece {
    pub(crate) fn from_json(json: &[u8]) -> Result<Self> {
        let bad = |what: &str| Error::Invalid(format!("tokenizer.json: {what}"));
        let tj: TokenizerJson =
            serde_json::from_slice(json).map_err(|e| bad(&format!("can't read it ({e})")))?;
        if tj.model.kind.as_deref().is_some_and(|k| k != "WordPiece") {
            return Err(bad("only WordPiece models are supported"));
        }
        if let Some(p) = &tj.pre_tokenizer
            && p.kind != "BertPreTokenizer"
        {
            return Err(bad(&format!("unsupported pre-tokenizer {}", p.kind)));
        }
        if tj.pre_tokenizer.is_none() {
            return Err(bad("a BertPreTokenizer is required"));
        }
        let norm = match tj.normalizer {
            None => None,
            Some(n) if n.kind == "BertNormalizer" => Some(Normalize {
                clean_text: n.clean_text,
                chinese: n.handle_chinese_chars,
                strip_accents: n.strip_accents.unwrap_or(n.lowercase),
                lowercase: n.lowercase,
            }),
            Some(n) => return Err(bad(&format!("unsupported normalizer {}", n.kind))),
        };
        let m = tj.model;
        let unk = *m
            .vocab
            .get(&m.unk_token)
            .ok_or_else(|| bad("the unknown token is not in the vocabulary"))?;
        let prefix = m.continuing_subword_prefix.as_str();
        let vocab_len = m.vocab.values().max().map_or(0, |&id| id as usize + 1);
        let mut lens: Vec<usize> = m.vocab.keys().map(String::len).collect();
        lens.sort_unstable();
        let median_token_len = lens.get(lens.len() / 2).copied().unwrap_or(1).max(1);

        let mut first = Vocab::default();
        let mut cont = Vocab::default();
        first.reserve(m.vocab.len());
        for (piece, id) in m.vocab {
            if !prefix.is_empty()
                && let Some(rest) = piece.strip_prefix(prefix)
            {
                cont.insert(rest.into(), id);
            }
            first.insert(piece.into_boxed_str(), id);
        }
        let first_max = first.keys().map(|k| k.len()).max().unwrap_or(0);
        let cont_max = cont.keys().map(|k| k.len()).max().unwrap_or(0);

        // Only added tokens with an id inside the vocabulary: the model has a
        // vector for those ids (checked when it loads), not for any others.
        let mut added: Vec<(Box<str>, u32)> = tj
            .added_tokens
            .into_iter()
            .filter(|t| !t.content.is_empty() && (t.id as usize) < vocab_len)
            .map(|t| (t.content.into_boxed_str(), t.id))
            .collect();
        added.sort_by_key(|(t, _)| std::cmp::Reverse(t.len()));
        let mut added_first_byte = [false; 256];
        for (t, _) in &added {
            added_first_byte[t.as_bytes()[0] as usize] = true;
        }
        Ok(Self {
            first,
            cont,
            first_max,
            cont_max,
            unk,
            max_word_chars: m.max_input_chars_per_word,
            added,
            added_first_byte,
            norm,
            vocab_len,
            median_token_len,
        })
    }

    pub(crate) fn unk_id(&self) -> u32 {
        self.unk
    }

    pub(crate) fn vocab_len(&self) -> usize {
        self.vocab_len
    }

    pub(crate) fn median_token_len(&self) -> usize {
        self.median_token_len
    }

    /// Appends the token ids of `text` to `out` (no `[CLS]`/`[SEP]`).
    pub(crate) fn encode(&self, text: &str, out: &mut Vec<u32>) {
        let mut norm = String::new();
        let mut rest = text;
        while let Some((pos, len, id)) = self.find_added(rest) {
            self.encode_plain(&rest[..pos], &mut norm, out);
            out.push(id);
            rest = &rest[pos + len..];
        }
        self.encode_plain(rest, &mut norm, out);
    }

    /// The leftmost (then longest) added token in `text`: (byte offset, length, id).
    fn find_added(&self, text: &str) -> Option<(usize, usize, u32)> {
        if self.added.is_empty() {
            return None;
        }
        let bytes = text.as_bytes();
        for (i, &b) in bytes.iter().enumerate() {
            if !self.added_first_byte[b as usize] {
                continue;
            }
            for (tok, id) in &self.added {
                if bytes[i..].starts_with(tok.as_bytes()) {
                    return Some((i, tok.len(), *id));
                }
            }
        }
        None
    }

    fn encode_plain(&self, text: &str, buf: &mut String, out: &mut Vec<u32>) {
        if text.is_empty() {
            return;
        }
        buf.clear();
        self.normalize(text, buf);
        let chinese = self.norm.is_some_and(|n| n.chinese);
        let mut start: Option<usize> = None;
        for (i, c) in buf.char_indices() {
            let alone = is_punctuation(c) || (chinese && is_chinese(c));
            if c.is_whitespace() || alone {
                if let Some(s) = start.take() {
                    self.word(&buf[s..i], out);
                }
                if alone {
                    self.word(&buf[i..i + c.len_utf8()], out);
                }
            } else if start.is_none() {
                start = Some(i);
            }
        }
        if let Some(s) = start {
            self.word(&buf[s..], out);
        }
    }

    fn normalize(&self, text: &str, out: &mut String) {
        let Some(n) = self.norm else {
            out.push_str(text);
            return;
        };
        if text.is_ascii() {
            // Fast path: nothing to decompose.
            out.extend(
                text.chars()
                    .filter(|&c| !(n.clean_text && is_removed(c)))
                    .map(|c| {
                        if n.lowercase {
                            c.to_ascii_lowercase()
                        } else {
                            c
                        }
                    }),
            );
            return;
        }
        let cleaned = text.chars().filter(|&c| !(n.clean_text && is_removed(c)));
        let mut push = |c: char| {
            if n.lowercase {
                out.extend(c.to_lowercase());
            } else {
                out.push(c);
            }
        };
        if n.strip_accents {
            for c in cleaned.nfd() {
                if !is_nonspacing_mark(c) {
                    push(c);
                }
            }
        } else {
            cleaned.for_each(push);
        }
    }

    /// WordPiece for one pre-tokenized word: greedy longest match from the left.
    fn word(&self, word: &str, out: &mut Vec<u32>) {
        if word.chars().count() > self.max_word_chars {
            out.push(self.unk);
            return;
        }
        let mark = out.len();
        let mut start = 0;
        while start < word.len() {
            let (vocab, max) = if start == 0 {
                (&self.first, self.first_max)
            } else {
                (&self.cont, self.cont_max)
            };
            let mut end = word.len().min(start + max);
            while !word.is_char_boundary(end) {
                end -= 1;
            }
            let mut found = None;
            while end > start {
                if let Some(&id) = vocab.get(&word[start..end]) {
                    found = Some(id);
                    break;
                }
                end -= 1;
                while !word.is_char_boundary(end) {
                    end -= 1;
                }
            }
            match found {
                Some(id) => {
                    out.push(id);
                    start = end;
                }
                None => {
                    out.truncate(mark);
                    out.push(self.unk);
                    return;
                }
            }
        }
    }
}

fn in_table(table: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    table
        .binary_search_by(|&(lo, hi)| {
            if hi < c {
                std::cmp::Ordering::Less
            } else if lo > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// Removed by `clean_text`: NUL, U+FFFD and "other" characters (control,
/// format, private use) except tab and newlines.
fn is_removed(c: char) -> bool {
    if matches!(c, '\t' | '\n' | '\r') {
        return false;
    }
    let u = c as u32;
    c == '\0'
        || c == '\u{FFFD}'
        || c.is_control()
        || (u >= 0x80 && in_table(FORMAT, c))
        || (0xE000..=0xF8FF).contains(&u)
        || (0xF_0000..=0xF_FFFD).contains(&u)
        || (0x10_0000..=0x10_FFFD).contains(&u)
}

/// Category Mn (what accent stripping removes after decomposing).
fn is_nonspacing_mark(c: char) -> bool {
    is_combining_mark(c) && !in_table(SPACING_MARKS, c)
}

/// BERT's punctuation: all ASCII punctuation (including `$+<=>^`|~`) plus Unicode P*.
fn is_punctuation(c: char) -> bool {
    c.is_ascii_punctuation() || (c as u32 >= 0x80 && in_table(PUNCTUATION, c))
}

/// CJK ideographs, which BERT treats as one word each.
fn is_chinese(c: char) -> bool {
    matches!(c as u32,
        0x4E00..=0x9FFF
        | 0x3400..=0x4DBF
        | 0x2_0000..=0x2_A6DF
        | 0x2_A700..=0x2_B73F
        | 0x2_B740..=0x2_B81F
        | 0x2_B920..=0x2_CEAF
        | 0xF900..=0xFAFF
        | 0x2_F800..=0x2_FA1F)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A tiny BERT-style tokenizer.json (same structure as the real model's).
    pub(crate) fn tiny_tokenizer_json() -> String {
        let pieces = [
            "[PAD]",
            "[UNK]",
            "[CLS]",
            "[SEP]",
            "[MASK]",
            "!",
            ",",
            ".",
            "'",
            "$",
            "-",
            "the",
            "cafe",
            "play",
            "##ing",
            "##ed",
            "un",
            "##believ",
            "##able",
            "trip",
            "lisbon",
            "flight",
            "##s",
            "hotel",
            "a",
            "b",
            "##b",
            "##c",
            "日",
            "本",
            "ि",
            "ना",
            "zurich",
            "cooperate",
            "naive",
        ];
        let vocab: Vec<String> = pieces
            .iter()
            .enumerate()
            .map(|(i, p)| format!("{}: {i}", serde_json::to_string(p).unwrap()))
            .collect();
        format!(
            r###"{{
  "version": "1.0",
  "added_tokens": [
    {{"id": 0, "content": "[PAD]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true}},
    {{"id": 1, "content": "[UNK]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true}},
    {{"id": 2, "content": "[CLS]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true}},
    {{"id": 3, "content": "[SEP]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true}},
    {{"id": 4, "content": "[MASK]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true}}
  ],
  "normalizer": {{"type": "BertNormalizer", "clean_text": true, "handle_chinese_chars": true, "strip_accents": null, "lowercase": true}},
  "pre_tokenizer": {{"type": "BertPreTokenizer"}},
  "post_processor": null,
  "decoder": {{"type": "WordPiece", "prefix": "##", "cleanup": true}},
  "model": {{"type": "WordPiece", "unk_token": "[UNK]", "continuing_subword_prefix": "##", "max_input_chars_per_word": 100,
    "vocab": {{{}}}}}
}}"###,
            vocab.join(", ")
        )
    }

    fn tok() -> WordPiece {
        WordPiece::from_json(tiny_tokenizer_json().as_bytes()).unwrap()
    }

    fn ids(t: &WordPiece, text: &str) -> Vec<u32> {
        let mut out = Vec::new();
        t.encode(text, &mut out);
        out
    }

    #[test]
    fn lowercases_and_strips_accents() {
        let t = tok();
        assert_eq!(ids(&t, "THE Café"), vec![11, 12]);
        assert_eq!(ids(&t, "Zürich naïve"), vec![32, 34]);
        // Decomposed input (e + combining acute) gives the same result.
        assert_eq!(ids(&t, "cafe\u{301}"), vec![12]);
    }

    #[test]
    fn splits_on_whitespace_and_punctuation() {
        let t = tok();
        assert_eq!(ids(&t, "the,cafe!"), vec![11, 6, 12, 5]);
        assert_eq!(ids(&t, "  the\t\ncafe  "), vec![11, 12]);
        // ASCII symbols count as punctuation for BERT; so does Unicode P*.
        assert_eq!(ids(&t, "$the"), vec![9, 11]);
        assert_eq!(ids(&t, "the\u{2014}cafe"), vec![11, 1, 12]); // em dash: punctuation, unknown
        assert_eq!(ids(&t, "trip's"), vec![19, 8, 1]); // "s" alone is not a word-initial piece
    }

    #[test]
    fn subwords_and_unknown_words() {
        let t = tok();
        assert_eq!(ids(&t, "playing played"), vec![13, 14, 13, 15]);
        assert_eq!(ids(&t, "unbelievable"), vec![16, 17, 18]);
        assert_eq!(ids(&t, "flights"), vec![21, 22]);
        // Greedy longest match: "abbc" -> a ##b ##b ##c.
        assert_eq!(ids(&t, "abbc"), vec![24, 26, 26, 27]);
        // A word that can't be fully covered is a single [UNK].
        assert_eq!(ids(&t, "playzzz the"), vec![1, 11]);
        assert_eq!(ids(&t, "xyz"), vec![1]);
        // Words longer than max_input_chars_per_word are [UNK].
        assert_eq!(ids(&t, &"a".repeat(101)), vec![1]);
        assert_eq!(ids(&t, ""), Vec::<u32>::new());
    }

    #[test]
    fn cleaning_cjk_marks_and_added_tokens() {
        let t = tok();
        // Soft hyphen and zero-width space (format chars) and controls are removed.
        assert_eq!(ids(&t, "co\u{AD}oper\u{200B}ate"), vec![33]);
        assert_eq!(ids(&t, "the\u{7}cafe"), vec![1]); // "thecafe" is one unknown word
        // Each CJK ideograph is its own word.
        assert_eq!(ids(&t, "日本"), vec![28, 29]);
        // Spacing marks (Mc, e.g. Devanagari vowel sign I) are kept, unlike accents.
        assert_eq!(ids(&t, "ि"), vec![30]);
        // Added tokens are matched in the raw text (and [UNK] stays [UNK]).
        assert_eq!(ids(&t, "the[MASK]cafe [UNK]"), vec![11, 4, 12, 1]);
        // Matching is case-sensitive: "[mask]" is "[", "mask", "]" (all unknown here).
        assert_eq!(ids(&t, "[mask]"), vec![1, 1, 1]);
    }

    #[test]
    fn added_tokens_outside_the_vocabulary_are_ignored() {
        // "[MASK]" claims id 4000000000, far past the 35 pieces: the model has no
        // vector for it, so it must never come out of the tokenizer.
        let json = tiny_tokenizer_json()
            .replace("\"id\": 4, \"content\"", "\"id\": 4000000000, \"content\"");
        let t = WordPiece::from_json(json.as_bytes()).unwrap();
        let out = ids(&t, "the[MASK]cafe");
        assert!(
            out.iter().all(|&id| (id as usize) < t.vocab_len()),
            "{out:?}"
        );
        assert_eq!(out, vec![11, 1, 1, 1, 12]);
        // In range, it still works.
        assert_eq!(ids(&tok(), "the[MASK]cafe"), vec![11, 4, 12]);
    }

    #[test]
    fn rejects_other_tokenizers() {
        let json = tiny_tokenizer_json().replace(
            "\"type\": \"WordPiece\", \"unk_token\"",
            "\"type\": \"BPE\", \"unk_token\"",
        );
        assert!(WordPiece::from_json(json.as_bytes()).is_err());
        assert!(WordPiece::from_json(b"{}").is_err());
    }
}
