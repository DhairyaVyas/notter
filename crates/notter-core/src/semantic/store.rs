//! The vector index: note id → content hash + one or more vectors (one per
//! chunk of the note), kept in memory for searching and persisted in a small
//! SQLite file so the app doesn't re-embed everything at each start.
//!
//! Vectors are stored as 8-bit integers with one scale per vector (a quarter
//! of the size of `f32`): scores stay within ~0.003 of the exact cosine and
//! rankings are unchanged on the sample notes. 10,000 typical notes (~32,000
//! chunks) take ~8.5 MB in memory and ~10 MB on disk; searching them all
//! takes a few milliseconds.
//!
//! Like the search index it is only a cache: it is wiped automatically when
//! the model, the vector size or the note recipe changes, and can be deleted
//! at any time.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{Error, Result};

/// Storage layout + note recipe version ([`super::Model::embed_note`]).
/// Bump it when either changes so old vectors are thrown away.
pub(crate) const SCHEMA: &str = "1";

/// One search result: a note and its cosine similarity to the query
/// (about -1..1; higher is closer).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SemanticHit {
    pub id: String,
    pub score: f32,
}

struct Entry {
    id: String,
    hash: String,
    /// One scale per chunk vector.
    scales: Vec<f32>,
    /// `scales.len() * dim` quantized components: component ≈ value * scale.
    values: Vec<i8>,
}

pub struct VectorIndex {
    conn: Connection,
    dim: usize,
    entries: Vec<Entry>,
    by_id: HashMap<String, usize>,
}

impl VectorIndex {
    /// Opens (or creates) the vector index at `path` and loads it into memory.
    /// Vectors made by another model (`model_id`), of another size (`dim`) or
    /// by an older version of this code are dropped.
    pub fn open(path: &Path, model_id: &str, dim: usize) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        match Connection::open(path)
            .map_err(Error::from)
            .and_then(|c| Self::init(c, model_id, dim))
        {
            Ok(v) => Ok(v),
            Err(_) => {
                // A corrupt cache is simply rebuilt.
                for suffix in ["", "-wal", "-shm"] {
                    let mut p = path.as_os_str().to_owned();
                    p.push(suffix);
                    let _ = std::fs::remove_file(p);
                }
                Self::init(Connection::open(path)?, model_id, dim)
            }
        }
    }

    /// An index that lives only in memory (tests, tools).
    pub fn open_in_memory(model_id: &str, dim: usize) -> Result<Self> {
        Self::init(Connection::open_in_memory()?, model_id, dim)
    }

    fn init(conn: Connection, model_id: &str, dim: usize) -> Result<Self> {
        if dim == 0 {
            return Err(Error::Invalid("vector size can't be 0".into()));
        }
        // secure_delete: the vectors of a note that got locked (they hint at
        // what it says) are overwritten with zeros when removed.
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA secure_delete=ON;
             CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        let get = |k: &str| -> Result<Option<String>> {
            Ok(conn
                .query_row("SELECT value FROM meta WHERE key=?1", [k], |r| r.get(0))
                .optional()?)
        };
        let dim_s = dim.to_string();
        let same = get("schema")?.as_deref() == Some(SCHEMA)
            && get("model")?.as_deref() == Some(model_id)
            && get("dim")?.as_deref() == Some(dim_s.as_str());
        if !same {
            conn.execute_batch("DROP TABLE IF EXISTS vectors;")?;
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS vectors(
                id TEXT PRIMARY KEY,
                hash TEXT NOT NULL,
                data BLOB NOT NULL
             );",
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES ('schema', ?1), ('model', ?2), ('dim', ?3)",
            params![SCHEMA, model_id, dim_s],
        )?;

        let mut index = Self {
            conn,
            dim,
            entries: Vec::new(),
            by_id: HashMap::new(),
        };
        let mut broken = Vec::new();
        {
            let mut stmt = index.conn.prepare("SELECT id, hash, data FROM vectors")?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let id: String = r.get(0)?;
                let hash: String = r.get(1)?;
                let decoded = match r.get_ref(2)? {
                    rusqlite::types::ValueRef::Blob(b) => decode(b, dim),
                    _ => None,
                };
                match decoded {
                    Some((scales, values)) => {
                        index.by_id.insert(id.clone(), index.entries.len());
                        index.entries.push(Entry {
                            id,
                            hash,
                            scales,
                            values,
                        });
                    }
                    None => broken.push(id),
                }
            }
        }
        for id in broken {
            index
                .conn
                .execute("DELETE FROM vectors WHERE id=?1", [id])?;
        }
        Ok(index)
    }

    /// Vector size this index was opened with.
    pub fn dim(&self) -> usize {
        self.dim
    }

    /// Number of notes with vectors.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of vectors (chunks) over all notes; memory use is about
    /// `vector_count * (dim + 4)` bytes.
    pub fn vector_count(&self) -> usize {
        self.entries.iter().map(|e| e.scales.len()).sum()
    }

    /// Ids of all notes with vectors (e.g. to drop notes that no longer exist).
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.id.as_str())
    }

    /// True when the note has no vectors yet or they were made from other content.
    pub fn needs_update(&self, id: &str, content_hash: &str) -> bool {
        self.by_id
            .get(id)
            .is_none_or(|&i| self.entries[i].hash != content_hash)
    }

    /// Starts a transaction: use around many upserts/removes (first indexing).
    pub fn begin(&self) -> Result<()> {
        self.conn.execute_batch("BEGIN")?;
        Ok(())
    }

    pub fn commit(&self) -> Result<()> {
        self.conn.execute_batch("COMMIT")?;
        Ok(())
    }

    /// Stores a note's vectors: `vectors` holds one or more L2-normalized
    /// vectors of [`dim`](Self::dim) floats back to back (from
    /// [`super::Model::embed_note`]).
    pub fn upsert(&mut self, id: &str, content_hash: &str, vectors: &[f32]) -> Result<()> {
        if vectors.is_empty() || !vectors.len().is_multiple_of(self.dim) {
            return Err(Error::Invalid(format!(
                "expected a multiple of {} floats, got {}",
                self.dim,
                vectors.len()
            )));
        }
        let (scales, values) = quantize(vectors, self.dim);
        self.conn
            .prepare_cached(
                "INSERT INTO vectors(id, hash, data) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET hash=excluded.hash, data=excluded.data",
            )?
            .execute(params![
                id,
                content_hash,
                encode(&scales, &values, self.dim)
            ])?;
        let entry = Entry {
            id: id.to_string(),
            hash: content_hash.to_string(),
            scales,
            values,
        };
        match self.by_id.get(id) {
            Some(&i) => self.entries[i] = entry,
            None => {
                self.by_id.insert(id.to_string(), self.entries.len());
                self.entries.push(entry);
            }
        }
        Ok(())
    }

    /// Forgets a note (deleted, or became password-locked).
    pub fn remove(&mut self, id: &str) -> Result<()> {
        let Some(i) = self.by_id.remove(id) else {
            return Ok(());
        };
        self.conn
            .prepare_cached("DELETE FROM vectors WHERE id=?1")?
            .execute([id])?;
        self.entries.swap_remove(i);
        if let Some(moved) = self.entries.get(i) {
            self.by_id.insert(moved.id.clone(), i);
        }
        Ok(())
    }

    /// Removes every note for which `keep` returns false. Returns their ids.
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) -> Result<Vec<String>> {
        let gone: Vec<String> = self
            .entries
            .iter()
            .filter(|e| !keep(&e.id))
            .map(|e| e.id.clone())
            .collect();
        for id in &gone {
            self.remove(id)?;
        }
        Ok(gone)
    }

    /// The `limit` notes closest to `query` (a normalized vector from
    /// [`super::Model::embed`]), best first. A note's score is that of its
    /// best-matching chunk.
    pub fn search(&self, query: &[f32], limit: usize) -> Vec<SemanticHit> {
        self.search_where(query, limit, |_| true)
    }

    /// Like [`search`](Self::search), but only among the notes `keep` accepts
    /// (the open folder or tag), so notes elsewhere can't crowd them out.
    pub fn search_where(
        &self,
        query: &[f32],
        limit: usize,
        keep: impl Fn(&str) -> bool,
    ) -> Vec<SemanticHit> {
        if query.len() != self.dim || limit == 0 {
            return Vec::new();
        }
        let mut scored: Vec<(f32, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| keep(&e.id))
            .map(|(i, e)| {
                let best = e
                    .values
                    .chunks_exact(self.dim)
                    .zip(&e.scales)
                    .map(|(v, &s)| dot_i8(query, v) * s)
                    .fold(f32::NEG_INFINITY, f32::max);
                (best, i)
            })
            .collect();
        let by_score = |a: &(f32, usize), b: &(f32, usize)| b.0.total_cmp(&a.0);
        if scored.len() > limit {
            scored.select_nth_unstable_by(limit - 1, by_score);
            scored.truncate(limit);
        }
        scored.sort_unstable_by(by_score);
        scored
            .into_iter()
            .map(|(score, i)| SemanticHit {
                id: self.entries[i].id.clone(),
                score,
            })
            .collect()
    }
}

/// Each vector → (scale, components as i8): value ≈ i8 * scale, with the
/// largest component mapped to ±127.
fn quantize(vectors: &[f32], dim: usize) -> (Vec<f32>, Vec<i8>) {
    let mut scales = Vec::with_capacity(vectors.len() / dim);
    let mut values = Vec::with_capacity(vectors.len());
    for v in vectors.chunks_exact(dim) {
        let max = v.iter().fold(0f32, |m, x| m.max(x.abs()));
        let scale = if max > 0.0 && max.is_finite() {
            max / 127.0
        } else {
            0.0
        };
        scales.push(scale);
        values.extend(v.iter().map(|&x| {
            if scale == 0.0 {
                0
            } else {
                (x / scale).round().clamp(-127.0, 127.0) as i8
            }
        }));
    }
    (scales, values)
}

/// Blob layout, per vector: scale (f32, little-endian) then `dim` i8 values.
fn encode(scales: &[f32], values: &[i8], dim: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(scales.len() * (4 + dim));
    for (s, v) in scales.iter().zip(values.chunks_exact(dim)) {
        out.extend_from_slice(&s.to_le_bytes());
        out.extend(v.iter().map(|&x| x as u8));
    }
    out
}

fn decode(blob: &[u8], dim: usize) -> Option<(Vec<f32>, Vec<i8>)> {
    let record = 4 + dim;
    if blob.is_empty() || !blob.len().is_multiple_of(record) {
        return None;
    }
    let mut scales = Vec::with_capacity(blob.len() / record);
    let mut values = Vec::with_capacity(blob.len() / record * dim);
    for r in blob.chunks_exact(record) {
        scales.push(f32::from_le_bytes(r[..4].try_into().expect("4 bytes")));
        values.extend(r[4..].iter().map(|&b| b as i8));
    }
    Some((scales, values))
}

/// Dot product of a float vector with a quantized one, written so the
/// compiler vectorizes it (8 independent sums).
fn dot_i8(a: &[f32], b: &[i8]) -> f32 {
    let (ac, ar) = a.as_chunks::<8>();
    let (bc, br) = b.as_chunks::<8>();
    let mut acc = [0f32; 8];
    for (x, y) in ac.iter().zip(bc) {
        for k in 0..8 {
            acc[k] += x[k] * f32::from(y[k]);
        }
    }
    let tail: f32 = ar.iter().zip(br).map(|(x, &y)| x * f32::from(y)).sum();
    acc.iter().sum::<f32>() + tail
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(v: &[f32]) -> Vec<f32> {
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter().map(|x| x / n).collect()
    }

    fn ids(hits: &[SemanticHit]) -> Vec<&str> {
        hits.iter().map(|h| h.id.as_str()).collect()
    }

    #[test]
    fn quantized_dot_is_close_to_exact() {
        let dim = 19;
        let a = unit(&(0..dim).map(|i| (i as f32 * 0.7).cos()).collect::<Vec<_>>());
        let b = unit(&(0..dim).map(|i| (i as f32 * 1.3).sin()).collect::<Vec<_>>());
        let exact: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
        let (s, v) = quantize(&b, dim);
        assert!((dot_i8(&a, &v) * s[0] - exact).abs() < 0.005);
        // Round trip through the blob format.
        let (s2, v2) = decode(&encode(&s, &v, dim), dim).unwrap();
        assert_eq!((s2, v2), (s, v));
        assert!(decode(&[1, 2, 3], dim).is_none());
        // A zero vector stays zero.
        let (s, v) = quantize(&[0.0; 4], 4);
        assert_eq!((s, v), (vec![0.0], vec![0; 4]));
    }

    #[test]
    fn search_orders_by_best_chunk() {
        let mut idx = VectorIndex::open_in_memory("m", 3).unwrap();
        idx.upsert("x", "h1", &unit(&[1.0, 0.0, 0.0])).unwrap();
        idx.upsert("y", "h1", &unit(&[0.6, 0.8, 0.0])).unwrap();
        // Two chunks: the second one points exactly at the query.
        let mut two = unit(&[0.0, 0.0, 1.0]);
        two.extend(unit(&[0.0, 1.0, 0.0]));
        idx.upsert("z", "h1", &two).unwrap();
        assert_eq!(idx.vector_count(), 4);
        let q = unit(&[0.0, 1.0, 0.0]);
        let hits = idx.search(&q, 10);
        assert_eq!(ids(&hits), vec!["z", "y", "x"]);
        assert!((hits[0].score - 1.0).abs() < 0.01);
        assert!((hits[1].score - 0.8).abs() < 0.01);
        assert!(hits[2].score.abs() < 0.01);
        assert_eq!(ids(&idx.search(&q, 2)), vec!["z", "y"]);
        assert!(idx.search(&q, 0).is_empty());
        assert!(idx.search(&[1.0, 0.0], 5).is_empty()); // wrong size
        assert!(idx.upsert("bad", "h", &[1.0, 2.0]).is_err());
        assert!(idx.upsert("bad", "h", &[]).is_err());
        // Only some notes (the open folder): the best of those, even when
        // better ones elsewhere would fill the limit.
        assert_eq!(ids(&idx.search_where(&q, 1, |id| id != "z")), vec!["y"]);
        assert_eq!(ids(&idx.search_where(&q, 5, |id| id == "x")), vec!["x"]);
        assert!(idx.search_where(&q, 5, |_| false).is_empty());
    }

    #[test]
    fn update_remove_and_needs_update() {
        let mut idx = VectorIndex::open_in_memory("m", 2).unwrap();
        assert!(idx.needs_update("a", "h1"));
        idx.upsert("a", "h1", &[1.0, 0.0]).unwrap();
        idx.upsert("b", "h1", &[0.0, 1.0]).unwrap();
        idx.upsert("c", "h1", &unit(&[0.7, 0.7])).unwrap();
        assert!(!idx.needs_update("a", "h1"));
        assert!(idx.needs_update("a", "h2"));
        idx.upsert("a", "h2", &[0.0, 1.0]).unwrap();
        assert!(!idx.needs_update("a", "h2"));
        assert_eq!(idx.len(), 3);
        idx.remove("a").unwrap(); // swap_remove moves "c" into a's slot
        idx.remove("nope").unwrap();
        assert_eq!(idx.len(), 2);
        assert!(idx.needs_update("a", "h2"));
        assert!(!idx.needs_update("c", "h1"));
        assert_eq!(ids(&idx.search(&[1.0, 0.0], 5)), vec!["c", "b"]);
        let gone = idx.retain(|id| id != "b").unwrap();
        assert_eq!(gone, vec!["b".to_string()]);
        assert_eq!(idx.ids().collect::<Vec<_>>(), vec!["c"]);
    }

    #[test]
    fn persists_and_resets_on_model_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vectors.sqlite");
        {
            let mut idx = VectorIndex::open(&path, "model-a", 2).unwrap();
            idx.begin().unwrap();
            idx.upsert("a", "h1", &[1.0, 0.0, 0.0, 1.0]).unwrap();
            idx.upsert("b", "h2", &[0.0, 1.0]).unwrap();
            idx.commit().unwrap();
            idx.remove("b").unwrap();
        }
        {
            let idx = VectorIndex::open(&path, "model-a", 2).unwrap();
            assert_eq!(idx.len(), 1);
            assert!(!idx.needs_update("a", "h1"));
            let hits = idx.search(&[0.0, 1.0], 5);
            assert_eq!(ids(&hits), vec!["a"]);
            assert!((hits[0].score - 1.0).abs() < 0.01); // second chunk survived the round trip
        }
        // Another model, or another vector size: start over.
        assert!(VectorIndex::open(&path, "model-b", 2).unwrap().is_empty());
        let mut idx = VectorIndex::open(&path, "model-b", 2).unwrap();
        idx.upsert("a", "h1", &[1.0, 0.0]).unwrap();
        drop(idx);
        assert!(VectorIndex::open(&path, "model-b", 3).unwrap().is_empty());
    }

    #[test]
    fn corrupt_file_is_rebuilt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vectors.sqlite");
        std::fs::write(&path, b"this is not a database, just some junk bytes....").unwrap();
        let mut idx = VectorIndex::open(&path, "m", 2).unwrap();
        idx.upsert("a", "h", &[1.0, 0.0]).unwrap();
        assert_eq!(idx.len(), 1);
    }
}
