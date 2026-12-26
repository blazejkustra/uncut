use std::path::{Path, PathBuf};
use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::Value;
use uncut_compat::json::{self, Object};

use crate::project::ModuleId;
use crate::schema::{Schema, SchemaError};

#[derive(Debug, thiserror::Error)]
pub enum ModuleError {
    #[error("{path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path}: {source}")]
    Syntax {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("a manifest needs a text {0}")]
    MissingField(&'static str),
    #[error("the params of {id}: {source}")]
    Params {
        id: ModuleId,
        #[source]
        source: SchemaError,
    },
}

/// How long a transition may be, in frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransitionLimits {
    pub min_frames: Option<f64>,
    pub max_frames: Option<f64>,
}

/// An installed module: a transition, a move, a look, a component, an effect and so on.
#[derive(Debug)]
pub struct Module {
    pub id: ModuleId,
    pub kind: String,
    pub transition: Option<TransitionLimits>,
    pub manifest: Object,
    /// The schema of its params or props.
    pub params: Option<Schema>,
}

impl Module {
    pub fn from_manifest(manifest: Object) -> Result<Self, ModuleError> {
        let id = text_field(&manifest, "id")?;
        let params = manifest
            .get("params")
            .filter(|params| json::is_truthy(params))
            .map(Schema::compile)
            .transpose()
            .map_err(|source| ModuleError::Params {
                id: id.clone(),
                source,
            })?;
        Ok(Self {
            id,
            kind: text_field(&manifest, "kind")?,
            transition: manifest
                .get("transition")
                .and_then(Value::as_object)
                .map(transition_limits),
            params,
            manifest,
        })
    }
}

fn text_field(manifest: &Object, key: &'static str) -> Result<String, ModuleError> {
    manifest
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or(ModuleError::MissingField(key))
}

fn transition_limits(limits: &Object) -> TransitionLimits {
    let frames = |key: &str| limits.get(key).and_then(Value::as_f64);
    TransitionLimits {
        min_frames: frames("minFrames"),
        max_frames: frames("maxFrames"),
    }
}

/// The installed modules by id.
#[derive(Clone, Debug, Default)]
pub struct Modules(IndexMap<ModuleId, Arc<Module>>);

impl Modules {
    /// Reads every `*.json` of a folder, by file name.
    pub fn load(folder: &Path) -> Result<Self, ModuleError> {
        let mut modules = Self::default();
        for path in manifest_files(folder).map_err(|source| ModuleError::Read {
            path: folder.to_path_buf(),
            source,
        })? {
            modules.insert(Module::from_manifest(read_manifest(&path)?)?);
        }
        Ok(modules)
    }

    pub fn get(&self, id: &str) -> Option<&Module> {
        self.0.get(id).map(Arc::as_ref)
    }

    /// Adds a module, or replaces the one with its id.
    pub fn insert(&mut self, module: Module) {
        self.0.insert(module.id.clone(), Arc::new(module));
    }

    pub fn remove(&mut self, id: &str) {
        self.0.shift_remove(id);
    }

    pub fn iter(&self) -> impl Iterator<Item = &Module> {
        self.0.values().map(Arc::as_ref)
    }
}

fn manifest_files(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut files = std::fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    files.retain(|path| {
        path.extension()
            .is_some_and(|extension| extension == "json")
    });
    files.sort();
    Ok(files)
}

fn read_manifest(path: &Path) -> Result<Object, ModuleError> {
    let text = std::fs::read_to_string(path).map_err(|source| ModuleError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let manifest = json::parse(&text).map_err(|source| ModuleError::Syntax {
        path: path.to_path_buf(),
        source,
    })?;
    match manifest {
        Value::Object(manifest) => Ok(manifest),
        _ => Err(ModuleError::MissingField("id")),
    }
}
