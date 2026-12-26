//! The effects the interface has controls for, with the numbers and choices of each. The names of
//! the parameters are those of the modules.

/// A number of an effect. Its limits are in the numbers the interface shows.
#[derive(Debug, PartialEq)]
pub struct Param {
    pub module: &'static str,
    pub key: &'static str,
    pub name: &'static str,
    pub range: (f64, f64),
    pub step: f64,
    pub default: f64,
    pub unit: &'static str,
    /// What is kept times this is what is shown.
    pub times: f64,
    /// At this value the parameter is left out, which turns that part of the effect off.
    pub off: Option<f64>,
}

#[derive(Debug, PartialEq)]
pub enum Choice {
    One {
        key: &'static str,
        name: &'static str,
        of: &'static [(&'static str, &'static str)],
    },
    Switch {
        key: &'static str,
        name: &'static str,
    },
    Colour {
        key: &'static str,
        name: &'static str,
        default: &'static str,
    },
}

#[derive(Debug, PartialEq)]
pub struct Effect {
    pub module: &'static str,
    pub name: &'static str,
    pub choices: &'static [Choice],
    pub params: &'static [Param],
}

const fn number(
    module: &'static str,
    key: &'static str,
    name: &'static str,
    range: (f64, f64),
    step: f64,
    default: f64,
    unit: &'static str,
) -> Param {
    Param {
        module,
        key,
        name,
        range,
        step,
        default,
        unit,
        times: 1.0,
        off: None,
    }
}

/// A share of one, shown as a percentage.
const fn share(
    module: &'static str,
    key: &'static str,
    name: &'static str,
    range: (f64, f64),
    default: f64,
) -> Param {
    Param {
        times: 100.0,
        ..number(module, key, name, range, 1.0, default, "%")
    }
}

pub const ADJUST: &str = "effect.color";
pub const LOOK: &str = "effect.look";
pub const MASK: &str = "effect.mask";

/// From -1 to 1, shown as -100 to 100.
const fn tone(key: &'static str, name: &'static str) -> Param {
    Param {
        times: 100.0,
        ..number(ADJUST, key, name, (-100.0, 100.0), 1.0, 0.0, "")
    }
}

pub static ADJUSTMENTS: [Param; 8] = [
    number(ADJUST, "exposure", "Exposure", (-2.0, 2.0), 0.05, 0.0, "EV"),
    tone("contrast", "Contrast"),
    tone("saturation", "Saturation"),
    tone("temperature", "Temperature"),
    tone("tint", "Tint"),
    tone("highlights", "Highlights"),
    tone("shadows", "Shadows"),
    tone("vibrance", "Vibrance"),
];

pub static LOOK_STRENGTH: Param = share(LOOK, "intensity", "Strength", (0.0, 100.0), 100.0);

pub static LOOKS: [(&str, &str); 16] = [
    ("natural", "Natural"),
    ("warm", "Warm"),
    ("cool", "Cool"),
    ("vintage", "Vintage"),
    ("film", "Film"),
    ("teal-orange", "Teal and orange"),
    ("bw", "Black and white"),
    ("noir", "Noir"),
    ("fade", "Fade"),
    ("vivid", "Vivid"),
    ("moody", "Moody"),
    ("sepia", "Sepia"),
    ("cinematic", "Cinematic"),
    ("pastel", "Pastel"),
    ("golden", "Golden hour"),
    ("arctic", "Arctic"),
];

const fn plain(module: &'static str, name: &'static str, params: &'static [Param]) -> Effect {
    Effect {
        module,
        name,
        choices: &[],
        params,
    }
}

const SHAPES: &[(&str, &str)] = &[("rectangle", "Rectangle"), ("ellipse", "Ellipse")];
const PIXELS: (f64, f64) = (-10_000.0, 10_000.0);
const LENGTHS: (f64, f64) = (0.0, 10_000.0);

/// What "Add effect" offers, in its order.
pub static EFFECTS: [Effect; 17] = [
    plain(
        "effect.blur",
        "Blur",
        &[number(
            "effect.blur",
            "amount",
            "Amount",
            (1.0, 60.0),
            1.0,
            8.0,
            "px",
        )],
    ),
    plain(
        "effect.sharpen",
        "Sharpen",
        &[number(
            "effect.sharpen",
            "amount",
            "Amount",
            (0.1, 2.0),
            0.05,
            0.6,
            "",
        )],
    ),
    plain(
        "effect.vignette",
        "Vignette",
        &[
            share("effect.vignette", "amount", "Amount", (0.0, 100.0), 50.0),
            share("effect.vignette", "size", "Size", (0.0, 100.0), 50.0),
        ],
    ),
    plain(
        "effect.grain",
        "Film grain",
        &[share(
            "effect.grain",
            "amount",
            "Amount",
            (0.0, 100.0),
            35.0,
        )],
    ),
    plain(
        "effect.glow",
        "Glow",
        &[
            share("effect.glow", "amount", "Amount", (0.0, 100.0), 50.0),
            share("effect.glow", "threshold", "Threshold", (0.0, 95.0), 65.0),
            number(
                "effect.glow",
                "radius",
                "Radius",
                (2.0, 60.0),
                1.0,
                16.0,
                "px",
            ),
        ],
    ),
    plain(
        "effect.rgb-split",
        "RGB split",
        &[number(
            "effect.rgb-split",
            "amount",
            "Amount",
            (1.0, 40.0),
            1.0,
            6.0,
            "px",
        )],
    ),
    plain(
        "effect.pixelate",
        "Pixelate",
        &[number(
            "effect.pixelate",
            "size",
            "Size",
            (2.0, 80.0),
            1.0,
            16.0,
            "px",
        )],
    ),
    plain("effect.mirror", "Mirror", &[]),
    plain(
        "effect.posterize",
        "Posterize",
        &[number(
            "effect.posterize",
            "levels",
            "Levels",
            (2.0, 16.0),
            1.0,
            5.0,
            "",
        )],
    ),
    plain("effect.invert", "Invert", &[]),
    plain(
        "effect.shake",
        "Shake",
        &[
            number(
                "effect.shake",
                "amount",
                "Amount",
                (1.0, 80.0),
                1.0,
                12.0,
                "px",
            ),
            number("effect.shake", "speed", "Speed", (0.5, 8.0), 0.1, 3.0, "Hz"),
        ],
    ),
    plain(
        "effect.zoom-pulse",
        "Zoom pulse",
        &[
            share("effect.zoom-pulse", "amount", "Amount", (2.0, 40.0), 8.0),
            number(
                "effect.zoom-pulse",
                "period",
                "Every",
                (0.25, 4.0),
                0.05,
                1.0,
                "s",
            ),
        ],
    ),
    plain(
        "effect.letterbox",
        "Letterbox",
        &[number(
            "effect.letterbox",
            "ratio",
            "Ratio",
            (1.6, 3.0),
            0.01,
            2.39,
            ": 1",
        )],
    ),
    Effect {
        module: "effect.chroma-key",
        name: "Chroma key",
        choices: &[Choice::Colour {
            key: "color",
            name: "Key colour",
            default: "#00ff00",
        }],
        params: &[
            share(
                "effect.chroma-key",
                "tolerance",
                "Tolerance",
                (0.0, 100.0),
                25.0,
            ),
            share(
                "effect.chroma-key",
                "softness",
                "Softness",
                (1.0, 100.0),
                10.0,
            ),
            share(
                "effect.chroma-key",
                "spill",
                "Spill removal",
                (0.0, 100.0),
                50.0,
            ),
        ],
    },
    Effect {
        module: "effect.blend",
        name: "Blend mode",
        choices: &[Choice::One {
            key: "mode",
            name: "Mode",
            of: &[
                ("screen", "Screen"),
                ("normal", "Normal"),
                ("multiply", "Multiply"),
                ("overlay", "Overlay"),
                ("add", "Add"),
                ("lighten", "Lighten"),
                ("darken", "Darken"),
            ],
        }],
        params: &[],
    },
    Effect {
        module: "effect.cutout",
        name: "Remove background",
        choices: &[Choice::One {
            key: "mode",
            name: "Keep",
            of: &[("person", "People"), ("subject", "Subject")],
        }],
        params: &[
            share(
                "effect.cutout",
                "softness",
                "Edge softness",
                (5.0, 100.0),
                100.0,
            ),
            share("effect.cutout", "shrink", "Shrink edge", (0.0, 100.0), 0.0),
        ],
    },
    Effect {
        module: "effect.face-blur",
        name: "Face blur",
        choices: &[Choice::One {
            key: "shape",
            name: "Shape",
            of: &[("ellipse", "Ellipse"), ("rectangle", "Rectangle")],
        }],
        params: &[
            number(
                "effect.face-blur",
                "amount",
                "Amount",
                (2.0, 80.0),
                1.0,
                24.0,
                "px",
            ),
            number(
                "effect.face-blur",
                "feather",
                "Feather",
                (0.0, 100.0),
                1.0,
                12.0,
                "px",
            ),
        ],
    },
];

/// The crop of a clip, a window over its box.
pub static CROP: Effect = Effect {
    module: MASK,
    name: "Crop",
    choices: &[
        Choice::One {
            key: "shape",
            name: "Shape",
            of: SHAPES,
        },
        Choice::Switch {
            key: "invert",
            name: "Show what is outside",
        },
    ],
    params: &[
        number(MASK, "x", "X", PIXELS, 1.0, 0.0, "px"),
        number(MASK, "y", "Y", PIXELS, 1.0, 0.0, "px"),
        number(MASK, "w", "W", LENGTHS, 1.0, 0.0, "px"),
        number(MASK, "h", "H", LENGTHS, 1.0, 0.0, "px"),
        number(
            MASK,
            "radius",
            "Corner radius",
            (0.0, 5000.0),
            1.0,
            0.0,
            "px",
        ),
        number(MASK, "feather", "Feather", (0.0, 500.0), 1.0, 0.0, "px"),
    ],
};

const EQ: &str = "audio.eq";
const COMPRESSOR: &str = "audio.compressor";
pub const DUCK: &str = "audio.duck";

/// What a sound track can do to its sound, in the order it is heard.
pub static VOICE: Effect = plain(
    "audio.voice-enhance",
    "Voice",
    &[share(
        "audio.voice-enhance",
        "amount",
        "Clarity",
        (0.0, 100.0),
        50.0,
    )],
);
pub static DENOISE: Effect = plain(
    "audio.denoise",
    "Denoise",
    &[share(
        "audio.denoise",
        "amount",
        "Amount",
        (0.0, 100.0),
        50.0,
    )],
);
pub static EQUALISER: Effect = plain(
    EQ,
    "EQ",
    &[
        Param {
            off: Some(20.0),
            ..number(EQ, "lowCutHz", "Low cut", (20.0, 1000.0), 10.0, 20.0, "Hz")
        },
        number(EQ, "lowGainDb", "Low", (-24.0, 24.0), 0.5, 0.0, "dB"),
        number(EQ, "lowHz", "Low at", (20.0, 1000.0), 10.0, 120.0, "Hz"),
        number(EQ, "midGainDb", "Middle", (-24.0, 24.0), 0.5, 0.0, "dB"),
        number(
            EQ,
            "midHz",
            "Middle at",
            (100.0, 10_000.0),
            50.0,
            1000.0,
            "Hz",
        ),
        number(EQ, "midQ", "Sharpness", (0.1, 10.0), 0.1, 1.0, ""),
        number(EQ, "highGainDb", "High", (-24.0, 24.0), 0.5, 0.0, "dB"),
        number(
            EQ,
            "highHz",
            "High at",
            (1000.0, 16_000.0),
            100.0,
            8000.0,
            "Hz",
        ),
        Param {
            off: Some(20_000.0),
            ..number(
                EQ,
                "highCutHz",
                "High cut",
                (1000.0, 20_000.0),
                100.0,
                20_000.0,
                "Hz",
            )
        },
    ],
);
pub static COMPRESS: Effect = plain(
    COMPRESSOR,
    "Compressor",
    &[
        number(
            COMPRESSOR,
            "thresholdDb",
            "Threshold",
            (-60.0, 0.0),
            1.0,
            -18.0,
            "dB",
        ),
        number(COMPRESSOR, "ratio", "Ratio", (1.0, 20.0), 0.5, 3.0, ": 1"),
        number(
            COMPRESSOR,
            "attackMs",
            "Attack",
            (1.0, 500.0),
            1.0,
            10.0,
            "ms",
        ),
        number(
            COMPRESSOR,
            "releaseMs",
            "Release",
            (10.0, 1000.0),
            10.0,
            150.0,
            "ms",
        ),
        number(
            COMPRESSOR,
            "makeupDb",
            "Make-up",
            (0.0, 24.0),
            0.5,
            0.0,
            "dB",
        ),
    ],
);
pub static DUCKING: Effect = plain(
    DUCK,
    "Ducking",
    &[
        number(DUCK, "amountDb", "Down by", (-40.0, 0.0), 1.0, -12.0, "dB"),
        number(DUCK, "attackMs", "Attack", (0.0, 2000.0), 10.0, 250.0, "ms"),
        number(
            DUCK,
            "releaseMs",
            "Release",
            (0.0, 5000.0),
            10.0,
            600.0,
            "ms",
        ),
    ],
);

pub static SOUND_EFFECTS: [&Effect; 5] = [&VOICE, &EQUALISER, &COMPRESS, &DENOISE, &DUCKING];

pub fn effect(module: &str) -> Option<&'static Effect> {
    let mut all = EFFECTS.iter().chain([&CROP]);
    all.find(|effect| effect.module == module)
        .or_else(|| sound_effect(module))
}

fn sound_effect(module: &str) -> Option<&'static Effect> {
    let mut all = SOUND_EFFECTS.into_iter();
    all.find(|effect| effect.module == module)
}

#[cfg(test)]
pub fn builtin() -> uncut_model::Modules {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    uncut_model::Modules::load(&folder.join("../../../spec/modules/builtin")).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_effects() -> impl Iterator<Item = &'static Effect> {
        EFFECTS.iter().chain([&CROP]).chain(SOUND_EFFECTS)
    }

    #[test]
    fn every_number_is_one_of_its_module_with_the_same_limits_and_default() {
        let modules = builtin();
        let params = all_effects().flat_map(|effect| effect.params);
        for param in params.chain(&ADJUSTMENTS).chain([&LOOK_STRENGTH]) {
            let manifest = &modules.get(param.module).unwrap().manifest;
            let known = &manifest["params"]["properties"][param.key];
            assert!(known.is_object(), "{} {}", param.module, param.key);
            let limit = |key: &str| known[key].as_f64().map(|it| it * param.times);
            let (least, most) = param.range;
            assert!(limit("minimum").is_none_or(|it| it <= least), "{param:?}");
            assert!(limit("maximum").is_none_or(|it| it >= most), "{param:?}");
            assert!(
                limit("default").is_none_or(|it| it == param.default),
                "{param:?}"
            );
        }
    }

    #[test]
    fn every_choice_is_one_its_module_takes() {
        let modules = builtin();
        for effect in all_effects() {
            let manifest = &modules.get(effect.module).unwrap().manifest;
            for choice in effect.choices {
                let Choice::One { key, of, .. } = choice else {
                    continue;
                };
                let known = manifest["params"]["properties"][*key]["enum"].as_array();
                for (id, _) in *of {
                    assert!(known.unwrap().iter().any(|it| it == id), "{id}");
                }
            }
        }
    }
}
