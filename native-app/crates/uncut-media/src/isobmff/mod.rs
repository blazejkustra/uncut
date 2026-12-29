//! Boxes of the ISO base media file format (MP4, MOV, M4A, HEIC). Every size in a file is
//! untrusted: reads are checked, counts are capped, and a box that doesn't fit ends the list.

use crate::MediaError;
use crate::bytes::ByteSource;

#[cfg(test)]
pub mod build;

pub type Kind = [u8; 4];

const MAX_CHILDREN: usize = 100_000;

#[derive(Clone, Copy, Debug)]
pub struct Atom<'a> {
    pub kind: Kind,
    pub body: &'a [u8],
    /// The box with its header.
    pub whole: &'a [u8],
}

/// The boxes inside `data`, up to the first one that is cut off or malformed.
pub fn boxes(data: &[u8]) -> Vec<Atom<'_>> {
    let mut found = Vec::new();
    let mut rest = data;
    while found.len() < MAX_CHILDREN {
        let Some(header) = Header::read(rest, rest.len() as u64) else {
            break;
        };
        if header.size < header.length || header.size > rest.len() as u64 {
            break;
        }
        let (whole, next) = rest.split_at(header.size as usize);
        found.push(Atom {
            kind: header.kind,
            body: &whole[header.length as usize..],
            whole,
        });
        rest = next;
    }
    found
}

pub fn child<'a>(data: &'a [u8], kind: &Kind) -> Option<&'a [u8]> {
    boxes(data)
        .into_iter()
        .find(|atom| atom.kind == *kind)
        .map(|atom| atom.body)
}

pub fn descendant<'a>(data: &'a [u8], path: &[&Kind]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, kind| child(data, kind))
}

/// The header of a box: its type, its own length and the size of the whole box.
pub struct Header {
    pub kind: Kind,
    pub length: u64,
    pub size: u64,
}

impl Header {
    /// `remaining` is what is left of the parent: the size of a box that says "up to the end".
    pub fn read(data: &[u8], remaining: u64) -> Option<Self> {
        let kind = data.get(4..8)?.try_into().ok()?;
        let (length, size) = match be32(data, 0)? {
            0 => (8, remaining),
            1 => (16, be64(data, 8)?),
            size => (8, u64::from(size)),
        };
        Some(Self { kind, length, size })
    }
}

pub fn be16(data: &[u8], at: usize) -> Option<u16> {
    read(data, at).map(u16::from_be_bytes)
}

pub fn be32(data: &[u8], at: usize) -> Option<u32> {
    read(data, at).map(u32::from_be_bytes)
}

pub fn be64(data: &[u8], at: usize) -> Option<u64> {
    read(data, at).map(u64::from_be_bytes)
}

fn read<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..at.checked_add(N)?)?.try_into().ok()
}

/// A field that sits elsewhere in version 1 of a box, where the times before it are 64 bits wide.
pub fn versioned32(body: &[u8], version0: usize, version1: usize) -> Option<u32> {
    be32(
        body,
        if is_version1(body) {
            version1
        } else {
            version0
        },
    )
}

pub fn is_version1(body: &[u8]) -> bool {
    body.first() == Some(&1)
}

pub(crate) fn read_header(source: &dyn ByteSource, at: u64) -> Result<Option<Header>, MediaError> {
    let mut bytes = [0; 16];
    let count = source.read_up_to(at, &mut bytes)?;
    if count < 8 {
        return Ok(None);
    }
    let remaining = source.len().saturating_sub(at);
    match Header::read(&bytes[..count], remaining) {
        Some(header) => Ok(Some(header)),
        None => Err(damaged("truncated box header")),
    }
}

pub(crate) fn damaged(what: &str) -> MediaError {
    MediaError::unreadable(format!("not a valid MP4/MOV file ({what})"))
}
