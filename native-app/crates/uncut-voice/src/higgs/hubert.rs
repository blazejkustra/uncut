//! What a recording says, frame by frame: HuBERT, with the mean of what all its layers see.

use candle_core::{D, Tensor};

use super::parts::{Conv, Linear, Norm};
use crate::error::{Result, unusable};
use crate::place::Place;
use crate::weights::Weights;

const STRIDES: [usize; 7] = [5, 2, 2, 2, 2, 2, 2];
const GROUPS: usize = 16;
const HEAD_WIDTH: usize = 64;
/// The codec has half as many frames.
const EVERY: usize = 2;

pub(super) struct Hubert {
    features: Vec<Conv>,
    first_norm: Norm,
    before_projection: Norm,
    projection: Linear,
    place_of: Conv,
    before_layers: Norm,
    layers: Vec<Layer>,
}

struct Layer {
    q: Linear,
    k: Linear,
    v: Linear,
    o: Linear,
    after_attention: Norm,
    wide: Linear,
    narrow: Linear,
    after_mlp: Norm,
}

impl Hubert {
    pub fn load(weights: &Weights, place: &Place) -> Result<Self> {
        let name = |part: &str| format!("semantic_model.{part}");
        let mut features: Vec<Conv> = Vec::new();
        for (index, stride) in STRIDES.into_iter().enumerate() {
            let conv = name(&format!("feature_extractor.conv_layers.{index}.conv"));
            let inputs = features.last().map_or(1, Conv::outputs);
            features.push(Conv::load(weights, &conv, inputs, place)?.strided(stride, 0));
        }
        let projection = name("feature_projection.projection");
        let hidden = weights.table_shape(&format!("{projection}.weight"))?.0;
        let place_of = name("encoder.pos_conv_embed.conv");
        let place_of = Conv::load(weights, &place_of, hidden / GROUPS, place)?;
        let kernel = weights
            .table_shape(&name("encoder.pos_conv_embed.conv.weight"))?
            .1;
        let kernel = kernel / (hidden / GROUPS);
        let layer = |index: usize| name(&format!("encoder.layers.{index}"));
        let layers = (0..).map(layer);
        let layers = layers.take_while(|layer| weights.has(&format!("{layer}.layer_norm.weight")));
        let layers = layers.map(|layer| Layer::load(weights, &layer, place));
        Ok(Self {
            features,
            first_norm: Norm::load(
                weights,
                &name("feature_extractor.conv_layers.0.layer_norm"),
                place,
            )?,
            before_projection: Norm::load(weights, &name("feature_projection.layer_norm"), place)?,
            projection: Linear::load(weights, &projection, place)?,
            place_of: place_of.grouped(GROUPS, kernel / 2),
            before_layers: Norm::load(weights, &name("encoder.layer_norm"), place)?,
            layers: layers.collect::<Result<_>>()?,
        })
    }

    /// `[1, 1, samples]` at 16 kHz to `[1, hidden, frames]`.
    pub fn forward(&self, sound: &Tensor) -> Result<Tensor> {
        let mut x = sound.clone();
        for (index, conv) in self.features.iter().enumerate() {
            x = conv.forward(&x)?;
            if index == 0 {
                x = self.first_norm.forward_channels(&x)?;
            }
            x = x.gelu_erf()?;
        }
        let x = x.squeeze(0)?.t()?.contiguous()?;
        let x = self
            .projection
            .forward(&self.before_projection.forward(&x)?)?;
        let frames = x.dim(0)?;
        if frames % EVERY != 0 {
            return unusable("its frames don't fit the codec's");
        }
        let around = self.place_of.forward(&x.t()?.contiguous()?.unsqueeze(0)?)?;
        let around = around.narrow(D::Minus1, 0, frames)?.gelu_erf()?;
        let around = around.squeeze(0)?.t()?.contiguous()?;
        let mut x = self.before_layers.forward(&(x + around)?)?;
        let mut sum = x.clone();
        for layer in &self.layers {
            x = layer.forward(&x)?;
            sum = (sum + &x)?;
        }
        let mean = (sum / (self.layers.len() + 1) as f64)?;
        let kept = mean.reshape((frames / EVERY, EVERY, ()))?.narrow(1, 0, 1)?;
        Ok(kept.squeeze(1)?.t()?.contiguous()?.unsqueeze(0)?)
    }
}

impl Layer {
    fn load(weights: &Weights, name: &str, place: &Place) -> Result<Self> {
        let linear = |part: &str| Linear::load(weights, &format!("{name}.{part}"), place);
        let norm = |part: &str| Norm::load(weights, &format!("{name}.{part}"), place);
        Ok(Self {
            q: linear("attention.q_proj")?,
            k: linear("attention.k_proj")?,
            v: linear("attention.v_proj")?,
            o: linear("attention.out_proj")?,
            after_attention: norm("layer_norm")?,
            wide: linear("feed_forward.intermediate_dense")?,
            narrow: linear("feed_forward.output_dense")?,
            after_mlp: norm("final_layer_norm")?,
        })
    }

    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let rows = x.dim(0)?;
        let heads = |by: &Linear| -> Result<Tensor> {
            let x = by.forward(x)?.reshape((rows, (), HEAD_WIDTH))?;
            Ok(x.transpose(0, 1)?.contiguous()?)
        };
        let scores = heads(&self.q)?.matmul(&heads(&self.k)?.transpose(1, 2)?.contiguous()?)?;
        let scores = (scores / (HEAD_WIDTH as f64).sqrt())?;
        let shares = scores
            .broadcast_sub(&scores.max_keepdim(D::Minus1)?)?
            .exp()?;
        let shares = shares.broadcast_div(&shares.sum_keepdim(D::Minus1)?)?;
        let looked = shares.matmul(&heads(&self.v)?)?;
        let looked = looked.transpose(0, 1)?.contiguous()?.reshape((rows, ()))?;
        let x = self
            .after_attention
            .forward(&(x + self.o.forward(&looked)?)?)?;
        let inner = self.narrow.forward(&self.wide.forward(&x)?.gelu_erf()?)?;
        self.after_mlp.forward(&(x + inner)?)
    }
}
