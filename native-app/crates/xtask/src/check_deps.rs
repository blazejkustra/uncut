use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use anyhow::{Context, bail};
use cargo_metadata::{Metadata, PackageId};

use crate::cargo;

const MAC_MEMBERS: [&str; 4] = ["uncut", "uncut-mac", "uncut-ui", "uncut-voice"];

const FORBIDDEN_FAMILIES: [&str; 13] = [
    "alsa",
    "cocoa",
    "core-foundation",
    "core-graphics",
    "core-media",
    "core-services",
    "core-text",
    "core-video",
    "coreaudio",
    "cpal",
    "gpui",
    "objc2",
    "security-framework",
];

const FORBIDDEN_CRATES: [&str; 14] = [
    "accesskit_macos",
    "block",
    "block2",
    "dispatch",
    "dispatch2",
    "fsevent-sys",
    "io-surface",
    "mach2",
    "metal",
    "objc",
    "objc_id",
    "screencapturekit",
    "uncut-mac",
    "uncut-ui",
];

pub fn run(manifest: &Path) -> anyhow::Result<()> {
    let mut findings = Vec::new();
    for target in cargo::LINUX_TARGETS {
        let graph = Graph::from_metadata(&cargo::metadata(manifest, target)?)?;
        let roots = graph.server_members();
        println!("check-deps: {} crates for {target}", roots.len());
        for root in roots {
            for path in graph.forbidden_paths(root) {
                findings.push(format!("{target}: {}", path.join(" -> ")));
            }
        }
    }
    if findings.is_empty() {
        println!("check-deps: ok");
        return Ok(());
    }
    bail!(
        "crates a server can't use reach the Linux server:\n{}",
        findings.join("\n")
    )
}

fn is_forbidden(name: &str) -> bool {
    FORBIDDEN_CRATES.contains(&name)
        || FORBIDDEN_FAMILIES
            .iter()
            .any(|family| is_in_family(name, family))
}

fn is_in_family(name: &str, family: &str) -> bool {
    name.strip_prefix(family)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '_']))
}

struct Graph {
    names: HashMap<PackageId, String>,
    dependencies: HashMap<PackageId, Vec<PackageId>>,
    members: Vec<PackageId>,
}

impl Graph {
    fn from_metadata(metadata: &Metadata) -> anyhow::Result<Self> {
        let resolve = metadata
            .resolve
            .as_ref()
            .context("cargo metadata returned no dependency graph")?;
        Ok(Self {
            names: metadata
                .packages
                .iter()
                .map(|package| (package.id.clone(), package.name.to_string()))
                .collect(),
            dependencies: resolve
                .nodes
                .iter()
                .map(|node| (node.id.clone(), node.dependencies.clone()))
                .collect(),
            members: metadata.workspace_members.clone(),
        })
    }

    fn server_members(&self) -> Vec<&PackageId> {
        self.members
            .iter()
            .filter(|id| !MAC_MEMBERS.contains(&self.names[id].as_str()))
            .collect()
    }

    fn forbidden_paths<'a>(&'a self, root: &'a PackageId) -> Vec<Vec<&'a str>> {
        let mut came_from = HashMap::new();
        let mut seen = HashSet::from([root]);
        let mut queue = VecDeque::from([root]);
        let mut paths = Vec::new();
        while let Some(package) = queue.pop_front() {
            if is_forbidden(&self.names[package]) {
                paths.push(self.path_to(package, &came_from));
                continue;
            }
            for dependency in &self.dependencies[package] {
                if seen.insert(dependency) {
                    came_from.insert(dependency, package);
                    queue.push_back(dependency);
                }
            }
        }
        paths
    }

    fn path_to<'a>(
        &'a self,
        package: &'a PackageId,
        came_from: &HashMap<&'a PackageId, &'a PackageId>,
    ) -> Vec<&'a str> {
        let mut path = vec![self.names[package].as_str()];
        let mut current = package;
        while let Some(parent) = came_from.get(current) {
            path.push(&self.names[*parent]);
            current = parent;
        }
        path.reverse();
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> PackageId {
        PackageId {
            repr: name.to_string(),
        }
    }

    fn graph(members: &[&str], edges: &[(&str, &[&str])]) -> Graph {
        Graph {
            names: edges
                .iter()
                .map(|(name, _)| (id(name), name.to_string()))
                .collect(),
            dependencies: edges
                .iter()
                .map(|(name, needs)| (id(name), needs.iter().map(|need| id(need)).collect()))
                .collect(),
            members: members.iter().map(|name| id(name)).collect(),
        }
    }

    #[test]
    fn families_match_whole_name_parts() {
        assert!(is_forbidden("objc2"));
        assert!(is_forbidden("objc2-metal"));
        assert!(is_forbidden("gpui_platform"));
        assert!(is_forbidden("gpui-kit"));
        assert!(is_forbidden("core-foundation-sys"));
        assert!(is_forbidden("alsa-sys"));
        assert!(is_forbidden("cpal"));
        assert!(!is_forbidden("block-buffer"));
        assert!(!is_forbidden("core_maths"));
        assert!(!is_forbidden("metallic"));
    }

    #[test]
    fn reports_the_path_to_a_macos_crate() {
        let graph = graph(
            &["uncut-server"],
            &[
                ("uncut-server", &["uncut-media", "serde"]),
                ("uncut-media", &["objc2-metal"]),
                ("objc2-metal", &["objc2"]),
                ("objc2", &[]),
                ("serde", &[]),
            ],
        );
        assert_eq!(
            graph.forbidden_paths(&id("uncut-server")),
            [["uncut-server", "uncut-media", "objc2-metal"]]
        );
    }

    #[test]
    fn mac_crates_may_use_macos_crates() {
        let graph = graph(
            &["uncut-mac", "uncut-core"],
            &[
                ("uncut-mac", &["objc2"]),
                ("uncut-core", &[]),
                ("objc2", &[]),
            ],
        );
        assert_eq!(graph.server_members(), [&id("uncut-core")]);
    }
}
