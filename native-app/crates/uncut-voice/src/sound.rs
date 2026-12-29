use crate::voice::SAMPLE_RATE;

const HEADER: u32 = 36;

/// A mono sound as a 16-bit WAV file.
pub fn wav(sound: &[f32]) -> Vec<u8> {
    let length = 2 * sound.len() as u32;
    let mut file = Vec::with_capacity(HEADER as usize + 8 + length as usize);
    file.extend(b"RIFF");
    file.extend((HEADER + length).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend(SAMPLE_RATE.to_le_bytes());
    file.extend((2 * SAMPLE_RATE).to_le_bytes());
    file.extend(2_u16.to_le_bytes());
    file.extend(16_u16.to_le_bytes());
    file.extend(b"data");
    file.extend(length.to_le_bytes());
    let samples = sound
        .iter()
        .map(|value| (value.clamp(-1.0, 1.0) * 32767.0).round() as i16);
    file.extend(samples.flat_map(i16::to_le_bytes));
    file
}
