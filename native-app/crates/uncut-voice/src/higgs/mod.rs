//! The codec: a voice's codes become its sound, and a recording becomes codes.

mod decoder;
mod encoder;
mod hubert;
mod parts;

pub(crate) use self::decoder::Decoder;
pub(crate) use self::encoder::Encoder;
