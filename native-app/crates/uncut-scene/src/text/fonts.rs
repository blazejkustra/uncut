use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use parley::FontContext;
use parley::fontique::{Blob, Collection, CollectionOptions, FontInfoOverride, SourceCache};
use parley::style::{FontFamilyName, GenericFamily};

macro_rules! bundled {
    ($family:literal, $file:literal) => {
        (
            $family,
            include_bytes!(concat!("../../../../assets/fonts/", $file)).as_slice(),
        )
    };
}

const BUNDLED: [(&str, &[u8]); 7] = [
    bundled!("Inter", "Inter-Variable.ttf"),
    bundled!("Inter", "Inter-Italic-Variable.ttf"),
    bundled!("JetBrains Mono", "JetBrainsMono-Variable.ttf"),
    bundled!("JetBrains Mono", "JetBrainsMono-Italic-Variable.ttf"),
    bundled!("DM Sans", "DMSans-Variable.ttf"),
    bundled!("DM Mono", "DMMono-Regular.ttf"),
    bundled!("DM Mono", "DMMono-Medium.ttf"),
];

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
            Self::SystemMono => FontFamilyName::named(".SF NS Mono"),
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
        for bytes in brand.iter().filter_map(|path| std::fs::read(path).ok()) {
            bytes.hash(&mut hasher);
            collection.register_fonts(Blob::from(bytes), None);
        }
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

    pub(super) fn context(&self) -> FontContext {
        FontContext {
            collection: self.collection.clone(),
            source_cache: SourceCache::default(),
        }
    }
}
