//! Pieces that both ways of the codec use. Sounds are `[1, channels, time]`.

use candle_core::Tensor;

use crate::error::{Result, unusable};
use crate::place::Place;
use crate::weights::Weights;

pub(super) struct Conv {
    weight: Tensor,
    bias: Option<Tensor>,
    padding: usize,
    stride: usize,
    dilation: usize,
    groups: usize,
}

impl Conv {
    /// A conv that keeps the length, with the kernel the weight's shape gives.
    pub fn load(weights: &Weights, name: &str, inputs: usize, place: &Place) -> Result<Self> {
        let stored = format!("{name}.weight");
        let (outputs, columns) = weights.table_shape(&stored)?;
        if inputs == 0 || columns % inputs != 0 {
            return unusable(format!("{stored} has another shape"));
        }
        let kernel = columns / inputs;
        let bias = format!("{name}.bias");
        let bias = if weights.has(&bias) {
            Some(weights.tensor(&bias, (1, outputs, 1), place)?)
        } else {
            None
        };
        Ok(Self {
            weight: weights.tensor(&stored, (outputs, inputs, kernel), place)?,
            bias,
            padding: (kernel - 1) / 2,
            stride: 1,
            dilation: 1,
            groups: 1,
        })
    }

    pub fn strided(mut self, stride: usize, padding: usize) -> Self {
        (self.stride, self.padding) = (stride, padding);
        self
    }

    pub fn dilated(mut self, dilation: usize) -> Self {
        self.padding *= dilation;
        self.dilation = dilation;
        self
    }

    pub fn grouped(mut self, groups: usize, padding: usize) -> Self {
        (self.groups, self.padding) = (groups, padding);
        self
    }

    pub fn outputs(&self) -> usize {
        self.weight.dims()[0]
    }

    pub fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let x = x.conv1d(
            &self.weight,
            self.padding,
            self.stride,
            self.dilation,
            self.groups,
        )?;
        Ok(match &self.bias {
            Some(bias) => x.broadcast_add(bias)?,
            None => x,
        })
    }
}

pub(super) struct Snake {
    alpha: Tensor,
}

impl Snake {
    pub fn load(weights: &Weights, name: &str, place: &Place) -> Result<Self> {
        let name = format!("{name}.alpha");
        let channels = weights.length(&name)?;
        Ok(Self {
            alpha: weights.tensor(&name, (1, channels, 1), place)?,
        })
    }

    pub fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let waves = x.broadcast_mul(&self.alpha)?.sin()?.sqr()?;
        Ok((x + waves.broadcast_div(&self.alpha)?)?)
    }
}

pub(super) struct Residual {
    snake1: Snake,
    conv1: Conv,
    snake2: Snake,
    conv2: Conv,
}

impl Residual {
    /// The three units of a block, each looking further around itself.
    pub fn load_three(
        weights: &Weights,
        block: &str,
        channels: usize,
        place: &Place,
    ) -> Result<Vec<Self>> {
        let unit = |(index, dilation): (usize, usize)| {
            let name = format!("{block}.res_unit{}", index + 1);
            let conv1 = Conv::load(weights, &format!("{name}.conv1"), channels, place)?;
            Ok(Self {
                snake1: Snake::load(weights, &format!("{name}.snake1"), place)?,
                conv1: conv1.dilated(dilation),
                snake2: Snake::load(weights, &format!("{name}.snake2"), place)?,
                conv2: Conv::load(weights, &format!("{name}.conv2"), channels, place)?,
            })
        };
        [1, 3, 9].into_iter().enumerate().map(unit).collect()
    }

    pub fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let y = self.conv1.forward(&self.snake1.forward(x)?)?;
        Ok((x + self.conv2.forward(&self.snake2.forward(&y)?)?)?)
    }
}

/// Rows times a table, plus a row.
pub(super) struct Linear {
    weight: Tensor,
    bias: Tensor,
}

impl Linear {
    pub fn load(weights: &Weights, name: &str, place: &Place) -> Result<Self> {
        let stored = format!("{name}.weight");
        let (outputs, inputs) = weights.table_shape(&stored)?;
        let weight = weights.tensor(&stored, (outputs, inputs), place)?;
        Ok(Self {
            weight: weight.t()?.contiguous()?,
            bias: weights.tensor(&format!("{name}.bias"), outputs, place)?,
        })
    }

    pub fn forward(&self, x: &Tensor) -> Result<Tensor> {
        Ok(x.matmul(&self.weight)?.broadcast_add(&self.bias)?)
    }
}

/// Each row gets the same mean and spread.
pub(super) struct Norm {
    weight: Tensor,
    bias: Tensor,
}

const EPSILON: f64 = 1e-5;

impl Norm {
    pub fn load(weights: &Weights, name: &str, place: &Place) -> Result<Self> {
        let name = |part: &str| format!("{name}.{part}");
        let width = weights.length(&name("weight"))?;
        Ok(Self {
            weight: weights.tensor(&name("weight"), width, place)?,
            bias: weights.tensor(&name("bias"), width, place)?,
        })
    }

    pub fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let x = evened(x)?.broadcast_mul(&self.weight)?;
        Ok(x.broadcast_add(&self.bias)?)
    }

    /// The same for each channel over the time.
    pub fn forward_channels(&self, x: &Tensor) -> Result<Tensor> {
        let channels = (1, (), 1);
        let x = evened(x)?.broadcast_mul(&self.weight.reshape(channels)?)?;
        Ok(x.broadcast_add(&self.bias.reshape(channels)?)?)
    }
}

fn evened(x: &Tensor) -> Result<Tensor> {
    let last = candle_core::D::Minus1;
    let x = x.broadcast_sub(&x.mean_keepdim(last)?)?;
    let spread = x.sqr()?.mean_keepdim(last)?.affine(1.0, EPSILON)?.sqrt()?;
    Ok(x.broadcast_div(&spread)?)
}
