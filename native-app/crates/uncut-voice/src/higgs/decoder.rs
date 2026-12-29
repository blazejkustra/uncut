use std::path::Path;

use candle_core::{DType, Tensor};

use super::parts::{Conv, Linear, Residual, Snake};
use crate::error::{Result, unusable};
use crate::place::Place;
use crate::voice::{CODEBOOKS, SOUNDS};
use crate::weights::Weights;

/// How many samples each step makes of one.
const STRIDES: [usize; 5] = [8, 5, 4, 2, 3];
const SAMPLES: usize = 960;
/// A long sound is made in parts, so that it needs no more memory than a short one.
const PART: usize = 250;
/// Frames around a part that its edges listen to.
const AROUND: usize = 16;

pub(crate) struct Decoder {
    place: Place,
    books: Vec<Book>,
    into: Linear,
    first: Conv,
    blocks: Vec<Block>,
    last_snake: Snake,
    last: Conv,
}

struct Book {
    sounds: Tensor,
    out: Linear,
}

struct Block {
    snake: Snake,
    weight: Tensor,
    bias: Tensor,
    stride: usize,
    units: Vec<Residual>,
}

impl Decoder {
    pub fn load(path: &Path, place: &Place) -> Result<Self> {
        let weights = Weights::open(path)?;
        let exact = place.exact();
        let books = (0..CODEBOOKS).map(|book| Book::load(&weights, book, &exact));
        let books = books.collect::<Result<_>>()?;
        let into = Linear::load(&weights, "fc2", &exact)?;
        let latent = weights.table_shape("fc2.weight")?.0;
        let first = Conv::load(&weights, "acoustic_decoder.conv1", latent, place)?;
        let mut channels = first.outputs();
        let mut blocks = Vec::new();
        for (index, stride) in STRIDES.into_iter().enumerate() {
            blocks.push(Block::load(&weights, index, channels, stride, place)?);
            channels /= 2;
        }
        Ok(Self {
            books,
            into,
            first,
            blocks,
            last_snake: Snake::load(&weights, "acoustic_decoder.snake1", place)?,
            last: Conv::load(&weights, "acoustic_decoder.conv2", channels, place)?,
            place: place.clone(),
        })
    }

    /// The sound of `codes`, one codebook after the other.
    pub fn sound(&self, codes: &[u32]) -> Result<Vec<f32>> {
        let frames = codes.len() / CODEBOOKS;
        if codes.len() != frames * CODEBOOKS || codes.iter().any(|code| *code >= SOUNDS) {
            return unusable("its codes aren't sounds");
        }
        let mut sound = Vec::with_capacity(frames * SAMPLES);
        for start in (0..frames).step_by(PART) {
            let end = (start + PART).min(frames);
            let (from, to) = (start.saturating_sub(AROUND), (end + AROUND).min(frames));
            let part = self.part(codes, frames, from, to)?;
            sound.extend_from_slice(&part[(start - from) * SAMPLES..(end - from) * SAMPLES]);
        }
        Ok(sound)
    }

    fn part(&self, codes: &[u32], frames: usize, from: usize, to: usize) -> Result<Vec<f32>> {
        let mut sum: Option<Tensor> = None;
        for (book, codes) in self.books.iter().zip(codes.chunks_exact(frames)) {
            let rows = Tensor::new(&codes[from..to], &self.place.device)?;
            let rows = book.out.forward(&book.sounds.index_select(&rows, 0)?)?;
            sum = Some(match sum {
                Some(sum) => (sum + rows)?,
                None => rows,
            });
        }
        let Some(sum) = sum else {
            return Ok(Vec::new());
        };
        let x = self.into.forward(&sum)?.t()?.contiguous()?.unsqueeze(0)?;
        let mut x = self.first.forward(&x.to_dtype(self.place.dtype)?)?;
        for block in &self.blocks {
            x = block.forward(&x)?;
        }
        let x = self.last.forward(&self.last_snake.forward(&x)?)?;
        let sound: Vec<f32> = x.to_dtype(DType::F32)?.flatten_all()?.to_vec1()?;
        if sound.len() != (to - from) * SAMPLES {
            return unusable("its sound has another length");
        }
        Ok(sound)
    }
}

impl Book {
    fn load(weights: &Weights, book: usize, place: &Place) -> Result<Self> {
        let sounds = format!("quantizer.quantizers.{book}.codebook.embed");
        Ok(Self {
            sounds: weights.tensor(&sounds, weights.table_shape(&sounds)?, place)?,
            out: Linear::load(
                weights,
                &format!("quantizer.quantizers.{book}.project_out"),
                place,
            )?,
        })
    }
}

impl Block {
    fn load(
        weights: &Weights,
        index: usize,
        inputs: usize,
        stride: usize,
        place: &Place,
    ) -> Result<Self> {
        let name = format!("acoustic_decoder.block.{index}");
        let (outputs, kernel) = (inputs / 2, 2 * stride);
        let stored = weights.values(&format!("{name}.conv_t1.weight"))?;
        if stored.len() != outputs * inputs * kernel {
            return unusable(format!("{name} has another shape"));
        }
        let weight = Tensor::from_vec(
            turned_around(&stored, outputs, inputs, kernel),
            (inputs, outputs, kernel),
            &place.device,
        )?;
        Ok(Self {
            snake: Snake::load(weights, &format!("{name}.snake1"), place)?,
            weight: weight.to_dtype(place.dtype)?,
            bias: weights.tensor(&format!("{name}.conv_t1.bias"), (1, outputs, 1), place)?,
            stride,
            units: Residual::load_three(weights, &name, outputs, place)?,
        })
    }

    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let x = self.snake.forward(x)?.conv_transpose1d(
            &self.weight,
            self.stride.div_ceil(2),
            self.stride % 2,
            self.stride,
            1,
            1,
        )?;
        let mut x = x.broadcast_add(&self.bias)?;
        for unit in &self.units {
            x = unit.forward(&x)?;
        }
        Ok(x)
    }
}

/// The file keeps a widening conv as the narrowing one it undoes: outputs first, kernel backwards.
fn turned_around(stored: &[f32], outputs: usize, inputs: usize, kernel: usize) -> Vec<f32> {
    let mut weight = vec![0.0; stored.len()];
    for (at, value) in stored.iter().enumerate() {
        let (column, tap) = (at / kernel, at % kernel);
        let (output, input) = (column / inputs, column % inputs);
        weight[(input * outputs + output) * kernel + kernel - 1 - tap] = *value;
    }
    weight
}
