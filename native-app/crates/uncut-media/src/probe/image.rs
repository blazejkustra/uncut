//! Picture sizes from the headers of PNG, JPEG and HEIC files.

use crate::bytes::ByteSource;
use crate::isobmff::{be16, be32, boxes, child, damaged, descendant};
use crate::probe::{Probe, Via};
use crate::{MediaError, MediaKind};

const MAX_SEGMENTS: usize = 10_000;
const MAX_EXIF: usize = 64 * 1024;
const ORIENTATION_TAG: u16 = 0x0112;

fn image(container: &str, codec: &str, (width, height): (u32, u32)) -> Probe {
    Probe {
        width: Some(width),
        height: Some(height),
        video_codec: Some(codec.into()),
        ..Probe::new(MediaKind::Image, container, Via::Headers)
    }
}

pub fn png(source: &dyn ByteSource) -> Result<Probe, MediaError> {
    let mut head = [0; 24];
    let is_whole = source.read_up_to(0, &mut head)? == head.len() && &head[12..16] == b"IHDR";
    match (be32(&head, 16), be32(&head, 20)) {
        (Some(width), Some(height)) if is_whole => Ok(image("png", "png", (width, height))),
        _ => Err(MediaError::unreadable("the PNG header is damaged")),
    }
}

/// Hops from segment to segment up to the frame header, so big EXIF blocks cost one read.
pub fn jpeg(source: &dyn ByteSource) -> Result<Probe, MediaError> {
    let mut at = 2;
    let mut turn = None;
    for _ in 0..MAX_SEGMENTS {
        if at + 4 > source.len() {
            break;
        }
        let mut head = [0; 9];
        source.read_up_to(at, &mut head)?;
        if head[0] != 0xFF {
            break;
        }
        let length = u16::from_be_bytes([head[2], head[3]]);
        match head[1] {
            0xFF => at += 1,
            0x01 | 0xD0..=0xD8 => at += 2,
            0xC4 | 0xC8 | 0xCC => at += 2 + u64::from(length),
            0xC0..=0xCF => {
                let height = u16::from_be_bytes([head[5], head[6]]);
                let width = u16::from_be_bytes([head[7], head[8]]);
                let (rotation, mirrored) = turn.unzip();
                return Ok(Probe {
                    rotation,
                    mirrored: mirrored.unwrap_or(false),
                    ..image("jpeg", "mjpeg", (width.into(), height.into()))
                });
            }
            0xD9 | 0xDA => break,
            0xE1 if turn.is_none() && length >= 8 => {
                turn = exif_turn(source, at + 4, usize::from(length) - 2)?;
                at += 2 + u64::from(length);
            }
            _ => at += 2 + u64::from(length),
        }
    }
    Err(MediaError::unreadable("no frame header in this JPEG"))
}

fn exif_turn(
    source: &dyn ByteSource,
    at: u64,
    length: usize,
) -> Result<Option<(u32, bool)>, MediaError> {
    let mut segment = vec![0; length.min(MAX_EXIF)];
    source.read_up_to(at, &mut segment)?;
    Ok(exif_orientation(&segment).and_then(turn_of))
}

/// Clockwise degrees and a flip, or nothing for a picture that is stored as it is shown.
fn turn_of(orientation: u16) -> Option<(u32, bool)> {
    match orientation {
        2 => Some((0, true)),
        3 => Some((180, false)),
        4 => Some((180, true)),
        5 => Some((270, true)),
        6 => Some((90, false)),
        7 => Some((90, true)),
        8 => Some((270, false)),
        _ => None,
    }
}

fn exif_orientation(segment: &[u8]) -> Option<u16> {
    let tiff = segment.strip_prefix(b"Exif\0\0")?;
    let is_little = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let short = |at: usize| be16(tiff, at).map(|v| if is_little { v.swap_bytes() } else { v });
    let long = |at: usize| be32(tiff, at).map(|v| if is_little { v.swap_bytes() } else { v });
    let directory = long(4)? as usize;
    let count = usize::from(short(directory)?);
    let entry = |index: usize| directory.checked_add(2 + index * 12);
    for index in 0..count.min(512) {
        let at = entry(index)?;
        if short(at)? == ORIENTATION_TAG {
            return short(at.checked_add(8)?);
        }
    }
    None
}

/// `meta` is the body of a HEIC file's `meta` box. The largest `ispe` is the picture.
pub fn heic(meta: &[u8]) -> Result<Probe, MediaError> {
    let body = meta.get(4..).ok_or_else(|| damaged("empty meta"))?;
    let properties =
        descendant(body, &[b"iprp", b"ipco"]).ok_or_else(|| damaged("no item properties"))?;
    let size = boxes(properties)
        .iter()
        .filter(|property| &property.kind == b"ispe")
        .filter_map(|property| Some((be32(property.body, 4)?, be32(property.body, 8)?)))
        .max_by_key(|(width, height)| u64::from(*width) * u64::from(*height))
        .ok_or_else(|| damaged("no image size"))?;
    let anticlockwise_quarters = child(properties, b"irot").and_then(|body| body.first());
    let rotation = anticlockwise_quarters.map(|turns| (360 - u32::from(turns & 3) * 90) % 360);
    Ok(Probe {
        rotation: rotation.filter(|degrees| *degrees != 0),
        ..image("heic", "hevc", size)
    })
}
