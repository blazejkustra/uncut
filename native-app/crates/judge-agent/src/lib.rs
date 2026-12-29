//! Compares the agent's rules with the TypeScript app's answers, stored in the cases.

mod disk;
mod meant;
mod permission;

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use uncut_compat::json::equal;

use crate::disk::FakeDisk;
use crate::meant::Stricter;

#[derive(Deserialize)]
#[serde(untagged)]
enum Line {
    Definition {
        define: String,
        disk: FakeDisk,
    },
    Case {
        id: String,
        family: String,
        input: Value,
        expect: Value,
    },
}

#[derive(Default)]
pub struct Verdict {
    pub count: usize,
    pub differences: Vec<String>,
}

/// Answers every case of a file and compares. A stricter answer counts when it is listed.
pub fn check(path: &Path) -> Result<Verdict> {
    let file = File::open(path).with_context(|| path.display().to_string())?;
    let mut stricter = Stricter::beside(path)?;
    let mut disks = HashMap::new();
    let mut verdict = Verdict::default();
    for (number, line) in BufReader::new(file).lines().enumerate() {
        let line = serde_json::from_str(&line?).with_context(|| format!("line {}", number + 1))?;
        match line {
            Line::Definition { define, disk } => {
                disks.insert(define, disk);
            }
            Line::Case {
                id,
                family,
                input,
                mut expect,
            } => {
                if family != "agent.permission" {
                    bail!("{id}: no family {family}");
                }
                verdict.count += 1;
                let answer = answer(&input, &disks);
                meant::in_a_clean_shell(&mut expect);
                if !equal(&answer, &expect) && !stricter.takes(&id, &expect, &answer) {
                    let difference =
                        format!("{id} {input}\n  expected {expect}\n  got      {answer}");
                    verdict.differences.push(difference);
                }
            }
        }
    }
    verdict.differences.extend(stricter.left());
    Ok(verdict)
}

fn answer(input: &Value, disks: &HashMap<String, FakeDisk>) -> Value {
    match catch_unwind(AssertUnwindSafe(|| permission::answer(input, disks))) {
        Ok(Ok(answer)) => json!({ "ok": answer }),
        Ok(Err(error)) => json!({ "crash": format!("{error:#}") }),
        Err(_) => json!({ "crash": "panic" }),
    }
}
