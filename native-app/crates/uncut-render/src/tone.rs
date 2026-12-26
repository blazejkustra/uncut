//! The tables that turn HDR colours into SDR ones, made by `cargo xtask tone`.

use std::borrow::Cow;

use half::f16;
use uncut_media::colour::Hdr;
use wgpu::TextureView;

use crate::Gpu;
use crate::passes::volume;

/// Points along each side, and the bytes of a point in the file.
const SIDE: u32 = 65;
const POINT_BYTES: usize = 6;
const HLG: &[u8] = include_bytes!("../../../assets/tone/hlg.rgb16");
/// For PQ films that don't tell their display: ffmpeg then takes the most that PQ can say.
const PQ: &[u8] = include_bytes!("../../../assets/tone/pq.rgb16");
/// PQ films by the brightest nits of the display they were made on, darkest first.
const MASTERED: [(f32, &[u8]); 4] = [
    (600.0, include_bytes!("../../../assets/tone/pq-600.rgb16")),
    (1000.0, include_bytes!("../../../assets/tone/pq-1000.rgb16")),
    (2000.0, include_bytes!("../../../assets/tone/pq-2000.rgb16")),
    (4000.0, include_bytes!("../../../assets/tone/pq-4000.rgb16")),
];
/// A display as bright as this says no more than none.
const BRIGHTEST: f32 = 10_000.0;

const TABLE_BYTES: usize = (SIDE * SIDE * SIDE) as usize * POINT_BYTES;
const _: () = {
    assert!(HLG.len() == TABLE_BYTES && PQ.len() == TABLE_BYTES);
    let mut table = 0;
    while table < MASTERED.len() {
        assert!(MASTERED[table].1.len() == TABLE_BYTES);
        table += 1;
    }
};

#[derive(Clone, Copy, PartialEq)]
enum Curve {
    Hlg,
    Pq,
    Mastered { peak: f32 },
}

impl Curve {
    fn of(hdr: Hdr, mastering_peak: Option<f32>) -> Self {
        let told = mastering_peak.filter(|peak| *peak > 0.0 && *peak < BRIGHTEST);
        match (hdr, told) {
            (Hdr::Hlg, _) => Self::Hlg,
            (Hdr::Pq, None) => Self::Pq,
            (Hdr::Pq, Some(peak)) => Self::Mastered {
                peak: peak.clamp(MASTERED[0].0, MASTERED[MASTERED.len() - 1].0),
            },
        }
    }
}

/// Uploaded when the first HDR picture of its kind comes.
#[derive(Default)]
pub(crate) struct Tables(Vec<(Curve, TextureView)>);

impl Tables {
    pub fn of(&mut self, gpu: &Gpu, hdr: Hdr, mastering_peak: Option<f32>) -> TextureView {
        let curve = Curve::of(hdr, mastering_peak);
        if let Some((_, table)) = self.0.iter().find(|(known, _)| *known == curve) {
            return table.clone();
        }
        let table = upload(gpu, &points_of(curve));
        self.0.push((curve, table.clone()));
        table
    }
}

fn points_of(curve: Curve) -> Cow<'static, [u8]> {
    let peak = match curve {
        Curve::Hlg => return HLG.into(),
        Curve::Pq => return PQ.into(),
        Curve::Mastered { peak } => peak,
    };
    let above = MASTERED.partition_point(|(known, _)| *known < peak);
    let (brighter, table) = MASTERED[above];
    if brighter == peak {
        return table.into();
    }
    let (darker, table_below) = MASTERED[above - 1];
    let share = (pq_signal(peak) - pq_signal(darker)) / (pq_signal(brighter) - pq_signal(darker));
    mixed(table_below, table, share).into()
}

fn mixed(from: &[u8], to: &[u8], share: f32) -> Vec<u8> {
    from.as_chunks()
        .0
        .iter()
        .zip(to.as_chunks().0)
        .flat_map(|(from, to)| {
            let (from, to) = (u16::from_le_bytes(*from), u16::from_le_bytes(*to));
            let level = f32::from(from) + (f32::from(to) - f32::from(from)) * share;
            (level.round() as u16).to_le_bytes()
        })
        .collect()
}

/// The PQ curve of SMPTE ST 2084: the signal, 0 to 1, that stands for this light.
fn pq_signal(nits: f32) -> f32 {
    let light = (nits / 10_000.0).powf(0.159_301_76);
    ((0.835_937_5 + 18.851_563 * light) / (1.0 + 18.6875 * light)).powf(78.84375)
}

fn upload(gpu: &Gpu, points: &[u8]) -> TextureView {
    let one = f16::ONE.to_le_bytes();
    let mut texels = Vec::with_capacity(points.len() / POINT_BYTES * 8);
    for point in points.as_chunks::<POINT_BYTES>().0 {
        for channel in point.as_chunks().0 {
            let level = u16::from_le_bytes(*channel);
            let share = f32::from(level) / f32::from(u16::MAX);
            texels.extend(f16::from_f32(share).to_le_bytes());
        }
        texels.extend(one);
    }
    let (texture, view) = volume(&gpu.device, SIDE);
    gpu.queue.write_texture(
        texture.as_image_copy(),
        &texels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SIDE * 8),
            rows_per_image: Some(SIDE),
        },
        texture.size(),
    );
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The level of a grey, 0 to 255, in the table for this peak.
    fn grey(peak: f32, step: usize) -> f32 {
        let side = SIDE as usize;
        let at = (step * side * side + step * side + step) * POINT_BYTES;
        let points = points_of(Curve::Mastered { peak });
        f32::from(u16::from_le_bytes([points[at], points[at + 1]])) / 257.0
    }

    #[test]
    fn a_film_for_a_darker_display_is_shown_brighter() {
        let levels = [600.0, 1000.0, 1500.0, 2000.0, 3000.0, 4000.0].map(|peak| {
            let level = grey(peak, 40);
            assert!((130.0..255.0).contains(&level), "{peak} nits: {level}");
            level
        });
        assert!(levels.is_sorted_by(|darker, brighter| darker > brighter));
    }

    #[test]
    fn only_a_likely_display_counts() {
        let curve = |peak| Curve::of(Hdr::Pq, peak);
        assert!(curve(None) == Curve::Pq);
        assert!(curve(Some(f32::NAN)) == Curve::Pq);
        assert!(curve(Some(10_000.0)) == Curve::Pq);
        assert!(curve(Some(100.0)) == Curve::Mastered { peak: 600.0 });
        assert!(curve(Some(1200.0)) == Curve::Mastered { peak: 1200.0 });
        assert!(Curve::of(Hdr::Hlg, Some(1000.0)) == Curve::Hlg);
    }

    #[test]
    fn the_curve_says_what_the_standard_says() {
        assert!((pq_signal(100.0) - 0.508).abs() < 0.001);
        assert!((pq_signal(1000.0) - 0.752).abs() < 0.001);
        assert!((pq_signal(10_000.0) - 1.0).abs() < 0.001);
    }
}
