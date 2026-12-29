/// The channels each side adds up, by the number of channels in ffmpeg's order for that many. A
/// side is their mean, so it can't clip, and bass and rear centre channels are left out.
fn sides(channels: usize) -> [&'static [usize]; 2] {
    match channels {
        1 => [&[0], &[0]],
        4 => [&[0, 2], &[1, 2]],
        5 => [&[0, 2, 3], &[1, 2, 4]],
        6 => [&[0, 2, 4], &[1, 2, 5]],
        7 => [&[0, 2, 5], &[1, 2, 6]],
        8 => [&[0, 2, 4, 6], &[1, 2, 5, 7]],
        _ => [&[0], &[1]],
    }
}

/// Interleaved samples as left and right. Mono plays at full level on both.
pub fn to_stereo(channels: usize, interleaved: &[f32]) -> Vec<[f32; 2]> {
    let sides = sides(channels);
    let mean = |frame: &[f32], side: &[usize]| {
        side.iter().map(|channel| frame[*channel]).sum::<f32>() / side.len() as f32
    };
    let frames = interleaved.chunks_exact(channels);
    frames
        .map(|frame| sides.map(|side| mean(frame, side)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_is_as_loud_on_both_sides() {
        assert_eq!(to_stereo(1, &[0.5, -0.25]), [[0.5, 0.5], [-0.25, -0.25]]);
    }

    #[test]
    fn surround_folds_centre_and_rear_and_leaves_out_the_bass() {
        let frame = [0.3, 0.6, 0.9, 1.0, 0.0, 0.3];
        let [[left, right]] = to_stereo(6, &frame)[..] else {
            panic!("one sample");
        };
        assert!((left - 0.4).abs() < 1e-6);
        assert!((right - 0.6).abs() < 1e-6);
    }
}
