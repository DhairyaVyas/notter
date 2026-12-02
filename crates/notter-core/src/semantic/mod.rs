//! Smart search: find notes by meaning, not just matching words ("ideas for
//! the trip" finds a note titled "Lisbon plans" about flights and hotels).
//!
//! Uses a [Model2Vec](https://github.com/MinishLab/model2vec) static embedding
//! model ([`MODEL_FILES`], downloaded on demand): text → BERT WordPiece tokens →
//! one learned vector per token → average → L2-normalize. There is no neural
//! network to run, so embedding is fast and the code small; similarity between
//! a query and a note is the cosine of their vectors.
//!
//! A note is stored as one vector per paragraph-sized chunk (title and folder
//! mixed into each), and scores as its best chunk, so one section of a long
//! note can still be found.
//!
//! How the app uses it:
//! 1. Download [`MODEL_FILES`] into a folder, checking each with [`ModelFile::verify`].
//! 2. [`Model::load`] that folder (≈ 30 MB in memory, ~25 ms) and open a
//!    [`VectorIndex`] next to the search index, keyed by [`MODEL_ID`] and
//!    [`Model::dim`].
//! 3. For every note that [`may_embed`] (never password-locked notes): if
//!    [`VectorIndex::needs_update`] with its [`content_key`], embed it with
//!    [`Model::embed_note`] and [`VectorIndex::upsert`] (≈ 0.03 ms per note).
//!    Remove vectors of deleted / newly locked notes ([`VectorIndex::remove`],
//!    or [`VectorIndex::retain`] after a full scan).
//! 4. To search: [`VectorIndex::search`] with [`Model::embed`] of the query
//!    (a few ms for 10,000 notes). Hits below [`MIN_SCORE`] are rarely useful.

mod safetensors;
mod store;
mod unicode_tables;
mod wordpiece;

use std::io::{BufReader, Read, Seek};
use std::path::Path;

pub use store::{SemanticHit, VectorIndex};

use crate::library::NoteMeta;
use crate::{Error, Result};
use wordpiece::WordPiece;

// ---------------------------------------------------------------------------
// The model download
// ---------------------------------------------------------------------------

/// Hugging Face repository of the model (MIT licence).
pub const MODEL_REPO: &str = "minishlab/potion-base-8M";
/// The exact commit the files below come from.
pub const MODEL_REVISION: &str = "bf8b056651a2c21b8d2565580b8569da283cab23";
/// Identifies the model's vectors: pass to [`VectorIndex::open`].
pub const MODEL_ID: &str = "minishlab/potion-base-8M@bf8b056651a2c21b8d2565580b8569da283cab23";
/// Licence of the model files (shown in the add-on's description).
pub const MODEL_LICENSE: &str = "MIT";

/// One file of the model download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    /// File name inside the model folder.
    pub name: &'static str,
    /// Download URL, pinned to [`MODEL_REVISION`].
    pub url: &'static str,
    /// Size in bytes.
    pub size: u64,
    /// BLAKE3 hash (hex) of the file: what [`ModelFile::verify`] checks.
    pub blake3: &'static str,
    /// SHA-256 (hex), for reference: Hugging Face shows it for large (LFS) files.
    pub sha256: &'static str,
}

/// The files [`Model::load`] needs, ≈ 30.9 MB in total.
pub const MODEL_FILES: [ModelFile; 3] = [
    ModelFile {
        name: "config.json",
        url: "https://huggingface.co/minishlab/potion-base-8M/resolve/bf8b056651a2c21b8d2565580b8569da283cab23/config.json",
        size: 202,
        blake3: "fa5039b3c2c49c37a7d7d36ee5990372868b0323693606b749db06797d6f99d6",
        sha256: "2a6ac0e9aaa356a68a5688070db78fc3a464fefe85d2f06a1905ce3718687553",
    },
    ModelFile {
        name: "tokenizer.json",
        url: "https://huggingface.co/minishlab/potion-base-8M/resolve/bf8b056651a2c21b8d2565580b8569da283cab23/tokenizer.json",
        size: 683_666,
        blake3: "ca033e2ab84c33be3537a08555e3af2986d85eec2e555cbddf12588e39c779e4",
        sha256: "e67e803f624fb4d67dea1c730d06e1067e1b14d830e2c2202569e3ef0f70bb50",
    },
    ModelFile {
        name: "model.safetensors",
        url: "https://huggingface.co/minishlab/potion-base-8M/resolve/bf8b056651a2c21b8d2565580b8569da283cab23/model.safetensors",
        size: 30_236_760,
        blake3: "82efbdca782502a13cb343507af0c93329e7c55dcc2894ea6fc61c8780151c0c",
        sha256: "f65d0f325faadc1e121c319e2faa41170d3fa07d8c89abd48ca5358d9a223de2",
    },
];

impl ModelFile {
    /// Checks downloaded bytes (size and BLAKE3 hash).
    pub fn verify(&self, bytes: &[u8]) -> Result<()> {
        if bytes.len() as u64 != self.size || blake3::hash(bytes).to_hex().as_str() != self.blake3 {
            return Err(Error::Invalid(format!(
                "{} didn't download correctly (size or checksum mismatch)",
                self.name
            )));
        }
        Ok(())
    }

    /// Checks a file already on disk (e.g. at startup, cheaply by size only
    /// with `full = false`; the full hash takes ~20 ms).
    pub fn verify_file(&self, dir: &Path, full: bool) -> Result<()> {
        let path = dir.join(self.name);
        if !full {
            let len = std::fs::metadata(&path)?.len();
            if len != self.size {
                return Err(Error::Invalid(format!("{} is incomplete", self.name)));
            }
            return Ok(());
        }
        self.verify(&std::fs::read(path)?)
    }
}

// ---------------------------------------------------------------------------
// The model
// ---------------------------------------------------------------------------

/// A loaded Model2Vec model. Load once and share (`Send + Sync`).
pub struct Model {
    tokenizer: WordPiece,
    /// `rows * dim` floats.
    embeddings: Vec<f32>,
    dim: usize,
    /// Optional per-token weights (by token id).
    weights: Option<Vec<f32>>,
    /// Optional token id → row of `embeddings` (vocabulary-quantized models).
    mapping: Option<Vec<u32>>,
    /// Model2Vec's `max_length`: tokens per text that [`Model::embed`] looks at.
    max_tokens: Option<usize>,
}

/// Model2Vec's default `max_length` when `config.json` doesn't set one.
const DEFAULT_MAX_TOKENS: usize = 512;

#[derive(serde::Deserialize, Default)]
struct ConfigJson {
    /// Missing → 512; `null` → no limit.
    #[serde(default = "default_max_length")]
    max_length: Option<usize>,
}

fn default_max_length() -> Option<usize> {
    Some(DEFAULT_MAX_TOKENS)
}

impl Model {
    /// Loads the model from a folder holding `tokenizer.json`,
    /// `model.safetensors` and (optionally) `config.json`.
    pub fn load(dir: &Path) -> Result<Model> {
        let tokenizer = std::fs::read(dir.join("tokenizer.json"))?;
        let config = match std::fs::read(dir.join("config.json")) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let tensors = BufReader::new(std::fs::File::open(dir.join("model.safetensors"))?);
        Self::from_parts(&tokenizer, tensors, config.as_deref())
    }

    /// Loads the model from the contents of its files.
    pub fn from_parts(
        tokenizer_json: &[u8],
        safetensors: impl Read + Seek,
        config_json: Option<&[u8]>,
    ) -> Result<Model> {
        let tokenizer = WordPiece::from_json(tokenizer_json)?;
        let config: ConfigJson = match config_json {
            Some(b) => serde_json::from_slice(b)
                .map_err(|e| Error::Invalid(format!("config.json: {e}")))?,
            None => ConfigJson {
                max_length: default_max_length(),
            },
        };
        let mut st = safetensors::SafeTensors::open(safetensors)?;
        // Tensor names used by Model2Vec (and accepted by its Rust version).
        let name = ["embeddings", "0", "embedding.weight"]
            .into_iter()
            .find(|n| st.info(n).is_some())
            .ok_or_else(|| Error::Invalid("model.safetensors has no embeddings".into()))?;
        let [rows, dim] = st.info(name).expect("found").shape[..] else {
            return Err(Error::Invalid("the embeddings are not a matrix".into()));
        };
        if dim == 0 {
            return Err(Error::Invalid("the embeddings are empty".into()));
        }
        let embeddings = st.read_f32(name)?;
        // One vector of `dim` numbers per row, exactly (rows are looked up by
        // slicing, so a shorter matrix would be read past its end).
        if rows.checked_mul(dim) != Some(embeddings.len()) {
            return Err(Error::Invalid(
                "the embeddings don't match their size".into(),
            ));
        }
        let weights = match st.info("weights") {
            Some(_) => Some(st.read_f32("weights")?),
            None => None,
        };
        let mapping = match st.info("mapping") {
            Some(_) => Some(st.read_indices("mapping")?),
            None => None,
        };

        // Every token id must have a row (and a weight), so lookups can't fail.
        let vocab = tokenizer.vocab_len();
        let rows_ok = match &mapping {
            Some(m) => m.len() >= vocab && m.iter().all(|&r| (r as usize) < rows),
            None => vocab <= rows,
        };
        if !rows_ok || weights.as_ref().is_some_and(|w| w.len() < vocab) {
            return Err(Error::Invalid(
                "the tokenizer and the embeddings don't match".into(),
            ));
        }
        Ok(Model {
            tokenizer,
            embeddings,
            dim,
            weights,
            mapping,
            max_tokens: config.max_length,
        })
    }

    /// Length of the vectors.
    pub fn dim(&self) -> usize {
        self.dim
    }

    /// Raw token ids of `text`, unknown tokens included (for tests and tools).
    pub fn token_ids(&self, text: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        self.tokenizer.encode(text, &mut ids);
        ids
    }

    /// The vector of `text` (L2-normalized; all zeros if no word is known).
    /// Same result as Model2Vec's `StaticModel.encode` (which only looks at
    /// the first `max_length` = 512 tokens).
    pub fn embed(&self, text: &str) -> Vec<f32> {
        let text = match self.max_tokens {
            Some(m) => truncate_chars(text, m.saturating_mul(self.tokenizer.median_token_len())),
            None => text,
        };
        let mut ids = self.token_ids(text);
        if let Some(m) = self.max_tokens {
            ids.truncate(m);
        }
        let mut v = vec![0.0; self.dim];
        self.add_tokens(&ids, 1.0, &mut v);
        normalize(&mut v);
        v
    }

    /// Adds `scale * vector` of every known token to `sum`. Returns how many there were.
    fn add_tokens(&self, ids: &[u32], scale: f32, sum: &mut [f32]) -> usize {
        let unk = self.tokenizer.unk_id();
        let mut n = 0;
        for &id in ids {
            if id == unk {
                // Model2Vec ignores unknown tokens.
                continue;
            }
            let id = id as usize;
            let row = self.mapping.as_ref().map_or(id, |m| m[id] as usize);
            let w = scale * self.weights.as_ref().map_or(1.0, |w| w[id]);
            let vec = &self.embeddings[row * self.dim..(row + 1) * self.dim];
            for (s, x) in sum.iter_mut().zip(vec) {
                *s += w * x;
            }
            n += 1;
        }
        n
    }

    /// The vectors stored for a note, ready for [`VectorIndex::upsert`]: one
    /// per chunk of about [`CHUNK_TOKENS`] tokens (a short note has one), back
    /// to back. Every chunk vector mixes in the note's title and folder, so a
    /// paragraph is found both by what it says and by what the note is about.
    ///
    /// `title` and `folder` come from [`NoteMeta`]; `plain_body` is
    /// [`note::plain_text`](crate::note::plain_text) of the note's body.
    /// Never call this for password-locked notes (see [`may_embed`]).
    pub fn embed_note(&self, title: &str, folder: &str, plain_body: &str) -> Vec<f32> {
        let mut ids = Vec::new();
        self.tokenizer.encode(title, &mut ids);
        // "Work/Meetings" -> "Work Meetings" (the slash isn't worth a token).
        self.tokenizer.encode(&folder.replace('/', " "), &mut ids);
        let mut context = vec![0.0; self.dim];
        self.add_tokens(&ids, 1.0, &mut context);
        normalize(&mut context);

        let mut out = Vec::new();
        for chunk in self.chunks(plain_body) {
            let mut v = vec![0.0; self.dim];
            self.add_tokens(&chunk, 1.0, &mut v);
            normalize(&mut v);
            for (x, c) in v.iter_mut().zip(&context) {
                *x = (1.0 - TITLE_MIX) * *x + TITLE_MIX * c;
            }
            normalize(&mut v);
            out.extend_from_slice(&v);
        }
        if out.is_empty() {
            // Nothing but the title (or nothing at all).
            out = context;
        }
        out
    }

    /// Splits plain text into chunks of known token ids: consecutive lines
    /// up to [`CHUNK_TOKENS`] tokens; a longer line (paragraph) is cut into
    /// even pieces; a short tail joins the chunk before it. At most [`MAX_CHUNKS`].
    fn chunks(&self, plain: &str) -> Vec<Vec<u32>> {
        let unk = self.tokenizer.unk_id();
        let mut chunks: Vec<Vec<u32>> = Vec::new();
        let mut cur: Vec<u32> = Vec::new();
        let mut ids = Vec::new();
        // Don't tokenize megabytes only to throw them away.
        let plain = truncate_chars(plain, MAX_CHUNKS * CHUNK_TOKENS * 16);
        for line in plain.lines() {
            if chunks.len() >= MAX_CHUNKS {
                break;
            }
            ids.clear();
            self.tokenizer.encode(line, &mut ids);
            ids.retain(|&id| id != unk);
            if cur.len() + ids.len() <= CHUNK_TOKENS {
                cur.extend_from_slice(&ids);
                continue;
            }
            if !cur.is_empty() {
                chunks.push(std::mem::take(&mut cur));
            }
            if ids.len() <= CHUNK_TOKENS {
                cur.extend_from_slice(&ids);
            } else {
                let pieces = ids.len().div_ceil(CHUNK_TOKENS);
                chunks.extend(ids.chunks(ids.len().div_ceil(pieces)).map(<[u32]>::to_vec));
            }
        }
        if !cur.is_empty() {
            match chunks.last_mut() {
                Some(last) if cur.len() < CHUNK_TOKENS / 4 => last.extend_from_slice(&cur),
                _ => chunks.push(cur),
            }
        }
        chunks.truncate(MAX_CHUNKS);
        chunks
    }
}

/// Target size of a note chunk, in tokens (about a paragraph, 45 words).
/// Measured on the sample notes: 48–64 ranks best; 200+ blurs topics together.
pub const CHUNK_TOKENS: usize = 64;
/// Chunks per note at most (≈ 1,500 words; the rest of a longer note isn't embedded).
pub const MAX_CHUNKS: usize = 32;
/// Share of the title + folder in each chunk vector.
const TITLE_MIX: f32 = 0.3;
/// Hits scoring below this are rarely related to the query. On the sample
/// notes it keeps 31 of 34 right answers and 3.5% of unrelated notes.
pub const MIN_SCORE: f32 = 0.3;

/// The content hash to give [`VectorIndex::needs_update`] / [`VectorIndex::upsert`]:
/// changes when the note's file or its folder changes.
pub fn content_key(meta: &NoteMeta) -> String {
    format!("{}:{}", meta.hash, meta.folder)
}

/// Whether a note may be embedded. Password-locked notes never are: vectors
/// reveal what a note is about, so their text must stay out of the index
/// (and their vectors must be removed when a note gets locked).
///
/// `markdown_body` is the body as stored in the file (`NoteDoc::body`).
pub fn may_embed(meta: &NoteMeta, markdown_body: &str) -> bool {
    // Locked notes are never embedded (the body check is a safety net).
    !meta.locked && !is_locked_body(markdown_body)
}

/// Safety net for [`may_embed`]: a locked note's file body is a
/// `~~~notter-locked` block of encrypted text.
pub fn is_locked_body(markdown_body: &str) -> bool {
    markdown_body
        .lines()
        .any(|l| l.trim_start().starts_with("~~~notter-locked"))
}

fn normalize(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-12 {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
}

fn truncate_chars(s: &str, max: usize) -> &str {
    s.char_indices().nth(max).map_or(s, |(i, _)| &s[..i])
}

#[cfg(test)]
mod tests {
    use super::safetensors::tests::{f32_bytes, write};
    use super::wordpiece::tests::tiny_tokenizer_json;
    use super::*;
    use std::io::Cursor;

    const DIM: usize = 4;

    /// Row `i` of the tiny model: a distinct direction per token.
    fn row(i: usize) -> [f32; DIM] {
        let mut r = [0.1; DIM];
        r[i % DIM] = 1.0 + i as f32;
        r
    }

    fn tiny_model(dtype: &str) -> Model {
        let rows = 35; // tokens in tiny_tokenizer_json
        let flat: Vec<f32> = (0..rows).flat_map(row).collect();
        let bytes = match dtype {
            "F32" => f32_bytes(&flat),
            _ => flat
                .iter()
                .flat_map(|&x| f32_to_f16_bits(x).to_le_bytes())
                .collect(),
        };
        let st = write(&[("embeddings", dtype, vec![rows, DIM], bytes)]);
        Model::from_parts(tiny_tokenizer_json().as_bytes(), Cursor::new(st), None).unwrap()
    }

    /// Only for exact small values (test data).
    fn f32_to_f16_bits(x: f32) -> u16 {
        let bits = x.to_bits();
        let sign = ((bits >> 16) & 0x8000) as u16;
        let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
        let mant = ((bits >> 13) & 0x3ff) as u16;
        sign | ((exp as u16) << 10) | mant
    }

    fn mean_normalized(ids: &[usize]) -> Vec<f32> {
        let mut v = [0.0; DIM];
        for &i in ids {
            for (s, x) in v.iter_mut().zip(row(i)) {
                *s += x;
            }
        }
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter().map(|x| x / n).collect()
    }

    fn close(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    #[test]
    fn embed_is_normalized_mean_of_known_tokens() {
        for dtype in ["F32", "F16"] {
            let m = tiny_model(dtype);
            assert_eq!(m.dim(), DIM);
            // "the café, playing" -> the(11) cafe(12) ,(6) play(13) ##ing(14); "xyz" -> [UNK], ignored.
            let v = m.embed("The café, playing xyz");
            assert!(
                close(&v, &mean_normalized(&[11, 12, 6, 13, 14])),
                "{dtype}: {v:?}"
            );
            let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!((norm - 1.0).abs() < 1e-5);
            // Nothing known -> zeros.
            assert_eq!(m.embed("xyz qqq"), vec![0.0; DIM]);
            assert_eq!(m.embed(""), vec![0.0; DIM]);
        }
    }

    #[test]
    fn embed_truncates_like_model2vec() {
        let mut m = tiny_model("F32");
        m.max_tokens = Some(2);
        // Only the first 2 tokens count (unknown ones are counted before being dropped).
        assert!(close(
            &m.embed("the cafe hotel"),
            &mean_normalized(&[11, 12])
        ));
        assert!(close(&m.embed("xyz cafe hotel"), &mean_normalized(&[12])));
    }

    #[test]
    fn weights_and_mapping_are_applied() {
        let rows = 35;
        let flat: Vec<f32> = (0..rows).flat_map(row).collect();
        let mut weights = vec![1.0f32; rows];
        weights[11] = 0.0; // "the" doesn't count
        // Every token uses the row after it (wrapping).
        let mapping: Vec<u8> = (0..rows as i64)
            .flat_map(|i| ((i + 1) % rows as i64).to_le_bytes())
            .collect();
        let st = write(&[
            ("embeddings", "F32", vec![rows, DIM], f32_bytes(&flat)),
            ("weights", "F32", vec![rows], f32_bytes(&weights)),
            ("mapping", "I64", vec![rows], mapping),
        ]);
        let m = Model::from_parts(
            tiny_tokenizer_json().as_bytes(),
            Cursor::new(st),
            Some(b"{}"),
        )
        .unwrap();
        assert!(close(
            &m.embed("the cafe hotel"),
            &mean_normalized(&[13, 24])
        ));
    }

    #[test]
    fn rejects_mismatched_files() {
        // Fewer rows than tokens.
        let st = write(&[(
            "embeddings",
            "F32",
            vec![3, DIM],
            f32_bytes(&[0.5; 3 * DIM]),
        )]);
        assert!(
            Model::from_parts(tiny_tokenizer_json().as_bytes(), Cursor::new(st), None).is_err()
        );
        let st = write(&[("other", "F32", vec![1], f32_bytes(&[0.5]))]);
        assert!(
            Model::from_parts(tiny_tokenizer_json().as_bytes(), Cursor::new(st), None).is_err()
        );
    }

    /// `n` known tokens (n a multiple of 5).
    fn words(n: usize) -> String {
        "the cafe hotel flight trip ".repeat(n / 5)
    }

    #[test]
    fn chunking() {
        let m = tiny_model("F32");
        let sizes = |text: &str| m.chunks(text).iter().map(Vec::len).collect::<Vec<_>>();
        // Short lines are grouped up to CHUNK_TOKENS.
        let ten = words(10);
        assert_eq!(sizes(&format!("{ten}\n{ten}\n{ten}\n")), vec![30]);
        let forty = words(40);
        assert_eq!(
            sizes(&format!("{forty}\n{forty}\n{forty}\n")),
            vec![40, 40, 40]
        );
        // A long paragraph is cut into even pieces.
        assert_eq!(sizes(&words(150)), vec![50, 50, 50]);
        // A short tail joins the chunk before it.
        assert_eq!(sizes(&format!("{}\n{}\n", words(60), words(10))), vec![70]);
        assert_eq!(
            sizes(&format!("{}\n{}\n", words(60), words(20))),
            vec![60, 20]
        );
        // Unknown words don't count.
        assert_eq!(sizes("xyz qqq\n\n"), Vec::<usize>::new());
        // At most MAX_CHUNKS, however long the note.
        assert_eq!(
            m.chunks(&format!("{}\n", words(60)).repeat(100)).len(),
            MAX_CHUNKS
        );
        assert_eq!(m.chunks(&words(5000)).len(), MAX_CHUNKS);
    }

    #[test]
    fn note_vectors_mix_in_title_and_folder() {
        let m = tiny_model("F32");
        let unit = |v: [f32; DIM]| -> Vec<f32> { mean_normalized_rows(&[v]) };
        // A short note: one vector = 0.7 * body + 0.3 * (title + folder), normalized.
        let v = m.embed_note("cafe", "Trip", "hotel");
        let (body, ctx) = (unit(row(23)), mean_normalized(&[12, 19]));
        let mixed: Vec<f32> = body
            .iter()
            .zip(&ctx)
            .map(|(b, c)| 0.7 * b + 0.3 * c)
            .collect();
        assert!(close(
            &v,
            &mean_normalized_rows(&[mixed.try_into().unwrap()])
        ));
        // "Work/Trip" counts the folder's words, not the slash.
        assert_eq!(
            m.embed_note("cafe", "the/Trip", "hotel"),
            m.embed_note("cafe", "the Trip", "hotel")
        );
        // One normalized vector per chunk.
        let v = m.embed_note("Lisbon", "", &words(150));
        assert_eq!(v.len(), 3 * DIM);
        for c in v.chunks(DIM) {
            let n: f32 = c.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!((n - 1.0).abs() < 1e-5);
        }
        // Nothing but a title: its vector. Nothing at all: zeros.
        assert!(close(&m.embed_note("cafe", "", ""), &unit(row(12))));
        assert_eq!(m.embed_note("", "", ""), vec![0.0; DIM]);
    }

    fn mean_normalized_rows(rows: &[[f32; DIM]]) -> Vec<f32> {
        let mut v = [0.0; DIM];
        for r in rows {
            for (s, x) in v.iter_mut().zip(r) {
                *s += x;
            }
        }
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter().map(|x| x / n).collect()
    }

    #[test]
    fn locked_notes_are_never_embedded() {
        let meta = NoteMeta {
            id: "a".into(),
            path: "a.md".into(),
            folder: String::new(),
            title: "Secret".into(),
            preview: String::new(),
            created: 0,
            updated: 0,
            pinned: false,
            deleted: None,
            math: None,
            locked: false,
            flags: 0,
            mtime: 0,
            size: 0,
            hash: String::new(),
        };
        assert!(may_embed(&meta, "# Secret\n\nplain text"));
        assert!(!may_embed(
            &NoteMeta {
                locked: true,
                ..meta.clone()
            },
            "# Secret\n\nplain text"
        ));
        assert!(!may_embed(
            &meta,
            "# Secret\n\n~~~notter-locked\nQUJD\n~~~\n"
        ));
        // Moving a note to another folder changes its content key (re-embed).
        let moved = NoteMeta {
            folder: "Work".into(),
            ..meta.clone()
        };
        assert_ne!(content_key(&meta), content_key(&moved));
    }

    #[test]
    fn model_file_checks() {
        let f = ModelFile {
            name: "x.bin",
            url: "",
            size: 3,
            blake3: "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85",
            sha256: "",
        };
        assert!(f.verify(b"abc").is_ok());
        assert!(f.verify(b"abd").is_err());
        assert!(f.verify(b"abcd").is_err());
        for f in MODEL_FILES {
            assert!(f.url.contains(MODEL_REVISION) && f.url.ends_with(f.name));
            assert!(MODEL_ID.ends_with(MODEL_REVISION) && MODEL_ID.starts_with(MODEL_REPO));
        }
    }
}
