//! The numbers of a model out of a safetensors file. Those of a small file are whole numbers of 8 or
//! 4 bits with a scale for each group of columns.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::Path;

use candle_core::{Shape, Tensor};
use serde::Deserialize;
use serde_json::Value;

use crate::error::{Result, VoiceError, unusable};
use crate::place::Place;

const LONGEST_HEADER: u64 = 16 << 20;

pub(crate) struct Weights {
    file: File,
    start: u64,
    entries: HashMap<String, Entry>,
}

#[derive(Clone, Deserialize)]
struct Entry {
    dtype: String,
    shape: Vec<usize>,
    data_offsets: (u64, u64),
}

impl Weights {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let mut length = [0; 8];
        file.read_exact(&mut length)?;
        let length = u64::from_le_bytes(length);
        if length > LONGEST_HEADER {
            return unusable("its beginning is damaged");
        }
        let mut header = vec![0; length as usize];
        file.read_exact(&mut header)?;
        let header: HashMap<String, Value> = serde_json::from_slice(&header)
            .map_err(|_| VoiceError::Unusable("its beginning is damaged".into()))?;
        let entries = header
            .into_iter()
            .filter(|(name, _)| name != "__metadata__");
        let entries = entries.map(|(name, entry)| Ok((name, serde_json::from_value(entry)?)));
        let entries: serde_json::Result<_> = entries.collect();
        Ok(Self {
            file,
            start: 8 + length,
            entries: entries
                .map_err(|_| VoiceError::Unusable("its beginning is damaged".into()))?,
        })
    }

    pub fn has(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    fn entry(&self, name: &str) -> Result<&Entry> {
        let entry = self.entries.get(name);
        entry.ok_or_else(|| VoiceError::Unusable(format!("it has no {name}")))
    }

    /// Rows and columns of a table, with 4-bit columns counted one by one.
    pub fn table_shape(&self, name: &str) -> Result<(usize, usize)> {
        let entry = self.entry(name)?;
        let [rows, columns] = entry.shape[..] else {
            return unusable(format!("{name} is no table"));
        };
        let is_packed = entry.dtype == "U8";
        Ok((rows, if is_packed { 2 * columns } else { columns }))
    }

    pub fn length(&self, name: &str) -> Result<usize> {
        Ok(self.entry(name)?.shape.iter().product())
    }

    fn bytes(&self, entry: &Entry, part: Range<u64>) -> Result<Vec<u8>> {
        let (begin, end) = entry.data_offsets;
        if part.start > part.end || part.end > end.saturating_sub(begin) {
            return unusable("a part of it is missing");
        }
        let mut bytes = vec![0; (part.end - part.start) as usize];
        let at = self.start + begin + part.start;
        self.file.read_exact_at(&mut bytes, at)?;
        Ok(bytes)
    }

    fn whole(&self, entry: &Entry) -> Result<Vec<u8>> {
        let (begin, end) = entry.data_offsets;
        self.bytes(entry, 0..end.saturating_sub(begin))
    }

    pub fn values(&self, name: &str) -> Result<Vec<f32>> {
        let entry = self.entry(name)?;
        match self.entries.get(&format!("{name}_scale")) {
            Some(_) => {
                let (rows, _) = self.table_shape(name)?;
                self.rows(name, 0..rows)
            }
            None => floats(&entry.dtype, &self.whole(entry)?),
        }
    }

    /// Some rows of a table, without reading the others.
    pub fn rows(&self, name: &str, rows: Range<usize>) -> Result<Vec<f32>> {
        let (entry, (count, _)) = (self.entry(name)?, self.table_shape(name)?);
        let part = |entry: &Entry| {
            let (begin, end) = entry.data_offsets;
            let row = end.saturating_sub(begin) / count.max(1) as u64;
            self.bytes(entry, rows.start as u64 * row..rows.end as u64 * row)
        };
        let Some(scale) = self.entries.get(&format!("{name}_scale")) else {
            return floats(&entry.dtype, &part(entry)?);
        };
        let scales = floats(&scale.dtype, &part(scale)?)?;
        let mut values = whole_numbers(&entry.dtype, &part(entry)?)?;
        if scales.is_empty() || values.len() % scales.len() != 0 {
            return unusable(format!("{name} has scales that don't fit"));
        }
        let group = values.len() / scales.len();
        for (values, scale) in values.chunks_mut(group).zip(scales) {
            values.iter_mut().for_each(|value| *value *= scale);
        }
        Ok(values)
    }

    pub fn tensor(&self, name: &str, shape: impl Into<Shape>, place: &Place) -> Result<Tensor> {
        let (values, shape) = (self.values(name)?, shape.into());
        if values.len() != shape.elem_count() {
            return unusable(format!("{name} has another shape"));
        }
        let tensor = Tensor::from_vec(values, shape, &place.device)?;
        Ok(tensor.to_dtype(place.dtype)?)
    }
}

fn floats(dtype: &str, bytes: &[u8]) -> Result<Vec<f32>> {
    let halves = || {
        let halves = bytes.as_chunks().0.iter();
        halves.map(|half| u16::from_le_bytes(*half))
    };
    let whole = bytes.as_chunks().0.iter();
    Ok(match dtype {
        "F32" => whole.map(|value| f32::from_le_bytes(*value)).collect(),
        "BF16" => halves()
            .map(|half| f32::from_bits(u32::from(half) << 16))
            .collect(),
        "F16" => halves()
            .map(|half| half::f16::from_bits(half).to_f32())
            .collect(),
        _ => return unusable(format!("it has numbers of the kind {dtype}")),
    })
}

fn whole_numbers(dtype: &str, bytes: &[u8]) -> Result<Vec<f32>> {
    Ok(match dtype {
        "I8" => bytes
            .iter()
            .map(|byte| f32::from(byte.cast_signed()))
            .collect(),
        "U8" => bytes
            .iter()
            .flat_map(|byte| [byte << 4, byte & 0xf0])
            .map(|high| f32::from(high.cast_signed() >> 4))
            .collect(),
        _ => return unusable(format!("it has small numbers of the kind {dtype}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_bit_numbers_come_low_half_first_and_with_their_sign() {
        assert_eq!(
            whole_numbers("U8", &[0x7f, 0x80]).unwrap(),
            [-1.0, 7.0, 0.0, -8.0]
        );
    }
}
