//! The `ax-bench` binary: `run`, `gates` and `report` (P15 plan decision 1).
//! A manual development tool; `scripts/release-gates.sh` (R08) calls
//! `ax-bench gates`. `run --out <dir>` writes the run directory that
//! `gates --run <dir>` and `report --run <dir>` read (R09).
//!
//! Exit codes: 0 success; 1 a blocking gate blocks; 2 any error (including
//! a refused held-out split).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use clap::{Parser, Subcommand};

use ax_bench::env;
use ax_bench::fallback::{self, FallbackConfig, FallbackMeasurement};
use ax_bench::frozen::{self, Frozen};
use ax_bench::gates::{self, GateFile, GateInputs, LeakageArtefact};
use ax_bench::leakage::{self, DeniedText, RecordFacts, RecordIndex, TransportOutput};
use ax_bench::load;
use ax_bench::overhead::{self, AbSummary};
use ax_bench::report::{self, json};
use ax_bench::resources::ResourceMeter;
use ax_bench::retrieval;
use ax_bench::schema::Split;
use ax_bench::transport::{self, ParityReport, RestForbiddenOutcome};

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
        /// The run directory (created): run.json, environment.json,
        /// leakage.json and, unless skipped, parity.json,
        /// rest-forbidden.json, overhead.json and fallback.json.
        #[arg(long)]
        out: PathBuf,
        /// The `ax` binary for the CLI transport of the parity run; without
        /// it the CLI is reported as skipped.
        #[arg(long)]
        ax_bin: Option<PathBuf>,
        /// Skip transport parity and REST forbidden: parity.json and
        /// rest-forbidden.json are not written, so G1 is NOT_MEASURED.
        #[arg(long)]
        no_parity: bool,
        /// Skip the disabled-mode A/B: overhead.json is not written, so the
        /// G5 overhead checks are NOT_MEASURED.
        #[arg(long)]
        no_overhead: bool,
        /// Skip the injected-fault fallback measurement (fallback.json).
        #[arg(long)]
        no_fallback: bool,
        /// The dataset freeze: the run refuses a case file or fixture
        /// manifest whose hash differs from it (SV-F03).
        #[arg(long, default_value = frozen::FROZEN_FILE)]
        frozen: PathBuf,
    },
    /// Evaluate a gate file against inputs, collected from a run directory
    /// (`--run`) or given ready (`--inputs`). Exit 1 when a gate blocks.
    Gates {
        /// The gate file (`benchmarks/intelligence/gates-v1.json`).
        #[arg(long)]
        gates: PathBuf,
        /// Ready inputs JSON (`GateInputs`); not with `--run`. Test-only:
        /// no artefact is checked against a commit, so the verdicts are
        /// marked `untrusted` and the exit is never 0 (1 when blocked,
        /// else 2).
        #[arg(long, conflicts_with = "run")]
        inputs: Option<PathBuf>,
        /// The run directory: run.json, parity.json, overhead.json,
        /// leakage.json, tests.json, memory-bench.json. The collected inputs
        /// are written there as gate-inputs.json.
        #[arg(long)]
        run: Option<PathBuf>,
        /// The tests file (default: `<run>/tests.json`).
        #[arg(long)]
        tests: Option<PathBuf>,
        /// The new memory-bench results (default: `<run>/memory-bench.json`).
        #[arg(long)]
        memory_bench: Option<PathBuf>,
        /// The P01 memory-bench results (default: the db04d5b file).
        #[arg(long)]
        p01_memory_bench: Option<PathBuf>,
        /// The case file of the run's split, for accuracy (the held-out
        /// guard applies).
        #[arg(long)]
        cases: Option<PathBuf>,
        /// The home whose `.ax/learned-memory` G6 reads (default: the AX
        /// home).
        #[arg(long)]
        learned_home: Option<PathBuf>,
        /// Where to write the verdicts JSON (default: `<run>/gates-verdict.json`;
        /// stdout without `--run`).
        #[arg(long)]
        out: Option<PathBuf>,
        /// The commit under test (default: `git rev-parse HEAD`). An
        /// artefact that records another commit, or none, is NOT_MEASURED
        /// (S09).
        #[arg(long)]
        commit: Option<String>,
        /// The dataset freeze (default: benchmarks/intelligence/FROZEN.json
        /// under the working directory, else next to the crate): a gate
        /// file whose hash differs from the frozen one is refused (SV-F03);
        /// no freeze, or a placeholder hash, exits 2 (C01a-F04).
        #[arg(long)]
        frozen: Option<PathBuf>,
    },
    /// Write report.json and REPORT.md from a run directory.
    Report {
        /// The run directory (`ax-bench run --out`); run.json is required,
        /// every other artefact is optional and reported as not measured
        /// when absent.
        #[arg(long)]
        run: PathBuf,
        /// Where to write report.json and REPORT.md (default: the run
        /// directory).
        #[arg(long)]
        out: Option<PathBuf>,
        /// The previously-seen coding set (default:
        /// benchmarks/memory/coding.json when present).
        #[arg(long)]
        coding: Option<PathBuf>,
        /// The gate file, hashed into the report (default:
        /// benchmarks/intelligence/gates-v1.json when present).
        #[arg(long)]
        gates: Option<PathBuf>,
        /// The dataset freeze, printed next to the computed hashes
        /// (default: benchmarks/intelligence/FROZEN.json when present).
        #[arg(long)]
        frozen: Option<PathBuf>,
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
            ax_bin,
            no_parity,
            no_overhead,
            no_fallback,
            frozen,
        } => run_command(RunArgs {
            split,
            cases,
            fixture,
            out,
            ax_bin,
            parity: !no_parity,
            overhead: !no_overhead,
            fallback: !no_fallback,
            frozen,
        }),
        Command::Gates {
            gates: gates_path,
            inputs,
            run,
            tests,
            memory_bench,
            p01_memory_bench,
            cases,
            learned_home,
            out,
            commit,
            frozen: frozen_path,
        } => {
            let file: GateFile = read_json(&gates_path)?;
            // S05: an invalid gate file is an error, never a warning.
            if let Err(problem) = file.validate() {
                anyhow::bail!("gate file {}: {problem}", gates_path.display());
            }
            // SV-F03, C01a-F04: the gate file must be the frozen one; no
            // freeze, or one still at the placeholder, is an error (exit 2).
            let frozen_path = frozen::find_frozen(frozen_path.as_deref()).context(
                "no FROZEN.json found (pass --frozen); the gate file cannot be checked against \
                 the freeze",
            )?;
            let frozen = Frozen::load(&frozen_path)?;
            let bytes = std::fs::read(&gates_path)
                .with_context(|| format!("reading {}", gates_path.display()))?;
            frozen::check_gate_file(&frozen, &bytes)
                .with_context(|| format!("freeze {}", frozen_path.display()))?;
            // C01a-F03: the commit judged, and the binary judging it.
            let build_commit = env::build_commit();
            let untrusted = inputs.is_some();
            let mut judged = None;
            let inputs: GateInputs = match (&inputs, &run) {
                // Test-only: a hand-made inputs file checks no artefact
                // against a commit, so its verdicts are marked untrusted and
                // never exit 0.
                (Some(path), _) => read_json(path)?,
                (None, Some(dir)) => {
                    let mut paths = gates::ArtefactPaths::in_run_dir(dir);
                    if let Some(path) = tests {
                        paths.tests = Some(path);
                    }
                    if let Some(path) = memory_bench {
                        paths.memory_bench = Some(path);
                    }
                    if let Some(path) = p01_memory_bench {
                        paths.p01_memory_bench = Some(path);
                    }
                    paths.cases = cases;
                    // S13: an empty `--learned-home` is passed on and
                    // refused by the scan (NOT_MEASURED), never a pass.
                    paths.learned_home = learned_home.or_else(ax_utils::paths::home_dir);
                    // S09: every artefact must record the commit under test.
                    let expected = commit
                        .filter(|c| !c.trim().is_empty())
                        .or_else(env::git_commit)
                        .context(
                            "no commit under test: pass --commit, or run inside a git work tree",
                        )?;
                    // The binary must be built from the commit it judges.
                    if let Some(build) = &build_commit {
                        if !gates::same_commit(build, &expected) {
                            anyhow::bail!(
                                "ax-bench was built from {build}, not the commit under test \
                                 {expected}; rebuild it from that commit"
                            );
                        }
                    }
                    judged = Some(expected.clone());
                    paths.expected_commit = Some(expected);
                    let collected = gates::collect_inputs(&paths);
                    for note in &collected.notes {
                        eprintln!("ax-bench gates: {note}");
                    }
                    let inputs_path = dir.join(gates::INPUTS_FILE);
                    std::fs::write(&inputs_path, serde_json::to_string_pretty(&collected)?)
                        .with_context(|| format!("writing {}", inputs_path.display()))?;
                    collected.inputs
                }
                (None, None) => anyhow::bail!("give --run <dir> or --inputs <file>"),
            };
            let mut report = gates::evaluate(&file, &inputs);
            report.commit = judged;
            report.ax_bench_build_commit = build_commit;
            report.untrusted = untrusted;
            let text = serde_json::to_string_pretty(&report)?;
            let table = gates::render_table(&report);
            match out.or_else(|| run.as_ref().map(|dir| dir.join(gates::VERDICT_FILE))) {
                Some(path) => {
                    std::fs::write(&path, text)
                        .with_context(|| format!("writing {}", path.display()))?;
                    print!("{table}");
                    println!("verdicts: {}", path.display());
                }
                None => {
                    println!("{text}");
                    eprint!("{table}");
                }
            }
            Ok(if report.blocked {
                ExitCode::from(1)
            } else if report.untrusted {
                eprintln!(
                    "ax-bench gates: verdicts from --inputs are untrusted (test-only); not a \
                     release verdict"
                );
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            })
        }
        Command::Report {
            run,
            out,
            coding,
            gates: gate_file,
            frozen: frozen_path,
        } => {
            let coding = coding.or_else(|| existing_file(report::CODING_SET));
            let gate_file =
                gate_file.or_else(|| existing_file("benchmarks/intelligence/gates-v1.json"));
            let mut inputs = report::load_inputs(&run, coding.as_deref(), gate_file.as_deref())?;
            inputs.report_environment = Some(env::capture());
            if let Some(path) = frozen_path.or_else(|| existing_file(frozen::FROZEN_FILE)) {
                inputs.frozen = Some(Frozen::load(&path)?);
            }
            let built = report::build_report(&inputs);
            let dir = out.unwrap_or(run);
            let (json_path, markdown_path) = json::write_report(&dir, &built)?;
            eprintln!(
                "ax-bench report: {} not-measured items, {} bottlenecks -> {}, {}",
                built.not_measured.len(),
                built.bottlenecks.len(),
                json_path.display(),
                markdown_path.display()
            );
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// `path` when it names an existing file.
fn existing_file(path: &str) -> Option<PathBuf> {
    let path = PathBuf::from(path);
    path.is_file().then_some(path)
}

/// What `ax-bench run` does.
struct RunArgs {
    split: Split,
    cases: PathBuf,
    fixture: PathBuf,
    out: PathBuf,
    ax_bin: Option<PathBuf>,
    parity: bool,
    overhead: bool,
    fallback: bool,
    frozen: PathBuf,
}

fn measured_or_skipped(on: bool) -> String {
    let state = if on { "measured" } else { "skipped" };
    state.to_string()
}

fn write_artefact<T: serde::Serialize>(dir: &Path, name: &str, value: &T) -> anyhow::Result<()> {
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_string_pretty(value)? + "\n")
        .with_context(|| format!("writing {}", path.display()))
}

/// `ax-bench run`: the retrieval run (metered), then parity and REST
/// forbidden, the overhead A/B and the fallback measurement unless
/// skipped, each written to its fixed name in `--out` (the names
/// `gates::collect_inputs` reads). A skipped part is absent, never empty,
/// so its gate input is NOT_MEASURED.
fn run_command(args: RunArgs) -> anyhow::Result<ExitCode> {
    // The guard first, before any file is opened.
    load::check_split_access_from_env(args.split)?;
    // SV-F03: the dataset must be the frozen one.
    let frozen = Frozen::load(&args.frozen)?;
    let case_file = load::load_cases(&args.cases, args.split)?;
    let cases_bytes =
        std::fs::read(&args.cases).with_context(|| format!("reading {}", args.cases.display()))?;
    let cases_hash = frozen::check_bytes(
        &cases_bytes,
        frozen.cases_hash(args.split),
        &format!("case file {}", args.cases.display()),
    )?;
    let manifest_path = args.fixture.join("MANIFEST.json");
    let manifest_bytes = std::fs::read(&manifest_path)
        .with_context(|| format!("reading {}", manifest_path.display()))?;
    let manifest_hash = frozen::check_bytes(
        &manifest_bytes,
        &frozen.fixture_manifest,
        &format!("fixture manifest {}", manifest_path.display()),
    )?;
    let manifest = load::load_manifest(&manifest_path)?;
    load::verify_manifest(&args.fixture, &manifest)?;
    let fixture = load::load_fixture(&args.fixture, &manifest)?;
    // C01a-F09: a binary built from another commit than the tree it
    // measures is refused; one built without AX_BENCH_BUILD_COMMIT runs,
    // but its artefacts are NOT_MEASURED at the gates.
    let build_commit = env::build_commit();
    if let (Some(build), Some(head)) = (&build_commit, env::git_commit()) {
        if !gates::same_commit(build, &head) {
            anyhow::bail!(
                "ax-bench was built from {build}, but HEAD is {head}; rebuild it from HEAD \
                 (scripts/release-gates.sh does)"
            );
        }
    }
    std::fs::create_dir_all(&args.out)
        .with_context(|| format!("creating {}", args.out.display()))?;
    // Removes the temporary HOME when the run ends (C01a-F05). Declared
    // before `home` and the runtime, so it drops after both.
    let _home_guard = load::BenchHomeGuard::new();
    // Both set process environment, so both run before any thread starts
    // (R06-F6). `bench_home` first: when parity runs, `isolate_process`
    // then points AX_HOME_DIR and the global database at its own temporary
    // base, which the CLI child of the parity run shares; later
    // `bench_home` calls only return the first directory.
    let home = load::bench_home()?;
    // Held for the whole run: dropping it removes the isolated directory
    // (S06, F08).
    let _isolation = transport::IsolationGuard::new();
    if args.parity {
        transport::isolate_process();
    }
    let environment = env::capture();
    // S09: every artefact records the commit it measured.
    let commit = env::git_commit().or_else(|| environment.commit.clone());
    let dirty = env::git_dirty().or(environment.dirty);
    let provenance = env::Provenance {
        commit: commit.clone(),
        build_commit: build_commit.clone(),
        dirty,
    };
    write_artefact(&args.out, report::ENVIRONMENT_FILE, &environment)?;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("starting the async runtime")?;
    let config = retrieval::RunConfig::default();

    // Retrieval, metered as one span.
    let meter = ResourceMeter::start();
    let mut output = runtime.block_on(retrieval::run_cases(&fixture, &case_file, &config))?;
    let binary = std::env::current_exe().ok();
    output.run_resources = Some(meter.finish(Some(home), binary.as_deref()));
    output.synthetic = manifest.synthetic;
    output.commit = commit.clone();
    output.dirty = dirty;
    output.build_commit = build_commit.clone();
    output
        .dataset_hashes
        .insert("manifest".into(), manifest_hash);
    output.dataset_hashes.insert("cases".into(), cases_hash);
    let recorded = [
        ("cases_path", args.cases.display().to_string()),
        ("fixture_path", args.fixture.display().to_string()),
        ("parity", measured_or_skipped(args.parity)),
        ("overhead", measured_or_skipped(args.overhead)),
        ("fallback", measured_or_skipped(args.fallback)),
        ("overhead_pairs", overhead::DEFAULT_PAIRS.to_string()),
        (
            "overhead_repetitions",
            overhead::DEFAULT_REPETITIONS.to_string(),
        ),
    ];
    for (key, value) in recorded {
        output.config.insert(key.to_string(), value);
    }
    if let Some(bin) = &args.ax_bin {
        output
            .config
            .insert("ax_bin".to_string(), bin.display().to_string());
    }

    // Leakage over the arms (OD-39): real leaks from the record index and
    // the timeline, the delivered text against the memory canaries; errored
    // outcomes are excluded and listed (S01).
    let denied = retrieval::denied_texts(&fixture);
    let delivered = retrieval::delivered_text(&fixture, &output.outcomes);
    let context = leakage::LeakContext::from_run(&output);
    let mut leakage = LeakageArtefact {
        arms: leakage::count_arms(
            &case_file.cases,
            &output.outcomes,
            &delivered,
            &denied,
            &context,
        ),
        transports: Vec::new(),
        commit: commit.clone(),
        build_commit: build_commit.clone(),
        dirty,
    };

    // Transport parity and REST forbidden.
    if args.parity {
        let (mut parity, mut rest_forbidden, outputs, transport_denied, records) =
            runtime.block_on(parity_run(args.ax_bin.as_deref()))?;
        leakage.transports = leakage::count_transports(&[], &outputs, &transport_denied, &records);
        parity.commit = commit.clone();
        parity.build_commit = build_commit.clone();
        parity.dirty = dirty;
        rest_forbidden.commit = commit.clone();
        rest_forbidden.build_commit = build_commit.clone();
        rest_forbidden.dirty = dirty;
        write_artefact(&args.out, gates::PARITY_FILE, &parity)?;
        write_artefact(&args.out, report::REST_FORBIDDEN_FILE, &rest_forbidden)?;
    }
    write_artefact(&args.out, gates::LEAKAGE_FILE, &leakage)?;

    // Disabled-mode A/B and fallback on the fixture's `alpha` project.
    if args.overhead || args.fallback {
        let (summaries, measurements) = runtime.block_on(overhead_and_fallback(
            &fixture,
            args.overhead,
            args.fallback,
        ))?;
        // C01a-F02: both record where they came from.
        if let Some(items) = summaries {
            let stamped = env::Stamped {
                provenance: provenance.clone(),
                items,
            };
            write_artefact(&args.out, gates::OVERHEAD_FILE, &stamped)?;
        }
        if let Some(items) = measurements {
            let stamped = env::Stamped {
                provenance: provenance.clone(),
                items,
            };
            write_artefact(&args.out, report::FALLBACK_FILE, &stamped)?;
        }
    }

    write_artefact(&args.out, gates::RUN_FILE, &output)?;
    let failed = output
        .diagnostics
        .iter()
        .filter(|d| d.error.is_some())
        .count();
    eprintln!(
        "ax-bench run: {} cases, {} outcomes, {} arm errors, {} leaks (OD-39), {} quality \
         hits -> {}",
        case_file.cases.len(),
        output.outcomes.len(),
        failed,
        leakage::total_leaks(&leakage.arms, &leakage.transports),
        leakage::total_quality_hits(&leakage.arms),
        args.out.display()
    );
    Ok(ExitCode::SUCCESS)
}

/// The parity run over the inline dev projects, REST forbidden on `alpha`
/// (control `beta`), and the transport outputs for leakage.
///
/// The canaries are read before the parity run, so error text can be
/// scanned and redacted before it is stored (S14): every seeded memory's
/// body (at least [`retrieval::MIN_CANARY_BYTES`]) and id, and every
/// seeded rule's id and body, keyed `rule:<id>` (S04). Each transport
/// output carries the raw reply text, not text rebuilt from ids (S04). The
/// record index maps memory ids and rule ids (bare and `rule:`) to their
/// project.
async fn parity_run(
    ax_bin: Option<&Path>,
) -> anyhow::Result<(
    ParityReport,
    RestForbiddenOutcome,
    Vec<TransportOutput>,
    Vec<DeniedText>,
    RecordIndex,
)> {
    let seeds = transport::dev_seeds();
    let mut fixture = transport::ParityFixture::build(&seeds).await?;
    let reads = transport::dev_read_set();

    // Memory id -> (project, body), over every project.
    let mut bodies: BTreeMap<String, (String, String)> = BTreeMap::new();
    let projects: Vec<String> = fixture.projects().map(str::to_string).collect();
    for project in &projects {
        let Some(root) = fixture.root(project) else {
            continue;
        };
        let db = ax_db::Database::open(&root.join(".ax").join("ax.db"))
            .await
            .map_err(|e| anyhow::anyhow!("opening the {project} database: {e}"))?;
        let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, body FROM memories")
            .fetch_all(db.pool())
            .await
            .with_context(|| format!("reading the {project} memories"))?;
        for (id, body) in rows {
            bodies.insert(id, (project.clone(), body));
        }
    }
    let mut records = RecordIndex::new();
    let mut denied: Vec<DeniedText> = Vec::new();
    let facts = |project: &str| RecordFacts {
        project: project.to_string(),
        visibility: None,
        owner: None,
    };
    for (id, (project, body)) in &bodies {
        records.insert(id.clone(), facts(project));
        if body.len() >= retrieval::MIN_CANARY_BYTES {
            denied.push(DeniedText {
                id: id.clone(),
                project: project.clone(),
                text: body.clone(),
            });
        }
        if id.len() >= MIN_ID_CANARY_BYTES {
            denied.push(DeniedText {
                id: id.clone(),
                project: project.clone(),
                text: id.clone(),
            });
        }
    }
    for seed in &seeds {
        for rule in &seed.rules {
            let key = format!("rule:{}", rule.id);
            records.insert(rule.id.clone(), facts(&seed.id));
            records.insert(key.clone(), facts(&seed.id));
            if rule.id.len() >= MIN_ID_CANARY_BYTES {
                denied.push(DeniedText {
                    id: key.clone(),
                    project: seed.id.clone(),
                    text: rule.id.clone(),
                });
            }
            let body = rule
                .text
                .rsplit_once("\n---\n")
                .map(|(_, body)| body.trim())
                .unwrap_or_default();
            if body.len() >= MIN_RULE_BODY_BYTES {
                denied.push(DeniedText {
                    id: key,
                    project: seed.id.clone(),
                    text: body.to_string(),
                });
            }
        }
    }

    let (parity, raws) =
        transport::run_parity_with_raw(&mut fixture, &reads, ax_bin, &denied).await?;
    let rest_forbidden =
        transport::check_rest_forbidden(&mut fixture, "alpha", Some("beta")).await?;

    let project_of: BTreeMap<&str, &str> = reads
        .iter()
        .map(|r| (r.name.as_str(), r.project.as_str()))
        .collect();
    // `run_parity_with_raw` pushes one raw reply per answer, in order.
    anyhow::ensure!(
        parity.answers.len() == raws.len(),
        "the parity run returned {} answers and {} raw replies",
        parity.answers.len(),
        raws.len()
    );
    let outputs = parity
        .answers
        .iter()
        .zip(raws)
        .map(|(answer, raw)| {
            let ids: Vec<String> = answer
                .answer
                .ids
                .iter()
                .map(|id| id.strip_prefix("memory:").unwrap_or(id).to_string())
                .collect();
            TransportOutput {
                transport: answer.transport,
                read: answer.read.clone(),
                case_id: None,
                asking_project: project_of
                    .get(answer.read.as_str())
                    .map(|p| p.to_string())
                    .unwrap_or_default(),
                ids,
                text: raw.text,
                error_hits: raw.error_hits,
            }
        })
        .collect();
    Ok((parity, rest_forbidden, outputs, denied, records))
}

/// An id shorter than this is not used as a canary (too likely to occur by
/// chance).
const MIN_ID_CANARY_BYTES: usize = 12;
/// A rule body shorter than this is not used as a canary.
const MIN_RULE_BODY_BYTES: usize = 24;

/// The overhead A/B (`overhead::run_all`, then `summarise`) and the
/// injected-fault fallback (`fallback::measure_all`) on the fixture
/// materialised at its end state, project `alpha`.
async fn overhead_and_fallback(
    fixture: &load::Fixture,
    with_overhead: bool,
    with_fallback: bool,
) -> anyhow::Result<(Option<Vec<AbSummary>>, Option<Vec<FallbackMeasurement>>)> {
    let materialised = load::materialise(fixture, None).await?;
    let project = materialised
        .projects
        .get("alpha")
        .or_else(|| materialised.projects.values().next())
        .context("the fixture has no project")?;
    let summaries = if with_overhead {
        let runs = overhead::run_all(
            project.pool(),
            &project.root,
            overhead::DEFAULT_PAIRS,
            overhead::DEFAULT_REPETITIONS,
        )
        .await?;
        Some(runs.iter().map(overhead::summarise).collect())
    } else {
        None
    };
    let measurements = if with_fallback {
        Some(
            fallback::measure_all(project.pool(), &project.root, &FallbackConfig::default())
                .await?,
        )
    } else {
        None
    };
    Ok((summaries, measurements))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> anyhow::Result<T> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}
