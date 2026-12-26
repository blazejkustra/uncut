//! Compares the agent's rules with the TypeScript app's answers, stored in the cases.

mod disk;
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

/// Answers every case of a file and compares.
pub fn check(path: &Path) -> Result<Verdict> {
    let file = File::open(path).with_context(|| path.display().to_string())?;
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
                expect,
            } => {
                if family != "agent.permission" {
                    bail!("{id}: no family {family}");
                }
                verdict.count += 1;
                let answer = answer(&input, &disks);
                if !equal(&answer, &expect) {
                    let difference =
                        format!("{id} {input}\n  expected {expect}\n  got      {answer}");
                    verdict.differences.push(difference);
                }
            }
        }
    }
    Ok(verdict)
}

fn answer(input: &Value, disks: &HashMap<String, FakeDisk>) -> Value {
    match catch_unwind(AssertUnwindSafe(|| permission::answer(input, disks))) {
        Ok(Ok(answer)) => json!({ "ok": answer }),
        Ok(Err(error)) => json!({ "crash": format!("{error:#}") }),
        Err(_) => json!({ "crash": "panic" }),
    }
}
