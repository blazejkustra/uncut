//! How bright a picture is, its white balance, and what would bring it to neutral or to the look of
//! another clip.

use std::sync::LazyLock;

use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_compat::number::{pow, round, to_text};
use uncut_render::Picture;

use super::super::pictures::rgb_of;
use super::{hundredths, tenths};

pub const DIRECTIONS: &str = "effect.color directions: exposure in stops (+1 doubles the light); temperature + is warmer (more red, less blue), − cooler; tint + is magenta (less green), − green; contrast + spreads blacks and whites apart; saturation and vibrance + more colour; highlights and shadows + brighten that third of the range. A cast is fixed by moving against it (a warm magenta cast: temperature − and tint −).";
const LIMITED: &str =
    " (at the control's limit: the cast is stronger than effect.color can take out fully)";
const NO_NEUTRAL: &str = "no near-neutral area to judge the white balance on";

/// How bright each channel looks.
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];
/// Channels that differ by less on the neutral pixels are the same.
const TOLERANCE: f64 = 3.0;
/// Pixels that can tell the white balance: neither dark nor bright, and none of the channels full.
const MIDDLE: std::ops::RangeInclusive<f64> = 40.0..=235.0;
const FULL: u8 = 250;
/// The share of those that count as neutral: the least colourful ones.
const NEUTRAL_SHARE: f64 = 0.2;
/// Of the whole picture. With fewer, nothing is said about the white balance.
const LEAST_NEUTRAL: f64 = 0.01;

static LINEAR: LazyLock<[f64; 256]> =
    LazyLock::new(|| std::array::from_fn(|level| linear(level as f64 / 255.0)));

fn linear(value: f64) -> f64 {
    match value <= 0.04045 {
        true => value / 12.92,
        false => pow((value + 0.055) / 1.055, 2.4),
    }
}

fn luma([r, g, b]: [f64; 3]) -> f64 {
    LUMA[0] * r + LUMA[1] * g + LUMA[2] * b
}

/// The pixels without a colour of their own.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Neutral {
    red_over_green: f64,
    blue_over_green: f64,
    /// In percent of the picture.
    share: f64,
    /// Their mean light.
    light: [f64; 3],
}

/// Levels go from 0 to 255, shares are in percent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    luma: f64,
    black: f64,
    white: f64,
    crushed: f64,
    clipped: f64,
    mean: [f64; 3],
    saturation: f64,
    neutral: Option<Neutral>,
}

/// The level that a share of the pixels doesn't go over.
fn percentile(levels: &[u32; 256], total: u32, share: f64) -> f64 {
    let wanted = f64::from(total) * share;
    let mut seen = 0_u32;
    let reaches = |count: &u32| {
        seen += count;
        f64::from(seen) >= wanted
    };
    levels.iter().position(reaches).unwrap_or(255) as f64
}

#[derive(Clone, Copy)]
struct Pixel {
    rgb: [u8; 3],
    luma: f64,
    most: u8,
    least: u8,
}

impl Pixel {
    fn new(rgb: [u8; 3]) -> Self {
        let [r, g, b] = rgb;
        Self {
            rgb,
            luma: luma(rgb.map(f64::from)),
            most: r.max(g).max(b),
            least: r.min(g).min(b),
        }
    }

    fn tells_balance(self, luma: f64) -> bool {
        MIDDLE.contains(&luma) && self.most < FULL
    }

    fn colour(self) -> u8 {
        self.most - self.least
    }
}

impl Colours {
    pub fn of(picture: &Picture) -> Self {
        let rgb = rgb_of(picture);
        let (pixels, _) = rgb.as_chunks::<3>();
        let pixels = || pixels.iter().map(|rgb| Pixel::new(*rgb));
        let count = pixels().len() as u32;
        let total = f64::from(count.max(1));
        let (mut bright, mut colourful) = ([0; 256], [0; 256]);
        let (mut sum, mut saturation, mut middle) = ([0.0; 3], 0.0, 0);
        for pixel in pixels() {
            let level = round(pixel.luma);
            bright[level as usize] += 1;
            for (sum, own) in sum.iter_mut().zip(pixel.rgb) {
                *sum += f64::from(own);
            }
            if pixel.most > 0 {
                saturation += f64::from(pixel.colour()) / f64::from(pixel.most);
            }
            if pixel.tells_balance(level) {
                colourful[usize::from(pixel.colour())] += 1;
                middle += 1;
            }
        }
        let limit = percentile(&colourful, middle, NEUTRAL_SHARE);
        let is_neutral =
            |pixel: &Pixel| pixel.tells_balance(pixel.luma) && f64::from(pixel.colour()) <= limit;
        let levels = bright.iter().zip(0..);
        let bright_sum: f64 = levels.map(|(count, level)| f64::from(count * level)).sum();
        let share = |levels: &[u32]| tenths(100.0 * f64::from(levels.iter().sum::<u32>()) / total);
        Self {
            luma: tenths(bright_sum / total),
            black: percentile(&bright, count, 0.01),
            white: percentile(&bright, count, 0.99),
            crushed: share(&bright[..3]),
            clipped: share(&bright[253..]),
            mean: sum.map(|sum| tenths(sum / total)),
            saturation: tenths(100.0 * saturation / total),
            neutral: Neutral::of(pixels().filter(is_neutral), total),
        }
    }

    /// Several looks at one clip: the means, and the widest black and white points.
    pub fn merged(all: Vec<Self>) -> Self {
        let mean = |of: fn(&Self) -> f64| {
            tenths(all.iter().map(of).sum::<f64>() / all.len().max(1) as f64)
        };
        let neutral: Vec<_> = all.iter().filter_map(|one| one.neutral).collect();
        Self {
            luma: mean(|one| one.luma),
            black: all.iter().map(|one| one.black).fold(255.0, f64::min),
            white: all.iter().map(|one| one.white).fold(0.0, f64::max),
            crushed: mean(|one| one.crushed),
            clipped: mean(|one| one.clipped),
            mean: [
                mean(|one| one.mean[0]),
                mean(|one| one.mean[1]),
                mean(|one| one.mean[2]),
            ],
            saturation: mean(|one| one.saturation),
            neutral: Neutral::merged(&neutral),
        }
    }

    pub fn to_value(self) -> Value {
        let mut value = json!({
            "luma": number(self.luma),
            "blackPoint": number(self.black),
            "whitePoint": number(self.white),
        });
        if self.crushed >= 1.0 {
            value["crushedPercent"] = number(self.crushed);
        }
        if self.clipped >= 1.0 {
            value["clippedPercent"] = number(self.clipped);
        }
        value["meanRgb"] = self.mean.map(number).to_vec().into();
        value["saturationPercent"] = number(self.saturation);
        let Some(neutral) = self.neutral else {
            value["whiteBalance"] = NO_NEUTRAL.into();
            return value;
        };
        let cast = neutral.cast();
        value["whiteBalance"] = format!(
            "{cast} (near-neutral pixels, {} % of the frame: R − G {}, B − G {})",
            to_text(neutral.share),
            to_text(neutral.red_over_green),
            to_text(neutral.blue_over_green)
        )
        .into();
        if cast != "neutral" {
            let shift = Balance::between(neutral.light, [1.0; 3]);
            value["neutralise"] = format!(
                "add temperature {} and tint {} to the clip's effect.color{}",
                to_text(shift.temperature),
                to_text(shift.tint),
                shift.limit()
            )
            .into();
        }
        value
    }
}

impl Neutral {
    fn of(pixels: impl Iterator<Item = Pixel>, total: f64) -> Option<Self> {
        let (mut levels, mut light, mut count) = ([0.0; 3], [0.0; 3], 0.0);
        for pixel in pixels {
            count += 1.0;
            for (channel, own) in pixel.rgb.into_iter().enumerate() {
                levels[channel] += f64::from(own);
                light[channel] += LINEAR[usize::from(own)];
            }
        }
        let share = count / total;
        let [r, g, b] = levels;
        (share >= LEAST_NEUTRAL).then(|| Self {
            red_over_green: tenths((r - g) / count),
            blue_over_green: tenths((b - g) / count),
            share: tenths(100.0 * share),
            light: light.map(|light| light / count),
        })
    }

    fn merged(all: &[Self]) -> Option<Self> {
        let mean = |of: &dyn Fn(&Self) -> f64| all.iter().map(of).sum::<f64>() / all.len() as f64;
        (!all.is_empty()).then(|| Self {
            red_over_green: tenths(mean(&|one| one.red_over_green)),
            blue_over_green: tenths(mean(&|one| one.blue_over_green)),
            share: tenths(mean(&|one| one.share)),
            light: std::array::from_fn(|channel| mean(&|one| one.light[channel])),
        })
    }

    fn cast(self) -> String {
        let warm = (self.red_over_green - self.blue_over_green) / 2.0;
        let magenta = (self.red_over_green + self.blue_over_green) / 2.0;
        let word = |amount: f64, more: &'static str, less: &'static str| {
            (amount.abs() >= TOLERANCE).then_some(if amount > 0.0 { more } else { less })
        };
        let words = [
            word(warm, "warm (orange)", "cool (blue)"),
            word(magenta, "magenta", "green"),
        ];
        let words: Vec<_> = words.into_iter().flatten().collect();
        match words.is_empty() {
            true => "neutral".to_owned(),
            false => format!("{} cast", words.join(" and ")),
        }
    }
}

/// Changes of the temperature and the tint of `effect.color`.
struct Balance {
    temperature: f64,
    tint: f64,
    is_limited: bool,
}

impl Balance {
    /// What turns one neutral light into another. The effect's gains, solved for its two numbers:
    /// R × (1 + 0.3 T + 0.06 t), G × (1 − 0.2 t), B × (1 − 0.3 T + 0.06 t).
    fn between(from: [f64; 3], to: [f64; 3]) -> Self {
        let red = (to[0] / to[1]) * (from[1] / from[0]);
        let blue = (to[2] / to[1]) * (from[1] / from[2]);
        let tint = (red + blue - 2.0) / (0.12 + 0.2 * (red + blue));
        let temperature = ((red - blue) * (1.0 - 0.2 * tint)) / 0.6;
        let within = |value: f64| hundredths(value.clamp(-1.0, 1.0));
        Self {
            temperature: within(temperature),
            tint: within(tint),
            is_limited: temperature.abs() > 1.0 || tint.abs() > 1.0,
        }
    }

    /// How much brighter it makes a grey, in light.
    fn gain(&self) -> f64 {
        let (warmth, tint) = (0.3 * self.temperature, self.tint);
        luma([
            1.0 + warmth + 0.06 * tint,
            1.0 - 0.2 * tint,
            1.0 - warmth + 0.06 * tint,
        ])
    }

    fn limit(&self) -> &'static str {
        if self.is_limited { LIMITED } else { "" }
    }
}

/// Stops that bring one mean brightness to another.
fn stops(from: f64, to: f64) -> f64 {
    let light = |level: f64| linear(level / 255.0).max(1e-4);
    hundredths((light(to) / light(from)).log2())
}

fn signed(value: f64) -> String {
    let sign = if value >= 0.0 { "+" } else { "" };
    format!("{sign}{}", to_text(value))
}

/// What to add to the second clip to make it look like the first.
pub fn matching(first: &(String, Colours), second: &(String, Colours)) -> Value {
    let ((to_name, to), (name, own)) = (first, second);
    let neutrals = to.neutral.zip(own.neutral);
    let balance = neutrals.map(|(to, own)| Balance::between(own.light, to.light));
    let gain = balance
        .as_ref()
        .map_or(0.0, |balance| balance.gain().log2());
    let exposure = hundredths(stops(own.luma, to.luma) - gain);
    let mut parts = vec![format!("exposure {}", signed(exposure))];
    if let Some(balance) = &balance {
        parts.push(format!("temperature {}", signed(balance.temperature)));
        parts.push(format!("tint {}", signed(balance.tint)));
    }
    let casts = match neutrals {
        Some((to, own)) => format!(", {} vs {}", own.cast(), to.cast()),
        None => ", white balance not comparable: too few near-neutral pixels".to_owned(),
    };
    let limit = balance.as_ref().map_or("", Balance::limit);
    format!(
        "To match {name} to {to_name}: add {} to {name}'s effect.color{limit} (luma {} vs {}{casts}).",
        parts.join(", "),
        to_text(own.luma),
        to_text(to.luma)
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(rgb: [u8; 3]) -> Colours {
        let [r, g, b] = rgb;
        Colours::of(&Picture {
            size: (20, 10),
            rgba: [r, g, b, 255].repeat(200),
        })
    }

    #[test]
    fn a_grey_is_neutral_and_a_warm_one_has_a_cast() {
        let grey = flat([128; 3]).to_value();
        assert_eq!(grey["luma"], 128);
        assert_eq!(
            (&grey["blackPoint"], &grey["whitePoint"]),
            (&json!(128), &json!(128))
        );
        let balance = grey["whiteBalance"].as_str().unwrap();
        assert!(balance.starts_with("neutral (near-neutral pixels, 100 %"));
        assert!(grey.get("neutralise").is_none() && grey.get("crushedPercent").is_none());
        let warm = flat([140, 128, 110]).to_value();
        let balance = warm["whiteBalance"].as_str().unwrap();
        assert!(
            balance.starts_with("warm (orange) and green cast")
                || balance.starts_with("warm (orange) cast")
        );
        assert!(
            warm["neutralise"]
                .as_str()
                .unwrap()
                .starts_with("add temperature -")
        );
    }

    #[test]
    fn black_and_white_are_crushed_and_clipped() {
        let black = flat([0; 3]).to_value();
        assert_eq!(black["crushedPercent"], 100);
        assert_eq!(black["whiteBalance"], NO_NEUTRAL);
        assert_eq!(flat([255; 3]).to_value()["clippedPercent"], 100);
    }

    #[test]
    fn a_match_brings_one_clip_to_the_other() {
        let named = |name: &str, rgb| (name.to_owned(), flat(rgb));
        let same = matching(&named("A", [100; 3]), &named("B", [100; 3]));
        assert_eq!(
            same,
            "To match B to A: add exposure +0, temperature +0, tint +0 to B's effect.color (luma 100 vs 100, neutral vs neutral)."
        );
        let darker = matching(&named("A", [180; 3]), &named("B", [90; 3]));
        assert!(
            darker.as_str().unwrap().contains("exposure +2."),
            "{darker}"
        );
    }
}
