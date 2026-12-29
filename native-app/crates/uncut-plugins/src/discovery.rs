//! Finds the plugins in their folders. One that can't be used is reported, and the others stay.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use uncut_compat::json;
use uncut_compat::text::first_units;
use uncut_compat::trouble;
use uncut_protocol::PluginSource;

use crate::contributions::{Contributions, MOST_SCENE_BYTES, Reserved, read_contributions};
use crate::folder::{Folder, ReadProblem};
use crate::icon;
use crate::manifest::{MANIFEST_FILE, Manifest, check_manifest, text};

const MOST_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;
const TOOL_NAME_SHOWN: usize = 80;

/// Claude's tool names have at most 64 characters, 12 of them for "mcp__uncut__".
static TOOL_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[A-Za-z0-9_-]{1,52}$").expect("the pattern is a constant"));

/// Folders are searched in order, and the first plugin with an id has it.
#[derive(Clone, Debug)]
pub struct Root {
    pub source: PluginSource,
    pub place: Place,
}

#[derive(Clone, Debug)]
pub enum Place {
    /// Its subfolders. Hidden ones and those that start with `_` are no plugins.
    Below(PathBuf),
    These(Vec<Folder>),
}

/// An action of a plugin that the agent can take.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plugin {
    pub manifest: Manifest,
    pub source: PluginSource,
    pub folder: Folder,
    pub tools: Vec<Tool>,
    pub warnings: Vec<String>,
    pub contributions: Contributions,
    /// As a data address.
    pub icon: Option<String>,
}

impl Plugin {
    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    pub fn name(&self) -> &str {
        &self.manifest.name
    }

    pub fn is_bundled(&self) -> bool {
        self.source == PluginSource::Bundled
    }

    /// Whether it starts a program.
    pub fn runs(&self) -> bool {
        self.manifest.program.is_some()
    }

    pub fn may(&self, capability: &str) -> bool {
        let all = &self.manifest.capabilities;
        all.iter().any(|one| one == capability)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    pub source: PluginSource,
    pub folder: Folder,
    pub id: Option<String>,
    pub name: Option<String>,
    pub problem: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Discovery {
    pub plugins: Vec<Plugin>,
    pub broken: Vec<Broken>,
}

pub fn discover(roots: &[Root], reserved: &Reserved) -> Discovery {
    let mut search = Search {
        reserved,
        found: Discovery::default(),
        folders: HashMap::new(),
        tools: HashMap::new(),
    };
    let mut searched = HashSet::new();
    for root in roots {
        let folders = match &root.place {
            Place::These(folders) => folders.clone(),
            Place::Below(path) => {
                let Ok(path) = path.canonicalize() else {
                    continue;
                };
                if !searched.insert(path.clone()) {
                    continue;
                }
                match below(&path) {
                    Ok(folders) => folders,
                    Err(error) => {
                        search.cannot_read(root.source, path, &error);
                        continue;
                    }
                }
            }
        };
        for folder in folders {
            search.look_at(root.source, folder);
        }
    }
    search.found
}

fn below(root: &std::path::Path) -> io::Result<Vec<Folder>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(root)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.retain(|name| !name.starts_with(['.', '_']));
    names.sort_by(|a, b| uncut_compat::text::compare(a, b));
    let folders = names.iter().filter_map(|name| {
        let folder = root.join(name).canonicalize().ok()?;
        folder.is_dir().then_some(Folder::OnDisk(folder))
    });
    Ok(folders.collect())
}

struct Search<'a> {
    reserved: &'a Reserved,
    found: Discovery,
    /// Of the plugins found, by id.
    folders: HashMap<String, String>,
    /// Who has a tool, by its name.
    tools: HashMap<String, String>,
}

impl Search<'_> {
    fn cannot_read(&mut self, source: PluginSource, path: PathBuf, error: &io::Error) {
        self.found.broken.push(Broken {
            source,
            folder: Folder::OnDisk(path),
            id: None,
            name: None,
            problem: format!(
                "Uncut can't read this plugin folder: {}.",
                trouble::reason(error)
            ),
        });
    }

    fn look_at(&mut self, source: PluginSource, folder: Folder) {
        let read = match folder.read(MANIFEST_FILE, MOST_MANIFEST_BYTES) {
            Err(ReadProblem::Unreadable(error)) if error.kind() == io::ErrorKind::NotFound => {
                return;
            }
            Err(problem) => Err(why(&problem)),
            Ok(bytes) => parse(&bytes),
        };
        let broken = |problem: String, id: Option<String>, name: Option<String>| Broken {
            source,
            folder: folder.clone(),
            id,
            name,
            problem,
        };
        let raw = match read {
            Ok(raw) => raw,
            Err(reason) => {
                let problem = format!("Its {MANIFEST_FILE} isn't valid JSON ({reason}).");
                self.found.broken.push(broken(problem, None, None));
                return;
            }
        };
        let manifest = match check_manifest(&raw, &self.reserved.modules, source) {
            Ok(manifest) => manifest,
            Err(refused) => {
                let broken = broken(refused.problem, refused.id, refused.name);
                self.found.broken.push(broken);
                return;
            }
        };
        if let Some(earlier) = self.folders.get(&manifest.id) {
            let problem = format!(
                "Another plugin with the id {} comes first ({earlier}), so this one is skipped.",
                manifest.id
            );
            let broken = broken(problem, Some(manifest.id), Some(manifest.name));
            self.found.broken.push(broken);
            return;
        }
        self.folders.insert(manifest.id.clone(), folder.shown());
        let plugin = self.plugin(manifest, source, folder);
        self.found.plugins.push(plugin);
    }

    fn plugin(&mut self, manifest: Manifest, source: PluginSource, folder: Folder) -> Plugin {
        let mut warnings = Vec::new();
        let (tools, has_declared) = self.tools(&manifest, &mut warnings);
        let icon = read_icon(&manifest, &folder, &mut warnings);
        let is_bundled = source == PluginSource::Bundled;
        let scene = |id: &str| {
            let script = folder.read(&format!("{id}.js"), MOST_SCENE_BYTES).ok()?;
            String::from_utf8(script).ok()
        };
        let (contributions, left_out) =
            read_contributions(&manifest, self.reserved, is_bundled, scene);
        warnings.extend(left_out);
        let is_called_by_uncut =
            ["analyzer", "importer", "generator"].contains(&manifest.kind.as_str());
        if !has_declared && !is_called_by_uncut && contributions.is_empty() {
            warnings.push("It has no agent tools, so the agent can't use it.".to_string());
        }
        Plugin {
            manifest,
            source,
            folder,
            tools,
            warnings,
            contributions,
            icon,
        }
    }

    /// The tools that can be offered, and whether the plugin wanted any.
    fn tools(&mut self, manifest: &Manifest, warnings: &mut Vec<String>) -> (Vec<Tool>, bool) {
        let declared = manifest.all.get("agentTools").and_then(Value::as_array);
        let declared = declared.map(Vec::as_slice).unwrap_or_default();
        let mut tools = Vec::new();
        for declared in declared {
            let name = text(declared, "name").unwrap_or_default();
            match self.tool_problem(&name, declared) {
                Some(reason) => {
                    let name = first_units(&name, TOOL_NAME_SHOWN);
                    warnings.push(format!("Its tool {name} is left out: {reason}."));
                }
                None => {
                    self.tools.insert(name.clone(), manifest.id.clone());
                    tools.push(Tool {
                        name,
                        description: text(declared, "description").unwrap_or_default(),
                        input_schema: declared.get("inputSchema").cloned().unwrap_or_default(),
                    });
                }
            }
        }
        (tools, !declared.is_empty())
    }

    fn tool_problem(&self, name: &str, declared: &Value) -> Option<String> {
        if !TOOL_NAME.is_match(name) {
            return Some("a tool name can have at most 52 letters, digits, _ or -".to_string());
        }
        let kind = declared.pointer("/inputSchema/type");
        if kind.and_then(Value::as_str) != Some("object") {
            return Some(
                "its inputSchema must be an object schema ({\"type\":\"object\", ...})".to_string(),
            );
        }
        if self.reserved.has_tool(name) {
            return Some("Uncut has a tool with that name".to_string());
        }
        let owner = self.tools.get(name)?;
        Some(format!("the plugin {owner} has one with that name"))
    }
}

fn parse(bytes: &[u8]) -> Result<Value, String> {
    let text = str::from_utf8(bytes).map_err(|error| error.to_string())?;
    json::parse(text).map_err(|error| error.to_string())
}

fn why(problem: &ReadProblem) -> String {
    match problem {
        ReadProblem::LinksOutside => "it links outside the plugin's folder".to_string(),
        ReadProblem::NoFile => "it isn't a file".to_string(),
        ReadProblem::TooBig => "it's too big".to_string(),
        ReadProblem::Unreadable(error) => trouble::reason(error),
    }
}

/// A plugin with a bad icon gets the general one.
fn read_icon(manifest: &Manifest, folder: &Folder, warnings: &mut Vec<String>) -> Option<String> {
    let name = manifest.all.get("icon").and_then(Value::as_str)?;
    let read = folder.read(name, icon::MOST_BYTES);
    let read = read.map_err(|problem| match problem {
        ReadProblem::TooBig => icon::too_big(),
        ReadProblem::Unreadable(_) => "Uncut can't read it".to_string(),
        other => why(&other),
    });
    let checked = read.and_then(|bytes| icon::check_icon(&String::from_utf8_lossy(&bytes)));
    checked
        .map_err(|reason| warnings.push(format!("Its icon {name} is left out: {reason}.")))
        .ok()
}
