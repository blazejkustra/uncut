use std::path::Path;

use candle_core::{D, Tensor};

use super::hubert::Hubert;
use super::parts::{Conv, Linear, Residual, Snake};
use crate::error::{Result, unusable};
use crate::place::Place;
use crate::resample::resample;
use crate::voice::{CODEBOOKS, FRAMES_PER_SECOND, SAMPLE_RATE};
use crate::weights::Weights;

const STRIDES: [usize; 5] = [8, 5, 4, 2, 3];
const HUBERT_RATE: u32 = 16_000;
const HUBERT_SILENCE: usize = 160;

/// Turns a recording into codes. It works in full precision.
pub(crate) struct Encoder {
    place: Place,
    first: Conv,
    blocks: Vec<Block>,
    last_snake: Snake,
    last: Conv,
    hubert: Hubert,
    meaning: Meaning,
    joined: Linear,
    books: Vec<Book>,
}

struct Block {
    units: Vec<Residual>,
    snake: Snake,
    conv: Conv,
}

/// The convs after HuBERT.
struct Meaning {
    first: Conv,
    blocks: Vec<(Vec<(Conv, Conv)>, Conv)>,
}

struct Book {
    into: Linear,
    sounds: Tensor,
    /// Twice the sounds, and their squares: the best score is the nearest sound.
    twice: Tensor,
    squares: Tensor,
    out: Linear,
}

impl Encoder {
    pub fn load(path: &Path, place: &Place) -> Result<Self> {
        let (weights, place) = (Weights::open(path)?, place.exact());
        let first = Conv::load(&weights, "acoustic_encoder.conv1", 1, &place)?;
        let mut channels = first.outputs();
        let mut blocks = Vec::new();
        for (index, stride) in STRIDES.into_iter().enumerate() {
            blocks.push(Block::load(&weights, index, channels, stride, &place)?);
            channels *= 2;
        }
        let books = (0..CODEBOOKS).map(|book| Book::load(&weights, book, &place));
        Ok(Self {
            first,
            blocks,
            last_snake: Snake::load(&weights, "acoustic_encoder.snake1", &place)?,
            last: Conv::load(&weights, "acoustic_encoder.conv2", channels, &place)?,
            hubert: Hubert::load(&weights, &place)?,
            meaning: Meaning::load(&weights, &place)?,
            joined: Linear::load(&weights, "fc", &place)?,
            books: books.collect::<Result<_>>()?,
            place,
        })
    }

    /// The codes of a sound at 24 kHz, one codebook after the other, and how many frames it has.
    pub fn codes(&self, sound: &[f32]) -> Result<(Vec<u32>, usize)> {
        let hop = SAMPLE_RATE as usize / FRAMES_PER_SECOND;
        let frames = sound.len().div_ceil(hop);
        let mut padded = sound.to_vec();
        padded.resize(frames * hop, 0.0);
        let silence = [0.0; HUBERT_SILENCE];
        let low = resample(&padded, SAMPLE_RATE, HUBERT_RATE);
        let low = [&silence[..], &low, &silence[..]].concat();

        let heard = self.acoustic(&self.tensor(padded)?)?;
        let meant = self
            .meaning
            .forward(&self.hubert.forward(&self.tensor(low)?)?)?;
        if heard.dim(D::Minus1)? != frames || meant.dim(D::Minus1)? != frames {
            return unusable("its two halves disagree about the length");
        }
        let rows = Tensor::cat(&[heard, meant], 1)?
            .squeeze(0)?
            .t()?
            .contiguous()?;
        let mut rest = self.joined.forward(&rows)?;
        let mut codes = Vec::with_capacity(CODEBOOKS * frames);
        for book in &self.books {
            let nearest = book.nearest(&rest)?;
            rest = (rest - book.out.forward(&book.sounds.index_select(&nearest, 0)?)?)?;
            codes.extend(nearest.to_vec1::<u32>()?);
        }
        Ok((codes, frames))
    }

    fn tensor(&self, sound: Vec<f32>) -> Result<Tensor> {
        let length = sound.len();
        Ok(Tensor::from_vec(sound, (1, 1, length), &self.place.device)?)
    }

    fn acoustic(&self, sound: &Tensor) -> Result<Tensor> {
        let mut x = self.first.forward(sound)?;
        for block in &self.blocks {
            for unit in &block.units {
                x = unit.forward(&x)?;
            }
            x = block.conv.forward(&block.snake.forward(&x)?)?;
        }
        self.last.forward(&self.last_snake.forward(&x)?)
    }
}

impl Block {
    fn load(
        weights: &Weights,
        index: usize,
        channels: usize,
        stride: usize,
        place: &Place,
    ) -> Result<Self> {
        let name = format!("acoustic_encoder.block.{index}");
        let conv = Conv::load(weights, &format!("{name}.conv1"), channels, place)?;
        Ok(Self {
            units: Residual::load_three(weights, &name, channels, place)?,
            snake: Snake::load(weights, &format!("{name}.snake1"), place)?,
            conv: conv.strided(stride, stride.div_ceil(2)),
        })
    }
}

impl Meaning {
    fn load(weights: &Weights, place: &Place) -> Result<Self> {
        let name = "encoder_semantic";
        let channels = weights.table_shape(&format!("{name}.conv.weight"))?.0;
        let conv = |part: String| Conv::load(weights, &format!("{name}.{part}"), channels, place);
        let block = |block: usize| {
            let unit = |unit: usize| {
                let unit = format!("conv_blocks.{block}.res_units.{unit}");
                Ok((
                    conv(format!("{unit}.conv1"))?,
                    conv(format!("{unit}.conv2"))?,
                ))
            };
            let units = (0..2).map(unit).collect::<Result<_>>()?;
            Ok((units, conv(format!("conv_blocks.{block}.conv"))?))
        };
        Ok(Self {
            first: conv("conv".into())?,
            blocks: (0..2).map(block).collect::<Result<_>>()?,
        })
    }

    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let mut x = self.first.forward(x)?;
        for (units, conv) in &self.blocks {
            for (first, second) in units {
                let y = first.forward(&x.elu(1.0)?)?.elu(1.0)?;
                x = (x + second.forward(&y)?)?;
            }
            x = conv.forward(&x)?;
        }
        Ok(x)
    }
}

impl Book {
    fn load(weights: &Weights, book: usize, place: &Place) -> Result<Self> {
        let name = format!("quantizer.quantizers.{book}");
        let sounds = format!("{name}.codebook.embed");
        let sounds = weights.tensor(&sounds, weights.table_shape(&sounds)?, place)?;
        Ok(Self {
            into: Linear::load(weights, &format!("{name}.project_in"), place)?,
            twice: (sounds.t()?.contiguous()? * 2.0)?,
            squares: sounds.sqr()?.sum(1)?,
            out: Linear::load(weights, &format!("{name}.project_out"), place)?,
            sounds,
        })
    }

    fn nearest(&self, rows: &Tensor) -> Result<Tensor> {
        let scores = self.into.forward(rows)?.matmul(&self.twice)?;
        Ok(scores.broadcast_sub(&self.squares)?.argmax(1)?)
    }
}
