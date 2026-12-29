//! How far two pictures of the same size are apart.

use uncut_media::test_support::{Channel, ssim};
use uncut_render::Picture;

/// The structural similarity of their brightness, 1 for the same one.
pub fn alike(one: &Picture, other: &Picture) -> f64 {
    ssim(&brightness(one), &brightness(other))
}

fn brightness(picture: &Picture) -> Channel {
    let (pixels, _) = picture.rgba.as_chunks::<4>();
    let luma = |[red, green, blue, _]: &[u8; 4]| {
        0.2126 * f64::from(*red) + 0.7152 * f64::from(*green) + 0.0722 * f64::from(*blue)
    };
    Channel {
        width: picture.size.0 as usize,
        height: picture.size.1 as usize,
        values: pixels.iter().map(luma).collect(),
    }
}

/// The most that the mean colour of a region differs, of 255, as judge-pictures compares them.
pub fn colour_apart(one: &Picture, other: &Picture) -> f64 {
    const REGIONS: (usize, usize) = (48, 27);
    let (width, height) = (one.size.0 as usize, one.size.1 as usize);
    let mut sums = vec![[0_i64; 4]; REGIONS.0 * REGIONS.1];
    let pixels = one.rgba.as_chunks::<4>().0.iter();
    for (index, (a, b)) in pixels.zip(other.rgba.as_chunks::<4>().0).enumerate() {
        let across = index % width * REGIONS.0 / width;
        let down = index / width * REGIONS.1 / height;
        let sum = &mut sums[down * REGIONS.0 + across];
        for channel in 0..3 {
            sum[channel] += i64::from(a[channel]) - i64::from(b[channel]);
        }
        sum[3] += 1;
    }
    let means = sums.iter().flat_map(|sum| {
        let most = sum[..3].iter().map(|sum| sum.abs()).max();
        most.map(|most| most as f64 / sum[3].max(1) as f64)
    });
    means.fold(0.0, f64::max)
}
