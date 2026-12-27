use std::io::BufReader;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result, bail};
use clap::Args;

use crate::GenerateArgs;
use crate::files::Input;

#[derive(Args, Clone, Copy)]
pub struct Seeds {
    /// How many random seeds
    #[arg(long, default_value_t = 0)]
    seeds: u64,
    /// The first seed
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// Edits in one editing session
    #[arg(long, default_value_t = 50)]
    steps: u64,
}

impl Seeds {
    /// Starts the TypeScript side, unless no seeds are asked for.
    pub fn start(&self, judge: &Path, family: &str) -> Result<Option<Generator>> {
        if self.seeds == 0 {
            return Ok(None);
        }
        let mut command = self.command(judge, family);
        let child = command
            .stdout(Stdio::piped())
            .spawn()
            .context("starting node")?;
        Ok(Some(Generator(child)))
    }

    fn command(&self, judge: &Path, family: &str) -> Command {
        let mut command = Command::new("node");
        command.arg(judge.join("ts/generate.ts"));
        command.args(["--family", family]);
        command.args(["--seed", &self.seed.to_string()]);
        command.args(["--seeds", &self.seeds.to_string()]);
        command.args(["--steps", &self.steps.to_string()]);
        command.arg("--native");
        command
    }
}

/// A process of the TypeScript side that writes cases with their answers.
pub struct Generator(Child);

impl Generator {
    /// The cases, as they are written.
    pub fn input(&mut self) -> Result<Input> {
        let output = self.0.stdout.take().context("the output is already read")?;
        Ok(Input {
            name: "generate.ts".to_string(),
            lines: Box::new(BufReader::new(output)),
        })
    }

    /// Waits for the end of the process and fails when it failed.
    pub fn finish(mut self) -> Result<()> {
        let status = self.0.wait()?;
        if !status.success() {
            bail!("generate.ts ended with {status}");
        }
        Ok(())
    }
}

impl Drop for Generator {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn write(judge: &Path, args: &GenerateArgs) -> Result<bool> {
    let mut command = args.seeds.command(judge, &args.family);
    if let Some(out) = &args.out {
        command.arg("--out").arg(out);
    }
    Ok(command.status().context("starting node")?.success())
}
