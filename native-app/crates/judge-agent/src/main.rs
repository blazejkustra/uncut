use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

const CASES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../judge/agent/permission.jsonl"
);

#[derive(Parser)]
#[command(about = "Compares the agent's rules with the TypeScript app's answers")]
struct Cli {
    /// Files of cases (default: agent/permission.jsonl of the judge's folder)
    files: Vec<PathBuf>,
    /// How many differences to show
    #[arg(long, default_value_t = 10)]
    show: usize,
}

fn main() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse();
    let files = match cli.files.is_empty() {
        true => vec![PathBuf::from(CASES)],
        false => cli.files,
    };
    let mut do_all_agree = true;
    for file in files {
        let verdict = judge_agent::check(&file)?;
        for difference in verdict.differences.iter().take(cli.show) {
            println!("DIFFERS {difference}");
        }
        let (count, wrong) = (verdict.count, verdict.differences.len());
        println!("{}: {} of {count} agree", file.display(), count - wrong);
        do_all_agree &= wrong == 0;
    }
    Ok(match do_all_agree {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    })
}
