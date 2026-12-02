//! Minimal reader for the safetensors format: an 8-byte little-endian header
//! length, a JSON header `{name: {dtype, shape, data_offsets: [start, end]}}`
//! and then the raw little-endian tensor data. Only what Model2Vec files use.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

use serde::Deserialize;

use crate::{Error, Result};

/// Refuse absurd headers (a real one is a few hundred bytes).
const MAX_HEADER: u64 = 1 << 20;

/// One header entry. Everything defaults so the `__metadata__` entry (a map
/// of strings) parses too; it is dropped afterwards.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct TensorInfo {
    pub dtype: String,
    pub shape: Vec<usize>,
    data_offsets: [u64; 2],
}

pub(crate) struct SafeTensors<R> {
    reader: R,
    /// File offset where tensor data starts.
    base: u64,
    len: u64,
    tensors: HashMap<String, TensorInfo>,
}

fn bad(msg: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("model.safetensors: {msg}"))
}

impl<R: Read + Seek> SafeTensors<R> {
    pub(crate) fn open(mut reader: R) -> Result<Self> {
        let len = reader.seek(SeekFrom::End(0))?;
        reader.seek(SeekFrom::Start(0))?;
        let mut n = [0u8; 8];
        reader
            .read_exact(&mut n)
            .map_err(|_| bad("file too short"))?;
        let n = u64::from_le_bytes(n);
        if n > MAX_HEADER || n > len.saturating_sub(8) {
            return Err(bad("bad header length"));
        }
        let mut header = vec![0u8; n as usize];
        reader.read_exact(&mut header)?;
        let mut tensors: HashMap<String, TensorInfo> =
            serde_json::from_slice(&header).map_err(|e| bad(format!("bad header ({e})")))?;
        tensors.remove("__metadata__");
        Ok(Self {
            reader,
            base: 8 + n,
            len,
            tensors,
        })
    }

    pub(crate) fn info(&self, name: &str) -> Option<&TensorInfo> {
        self.tensors.get(name)
    }

    /// Reads a tensor as `f32` (F32, F16, BF16 and F64 are converted).
    pub(crate) fn read_f32(&mut self, name: &str) -> Result<Vec<f32>> {
        let info = self
            .tensors
            .get(name)
            .ok_or_else(|| bad(format!("no tensor {name}")))?;
        let size = match info.dtype.as_str() {
            "F32" => 4,
            "F16" | "BF16" => 2,
            "F64" => 8,
            other => return Err(bad(format!("{name}: unsupported dtype {other}"))),
        };
        let dtype = info.dtype.clone();
        let mut out = Vec::new();
        self.read_raw(name, size, |chunk| {
            out.extend(chunk.chunks_exact(size).map(|b| match dtype.as_str() {
                "F32" => f32::from_le_bytes(b.try_into().expect("4 bytes")),
                "F16" => f16_to_f32(u16::from_le_bytes(b.try_into().expect("2 bytes"))),
                "BF16" => f32::from_bits(
                    u32::from(u16::from_le_bytes(b.try_into().expect("2 bytes"))) << 16,
                ),
                _ => f64::from_le_bytes(b.try_into().expect("8 bytes")) as f32,
            }))
        })?;
        Ok(out)
    }

    /// Reads an integer tensor (I32 / I64 / U32 / U64) as indices.
    pub(crate) fn read_indices(&mut self, name: &str) -> Result<Vec<u32>> {
        let info = self
            .tensors
            .get(name)
            .ok_or_else(|| bad(format!("no tensor {name}")))?;
        let (size, signed) = match info.dtype.as_str() {
            "I32" => (4, true),
            "U32" => (4, false),
            "I64" => (8, true),
            "U64" => (8, false),
            other => return Err(bad(format!("{name}: unsupported dtype {other}"))),
        };
        let mut out = Vec::new();
        let mut ok = true;
        self.read_raw(name, size, |chunk| {
            for b in chunk.chunks_exact(size) {
                let v: i128 = match (size, signed) {
                    (4, true) => i32::from_le_bytes(b.try_into().expect("4")).into(),
                    (4, false) => u32::from_le_bytes(b.try_into().expect("4")).into(),
                    (_, true) => i64::from_le_bytes(b.try_into().expect("8")).into(),
                    (_, false) => u64::from_le_bytes(b.try_into().expect("8")).into(),
                };
                match u32::try_from(v) {
                    Ok(v) => out.push(v),
                    Err(_) => ok = false,
                }
            }
        })?;
        if !ok {
            return Err(bad(format!("{name}: index out of range")));
        }
        Ok(out)
    }

    /// Streams a tensor's bytes in chunks (whole elements) to `f`.
    fn read_raw(&mut self, name: &str, elem: usize, mut f: impl FnMut(&[u8])) -> Result<()> {
        let info = &self.tensors[name];
        let [start, end] = info.data_offsets;
        // Checked: a crafted header could make these overflow (wrapping around
        // in release builds, a panic in debug builds).
        let expected = info
            .shape
            .iter()
            .try_fold(1u64, |n, &d| n.checked_mul(d as u64))
            .and_then(|count| count.checked_mul(elem as u64));
        let fits = self.base.checked_add(end).is_some_and(|e| e <= self.len);
        if start > end || Some(end - start) != expected || !fits {
            return Err(bad(format!("{name}: size doesn't match its shape")));
        }
        self.reader.seek(SeekFrom::Start(self.base + start))?;
        let mut left = (end - start) as usize;
        let mut buf = vec![0u8; (64 * 1024 / elem).max(1) * elem];
        while left > 0 {
            let n = left.min(buf.len());
            self.reader.read_exact(&mut buf[..n])?;
            f(&buf[..n]);
            left -= n;
        }
        Ok(())
    }
}

/// IEEE 754 half precision to single precision (exact).
pub(crate) fn f16_to_f32(h: u16) -> f32 {
    let sign = u32::from(h >> 15) << 31;
    let exp = u32::from((h >> 10) & 0x1f);
    let mant = u32::from(h & 0x3ff);
    let bits = match (exp, mant) {
        (0, 0) => sign,
        (0, _) => {
            // Subnormal: shift the mantissa up until it is normalized.
            let mut e = 127 - 15 + 1;
            let mut m = mant;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            sign | (e << 23) | ((m & 0x3ff) << 13)
        }
        (0x1f, _) => sign | 0x7f80_0000 | (mant << 13),
        _ => sign | ((exp + 127 - 15) << 23) | (mant << 13),
    };
    f32::from_bits(bits)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;

    /// Writes a safetensors file: (name, dtype, shape, raw little-endian bytes).
    pub(crate) fn write(tensors: &[(&str, &str, Vec<usize>, Vec<u8>)]) -> Vec<u8> {
        let mut header = serde_json::Map::new();
        header.insert("__metadata__".into(), serde_json::json!({"format": "pt"}));
        let mut data = Vec::new();
        for (name, dtype, shape, bytes) in tensors {
            let start = data.len();
            data.extend_from_slice(bytes);
            header.insert(
                (*name).into(),
                serde_json::json!({"dtype": dtype, "shape": shape, "data_offsets": [start, data.len()]}),
            );
        }
        let header = serde_json::to_vec(&header).unwrap();
        let mut out = (header.len() as u64).to_le_bytes().to_vec();
        out.extend_from_slice(&header);
        out.extend_from_slice(&data);
        out
    }

    pub(crate) fn f32_bytes(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    #[test]
    fn half_precision() {
        assert_eq!(f16_to_f32(0x3C00), 1.0);
        assert_eq!(f16_to_f32(0xC000), -2.0);
        assert_eq!(f16_to_f32(0x7BFF), 65504.0);
        assert_eq!(f16_to_f32(0x3555), 0.333_251_95);
        assert_eq!(f16_to_f32(0x0001), 2f32.powi(-24)); // smallest subnormal
        assert_eq!(f16_to_f32(0x03FF), 1023.0 * 2f32.powi(-24)); // largest subnormal
        assert_eq!(f16_to_f32(0x8000).to_bits(), (-0.0f32).to_bits());
        assert_eq!(f16_to_f32(0x7C00), f32::INFINITY);
        assert!(f16_to_f32(0x7E00).is_nan());
    }

    #[test]
    fn reads_f32_f16_and_indices() {
        let f16: Vec<u8> = [0x3C00u16, 0xC000, 0x3800, 0x0000]
            .iter()
            .flat_map(|h| h.to_le_bytes())
            .collect();
        let file = write(&[
            ("a", "F32", vec![2, 2], f32_bytes(&[1.0, 2.0, 3.0, -4.5])),
            ("b", "F16", vec![2, 2], f16),
            (
                "m",
                "I64",
                vec![3],
                [2i64, 0, 1].iter().flat_map(|x| x.to_le_bytes()).collect(),
            ),
        ]);
        let mut st = SafeTensors::open(Cursor::new(file)).unwrap();
        assert_eq!(st.info("a").unwrap().shape, vec![2, 2]);
        assert_eq!(st.read_f32("a").unwrap(), vec![1.0, 2.0, 3.0, -4.5]);
        assert_eq!(st.read_f32("b").unwrap(), vec![1.0, -2.0, 0.5, 0.0]);
        assert_eq!(st.read_indices("m").unwrap(), vec![2, 0, 1]);
        assert!(st.read_f32("m").is_err());
        assert!(st.read_f32("missing").is_err());
    }

    #[test]
    fn rejects_broken_files() {
        assert!(SafeTensors::open(Cursor::new(vec![1, 2, 3])).is_err());
        assert!(SafeTensors::open(Cursor::new(u64::MAX.to_le_bytes().to_vec())).is_err());
        // Shape says 4 floats, data has 3.
        let file = write(&[("a", "F32", vec![2, 2], f32_bytes(&[1.0, 2.0, 3.0]))]);
        let mut st = SafeTensors::open(Cursor::new(file)).unwrap();
        assert!(st.read_f32("a").is_err());
    }

    /// A file with a hand-made header (any numbers) and `data` after it.
    fn raw(header: serde_json::Value, data: &[u8]) -> Vec<u8> {
        let header = serde_json::to_vec(&header).unwrap();
        let mut out = (header.len() as u64).to_le_bytes().to_vec();
        out.extend_from_slice(&header);
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn rejects_headers_whose_numbers_overflow() {
        let data = f32_bytes(&[1.0, 2.0, 3.0, 4.0]);
        let cases = [
            // The element count overflows (it would wrap to a small number).
            serde_json::json!({"a": {"dtype": "F32", "shape": [u64::MAX, 2, 2], "data_offsets": [0, 16]}}),
            serde_json::json!({"a": {"dtype": "F32", "shape": [1u64 << 62, 4], "data_offsets": [0, 16]}}),
            // Count * element size overflows.
            serde_json::json!({"a": {"dtype": "F64", "shape": [1u64 << 61], "data_offsets": [0, 16]}}),
            // The data's end overflows when added to the header size.
            serde_json::json!({"a": {"dtype": "F32", "shape": [4], "data_offsets": [u64::MAX - 15, u64::MAX]}}),
        ];
        for header in cases {
            let mut st = SafeTensors::open(Cursor::new(raw(header.clone(), &data))).unwrap();
            assert!(st.read_f32("a").is_err(), "{header}");
        }
        // The same header with sane numbers reads fine.
        let ok =
            serde_json::json!({"a": {"dtype": "F32", "shape": [2, 2], "data_offsets": [0, 16]}});
        let mut st = SafeTensors::open(Cursor::new(raw(ok, &data))).unwrap();
        assert_eq!(st.read_f32("a").unwrap(), vec![1.0, 2.0, 3.0, 4.0]);
    }
}
