use uncut_compat::number::pow;

use super::looks::{Look, LookSteps};
use crate::params::Params;

/// Encoded red, green and blue, 0 to 1.
pub(super) type Rgb = [f64; 3];

/// Points on each side of a table.
pub(super) const TABLE_SIZE: usize = 33;
/// How bright each channel looks.
const LUMA: Rgb = [0.2126, 0.7152, 0.0722];

/// A colour for every colour, read between its points.
#[derive(Clone, Debug, PartialEq)]
pub struct ColourTable {
    /// Points on each side.
    pub size: usize,
    /// Red changes fastest, then green.
    pub rgb: Vec<[f32; 3]>,
}

impl ColourTable {
    pub(super) fn new(size: usize, colour: impl Fn(Rgb) -> Rgb) -> Self {
        let last = (size - 1) as f64;
        let points = (0..size.pow(3)).map(|index| {
            let [r, g, b] = [index % size, index / size % size, index / size / size];
            colour([r, g, b].map(|step| step as f64 / last)).map(|channel| channel as f32)
        });
        Self {
            size,
            rgb: points.collect(),
        }
    }

    /// The colour between the eight points around it.
    pub fn at(&self, colour: [f64; 3]) -> [f64; 3] {
        let last = self.size - 1;
        let [r, g, b] = colour.map(|channel| {
            let at = channel.clamp(0.0, 1.0) * last as f64;
            let below = (at as usize).min(last - 1);
            (below, at - below as f64)
        });
        let between = |low: Rgb, high: Rgb, share: f64| -> Rgb {
            std::array::from_fn(|channel| low[channel] * (1.0 - share) + high[channel] * share)
        };
        let point = |r: usize, g: usize, b: usize| {
            self.rgb[(b * self.size + g) * self.size + r].map(f64::from)
        };
        let along_red = |g: usize, b: usize| between(point(r.0, g, b), point(r.0 + 1, g, b), r.1);
        let along_green = |b: usize| between(along_red(g.0, b), along_red(g.0 + 1, b), g.1);
        between(along_green(b.0), along_green(b.0 + 1), b.1)
    }
}

/// What changes the colours of a clip.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClipColour {
    /// And how much of it, 0 to 1.
    pub look: Option<(Look, f64)>,
    pub adjust: Option<Adjust>,
    pub invert: bool,
}

impl ClipColour {
    pub fn table(&self) -> ColourTable {
        ColourTable::new(TABLE_SIZE, |colour| self.apply(colour))
    }

    fn apply(&self, colour: Rgb) -> Rgb {
        let mut changed = colour;
        if let Some((look, intensity)) = &self.look {
            let looked = look.apply(colour);
            changed = std::array::from_fn(|channel| {
                colour[channel] + (looked[channel] - colour[channel]) * intensity
            });
        }
        if let Some(adjust) = &self.adjust {
            changed = adjust.apply(changed);
        }
        if self.invert {
            changed = changed.map(|channel| 1.0 - channel);
        }
        clamped(changed)
    }
}

/// The sliders of a clip's colours. 0 changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Adjust {
    /// In stops, -2 to 2. The others go from -1 to 1.
    pub exposure: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub temperature: f64,
    pub tint: f64,
    pub highlights: f64,
    pub shadows: f64,
    pub vibrance: f64,
}

impl Adjust {
    pub(super) fn new(params: Params) -> Self {
        let slider = |key| params.number(key, -1.0..=1.0, 0.0);
        Self {
            exposure: params.number("exposure", -2.0..=2.0, 0.0),
            contrast: slider("contrast"),
            saturation: slider("saturation"),
            temperature: slider("temperature"),
            tint: slider("tint"),
            highlights: slider("highlights"),
            shadows: slider("shadows"),
            vibrance: slider("vibrance"),
        }
    }

    fn apply(&self, colour: Rgb) -> Rgb {
        let mut colour = colour;
        if self.exposure != 0.0 || self.temperature != 0.0 || self.tint != 0.0 {
            colour = self.expose(colour);
        }
        if self.highlights != 0.0 || self.shadows != 0.0 {
            colour = self.tone(colour);
        }
        if self.contrast != 0.0 {
            let stretched = |channel: f64| 0.5 + (channel - 0.5) * (1.0 + self.contrast);
            colour = clamped(colour.map(stretched));
        }
        if self.saturation != 0.0 || self.vibrance != 0.0 {
            colour = self.saturate(colour);
        }
        colour
    }

    /// Exposure and white balance, in linear light.
    fn expose(&self, colour: Rgb) -> Rgb {
        let gain = pow(2.0, self.exposure);
        let balance = [
            1.0 + 0.3 * self.temperature + 0.06 * self.tint,
            1.0 - 0.2 * self.tint,
            1.0 - 0.3 * self.temperature + 0.06 * self.tint,
        ];
        clamped(std::array::from_fn(|channel| {
            encoded((linear(colour[channel]) * gain * balance[channel]).min(1.0))
        }))
    }

    /// Lifts or sinks the dark third and the bright third.
    fn tone(&self, colour: Rgb) -> Rgb {
        let luma = luma(colour);
        let dark = self.shadows * 6.75 * luma * (1.0 - luma) * (1.0 - luma);
        let bright = self.highlights * 6.75 * luma * luma * (1.0 - luma);
        clamped(colour.map(|channel| channel + 0.25 * (dark + bright)))
    }

    /// Vibrance moves quiet colours more than loud ones.
    fn saturate(&self, colour: Rgb) -> Rgb {
        let luma = luma(colour);
        let [r, g, b] = colour;
        let quiet = 1.0 - (r.max(g).max(b) - r.min(g).min(b));
        let factor = 1.0 + self.saturation + self.vibrance * quiet * quiet;
        clamped(colour.map(|channel| luma + (channel - luma) * factor.max(0.0)))
    }
}

impl Look {
    fn apply(&self, colour: Rgb) -> Rgb {
        match self {
            Self::Table(table) => table.at(colour),
            Self::Steps(steps) => steps.apply(colour),
        }
    }
}

impl LookSteps {
    fn apply(&self, colour: Rgb) -> Rgb {
        let mut colour = colour;
        if let Some(rows) = &self.mixer {
            let mixed = rows.map(|[r, g, b]| r * colour[0] + g * colour[1] + b * colour[2]);
            colour = clamped(mixed);
        }
        if self.mono != 0.0 {
            let luma = luma(colour);
            colour = colour.map(|channel| channel + (luma - channel) * self.mono);
        }
        if let Some(adjust) = &self.adjust {
            colour = adjust.apply(colour);
        }
        if let Some(curve) = &self.curve {
            colour = colour.map(|channel| curve.at(channel));
        }
        for (channel, curve) in colour.iter_mut().zip(&self.channel_curves) {
            if let Some(curve) = curve {
                *channel = curve.at(*channel);
            }
        }
        if self.shadows.is_some() || self.highlights.is_some() {
            colour = self.split_tones(colour);
        }
        if self.fade != 0.0 {
            colour = colour.map(|channel| self.fade + channel * (1.0 - self.fade));
        }
        colour
    }

    /// Towards one colour where it's dark and another where it's bright.
    fn split_tones(&self, colour: Rgb) -> Rgb {
        let luma = luma(colour);
        let mut toned = colour;
        let dark = self.shadows.map(|tint| (tint, (1.0 - luma) * (1.0 - luma)));
        let bright = self.highlights.map(|tint| (tint, luma * luma));
        for (tint, weight) in dark.into_iter().chain(bright) {
            for (channel, towards) in toned.iter_mut().zip(tint.colour) {
                *channel += tint.amount * weight * (towards - 0.5);
            }
        }
        clamped(toned)
    }
}

/// A smooth curve through points. It never turns between two of them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Curve(Vec<CurvePoint>);

#[derive(Clone, Copy, Debug, PartialEq)]
struct CurvePoint {
    x: f64,
    y: f64,
    slope: f64,
}

impl Curve {
    /// None with fewer than two points.
    pub fn through(points: &[(f64, f64)]) -> Option<Self> {
        if points.len() < 2 {
            return None;
        }
        let mut sorted = points.to_vec();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let points: Vec<_> = sorted
            .iter()
            .map(|(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
            .collect();
        let slopes = tamed(&secants(&points));
        let points = points.iter().zip(slopes);
        Some(Self(
            points
                .map(|((x, y), slope)| CurvePoint {
                    x: *x,
                    y: *y,
                    slope,
                })
                .collect(),
        ))
    }

    pub fn at(&self, x: f64) -> f64 {
        let points = &self.0;
        let (first, last) = (points[0], points[points.len() - 1]);
        if x <= first.x {
            return first.y;
        }
        if x >= last.x {
            return last.y;
        }
        let after = points.partition_point(|point| point.x < x);
        let (from, to) = (points[after - 1], points[after]);
        let width = to.x - from.x;
        let t = (x - from.x) / width;
        let (t2, t3) = (t * t, t * t * t);
        let y = (2.0 * t3 - 3.0 * t2 + 1.0) * from.y
            + (t3 - 2.0 * t2 + t) * width * from.slope
            + (-2.0 * t3 + 3.0 * t2) * to.y
            + (t3 - t2) * width * to.slope;
        y.clamp(0.0, 1.0)
    }
}

/// The slopes of the straight lines between the points.
fn secants(points: &[(f64, f64)]) -> Vec<f64> {
    let lines = points.windows(2).map(|pair| {
        let (from, to) = (pair[0], pair[1]);
        if to.0 > from.0 {
            (to.1 - from.1) / (to.0 - from.0)
        } else {
            0.0
        }
    });
    lines.collect()
}

/// The slope at each point (Fritsch and Carlson), small enough for the curve not to overshoot.
fn tamed(secants: &[f64]) -> Vec<f64> {
    const STEEPEST: f64 = 3.0;
    let mut slopes = vec![secants[0]];
    slopes.extend(secants.windows(2).map(|pair| {
        if pair[0] * pair[1] <= 0.0 {
            0.0
        } else {
            (pair[0] + pair[1]) / 2.0
        }
    }));
    slopes.push(secants[secants.len() - 1]);
    for (index, secant) in secants.iter().enumerate() {
        if *secant == 0.0 {
            slopes[index] = 0.0;
            slopes[index + 1] = 0.0;
            continue;
        }
        let (a, b) = (slopes[index] / secant, slopes[index + 1] / secant);
        let steepness = (a * a + b * b).sqrt();
        if steepness > STEEPEST {
            slopes[index] = STEEPEST / steepness * a * secant;
            slopes[index + 1] = STEEPEST / steepness * b * secant;
        }
    }
    slopes
}

fn clamped(colour: Rgb) -> Rgb {
    colour.map(|channel| channel.clamp(0.0, 1.0))
}

fn luma(colour: Rgb) -> f64 {
    LUMA[0] * colour[0] + LUMA[1] * colour[1] + LUMA[2] * colour[2]
}

fn linear(encoded: f64) -> f64 {
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        pow((encoded + 0.055) / 1.055, 2.4)
    }
}

fn encoded(linear: f64) -> f64 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * pow(linear, 1.0 / 2.4) - 0.055
    }
}
