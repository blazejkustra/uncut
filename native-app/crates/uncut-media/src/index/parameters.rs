//! What the sequence parameter set of an H.264 or HEVC stream says beyond its size: colours, and
//! how many frames a decoder has to keep.

use crate::index::bits::Bits;
use crate::isobmff::be16;

const HIGH_PROFILES: [u32; 13] = [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135];
const EXTENDED_ASPECT: u32 = 255;
const HEVC_SEQUENCE_PARAMETERS: u8 = 33;

/// The colour codes a stream or its container gives, each of which may be missing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColourTags {
    pub primaries: Option<u16>,
    pub transfer: Option<u16>,
    pub matrix: Option<u16>,
    pub is_full_range: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SequenceParameters {
    pub colour: ColourTags,
    pub reference_frames: u32,
}

/// The first sequence parameter set of an `avcC` record.
pub fn avc(configuration: &[u8]) -> Option<SequenceParameters> {
    let count = configuration.get(5)? & 0x1F;
    let length = usize::from(be16(configuration, 6)?);
    let unit = &configuration[8..configuration.len().min(8 + length)];
    (count > 0).then(|| read_avc(unit))?
}

/// The first sequence parameter set of an `hvcC` record.
pub fn hevc(configuration: &[u8]) -> Option<SequenceParameters> {
    hevc_units(configuration, HEVC_SEQUENCE_PARAMETERS)
        .next()
        .and_then(read_hevc)
}

/// The units of one kind in an `hvcC` record, with their headers.
pub fn hevc_units(configuration: &[u8], wanted: u8) -> impl Iterator<Item = &[u8]> {
    let arrays = configuration.get(22).copied().unwrap_or(0);
    let mut at = 23;
    let mut found = Vec::new();
    for _ in 0..arrays {
        let Some(units) = be16(configuration, at + 1) else {
            break;
        };
        let kind = configuration[at] & 0x3F;
        at += 3;
        for _ in 0..units {
            let Some(length) = be16(configuration, at) else {
                break;
            };
            let end = configuration.len().min(at + 2 + usize::from(length));
            if kind == wanted {
                found.push(&configuration[at + 2..end]);
            }
            at = end;
        }
    }
    found.into_iter()
}

fn read_avc(unit: &[u8]) -> Option<SequenceParameters> {
    let mut bits = Bits::of_payload(unit.get(1..)?);
    let profile = bits.unsigned(8)?;
    bits.skip(16)?;
    bits.golomb()?;
    if HIGH_PROFILES.contains(&profile) {
        skip_avc_high_fields(&mut bits)?;
    }
    bits.golomb()?;
    match bits.golomb()? {
        0 => bits.skip_golombs(1)?,
        1 => {
            bits.skip(1)?;
            bits.skip_golombs(2)?;
            let cycle = bits.golomb()?;
            bits.skip_golombs(cycle as usize)?;
        }
        _ => {}
    }
    let reference_frames = bits.golomb()?;
    bits.skip(1)?;
    bits.skip_golombs(2)?;
    let has_only_frames = bits.flag()?;
    bits.skip(if has_only_frames { 1 } else { 2 })?;
    if bits.flag()? {
        bits.skip_golombs(4)?;
    }
    Some(SequenceParameters {
        colour: usability_colour(&mut bits)?,
        reference_frames,
    })
}

fn skip_avc_high_fields(bits: &mut Bits) -> Option<()> {
    let chroma = bits.golomb()?;
    if chroma == 3 {
        bits.skip(1)?;
    }
    bits.skip_golombs(2)?;
    bits.skip(1)?;
    if !bits.flag()? {
        return Some(());
    }
    for list in 0..if chroma == 3 { 12 } else { 8 } {
        if bits.flag()? {
            skip_avc_scaling_list(bits, if list < 6 { 16 } else { 64 })?;
        }
    }
    Some(())
}

fn skip_avc_scaling_list(bits: &mut Bits, size: usize) -> Option<()> {
    let mut last = 8;
    for _ in 0..size {
        let next = (last + bits.signed_golomb()? + 256) % 256;
        if next == 0 {
            break;
        }
        last = next;
    }
    Some(())
}

/// The video signal type of the usability information. Both codecs start it alike.
fn usability_colour(bits: &mut Bits) -> Option<ColourTags> {
    if !bits.flag()? {
        return Some(ColourTags::default());
    }
    if bits.flag()? && bits.unsigned(8)? == EXTENDED_ASPECT {
        bits.skip(32)?;
    }
    if bits.flag()? {
        bits.skip(1)?;
    }
    if !bits.flag()? {
        return Some(ColourTags::default());
    }
    bits.skip(3)?;
    let mut colour = ColourTags {
        is_full_range: Some(bits.flag()?),
        ..ColourTags::default()
    };
    if bits.flag()? {
        colour.primaries = Some(bits.unsigned(8)? as u16);
        colour.transfer = Some(bits.unsigned(8)? as u16);
        colour.matrix = Some(bits.unsigned(8)? as u16);
    }
    Some(colour)
}

fn read_hevc(unit: &[u8]) -> Option<SequenceParameters> {
    let mut bits = Bits::of_payload(unit.get(2..)?);
    bits.skip(4)?;
    let sub_layers = bits.unsigned(3)? as usize;
    bits.skip(1)?;
    skip_hevc_profiles(&mut bits, sub_layers)?;
    bits.golomb()?;
    if bits.golomb()? == 3 {
        bits.skip(1)?;
    }
    bits.skip_golombs(2)?;
    if bits.flag()? {
        bits.skip_golombs(4)?;
    }
    bits.skip_golombs(2)?;
    let order_bits = bits.golomb()?.checked_add(4)?;
    if order_bits > 16 {
        return None;
    }
    let reference_frames = hevc_reference_frames(&mut bits, sub_layers)?;
    skip_hevc_coding_tools(&mut bits)?;
    skip_hevc_reference_sets(&mut bits, order_bits as usize)?;
    bits.skip(2)?;
    Some(SequenceParameters {
        colour: usability_colour(&mut bits)?,
        reference_frames,
    })
}

fn skip_hevc_profiles(bits: &mut Bits, sub_layers: usize) -> Option<()> {
    const PROFILE: usize = 88;
    const LEVEL: usize = 8;
    bits.skip(PROFILE + LEVEL)?;
    let mut present = Vec::new();
    for _ in 0..sub_layers {
        present.push((bits.flag()?, bits.flag()?));
    }
    if sub_layers > 0 {
        bits.skip((8 - sub_layers) * 2)?;
    }
    for (has_profile, has_level) in present {
        bits.skip(if has_profile { PROFILE } else { 0 } + if has_level { LEVEL } else { 0 })?;
    }
    Some(())
}

fn hevc_reference_frames(bits: &mut Bits, sub_layers: usize) -> Option<u32> {
    let lists_all = bits.flag()?;
    let mut most = 0;
    for _ in if lists_all { 0 } else { sub_layers }..=sub_layers {
        most = most.max(bits.golomb()?);
        bits.skip_golombs(2)?;
    }
    Some(most)
}

fn skip_hevc_coding_tools(bits: &mut Bits) -> Option<()> {
    bits.skip_golombs(6)?;
    if bits.flag()? && bits.flag()? {
        skip_hevc_scaling_lists(bits)?;
    }
    bits.skip(2)?;
    if bits.flag()? {
        bits.skip(8)?;
        bits.skip_golombs(2)?;
        bits.skip(1)?;
    }
    Some(())
}

fn skip_hevc_scaling_lists(bits: &mut Bits) -> Option<()> {
    for size in 0..4 {
        for _ in 0..if size == 3 { 2 } else { 6 } {
            if bits.flag()? {
                let first = usize::from(size > 1);
                bits.skip_golombs(first + 64.min(1 << (4 + size * 2)))?;
            } else {
                bits.golomb()?;
            }
        }
    }
    Some(())
}

fn skip_hevc_reference_sets(bits: &mut Bits, order_bits: usize) -> Option<()> {
    let count = bits.golomb()?;
    if count > 64 {
        return None;
    }
    let mut pictures = 0;
    for index in 0..count {
        pictures = skip_hevc_reference_set(bits, index > 0, pictures)?;
    }
    if bits.flag()? {
        let long_term = bits.golomb()?;
        if long_term > 32 {
            return None;
        }
        bits.skip(long_term as usize * (order_bits + 1))?;
    }
    Some(())
}

/// Returns how many pictures the set names: a set that is predicted from it has as many flags.
fn skip_hevc_reference_set(bits: &mut Bits, may_predict: bool, before: u32) -> Option<u32> {
    if may_predict && bits.flag()? {
        bits.skip(1)?;
        bits.golomb()?;
        let mut pictures = 0;
        for _ in 0..=before {
            if bits.flag()? || bits.flag()? {
                pictures += 1;
            }
        }
        return Some(pictures);
    }
    let (negative, positive) = (bits.golomb()?, bits.golomb()?);
    if negative > 64 || positive > 64 {
        return None;
    }
    for _ in 0..negative + positive {
        bits.golomb()?;
        bits.skip(1)?;
    }
    Some(negative + positive)
}
