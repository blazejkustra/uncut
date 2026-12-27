//! Encoding with the Mac's own encoders, and the file AVFoundation writes from it.

mod compressor;
pub(crate) mod sample;
mod sink;
mod small_copy;
pub(crate) mod writer;

use std::sync::{Arc, OnceLock};

use uncut_media::{Codec, EncodeSettings, Encoder, Encoders, FrameSink, MediaError};

use self::compressor::is_there_one_for;
use self::sink::MacSink;
pub use self::small_copy::{SMALL_COPY_QUALITY, SmallCopyQuality, draw_small_copy};

const CODECS: [Codec; 2] = [Codec::H264, Codec::Hevc];

/// H.264 and HEVC through VideoToolbox. ProRes is the software encoder's.
pub fn mac_encoders() -> Arc<dyn Encoders> {
    Arc::new(MacEncoders::default())
}

#[derive(Default)]
struct MacEncoders {
    known: OnceLock<Vec<Codec>>,
}

impl MacEncoders {
    fn known(&self) -> &[Codec] {
        self.known.get_or_init(|| {
            let codecs = CODECS.into_iter();
            codecs.filter(|codec| is_there_one_for(*codec)).collect()
        })
    }
}

impl Encoders for MacEncoders {
    fn available(&self) -> Vec<(Codec, Encoder)> {
        let known = self.known().iter();
        known.map(|codec| (*codec, Encoder::Hardware)).collect()
    }

    fn open(&self, settings: &EncodeSettings) -> Result<Box<dyn FrameSink>, MediaError> {
        let is_ours =
            settings.encoder == Encoder::Hardware && self.known().contains(&settings.codec);
        if !is_ours {
            let codec = settings.codec;
            return Err(MediaError::Unsupported(format!(
                "this Mac has no encoder for {codec:?}"
            )));
        }
        Ok(Box::new(MacSink::new(settings)?))
    }
}
