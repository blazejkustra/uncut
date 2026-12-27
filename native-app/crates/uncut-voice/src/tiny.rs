//! Files in the shape of the real model's with a few numbers in them, for tests. What they say is
//! noise.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

use serde_json::{Map, json};

use crate::Voice;

const HIDDEN: usize = 32;
const LATENT: usize = 8;
const MEANING: usize = 64;
const JOINED: usize = LATENT + MEANING;
const ROWS: usize = 8 * 1025;
const STRIDES: [usize; 5] = [8, 5, 4, 2, 3];

const TOKENIZER: &str = r#"{"version":"1.0","truncation":null,"padding":null,"added_tokens":[],"normalizer":null,"pre_tokenizer":{"type":"Whitespace"},"post_processor":null,"decoder":null,"model":{"type":"WordLevel","vocab":{"[UNK]":0},"unk_token":"[UNK]"}}"#;

type Tensors = Vec<(String, Vec<usize>)>;

/// Writes the files under these names.
pub fn write_tiny_model(model: &Path, codec: &Path, tokenizer: &Path) -> io::Result<()> {
    write(model, &reverb())?;
    write(codec, &higgs())?;
    fs::write(tokenizer, TOKENIZER)
}

/// Serves the files under the names the app knows the real ones by, each after a pause. Its address
/// goes into `UNCUT_REVERB_MODEL_URL`.
pub fn serve_tiny_model(pause: Duration) -> io::Result<String> {
    let folder = tempfile::tempdir()?;
    let at = |name: &str| folder.path().join(name);
    let names = [
        "reverb-int4.safetensors",
        "higgs-codec.safetensors",
        "tokenizer.json",
    ];
    write_tiny_model(&at(names[0]), &at(names[1]), &at(names[2]))?;
    let mut files = HashMap::new();
    for name in names {
        files.insert(format!("/{name}"), fs::read(at(name))?);
    }
    let preset = Voice {
        language: "en".into(),
        transcript: "A voice that comes with the model.".into(),
        frames: 100,
        speech_frames: None,
        codes: vec![0; 800],
    };
    let preset = serde_json::to_vec(&preset)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}", listener.local_addr()?);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let asked = lines.next().unwrap_or_default();
            lines.take_while(|line| !line.is_empty()).for_each(drop);
            let path = asked.split(' ').nth(1).unwrap_or_default();
            let body = files.get(path).unwrap_or(&preset);
            std::thread::sleep(pause);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(&[head.as_bytes(), body].concat()).ok();
        }
    });
    Ok(address)
}

fn reverb() -> Tensors {
    let mut all = Tensors::new();
    let mut add = |name: &str, shape: &[usize]| {
        all.push((format!("{name}.weight"), shape.to_vec()));
    };
    add("llm.embed_tokens.table", &[4, 16]);
    add("llm.embed_tokens.project", &[HIDDEN, 16]);
    add("llm.norm", &[HIDDEN]);
    add("audio_embeddings", &[ROWS, HIDDEN]);
    add("audio_heads", &[ROWS, HIDDEN]);
    let layer = |part: &str| format!("llm.layers.0.{part}");
    add(&layer("input_layernorm"), &[HIDDEN]);
    add(&layer("post_attention_layernorm"), &[HIDDEN]);
    add(&layer("self_attn.q_norm"), &[16]);
    add(&layer("self_attn.k_norm"), &[16]);
    add(&layer("self_attn.q_proj"), &[64, HIDDEN]);
    add(&layer("self_attn.k_proj"), &[32, HIDDEN]);
    add(&layer("self_attn.v_proj"), &[32, HIDDEN]);
    add(&layer("self_attn.o_proj"), &[HIDDEN, 64]);
    add(&layer("mlp.up_proj"), &[48, HIDDEN]);
    add(&layer("mlp.gate_proj"), &[48, HIDDEN]);
    add(&layer("mlp.down_proj"), &[HIDDEN, 48]);
    all
}

struct Codec(Tensors);

impl Codec {
    /// With a bias.
    fn table(&mut self, name: &str, rows: usize, columns: usize) {
        self.without_bias(name, rows, columns);
        self.0.push((format!("{name}.bias"), vec![rows]));
    }

    fn without_bias(&mut self, name: &str, rows: usize, columns: usize) {
        self.0.push((format!("{name}.weight"), vec![rows, columns]));
    }

    fn norm(&mut self, name: &str, width: usize) {
        self.0.push((format!("{name}.weight"), vec![width]));
        self.0.push((format!("{name}.bias"), vec![width]));
    }

    fn snake(&mut self, name: &str, channels: usize) {
        self.0.push((format!("{name}.alpha"), vec![1, channels, 1]));
    }

    fn units(&mut self, block: &str, channels: usize) {
        for unit in 1..=3 {
            let name = format!("{block}.res_unit{unit}");
            self.snake(&format!("{name}.snake1"), channels);
            self.table(&format!("{name}.conv1"), channels, channels * 7);
            self.snake(&format!("{name}.snake2"), channels);
            self.table(&format!("{name}.conv2"), channels, channels);
        }
    }

    fn decoder(&mut self) {
        let mut channels = 32;
        self.table("acoustic_decoder.conv1", channels, LATENT * 7);
        for (index, stride) in STRIDES.into_iter().enumerate() {
            let block = format!("acoustic_decoder.block.{index}");
            self.snake(&format!("{block}.snake1"), channels);
            self.table(
                &format!("{block}.conv_t1"),
                channels / 2,
                channels * 2 * stride,
            );
            channels /= 2;
            self.units(&block, channels);
        }
        self.snake("acoustic_decoder.snake1", channels);
        self.table("acoustic_decoder.conv2", 1, channels * 7);
        self.table("fc2", LATENT, JOINED);
    }

    fn encoder(&mut self) {
        let mut channels = 2;
        self.table("acoustic_encoder.conv1", channels, 7);
        for (index, stride) in STRIDES.into_iter().enumerate() {
            let block = format!("acoustic_encoder.block.{index}");
            self.units(&block, channels);
            self.snake(&format!("{block}.snake1"), channels);
            self.table(
                &format!("{block}.conv1"),
                2 * channels,
                channels * 2 * stride,
            );
            channels *= 2;
        }
        self.snake("acoustic_encoder.snake1", channels);
        self.table("acoustic_encoder.conv2", LATENT, channels * 3);
        self.table("fc", JOINED, JOINED);
    }

    fn hubert(&mut self) {
        let name = |part: &str| format!("semantic_model.{part}");
        for (index, kernel) in [10, 3, 3, 3, 3, 2, 2].into_iter().enumerate() {
            let conv = name(&format!("feature_extractor.conv_layers.{index}.conv"));
            self.without_bias(&conv, 8, if index == 0 { kernel } else { 8 * kernel });
        }
        self.norm(&name("feature_extractor.conv_layers.0.layer_norm"), 8);
        self.norm(&name("feature_projection.layer_norm"), 8);
        self.table(&name("feature_projection.projection"), MEANING, 8);
        self.table(
            &name("encoder.pos_conv_embed.conv"),
            MEANING,
            MEANING / 16 * 128,
        );
        self.norm(&name("encoder.layer_norm"), MEANING);
        let layer = |part: &str| name(&format!("encoder.layers.0.{part}"));
        for part in ["q_proj", "k_proj", "v_proj", "out_proj"] {
            self.table(&layer(&format!("attention.{part}")), MEANING, MEANING);
        }
        self.norm(&layer("layer_norm"), MEANING);
        self.table(&layer("feed_forward.intermediate_dense"), MEANING, MEANING);
        self.table(&layer("feed_forward.output_dense"), MEANING, MEANING);
        self.norm(&layer("final_layer_norm"), MEANING);
    }

    fn meaning(&mut self) {
        self.without_bias("encoder_semantic.conv", MEANING, MEANING * 3);
        for block in 0..2 {
            let block = format!("encoder_semantic.conv_blocks.{block}");
            for unit in 0..2 {
                let unit = format!("{block}.res_units.{unit}");
                self.without_bias(&format!("{unit}.conv1"), MEANING, MEANING * 3);
                self.without_bias(&format!("{unit}.conv2"), MEANING, MEANING);
            }
            self.table(&format!("{block}.conv"), MEANING, MEANING * 3);
        }
    }

    fn books(&mut self) {
        for book in 0..8 {
            let book = format!("quantizer.quantizers.{book}");
            self.0
                .push((format!("{book}.codebook.embed"), vec![1024, 4]));
            self.table(&format!("{book}.project_in"), 4, JOINED);
            self.table(&format!("{book}.project_out"), JOINED, 4);
        }
    }
}

fn higgs() -> Tensors {
    let mut codec = Codec(Tensors::new());
    codec.decoder();
    codec.encoder();
    codec.hubert();
    codec.meaning();
    codec.books();
    codec.0
}

fn write(path: &Path, tensors: &Tensors) -> io::Result<()> {
    let (mut header, mut bytes) = (Map::new(), Vec::new());
    let mut number = 7_u32;
    for (name, shape) in tensors {
        let begin = bytes.len();
        let is_scale = name.ends_with("alpha") || name.contains("norm.weight");
        let size = 1.0 / (shape[shape.len() - 1] as f32).sqrt();
        for _ in 0..shape.iter().product() {
            number = number.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let share = (number >> 8) as f32 / (1 << 24) as f32;
            let value = if is_scale {
                0.5 + share
            } else {
                (2.0 * share - 1.0) * size
            };
            bytes.extend(value.to_le_bytes());
        }
        let offsets = [begin, bytes.len()];
        let entry = json!({ "dtype": "F32", "shape": shape, "data_offsets": offsets });
        header.insert(name.clone(), entry);
    }
    let header = serde_json::to_vec(&header)?;
    let length = (header.len() as u64).to_le_bytes();
    fs::write(path, [&length[..], &header, &bytes].concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ModelFiles, Place, SAMPLE_RATE, Speaker, VoiceMaker};

    #[test]
    fn a_recording_becomes_a_voice_that_reads_a_text() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name| folder.path().join(name);
        let files = ModelFiles {
            model: file("model"),
            codec: file("codec"),
            tokenizer: file("tokenizer"),
        };
        write_tiny_model(&files.model, &files.codec, &files.tokenizer).unwrap();
        let rate = SAMPLE_RATE as f32;
        let hum = |at: usize| 0.3 * (at as f32 / rate * 440.0).sin();
        let recording: Vec<f32> = (0..4 * SAMPLE_RATE as usize).map(hum).collect();

        let maker = VoiceMaker::load(&files.codec, &Place::processor()).unwrap();
        let voice = maker.learn(&recording, "I talk like this.", "en").unwrap();
        assert_eq!((voice.frames, voice.codes.len()), (100, 800));
        let too_short = maker.learn(&recording[..SAMPLE_RATE as usize], "Hi.", "en");
        assert!(too_short.unwrap_err().to_string().contains("3 s"));

        let mut loaded = Vec::new();
        let mut hear = |share| loaded.push(share);
        let speaker = Speaker::load(&files, &Place::processor(), &mut hear).unwrap();
        assert_eq!(loaded.last(), Some(&1.0));
        let read = || {
            speaker
                .speak("Read this.", &voice, "en", 3, &mut |_| ())
                .unwrap()
        };
        let sound = read();
        assert!(sound.len() > SAMPLE_RATE as usize / 2, "{}", sound.len());
        assert_eq!(sound, read());
    }
}
