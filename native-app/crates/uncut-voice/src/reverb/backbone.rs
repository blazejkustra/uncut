//! The transformer. The prompt and the voice's frames never look at the frames that are made, so
//! they are read once, and each look runs the new frames only.

use std::path::Path;

use candle_core::{D, DType, Tensor};

use super::MASK;
use super::sampler::Guess;
use crate::error::{Result, unusable};
use crate::place::Place;
use crate::voice::CODEBOOKS;
use crate::weights::Weights;

const EPSILON: f64 = 1e-6;
const ROPE_BASE: f64 = 1e6;
const CODES: usize = MASK as usize + 1;
const COARSE_BOOKS: usize = 2;
/// How much more the fine books look at the voice itself.
const VOICE_BIAS: f64 = 1.0;
/// How far the second look at the fine books goes beyond the first.
const GUIDANCE: f32 = 0.5;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Books {
    Coarse,
    Fine,
}

impl Books {
    fn count(self) -> usize {
        match self {
            Self::Coarse => COARSE_BOOKS,
            Self::Fine => CODEBOOKS - COARSE_BOOKS,
        }
    }
}

pub(super) struct Backbone {
    place: Place,
    weights: Weights,
    layers: Vec<Layer>,
    norm: Tensor,
    project: Tensor,
    sounds: Tensor,
    coarse: Tensor,
    fine: Tensor,
}

struct Layer {
    before_attention: Tensor,
    q: Tensor,
    k: Tensor,
    v: Tensor,
    o: Tensor,
    q_norm: Tensor,
    k_norm: Tensor,
    before_mlp: Tensor,
    up: Tensor,
    gate: Tensor,
    down: Tensor,
}

/// Keys and values that later rows look at.
type Kept = (Tensor, Tensor);

struct Turn {
    cos: Tensor,
    sin: Tensor,
}

/// A prompt and a voice that were read, for the frames after them.
pub(super) struct Reading<'a> {
    backbone: &'a Backbone,
    kept: Vec<Kept>,
    turn: Turn,
    bias: Tensor,
    frames: usize,
}

const TABLE: &str = "llm.embed_tokens.table.weight";

impl Backbone {
    pub fn load(path: &Path, place: &Place, progress: &mut dyn FnMut(f64)) -> Result<Self> {
        let weights = Weights::open(path)?;
        let hidden = weights.length("llm.norm.weight")?;
        let has_layer =
            |index: &usize| weights.has(&format!("llm.layers.{index}.self_attn.q_norm.weight"));
        let count = (0..).take_while(has_layer).count();
        if count == 0 {
            return unusable("it has no layers");
        }
        let mut layers = Vec::with_capacity(count);
        for index in 0..count {
            layers.push(Layer::load(&weights, index, place)?);
            place.device.synchronize()?;
            progress((index + 1) as f64 / (count + 1) as f64);
        }
        let table =
            |name: &str, place: &Place| weights.tensor(name, weights.table_shape(name)?, place);
        let heads = table("audio_heads.weight", &place.exact())?;
        let heads = heads.reshape((CODEBOOKS, CODES, hidden))?;
        let heads = heads.broadcast_sub(&heads.mean_keepdim(1)?)?;
        let part = |from: usize, count: usize| -> Result<Tensor> {
            let part = heads.narrow(0, from, count)?;
            Ok(part.reshape((count * CODES, hidden))?.t()?.contiguous()?)
        };
        let backbone = Self {
            layers,
            norm: weights.tensor("llm.norm.weight", hidden, &place.exact())?,
            project: table("llm.embed_tokens.project.weight", place)?
                .t()?
                .contiguous()?,
            sounds: table("audio_embeddings.weight", place)?,
            coarse: part(0, COARSE_BOOKS)?,
            fine: part(COARSE_BOOKS, CODEBOOKS - COARSE_BOOKS)?,
            place: place.clone(),
            weights,
        };
        progress(1.0);
        Ok(backbone)
    }

    /// Takes in the prompt and the voice, for `frames` frames after them.
    pub fn read(
        &self,
        prompt: &[u32],
        voice: &[u32],
        voice_frames: usize,
        frames: usize,
    ) -> Result<Reading<'_>> {
        let before = prompt.len() + voice_frames;
        let words = self.words(prompt)?;
        let mut x = Tensor::cat(&[&words, &self.frames(voice, voice_frames)?], 0)?;
        let turn = self.turn(0, before)?;
        let mut kept = Vec::with_capacity(self.layers.len());
        for layer in &self.layers {
            let own;
            (x, own) = layer.forward(&x, &turn, None, None)?;
            kept.push(own);
        }
        let mut bias = vec![0.0_f32; before + frames];
        bias[prompt.len()..before].fill(VOICE_BIAS as f32);
        Ok(Reading {
            backbone: self,
            kept,
            turn: self.turn(before, before + frames)?,
            bias: Tensor::from_vec(bias, before + frames, &self.place.device)?,
            frames,
        })
    }

    fn words(&self, prompt: &[u32]) -> Result<Tensor> {
        let (count, width) = self.weights.table_shape(TABLE)?;
        let mut rows = Vec::with_capacity(prompt.len() * width);
        for word in prompt {
            let word = *word as usize;
            if word >= count {
                return unusable("its words don't fit it");
            }
            rows.extend(self.weights.rows(TABLE, word..word + 1)?);
        }
        let rows = Tensor::from_vec(rows, (prompt.len(), width), &self.place.device)?;
        Ok(rows.to_dtype(self.place.dtype)?.matmul(&self.project)?)
    }

    /// A row for each frame: the sum of its codes' rows.
    fn frames(&self, codes: &[u32], frames: usize) -> Result<Tensor> {
        let row_of =
            |frame: usize, book: usize| (book * CODES) as u32 + codes[book * frames + frame];
        let rows = (0..frames).flat_map(|frame| (0..CODEBOOKS).map(move |book| (frame, book)));
        let rows: Vec<u32> = rows.map(|(frame, book)| row_of(frame, book)).collect();
        let rows = Tensor::from_vec(rows, frames * CODEBOOKS, &self.place.device)?;
        let rows = self.sounds.index_select(&rows, 0)?;
        let width = rows.dim(1)?;
        Ok(rows.reshape((frames, CODEBOOKS, width))?.sum(1)?)
    }

    fn turn(&self, from: usize, to: usize) -> Result<Turn> {
        let width = self.layers[0].q_norm.dim(0)?;
        let angles = |of: fn(f64) -> f64| -> Result<Tensor> {
            let half = width / 2;
            let row = |at: usize| {
                (0..width).map(move |column| {
                    let step = (2 * (column % half)) as f64 / width as f64;
                    of(at as f64 / ROPE_BASE.powf(step)) as f32
                })
            };
            let values: Vec<f32> = (from..to).flat_map(row).collect();
            let values = Tensor::from_vec(values, (to - from, width), &self.place.device)?;
            Ok(values.to_dtype(self.place.dtype)?)
        };
        Ok(Turn {
            cos: angles(f64::cos)?,
            sin: angles(f64::sin)?,
        })
    }
}

impl Layer {
    fn load(weights: &Weights, index: usize, place: &Place) -> Result<Self> {
        let whole = |name: &str| {
            let name = format!("llm.layers.{index}.{name}.weight");
            let table = weights.tensor(&name, weights.table_shape(&name)?, place)?;
            Ok::<_, crate::VoiceError>(table.t()?.contiguous()?)
        };
        let row = |name: &str| {
            let name = format!("llm.layers.{index}.{name}.weight");
            weights.tensor(&name, weights.length(&name)?, &place.exact())
        };
        Ok(Self {
            before_attention: row("input_layernorm")?,
            q: whole("self_attn.q_proj")?,
            k: whole("self_attn.k_proj")?,
            v: whole("self_attn.v_proj")?,
            o: whole("self_attn.o_proj")?,
            q_norm: row("self_attn.q_norm")?,
            k_norm: row("self_attn.k_norm")?,
            before_mlp: row("post_attention_layernorm")?,
            up: whole("mlp.up_proj")?,
            gate: whole("mlp.gate_proj")?,
            down: whole("mlp.down_proj")?,
        })
    }

    fn forward(
        &self,
        x: &Tensor,
        turn: &Turn,
        kept: Option<&Kept>,
        bias: Option<&Tensor>,
    ) -> Result<(Tensor, Kept)> {
        let rows = x.dim(0)?;
        let width = self.q_norm.dim(0)?;
        let h = normed(x, &self.before_attention)?;
        let heads = |by: &Tensor| -> Result<Tensor> {
            Ok(h.matmul(by)?
                .reshape((rows, (), width))?
                .transpose(0, 1)?
                .contiguous()?)
        };
        let q = turned(&normed(&heads(&self.q)?, &self.q_norm)?, turn)?;
        let k = turned(&normed(&heads(&self.k)?, &self.k_norm)?, turn)?;
        let v = heads(&self.v)?;
        let own = (k, v);
        let (k, v) = match kept {
            Some((k, v)) => (Tensor::cat(&[k, &own.0], 1)?, Tensor::cat(&[v, &own.1], 1)?),
            None => own.clone(),
        };
        let shared = q.dim(0)? / k.dim(0)?;
        let (k, v) = (repeated(&k, shared)?, repeated(&v, shared)?);
        let scores = q.matmul(&k.transpose(1, 2)?.contiguous()?)?;
        let mut scores = scores
            .to_dtype(DType::F32)?
            .affine((width as f64).powf(-0.5), 0.0)?;
        if let Some(bias) = bias {
            scores = scores.broadcast_add(bias)?;
        }
        let looked = softmax(&scores)?.to_dtype(v.dtype())?.matmul(&v)?;
        let looked = looked.transpose(0, 1)?.contiguous()?.reshape((rows, ()))?;
        let x = (x + looked.matmul(&self.o)?)?;
        let h = normed(&x, &self.before_mlp)?;
        let inner = (h.matmul(&self.up)? * h.matmul(&self.gate)?.silu()?)?;
        Ok(((x + inner.matmul(&self.down)?)?, own))
    }
}

/// In full precision: squares don't fit into half of it.
fn normed(x: &Tensor, weight: &Tensor) -> Result<Tensor> {
    let whole = x.to_dtype(DType::F32)?;
    let size = whole.sqr()?.mean_keepdim(D::Minus1)?.affine(1.0, EPSILON)?;
    let normed = whole.broadcast_div(&size.sqrt()?)?.broadcast_mul(weight)?;
    Ok(normed.to_dtype(x.dtype())?)
}

fn turned(x: &Tensor, turn: &Turn) -> Result<Tensor> {
    let half = x.dim(D::Minus1)? / 2;
    let (first, second) = (
        x.narrow(D::Minus1, 0, half)?,
        x.narrow(D::Minus1, half, half)?,
    );
    let across = Tensor::cat(&[&second.neg()?, &first], D::Minus1)?;
    Ok((x.broadcast_mul(&turn.cos)? + across.broadcast_mul(&turn.sin)?)?)
}

/// Each head's rows for the `times` heads that share them.
fn repeated(x: &Tensor, times: usize) -> Result<Tensor> {
    let (heads, rows, width) = x.dims3()?;
    let x = x.unsqueeze(1)?.expand((heads, times, rows, width))?;
    Ok(x.contiguous()?.reshape((heads * times, rows, width))?)
}

fn softmax(x: &Tensor) -> Result<Tensor> {
    let shifted = x.broadcast_sub(&x.max_keepdim(D::Minus1)?)?.exp()?;
    Ok(shifted.broadcast_div(&shifted.sum_keepdim(D::Minus1)?)?)
}

impl Reading<'_> {
    /// How likely each code is, frame by frame, with a row for each book.
    pub fn logits(&self, codes: &[u32], books: Books) -> Result<Vec<f32>> {
        let backbone = self.backbone;
        let bias = (books == Books::Fine).then_some(&self.bias);
        let mut x = backbone.frames(codes, self.frames)?;
        for (layer, kept) in backbone.layers.iter().zip(&self.kept) {
            (x, _) = layer.forward(&x, &self.turn, Some(kept), bias)?;
        }
        let x = normed(&x, &backbone.norm)?.to_dtype(DType::F32)?;
        let heads = match books {
            Books::Coarse => &backbone.coarse,
            Books::Fine => &backbone.fine,
        };
        Ok(x.matmul(heads)?.flatten_all()?.to_vec1()?)
    }

    pub fn guess(&self, codes: &[u32], books: Books, first: Option<&[f32]>) -> Result<Guess> {
        self.best(&self.logits(codes, books)?, books, first)
    }

    /// The likeliest code of each book and frame, and how sure that is.
    pub fn best(&self, logits: &[f32], books: Books, first: Option<&[f32]>) -> Result<Guess> {
        let (books, frames) = (books.count(), self.frames);
        if logits.len() != books * frames * CODES {
            return unusable("its answer has another size");
        }
        let mut guess = Guess {
            best: vec![0; books * frames],
            confidence: vec![0.0; books * frames],
        };
        for (at, row) in logits.as_chunks::<CODES>().0.iter().enumerate() {
            let first = first.map(|first| &first[at * CODES..(at + 1) * CODES]);
            let score = |code: usize| match first {
                Some(first) => (1.0 + GUIDANCE) * row[code] - GUIDANCE * first[code],
                None => row[code],
            };
            let codes = 0..MASK as usize;
            let best = codes.fold(0, |best, code| {
                if score(code) > score(best) {
                    code
                } else {
                    best
                }
            });
            let slot = (at % books) * frames + at / books;
            guess.best[slot] = best as u32;
            guess.confidence[slot] = log_share(row, best);
        }
        Ok(guess)
    }
}

fn log_share(row: &[f32], of: usize) -> f32 {
    let most = row.iter().copied().fold(f32::MIN, f32::max);
    let sum: f32 = row.iter().map(|value| (value - most).exp()).sum();
    row[of] - most - sum.ln()
}
