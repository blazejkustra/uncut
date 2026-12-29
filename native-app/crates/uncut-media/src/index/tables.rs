//! The sample tables of a track, read into one record per sample.

use crate::MediaError;
use crate::isobmff::{be32, be64, child, damaged};

/// Ten hours at 240 frames a second.
const MAX_SAMPLES: usize = 10 * 3600 * 240;

/// One stored frame, in decode order. Times are in the track's units and know nothing of edits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    pub offset: u64,
    pub size: u32,
    pub shown: i64,
    pub duration: u32,
    pub is_sync: bool,
}

pub fn read(stbl: &[u8]) -> Result<Vec<Sample>, MediaError> {
    let mut samples = sizes(child(stbl, b"stsz").ok_or_else(|| damaged("no sample sizes"))?)?;
    set_offsets(&mut samples, stbl)?;
    set_times(&mut samples, stbl)?;
    set_sync(&mut samples, stbl)?;
    Ok(samples)
}

/// A table of 32-bit fields with its length before it.
struct Table<'a> {
    entries: &'a [u8],
    width: usize,
}

impl<'a> Table<'a> {
    fn read(body: &'a [u8], width: usize) -> Result<Self, MediaError> {
        let count = be32(body, 4).ok_or_else(|| damaged("a table is cut off"))? as usize;
        if count > MAX_SAMPLES * 2 {
            return Err(damaged("a table is implausibly long"));
        }
        let entries = body.get(8..8 + count * width);
        Ok(Self {
            entries: entries.ok_or_else(|| damaged("a table is cut off"))?,
            width,
        })
    }

    fn of(stbl: &'a [u8], kind: &[u8; 4], width: usize) -> Result<Option<Self>, MediaError> {
        child(stbl, kind)
            .map(|body| Self::read(body, width))
            .transpose()
    }

    fn rows(&self) -> impl Iterator<Item = &'a [u8]> + use<'a> {
        self.entries.chunks_exact(self.width)
    }
}

fn field(row: &[u8], index: usize) -> u32 {
    be32(row, index * 4).unwrap_or(0)
}

fn sizes(stsz: &[u8]) -> Result<Vec<Sample>, MediaError> {
    let fields = be32(stsz, 4).zip(be32(stsz, 8));
    let (shared, count) = fields.ok_or_else(|| damaged("a table is cut off"))?;
    let count = count as usize;
    if count == 0 || count > MAX_SAMPLES {
        return Err(damaged("no samples, or implausibly many"));
    }
    let with_size = |size| Sample {
        size,
        ..Sample::default()
    };
    if shared != 0 {
        return Ok(vec![with_size(shared); count]);
    }
    let table = stsz.get(12..12 + count * 4);
    let table = table.ok_or_else(|| damaged("a table is cut off"))?;
    let (rows, _) = table.as_chunks();
    Ok(rows
        .iter()
        .map(|row| with_size(u32::from_be_bytes(*row)))
        .collect())
}

fn chunk_offsets(stbl: &[u8]) -> Result<Vec<u64>, MediaError> {
    let offsets: Vec<u64> = if let Some(table) = Table::of(stbl, b"co64", 8)? {
        table.rows().map(|row| be64(row, 0).unwrap_or(0)).collect()
    } else if let Some(table) = Table::of(stbl, b"stco", 4)? {
        table.rows().map(|row| field(row, 0).into()).collect()
    } else {
        Vec::new()
    };
    if offsets.is_empty() {
        return Err(damaged("no chunk offsets"));
    }
    Ok(offsets)
}

/// Samples lie one after another in chunks. `stsc` says from which chunk on how many fit in one.
fn set_offsets(samples: &mut [Sample], stbl: &[u8]) -> Result<(), MediaError> {
    let chunks = chunk_offsets(stbl)?;
    let runs = Table::of(stbl, b"stsc", 12)?.ok_or_else(|| damaged("no chunk table"))?;
    let starts: Vec<usize> = runs.rows().map(|row| field(row, 0) as usize).collect();
    let mut rest = samples.iter_mut();
    for (index, run) in runs.rows().enumerate() {
        let per_chunk = field(run, 1) as usize;
        let first = starts[index];
        let next = starts.get(index + 1).copied().unwrap_or(chunks.len() + 1);
        if rest.len() == 0 {
            break;
        }
        if first == 0 || next < first || per_chunk == 0 {
            return Err(damaged("the chunk table contradicts itself"));
        }
        let run_chunks = first.min(chunks.len() + 1)..next.min(chunks.len() + 1);
        for chunk in run_chunks {
            if rest.len() == 0 {
                break;
            }
            let mut offset = chunks[chunk - 1];
            for sample in rest.by_ref().take(per_chunk) {
                sample.offset = offset;
                offset = offset.saturating_add(sample.size.into());
            }
        }
    }
    if rest.len() > 0 {
        return Err(damaged("samples without a place in the file"));
    }
    Ok(())
}

fn set_times(samples: &mut [Sample], stbl: &[u8]) -> Result<(), MediaError> {
    let durations = Table::of(stbl, b"stts", 8)?.ok_or_else(|| damaged("no sample times"))?;
    let mut decoded = 0_i64;
    let mut rest = samples.iter_mut();
    for run in durations.rows() {
        for sample in rest.by_ref().take(field(run, 0) as usize) {
            sample.shown = decoded;
            sample.duration = field(run, 1);
            decoded += i64::from(sample.duration);
        }
    }
    if rest.len() > 0 {
        return Err(damaged("samples without a time"));
    }
    if let Some(delays) = Table::of(stbl, b"ctts", 8)? {
        let mut rest = samples.iter_mut();
        for run in delays.rows() {
            for sample in rest.by_ref().take(field(run, 0) as usize) {
                sample.shown += i64::from(field(run, 1) as i32);
            }
        }
    }
    Ok(())
}

/// Without a sync table every sample starts a decode of its own.
fn set_sync(samples: &mut [Sample], stbl: &[u8]) -> Result<(), MediaError> {
    match Table::of(stbl, b"stss", 4)? {
        None => samples.iter_mut().for_each(|sample| sample.is_sync = true),
        Some(table) => {
            for row in table.rows() {
                let number = field(row, 0) as usize;
                let sample = number.checked_sub(1).and_then(|at| samples.get_mut(at));
                if let Some(sample) = sample {
                    sample.is_sync = true;
                }
            }
        }
    }
    if samples.first().is_some_and(|sample| !sample.is_sync) {
        return Err(damaged("the first picture needs an earlier one"));
    }
    Ok(())
}
