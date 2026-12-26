use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context, bail};
use cargo_metadata::{Metadata, Package};
use spdx::{Expression, ParseMode};

use crate::cargo;

const PERMITTED: [&str; 12] = [
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "ISC",
    "MIT",
    "MIT-0",
    "MPL-2.0",
    "Unicode-3.0",
    "Zlib",
];
const FONT_LICENCE: &str = "OFL-1.1";
const FONT_CRATES: [&str; 0] = [];

pub fn run(manifest: &Path) -> anyhow::Result<()> {
    let mut checked = BTreeSet::new();
    let mut refused = BTreeSet::new();
    for target in [cargo::MAC_TARGET].into_iter().chain(cargo::LINUX_TARGETS) {
        let metadata = cargo::metadata(manifest, target)?;
        for package in used_packages(&metadata)? {
            let label = format!("{} {}", package.name, package.version);
            if let Err(reason) = check(package) {
                refused.insert(format!("{label}: {reason}"));
            }
            checked.insert(label);
        }
    }
    println!("licences: {} crates checked", checked.len());
    if refused.is_empty() {
        println!("licences: ok");
        return Ok(());
    }
    let list: Vec<_> = refused.into_iter().collect();
    bail!("licences outside the permitted list:\n{}", list.join("\n"))
}

fn used_packages(metadata: &Metadata) -> anyhow::Result<impl Iterator<Item = &Package>> {
    let resolve = metadata
        .resolve
        .as_ref()
        .context("cargo metadata returned no dependency graph")?;
    Ok(resolve.nodes.iter().map(|node| &metadata[&node.id]))
}

fn check(package: &Package) -> Result<(), String> {
    let Some(licence) = &package.license else {
        return Err("no licence named in its manifest".to_string());
    };
    let is_font = FONT_CRATES.contains(&package.name.as_str());
    match is_permitted(licence, is_font) {
        Ok(true) => Ok(()),
        Ok(false) => Err(licence.clone()),
        Err(error) => Err(format!("unreadable licence {licence:?}: {}", error.reason)),
    }
}

fn is_permitted(licence: &str, is_font: bool) -> Result<bool, spdx::ParseError> {
    let expression = Expression::parse_mode(licence, ParseMode::LAX)?;
    Ok(expression.evaluate(|requirement| {
        let Some(id) = requirement.license.id() else {
            return false;
        };
        let permitted = PERMITTED.contains(&id.name) || (is_font && id.name == FONT_LICENCE);
        permitted && requirement.addition.is_none()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn permitted(licence: &str) -> bool {
        is_permitted(licence, false).unwrap()
    }

    #[test]
    fn one_permitted_choice_is_enough() {
        assert!(permitted("MIT OR Apache-2.0"));
        assert!(permitted("MIT/Apache-2.0"));
        assert!(permitted("Apache-2.0 OR GPL-2.0-only"));
        assert!(permitted(
            "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT"
        ));
    }

    #[test]
    fn every_required_licence_must_be_permitted() {
        assert!(permitted("(MIT OR Apache-2.0) AND Unicode-3.0"));
        assert!(!permitted("MIT AND GPL-3.0-or-later"));
        assert!(!permitted("GPL-3.0-only"));
        assert!(!permitted("LGPL-2.1-or-later"));
        assert!(!permitted("LicenseRef-Commercial"));
    }

    #[test]
    fn permissive_licences_beyond_mit_pass() {
        for licence in ["0BSD", "BSL-1.0", "CC0-1.0", "ISC", "MIT-0", "Unicode-3.0"] {
            assert!(permitted(licence), "{licence}");
        }
    }

    #[test]
    fn ofl_is_for_fonts_only() {
        assert!(!is_permitted("OFL-1.1", false).unwrap());
        assert!(is_permitted("OFL-1.1", true).unwrap());
        assert!(!is_permitted("GPL-3.0-only", true).unwrap());
    }

    #[test]
    fn an_unreadable_licence_is_an_error() {
        assert!(is_permitted("see the website", false).is_err());
    }
}
