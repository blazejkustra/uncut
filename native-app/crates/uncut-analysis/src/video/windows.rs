//! What was measured in each frame, summed up for every second of the file.

use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_compat::number::{pow, round};
use uncut_core::transcript::Stretch;

use super::correlator::Motion;

/// The path of the camera is smoothed over this many seconds. What's left is shake.
const SMOOTH_SECONDS: f64 = 0.15;

pub(super) struct Sample {
    pub seconds: f64,
    /// Since the frame before, when the two could be matched.
    pub motion: Option<Motion>,
    pub blur: Option<f64>,
    pub light: Light,
}

/// The mean brightness of a frame and how much of it is nearly black and nearly white, from 0 to 1.
#[derive(Clone, Copy, Default)]
pub(super) struct Light {
    pub brightness: f64,
    pub dark: f64,
    pub bright: f64,
}

impl Light {
    pub fn of(pixels: &[u8]) -> Self {
        let mut sum = 0_u64;
        let mut dark = 0_u32;
        let mut bright = 0_u32;
        for pixel in pixels {
            sum += u64::from(*pixel);
            dark += u32::from(*pixel <= 16);
            bright += u32::from(*pixel >= 245);
        }
        let count = pixels.len() as f64;
        Self {
            brightness: sum as f64 / count / 255.0,
            dark: f64::from(dark) / count,
            bright: f64::from(bright) / count,
        }
    }
}

pub(super) fn rounded(value: f64, digits: i32) -> f64 {
    let factor = pow(10.0, f64::from(digits));
    round(value * factor) / factor
}

/// A curve through the values: around each one a parabola is fitted with weights that fall over
/// `sigma` values. A steady pan and one that speeds up stay as they are, so only the wobble on top
/// is shake.
fn smooth(values: &[f64], sigma: f64) -> Vec<f64> {
    if sigma <= 0.0 || values.len() < 4 {
        return values.to_vec();
    }
    let reach = (sigma * 3.0).ceil() as usize;
    let weight = |distance: usize| {
        let distance = distance as f64;
        (-(distance * distance) / (2.0 * sigma * sigma)).exp()
    };
    let weights: Vec<f64> = (0..=reach).map(weight).collect();
    (0..values.len())
        .map(|index| fit_at(values, index, &weights))
        .collect()
}

/// The value at `index` of the parabola fitted around it.
fn fit_at(values: &[f64], index: usize, weights: &[f64]) -> f64 {
    let reach = weights.len() - 1;
    let first = index.saturating_sub(reach);
    let near = &values[first..values.len().min(index + reach + 1)];
    let mut s = [0.0; 5];
    let mut t = [0.0; 3];
    for (place, value) in near.iter().enumerate() {
        let k = (first + place) as f64 - index as f64;
        let weight = weights[(first + place).abs_diff(index)];
        let square = k * k;
        s[0] += weight;
        s[1] += weight * k;
        s[2] += weight * square;
        s[3] += weight * square * k;
        s[4] += weight * square * square;
        t[0] += weight * value;
        t[1] += weight * k * value;
        t[2] += weight * square * value;
    }
    let [s0, s1, s2, s3, s4] = s;
    let [t0, t1, t2] = t;
    let whole = s0 * (s2 * s4 - s3 * s3) - s1 * (s1 * s4 - s3 * s2) + s2 * (s1 * s3 - s2 * s2);
    let part = t0 * (s2 * s4 - s3 * s3) - s1 * (t1 * s4 - s3 * t2) + s2 * (t1 * s3 - s2 * t2);
    if whole.abs() > 1e-9 * (s0 * s2 * s4).max(1.0) {
        part / whole
    } else {
        t0 / s0
    }
}

/// How the camera moves at one frame, in pictures' widths.
#[derive(Clone, Copy, Default)]
struct Path {
    /// The distance from the smoothed path.
    shake: Option<f64>,
    /// How fast the smoothed path goes, a second.
    speed: Option<f64>,
}

/// The path of the camera. It starts anew where two frames couldn't be matched.
fn paths_of(samples: &[Sample], sigma: f64, width: f64) -> Vec<Path> {
    let mut paths = vec![Path::default(); samples.len()];
    let mut start = 0;
    while start < samples.len() {
        let matched = samples[start + 1..]
            .iter()
            .take_while(|sample| sample.motion.is_some())
            .count();
        let end = start + 1 + matched;
        if matched > 0 {
            let run = &samples[start..end];
            follow_run(run, sigma, width, &mut paths[start..end]);
        }
        start = end;
    }
    paths
}

fn follow_run(run: &[Sample], sigma: f64, width: f64, paths: &mut [Path]) {
    let along = |axis: fn(&Motion) -> f64| {
        let mut at = 0.0;
        let mut path = vec![at];
        for sample in &run[1..] {
            at += sample.motion.as_ref().map_or(0.0, axis);
            path.push(at);
        }
        path
    };
    let (x, y) = (along(|motion| motion.x), along(|motion| motion.y));
    let (smooth_x, smooth_y) = (smooth(&x, sigma), smooth(&y, sigma));
    for (k, path) in paths.iter_mut().enumerate() {
        path.shake = Some((x[k] - smooth_x[k]).hypot(y[k] - smooth_y[k]) / width);
        if k > 0 {
            let seconds = (run[k].seconds - run[k - 1].seconds).max(1e-6);
            let step_x = smooth_x[k] - smooth_x[k - 1];
            let step_y = smooth_y[k] - smooth_y[k - 1];
            path.speed = Some(step_x.hypot(step_y) / width / seconds);
        }
    }
}

/// A mean of the values that are there.
#[derive(Default)]
struct Mean {
    sum: f64,
    count: usize,
}

impl Mean {
    fn add(&mut self, value: Option<f64>) {
        if let Some(value) = value {
            self.sum += value;
            self.count += 1;
        }
    }

    fn get(&self) -> Option<f64> {
        (self.count > 0).then(|| self.sum / self.count as f64)
    }
}

/// One second of the file. `width`: of the whole picture, in the pixels of the motions.
pub(super) fn windows_of(
    samples: &[Sample],
    frozen: &[Stretch],
    width: f64,
    end: f64,
) -> Vec<Value> {
    let count = samples.len();
    let rate = if count > 1 && end > 0.0 {
        count as f64 / end
    } else {
        30.0
    };
    let paths = paths_of(samples, SMOOTH_SECONDS * rate, width);
    let seconds = (end - 1e-6).ceil().max(1.0) as usize;
    let mut windows = Vec::new();
    let mut frame = 0;
    for second in 0..seconds {
        let window_end = end.min(second as f64 + 1.0);
        let inside = samples[frame..]
            .iter()
            .take_while(|sample| sample.seconds < window_end)
            .count();
        let frames = frame..frame + inside;
        frame = frames.end;
        if inside > 0 {
            let (samples, paths) = (&samples[frames.clone()], &paths[frames]);
            windows.push(window(second, window_end, samples, paths, frozen));
        }
    }
    windows
}

fn window(
    second: usize,
    end: f64,
    samples: &[Sample],
    paths: &[Path],
    frozen: &[Stretch],
) -> Value {
    let mut shake = Mean::default();
    let mut speed = Mean::default();
    let mut blur = Mean::default();
    let mut light = Light::default();
    let mut still = 0_usize;
    let mut tracked = 0_usize;
    for (sample, path) in samples.iter().zip(paths) {
        shake.add(path.shake.map(|shake| shake * shake));
        speed.add(path.speed);
        blur.add(sample.blur);
        light.brightness += sample.light.brightness;
        light.dark += sample.light.dark;
        light.bright += sample.light.bright;
        tracked += usize::from(sample.motion.is_some());
        let time = sample.seconds;
        let is_frozen = |stretch: &Stretch| time >= stretch.start && time < stretch.end;
        still += usize::from(frozen.iter().any(is_frozen));
    }
    let count = samples.len();
    let of_frames = |sum: f64, digits| number(rounded(sum / count as f64, digits));
    let pairs = if second == 0 { count - 1 } else { count }.max(1);
    let maybe =
        |mean: Option<f64>, digits| mean.map_or(Value::Null, |mean| number(rounded(mean, digits)));
    json!({
        "start": second,
        "end": number(rounded(end, 3)),
        "frames": count,
        "jitter": maybe(shake.get().map(f64::sqrt), 5),
        "motion": maybe(speed.get(), 4),
        "tracked": number(rounded(tracked as f64 / pairs as f64, 3)),
        "blur": maybe(blur.get(), 3),
        "brightness": of_frames(light.brightness, 3),
        "dark": of_frames(light.dark, 4),
        "bright": of_frames(light.bright, 4),
        "frozen": of_frames(still as f64, 3),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(x: impl Fn(f64) -> f64) -> Vec<Sample> {
        (0..90)
            .map(|frame| Sample {
                seconds: f64::from(frame) / 30.0,
                motion: (frame > 0).then(|| Motion {
                    x: x(f64::from(frame)) - x(f64::from(frame - 1)),
                    y: 0.0,
                    likeness: 0.9,
                }),
                blur: Some(5.0),
                light: Light::of(&[0, 255, 128, 128]),
            })
            .collect()
    }

    #[test]
    fn a_pan_that_speeds_up_isnt_shake_and_a_wobble_is() {
        let pan = windows_of(&samples(|t| 0.02 * t * t), &[], 128.0, 3.0);
        assert_eq!(pan.len(), 3);
        assert!(
            pan.iter()
                .all(|window| window["jitter"].as_f64() < Some(1e-4))
        );
        assert!(pan[2]["motion"].as_f64() > pan[0]["motion"].as_f64());

        let wobble = |t: f64| 2.0 * (t * 2.1).sin();
        let frozen = [Stretch::new(1.0, 1.5)];
        let shaky = windows_of(&samples(wobble), &frozen, 128.0, 3.0);
        assert!(shaky[1]["jitter"].as_f64() > Some(0.005));
        assert_eq!(shaky[1]["frozen"], json!(0.5));
        assert_eq!(shaky[0]["tracked"], json!(1));
        assert_eq!(shaky[0]["dark"], json!(0.25));
    }
}
