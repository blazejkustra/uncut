//! `.cube` files as tables a project keeps, so that it needs the file no longer.

use std::fmt;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use uncut_compat::number;
use uncut_compat::text::{first_units, is_white_space, trim};
use uncut_model::ProjectLut;

use super::colour::{ColourTable, Rgb, TABLE_SIZE};

/// How many tables a project holds.
pub const MAX_PROJECT_LUTS: usize = 32;

const SMALLEST: usize = 2;
const LARGEST_CUBE: usize = 129;
const LARGEST_CURVE: usize = 65536;
const LONGEST_NAME: usize = 60;
const SHOWN_OF_A_LINE: usize = 40;

/// Why a file can't be a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CubeError {
    UnknownLine(String),
    NoSize,
    Size { largest: usize },
    Rows { found: usize, needed: usize },
    EmptyDomain,
}

impl std::error::Error for CubeError {}

impl fmt::Display for CubeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownLine(line) => {
                write!(f, "That .cube file has a line it can't read: {line}")
            }
            Self::NoSize => {
                f.write_str("That .cube file doesn't say its size (LUT_3D_SIZE or LUT_1D_SIZE).")
            }
            Self::Size { largest } => {
                write!(
                    f,
                    "That .cube file's size has to be {SMALLEST} to {largest}."
                )
            }
            Self::Rows { found, needed } => {
                write!(
                    f,
                    "That .cube file has {found} rows and its size needs {needed}."
                )
            }
            Self::EmptyDomain => f.write_str("That .cube file's domain is empty."),
        }
    }
}

/// A `.cube` file as a table of a project. Its id comes from its colours: the same table read twice
/// is one.
pub fn read_cube(text: &str, file_name: &str) -> Result<ProjectLut, CubeError> {
    let lines = Lines::read(text)?;
    let table = lines.table()?;
    let data = stored(&table);
    let title = lines
        .title
        .as_deref()
        .map(trim)
        .filter(|title| !title.is_empty());
    let id = format!("lut-{}", short_name(&data));
    let name = first_units(title.unwrap_or(without_ending(file_name)), LONGEST_NAME);
    Ok(ProjectLut::new(id, name, table.size as f64, data))
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// A colour for every colour.
    Cube,
    /// A curve for each channel.
    Curves,
}

struct Lines {
    title: Option<String>,
    size: Option<(Shape, f64)>,
    lowest: Rgb,
    highest: Rgb,
    rows: Vec<[f32; 3]>,
}

impl Lines {
    fn read(text: &str) -> Result<Self, CubeError> {
        let mut lines = Self {
            title: None,
            size: None,
            lowest: [0.0; 3],
            highest: [1.0; 3],
            rows: Vec::new(),
        };
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        for line in text.split('\n').map(trim) {
            if !line.is_empty() && !line.starts_with('#') {
                lines.take(line)?;
            }
        }
        Ok(lines)
    }

    fn take(&mut self, line: &str) -> Result<(), CubeError> {
        let (word, rest) = line.split_once(is_white_space).unwrap_or((line, ""));
        match word {
            "TITLE" => self.title = Some(title_in(rest)),
            "LUT_3D_SIZE" => self.size = Some((Shape::Cube, first_number(rest))),
            "LUT_1D_SIZE" => self.size = Some((Shape::Curves, first_number(rest))),
            "DOMAIN_MIN" => self.lowest = three_numbers(rest).unwrap_or(self.lowest),
            "DOMAIN_MAX" => self.highest = three_numbers(rest).unwrap_or(self.highest),
            "LUT_3D_INPUT_RANGE" | "LUT_1D_INPUT_RANGE" => self.take_range(rest),
            _ => {
                let row = three_numbers(line)
                    .ok_or_else(|| CubeError::UnknownLine(first_units(line, SHOWN_OF_A_LINE)))?;
                self.rows.push(row.map(|channel| channel as f32));
            }
        }
        Ok(())
    }

    fn take_range(&mut self, rest: &str) {
        let mut ends = words(rest).map(number::parse);
        let mut next = || ends.next().filter(|end| end.is_finite());
        if let (Some(low), Some(high)) = (next(), next()) {
            self.lowest = [low; 3];
            self.highest = [high; 3];
        }
    }

    /// The table at the size every table of a project has.
    fn table(&self) -> Result<ColourTable, CubeError> {
        let (shape, size) = self.size.ok_or(CubeError::NoSize)?;
        let largest = match shape {
            Shape::Cube => LARGEST_CUBE,
            Shape::Curves => LARGEST_CURVE,
        };
        let is_size = size.fract() == 0.0 && size >= SMALLEST as f64 && size <= largest as f64;
        if !is_size {
            return Err(CubeError::Size { largest });
        }
        let size = size as usize;
        let needed = match shape {
            Shape::Cube => size.pow(3),
            Shape::Curves => size,
        };
        if self.rows.len() != needed {
            let found = self.rows.len();
            return Err(CubeError::Rows { found, needed });
        }
        if self
            .lowest
            .iter()
            .zip(self.highest)
            .any(|(low, high)| *low >= high)
        {
            return Err(CubeError::EmptyDomain);
        }
        let file = ColourTable {
            size,
            rgb: self.rows.clone(),
        };
        let colour_of = |colour: Rgb| match shape {
            Shape::Cube => file.at(colour),
            Shape::Curves => along_curves(&file.rgb, colour),
        };
        Ok(ColourTable::new(TABLE_SIZE, |colour| {
            colour_of(self.in_domain(colour)).map(|channel| channel.clamp(0.0, 1.0))
        }))
    }

    fn in_domain(&self, colour: Rgb) -> Rgb {
        std::array::from_fn(|channel| {
            let lowest = self.lowest[channel];
            (colour[channel] - lowest) / (self.highest[channel] - lowest)
        })
    }
}

fn along_curves(rows: &[[f32; 3]], colour: Rgb) -> Rgb {
    let last = rows.len() - 1;
    std::array::from_fn(|channel| {
        let at = colour[channel].clamp(0.0, 1.0) * last as f64;
        let below = (at as usize).min(last - 1);
        let share = at - below as f64;
        let value = |row: usize| f64::from(rows[row][channel]);
        value(below) * (1.0 - share) + value(below + 1) * share
    })
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_white_space).filter(|word| !word.is_empty())
}

fn first_number(text: &str) -> f64 {
    words(text).next().map_or(f64::NAN, number::parse)
}

/// The first three of them. None when there are fewer.
fn three_numbers(text: &str) -> Option<Rgb> {
    let mut numbers = words(text).map(number::parse);
    let mut next = || numbers.next().filter(|number| number.is_finite());
    Some([next()?, next()?, next()?])
}

fn title_in(rest: &str) -> String {
    let quoted = rest
        .split_once('"')
        .and_then(|(_, rest)| rest.rsplit_once('"'));
    quoted.map_or_else(
        || words(rest).collect::<Vec<_>>().join(" "),
        |(title, _)| title.to_owned(),
    )
}

fn without_ending(file_name: &str) -> &str {
    const ENDING: &str = ".cube";
    let split = file_name.len().checked_sub(ENDING.len());
    let split = split.and_then(|at| file_name.split_at_checked(at));
    match split {
        Some((name, ending)) if ending.eq_ignore_ascii_case(ENDING) => name,
        _ => file_name,
    }
}

/// 16 bits a channel, the lowest first.
fn stored(table: &ColourTable) -> String {
    let words = table
        .rgb
        .iter()
        .flatten()
        .map(|channel| number::round(f64::from(*channel) * f64::from(u16::MAX)) as u16);
    BASE64_STANDARD.encode(words.flat_map(u16::to_le_bytes).collect::<Vec<_>>())
}

/// Sixteen digits that stand for a text.
fn short_name(text: &str) -> String {
    let (mut first, mut second) = (0x811c_9dc5_u32, 0x0100_0193_u32);
    for byte in text.bytes() {
        first = (first ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        second = (second ^ u32::from(byte)).wrapping_mul(0x5bd1_e995);
    }
    format!("{first:08x}{second:08x}")
}
