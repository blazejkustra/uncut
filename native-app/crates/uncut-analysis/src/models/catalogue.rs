//! The ggml files of whisper.cpp that Uncut knows. Sizes and hashes are those of
//! huggingface.co/ggerganov/whisper.cpp on 2026-10-12.

pub(super) const USUAL_ADDRESS: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

#[derive(Debug, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: &'static str,
    pub file: &'static str,
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    /// What whisper.cpp calls the parts of this model that follow the sound.
    pub attention: &'static str,
    /// Hears other languages than English.
    pub is_multilingual: bool,
    /// Shown to people. The others are for tests.
    pub is_offered: bool,
}

static MODELS: [ModelInfo; 5] = [
    ModelInfo {
        id: "large-v3-turbo-q5_0",
        file: "ggml-large-v3-turbo-q5_0.bin",
        name: "Large v3 Turbo",
        bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        attention: "large.v3.turbo",
        is_multilingual: true,
        is_offered: true,
    },
    ModelInfo {
        id: "small",
        file: "ggml-small.bin",
        name: "Small",
        bytes: 487_601_967,
        sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
        attention: "small",
        is_multilingual: true,
        is_offered: true,
    },
    ModelInfo {
        id: "base",
        file: "ggml-base.bin",
        name: "Base",
        bytes: 147_951_465,
        sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
        attention: "base",
        is_multilingual: true,
        is_offered: true,
    },
    ModelInfo {
        id: "base.en",
        file: "ggml-base.en.bin",
        name: "Base (English only)",
        bytes: 147_964_211,
        sha256: "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002",
        attention: "base.en",
        is_multilingual: false,
        is_offered: false,
    },
    ModelInfo {
        id: "tiny.en",
        file: "ggml-tiny.en.bin",
        name: "Tiny (English only)",
        bytes: 77_704_715,
        sha256: "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f",
        attention: "tiny.en",
        is_multilingual: false,
        is_offered: false,
    },
];

/// Hears many languages, and is the best one that is offered.
pub fn usual_model() -> &'static ModelInfo {
    &MODELS[0]
}

pub fn models() -> &'static [ModelInfo] {
    &MODELS
}

pub fn model_named(id: &str) -> Option<&'static ModelInfo> {
    MODELS.iter().find(|model| model.id == id)
}
