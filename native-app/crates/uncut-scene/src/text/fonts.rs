use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use parley::FontContext;
use parley::fontique::{Blob, Collection, CollectionOptions, FontInfoOverride, SourceCache};
use parley::style::{FontFamilyName, FontStyle, GenericFamily};
use skrifa::FontRef;
use skrifa::raw::TableProvider as _;

use super::emoji;
use super::font_files::{family_by_name, read_font};

macro_rules! bundled {
    ($family:expr, $file:literal) => {
        (
            $family,
            include_bytes!(concat!("../../../../assets/fonts/", $file)).as_slice(),
        )
    };
}

const BUNDLED: [(&str, &[u8]); 11] = [
    bundled!("Inter", "Inter-Variable.ttf"),
    bundled!("Inter", "Inter-Italic-Variable.ttf"),
    bundled!("JetBrains Mono", "JetBrainsMono-Variable.ttf"),
    bundled!("JetBrains Mono", "JetBrainsMono-Italic-Variable.ttf"),
    bundled!("DM Sans", "DMSans-Variable.ttf"),
    bundled!("DM Mono", "DMMono-Regular.ttf"),
    bundled!("DM Mono", "DMMono-Medium.ttf"),
    bundled!(STAND_IN, "LiberationSans-Regular.ttf"),
    bundled!(STAND_IN, "LiberationSans-Italic.ttf"),
    bundled!(STAND_IN, "LiberationSans-Bold.ttf"),
    bundled!(STAND_IN, "LiberationSans-BoldItalic.ttf"),
];

/// As wide as Helvetica, letter by letter. It has letters that DM Sans lacks, the Greek and the
/// Cyrillic ones, so that lines break at the same place on every system.
const STAND_IN: &str = "Liberation Sans";
const MONO: &str = "JetBrains Mono";

/// The fonts behind a generic name, before those of the system. A server has no interface with
/// fonts of its own.
const GENERIC: &[(GenericFamily, &str)] = if cfg!(target_os = "macos") {
    &[(GenericFamily::SansSerif, STAND_IN)]
} else {
    &[
        (GenericFamily::SansSerif, STAND_IN),
        (GenericFamily::SystemUi, "Inter"),
        (GenericFamily::Monospace, MONO),
    ]
};
/// Its upright and its slanted letters are two files, which both call themselves upright.
const INSTALLED_MONO: &str = ".SF NS Mono";
const SYSTEM_MONO: &str = if cfg!(target_os = "macos") {
    "System Mono"
} else {
    MONO
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FontName {
    Named(Arc<str>),
    /// The font of the system's own interface.
    System,
    SystemMono,
    AnySans,
    AnyMono,
}

impl FontName {
    pub fn named(family: &str) -> Self {
        Self::Named(family.into())
    }

    pub(super) fn family(&self) -> FontFamilyName<'_> {
        match self {
            Self::Named(family) => FontFamilyName::named(family),
            Self::System => FontFamilyName::Generic(GenericFamily::SystemUi),
            Self::SystemMono => FontFamilyName::named(SYSTEM_MONO),
            Self::AnySans => FontFamilyName::Generic(GenericFamily::SansSerif),
            Self::AnyMono => FontFamilyName::Generic(GenericFamily::Monospace),
        }
    }
}

/// Bundled, brand and installed fonts. A brand's font wins over a bundled one of the same name, and
/// a bundled one over an installed one.
pub struct Fonts {
    collection: Collection,
    digest: u64,
}

/// The families that a font is found by: the given one, else those it names itself.
pub(super) fn families_of(font: Vec<u8>, family_name: Option<&str>) -> Vec<String> {
    let mut collection = Collection::new(CollectionOptions {
        system_fonts: false,
        ..Default::default()
    });
    let known = FontInfoOverride {
        family_name,
        ..Default::default()
    };
    let families = collection.register_fonts(Blob::from(font), Some(known));
    let names = families.iter();
    let names = names.filter_map(|(family, _)| collection.family_name(*family).map(str::to_owned));
    names.collect()
}

fn add_system_mono(collection: &mut Collection) {
    let installed = collection.family_by_name(INSTALLED_MONO);
    for font in installed.iter().flat_map(|family| family.fonts()) {
        let Some(bytes) = font.load(None) else {
            continue;
        };
        let style = if is_slanted(bytes.as_ref(), font.index()) {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        let known = FontInfoOverride {
            family_name: Some(SYSTEM_MONO),
            style: Some(style),
            ..Default::default()
        };
        collection.register_fonts(bytes, Some(known));
    }
}

fn is_slanted(font: &[u8], index: u32) -> bool {
    let font = FontRef::from_index(font, index);
    let post = font.and_then(|font| font.post());
    post.is_ok_and(|post| post.italic_angle().to_f64() != 0.0)
}

/// Each goes by the family it names itself, and by that of its file's name where no other font has
/// it: the fonts of a kit are files named after the family that the kit gives them.
fn add_files(collection: &mut Collection, files: &[PathBuf], hasher: &mut DefaultHasher) {
    let mut others = collection.clone();
    for file in files {
        let font = match read_font(file) {
            Ok(font) => font,
            Err(problem) => {
                tracing::warn!("{} isn't used: {problem}", file.display());
                continue;
            }
        };
        let family = family_by_name(file);
        (&font, &family).hash(hasher);
        let font = Blob::from(font);
        let own = collection.register_fonts(font.clone(), None);
        let Some(family) = family.filter(|family| others.family_id(family).is_none()) else {
            continue;
        };
        let known_as = collection.family_id(&family);
        if !own.iter().any(|(own, _)| known_as == Some(*own)) {
            let known = FontInfoOverride {
                family_name: Some(&family),
                ..Default::default()
            };
            collection.register_fonts(font, Some(known));
        }
    }
}

impl Fonts {
    pub fn load(brand: &[PathBuf]) -> Arc<Self> {
        let mut collection = Collection::new(CollectionOptions::default());
        let mut hasher = DefaultHasher::new();
        for name in collection.family_names() {
            name.hash(&mut hasher);
        }
        for (family, bytes) in BUNDLED {
            // Without the name, fontique goes by the font's own one, which may differ.
            let name = FontInfoOverride {
                family_name: Some(family),
                ..Default::default()
            };
            collection.register_fonts(Blob::new(Arc::new(bytes)), Some(name));
            (family, bytes.len()).hash(&mut hasher);
        }
        add_system_mono(&mut collection);
        for (generic, family) in GENERIC {
            let bundled = collection.family_id(family);
            let installed: Vec<_> = collection.generic_families(*generic).collect();
            let families = bundled.into_iter().chain(installed);
            collection.set_generic_families(*generic, families);
        }
        add_files(&mut collection, brand, &mut hasher);
        Arc::new(Self {
            collection,
            digest: hasher.finish(),
        })
    }

    /// Part of every cache key.
    pub fn digest(&self) -> u64 {
        self.digest
    }

    /// Whether a family is there under this name.
    pub fn has(&self, family: &str) -> bool {
        self.collection.clone().family_id(family).is_some()
    }

    /// Whether emoji are drawn in colour.
    pub fn has_emoji(&self) -> bool {
        emoji::has_font(&mut self.context())
    }

    pub(super) fn context(&self) -> FontContext {
        FontContext {
            collection: self.collection.clone(),
            source_cache: SourceCache::default(),
        }
    }
}
