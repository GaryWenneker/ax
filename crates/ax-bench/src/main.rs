//! The `ax-bench` binary: `run`, `gates` and `report` (P15 plan decision 1).
//! A manual development tool; `scripts/release-gates.sh` (R08) calls
//! `ax-bench gates`.
//!
//! Exit codes: 0 success; 1 a blocking gate blocks; 2 any error (including
//! a refused held-out split).

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Parser, Subcommand};

use ax_bench::gates::{self, GateFile, GateInputs};
use ax_bench::load;
use ax_bench::report::{json, markdown};
use ax_bench::retrieval;
use ax_bench::schema::{hash_bytes, Split};

#[derive(Parser)]
#[command(
    name = "ax-bench",
    version,
    about = "AX intelligence benchmark and release gates (development tool)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the pre-registered arms over a case split.
    Run {
        /// `dev` or `heldout`. `heldout` also needs AX_BENCH_HELDOUT=1.
        #[arg(long, default_value = "dev")]
        split: Split,
        /// The case file of that split.
        #[arg(long)]
        cases: PathBuf,
        /// The fixture directory (with MANIFEST.json).
        #[arg(long)]
        fixture: PathBuf,
        /// Where to write the results JSON.
        #[arg(long)]
        out: PathBuf,
    },
    /// Evaluate a gate file against collected inputs.
    Gates {
        /// The gate file (`benchmarks/intelligence/gates-v1.json`).
        #[arg(long)]
        gates: PathBuf,
        /// The collected inputs JSON.
        #[arg(long)]
        inputs: PathBuf,
        /// Where to write the verdicts JSON; stdout when absent.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Write report.json and REPORT.md from a results JSON.
    Report {
        #[arg(long)]
        results: PathBuf,
        #[arg(long)]
        json: PathBuf,
        #[arg(long)]
        markdown: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match dispatch(cli.command) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("ax-bench: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn dispatch(command: Command) -> anyhow::Result<ExitCode> {
    match command {
        Command::Run {
            split,
            cases,
            fixture,
            out,
        } => {
            // The guard first, before any file is opened.
            load::check_split_access_from_env(split)?;
            let case_file = load::load_cases(&cases, split)?;
            let manifest_path = fixture.join("MANIFEST.json");
            let manifest = load::load_manifest(&manifest_path)?;
            load::verify_manifest(&fixture, &manifest)?;
            // The temporary HOME is set before any thread starts: it changes
            // process environment.
            load::bench_home()?;
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .context("starting the async runtime")?;
            let config = retrieval::RunConfig::default();
            let mut output =
                runtime.block_on(retrieval::run(&fixture, &manifest, &case_file, &config))?;
            let cases_bytes =
                std::fs::read(&cases).with_context(|| format!("reading {}", cases.display()))?;
            output
                .dataset_hashes
                .insert("cases".into(), hash_bytes(&cases_bytes));
            let text = serde_json::to_string_pretty(&output)?;
            std::fs::write(&out, text).with_context(|| format!("writing {}", out.display()))?;
            let failed = output
                .diagnostics
                .iter()
                .filter(|d| d.error.is_some())
                .count();
            eprintln!(
                "ax-bench run: {} cases, {} outcomes, {} arm errors -> {}",
                case_file.cases.len(),
                output.outcomes.len(),
                failed,
                out.display()
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Gates {
            gates: gates_path,
            inputs,
            out,
        } => {
            let file: GateFile = read_json(&gates_path)?;
            if let Err(problem) = file.validate() {
                eprintln!("ax-bench: gate file: {problem} (missing gates count as NOT_MEASURED)");
            }
            let inputs: GateInputs = read_json(&inputs)?;
            let report = gates::evaluate(&file, &inputs);
            let text = serde_json::to_string_pretty(&report)?;
            match out {
                Some(path) => std::fs::write(&path, text)
                    .with_context(|| format!("writing {}", path.display()))?,
                None => println!("{text}"),
            }
            for gate in &report.gates {
                eprintln!(
                    "{} {:?} {}{}",
                    gate.id,
                    gate.kind,
                    gate.verdict,
                    if gate.blocks { " (blocks)" } else { "" }
                );
            }
            Ok(if report.blocked {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            })
        }
        Command::Report {
            results,
            json: json_path,
            markdown: markdown_path,
        } => {
            let text = std::fs::read_to_string(&results)
                .with_context(|| format!("reading {}", results.display()))?;
            let report = json::from_json(&text)?;
            std::fs::write(&json_path, json::to_json(&report)?)
                .with_context(|| format!("writing {}", json_path.display()))?;
            std::fs::write(&markdown_path, markdown::to_markdown(&report))
                .with_context(|| format!("writing {}", markdown_path.display()))?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> anyhow::Result<T> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}
