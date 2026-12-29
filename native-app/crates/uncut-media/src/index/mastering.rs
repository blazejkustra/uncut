//! The brightness of the display an HDR film was made on (SMPTE ST 2086).

use super::bits::Bits;
use super::parameters::hevc_units;
use super::{VideoCodec, VideoIndex};
use crate::bytes::ByteSource;
use crate::isobmff::be32;

const PREFIX_MESSAGE: u8 = 39;
const FIRST_PICTURE_KINDS: std::ops::Range<u8> = 0..32;
const HEVC_LENGTH_AT: usize = 21;
const UNIT_HEADER: usize = 2;
const MASTERING_DISPLAY: u32 = 137;
/// The colours and the white of the display come before its light.
const LIGHT_AT: usize = 16;
const LIGHTS: usize = 8;
const STEPS_PER_NIT: f32 = 10_000.0;
const MOST_MESSAGE_BYTES: u64 = 64 * 1024;

impl VideoIndex {
    /// The stream's word goes before the container's.
    pub(super) fn read_mastering_peak(&self, bytes: &dyn ByteSource) -> Option<f32> {
        self.stream_peak(bytes).or(self.entry.mastering_peak)
    }

    fn stream_peak(&self, bytes: &dyn ByteSource) -> Option<f32> {
        if self.entry.codec != VideoCodec::Hevc {
            return None;
        }
        hevc_units(&self.entry.configuration, PREFIX_MESSAGE)
            .find_map(peak_of_messages)
            .or_else(|| self.first_sample_peak(bytes))
    }

    fn first_sample_peak(&self, bytes: &dyn ByteSource) -> Option<f32> {
        let kind = |first: u8| first >> 1 & 63;
        self.units(bytes, 0, HEVC_LENGTH_AT)
            .take_while(|unit| !FIRST_PICTURE_KINDS.contains(&kind(unit.first)))
            .filter(|unit| kind(unit.first) == PREFIX_MESSAGE && unit.length <= MOST_MESSAGE_BYTES)
            .find_map(|unit| {
                let unit = bytes.read_range(unit.at, unit.length as usize).ok()?;
                peak_of_messages(&unit)
            })
    }
}

/// The light in an `mdcv` box or in the message of a stream, which are laid out alike.
pub fn peak_of_display(display: &[u8]) -> Option<f32> {
    let light = display.get(LIGHT_AT..LIGHT_AT + LIGHTS)?;
    let (brightest, darkest) = (be32(light, 0)?, be32(light, 4)?);
    (brightest > darkest).then_some(brightest as f32 / STEPS_PER_NIT)
}

fn peak_of_messages(unit: &[u8]) -> Option<f32> {
    let mut bits = Bits::of_payload(unit.get(UNIT_HEADER..)?);
    loop {
        let kind = message_number(&mut bits)?;
        let length = message_number(&mut bits)? as usize;
        if kind != MASTERING_DISPLAY {
            bits.skip(length * 8)?;
            continue;
        }
        let display = (0..length).map(|_| bits.unsigned(8).map(|byte| byte as u8));
        return peak_of_display(&display.collect::<Option<Vec<u8>>>()?);
    }
}

/// A number in bytes that are added up until one is below 255.
fn message_number(bits: &mut Bits) -> Option<u32> {
    let mut number = 0;
    loop {
        let byte = bits.unsigned(8)?;
        number += byte;
        if byte < 255 {
            return Some(number);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(brightest: u32, darkest: u32) -> Vec<u8> {
        let light = [brightest, darkest].map(u32::to_be_bytes).concat();
        [vec![0x12; LIGHT_AT], light].concat()
    }

    #[test]
    fn the_peak_lies_behind_other_messages() {
        let mut unit = vec![PREFIX_MESSAGE << 1, 1];
        unit.extend([255, 1, 3, 9, 9, 9]);
        unit.extend([MASTERING_DISPLAY as u8, 24]);
        unit.extend(display(10_000_000, 0x0100));
        unit.push(0x80);
        assert_eq!(peak_of_messages(&unit), Some(1000.0));
        assert_eq!(peak_of_messages(&unit[..unit.len() - 8]), None);
        assert_eq!(peak_of_messages(&[]), None);
    }

    #[test]
    fn bytes_that_keep_start_codes_out_are_left_out() {
        let mut unit = vec![PREFIX_MESSAGE << 1, 1, MASTERING_DISPLAY as u8, 24];
        unit.extend(vec![0x12; LIGHT_AT]);
        unit.extend([0x02, 0x62, 0x5A, 0, 0, 0, 3, 0, 0x32, 0x80]);
        assert_eq!(peak_of_messages(&unit), Some(4000.0));
    }

    #[test]
    fn a_display_without_light_says_nothing() {
        assert_eq!(peak_of_display(&display(0, 0)), None);
        assert_eq!(peak_of_display(&display(5, 50)), None);
        assert_eq!(peak_of_display(&[0; 20]), None);
    }
}
