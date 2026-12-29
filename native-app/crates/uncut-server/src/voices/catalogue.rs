//! Reverb's files and its own voices. Sizes and hashes are those of the pinned commits.

use uncut_analysis::models::Expected;

const REVERB: &str = "https://huggingface.co/software-mansion/Reverb-TTS/resolve/d0dd065f2a7147ba6509007409200c802fe720b3";
const CODEC: &str = "https://huggingface.co/software-mansion/higgs-audio-v2-tokenizer-Reverb/resolve/e0d9ccd2935d7f953764a83b09444dc0677a44a0";

pub(super) const LANGUAGES: [&str; 7] = ["en", "de", "fr", "es", "it", "pl", "pt"];
pub(super) const USUAL_VOICE: &str = "en_male_narrator_1";

pub(super) const MODEL: &str = "reverb-int4.safetensors";
pub(super) const CODEC_FILE: &str = "higgs-codec.safetensors";
pub(super) const TOKENIZER: &str = "tokenizer.json";

pub(super) struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub language: &'static str,
    bytes: u64,
    sha256: &'static str,
}

/// A file as it lies in the folder of the model.
pub(super) struct ModelFile {
    pub file: String,
    pub address: String,
    pub expected: Expected,
}

pub(super) fn files() -> impl Iterator<Item = ModelFile> {
    let model = [
        (
            MODEL,
            format!("{REVERB}/model/runntime/int4/model.safetensors"),
            190_532_806,
            "7df6cca18cfe8039cc840721d7d32a84d4747d89e50c30526326a87a9c756e68",
        ),
        (
            CODEC_FILE,
            format!("{CODEC}/combined/safetensors/d8e8/model.safetensors"),
            193_091_970,
            "6f5da87e4bf48b8d15794271cce73983e02873da7e35d4583583b0adc160f3f3",
        ),
        (
            TOKENIZER,
            format!("{REVERB}/model/tokenizer.json"),
            2_170_389,
            "11a8be5d2c46fe27ff15450e91c3cfdfc7b9949f2de8612ae2991d865c51b5fc",
        ),
    ];
    let model = model
        .into_iter()
        .map(|(file, address, bytes, sha256)| ModelFile {
            file: file.to_owned(),
            address,
            expected: Expected { bytes, sha256 },
        });
    model.chain(PRESETS.iter().map(|preset| ModelFile {
        file: preset_file(preset.id),
        address: format!("{REVERB}/{}", preset_file(preset.id)),
        expected: Expected {
            bytes: preset.bytes,
            sha256: preset.sha256,
        },
    }))
}

pub(super) fn preset_file(id: &str) -> String {
    format!("voices/{id}.json")
}

const fn preset(
    id: &'static str,
    name: &'static str,
    language: &'static str,
    bytes: u64,
    sha256: &'static str,
) -> Preset {
    Preset {
        id,
        name,
        language,
        bytes,
        sha256,
    }
}

#[rustfmt::skip]
pub(super) const PRESETS: [Preset; 16] = [
    preset("en_male_narrator_1", "Narrator, male", "en", 7_855, "e69282b398ae1d5adfbb81b462b0ab8d3d5c65c09a64eb72507fa7926e456f69"),
    preset("en_male_narrator_2", "Narrator, male 2", "en", 14_830, "0f57ac5493d7cf89b6152510b9c627c1b49b58d334e42ffa8753006e6abf56aa"),
    preset("en_female_narrator", "Narrator, female", "en", 14_990, "7d7270b9f5134c79427b8d0dbc23f62ce4eebbdbe570b9d3dd90d44ce81d2eff"),
    preset("en_female_whisper", "Whisper, female", "en", 13_933, "624959a3eff869858c58583146fa96d188e5845a473d385de33b78694833c1da"),
    preset("en_male_angry", "Angry, male", "en", 7_017, "24ea16c9e15118ea55cc1dabfd4f37901fc5ba0dcc92c6793988d816a2963ea3"),
    preset("de_male_standard", "German, male", "de", 9_466, "b9ab5c9485fca36c203ac33c9f97b3a500922f6f7de73ca198028639eb2ae8ad"),
    preset("de_female_standard", "German, female", "de", 6_775, "17584e994a0743a0461c82a6dd0493566e2e1f84e617c00a11440016bdef64c7"),
    preset("fr_male_standard", "French, male", "fr", 7_772, "6bdb764082b824729065037d9f61deaf6528f161f862045feb11fedf1e7770ff"),
    preset("fr_female_standard", "French, female", "fr", 6_394, "56895e4055e142fbdbd9b8cade541880d4b5ad3e4d911f844459c3ddced1b1f5"),
    preset("es_male_standard_1", "Spanish, male", "es", 5_365, "287882480b440cde3b77b6f8e9828776cbbbdf59e0f1a8103302ed0d7cf610bb"),
    preset("es_male_standard_2", "Spanish, male 2", "es", 8_087, "374dc5146b6a6eb11360d0347f91dedf1e186a0af8b8a843cc4af29154e7524e"),
    preset("it_male_standard", "Italian, male", "it", 6_448, "ee12da09566c21678a9787423bd70bad6320783b5071cd7e965ba06997cd26e9"),
    preset("it_male_expressive", "Italian, male, expressive", "it", 8_770, "7a447a4d69a570608222665179e4de425297b15adc75fd6c5389411d24f8500a"),
    preset("pl_male_standard", "Polish, male", "pl", 8_867, "5b0b1a001a756a76e8335f2fa8284c65f64325a2639722659e1501192d931309"),
    preset("pt_male_standard", "Portuguese, male", "pt", 6_436, "0849dbf87865791cca55787359d40b18e845cbc1df97b4f69f456c7bad4567c6"),
    preset("pt_female_standard", "Portuguese, female", "pt", 7_164, "aafee267501834987340b26fb8e0081148c7ddbc365f737a5c50643702cf5508"),
];
