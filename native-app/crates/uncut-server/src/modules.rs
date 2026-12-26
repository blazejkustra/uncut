use std::path::Path;

use rust_embed::RustEmbed;
use uncut_model::{Module, ModuleError, Modules};

#[derive(RustEmbed)]
#[folder = "../../../spec/modules/builtin"]
struct Builtin;

/// The modules Uncut comes with, or those of a folder in their place.
pub fn modules(folder: Option<&Path>) -> Result<Modules, ModuleError> {
    match folder {
        Some(folder) => Modules::load(folder),
        None => builtin(),
    }
}

fn builtin() -> Result<Modules, ModuleError> {
    let mut modules = Modules::default();
    let mut names: Vec<_> = Builtin::iter().collect();
    names.sort_unstable();
    for name in names {
        let manifest = Builtin::get(&name).and_then(|file| {
            let text = str::from_utf8(&file.data).ok()?;
            serde_json::from_str(text).ok()
        });
        modules.insert(Module::from_manifest(manifest.unwrap_or_default())?);
    }
    Ok(modules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modules_inside_are_those_of_the_folder() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/modules/builtin");
        let own = modules(None).unwrap();
        let read = modules(Some(&folder)).unwrap();
        let ids = |modules: &Modules| -> Vec<_> {
            modules.iter().map(|module| module.id.clone()).collect()
        };
        assert_eq!(ids(&own), ids(&read));
        assert!(ids(&own).len() > 100);
    }
}
