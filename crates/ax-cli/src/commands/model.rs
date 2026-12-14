//! `ax model` — the local models: embedding models for semantic search and answer models
//! that write short answers (`ax answer`). The same code path as the
//! MCP tool `ax_neural_model` and the Semantic search card in AX Admin (ax_neural::semantic).

use ax_neural::semantic::{self, download};
use clap::Subcommand;
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Subcommand, Debug, Clone)]
pub enum ModelCommands {
    /// The models ax knows: size, languages, license, recommended, installed and active.
    List,
    /// Whether the GitHub release and the Hugging Face fallback can be reached from here.
    Check {
        /// Model id. Defaults to the recommended model.
        id: Option<String>,
    },
    /// Download a model (GitHub release, Hugging Face as fallback) and check its SHA-256.
    Pull {
        /// Model id. Defaults to the recommended model.
        id: Option<String>,
        /// Copy the files from this folder instead of downloading (our names or the upstream ones).
        #[arg(long, value_name = "FOLDER")]
        from: Option<PathBuf>,
        /// Turn semantic search on with this model when it is in place.
        #[arg(long = "use")]
        use_it: bool,
    },
    /// Turn semantic search on with an installed model.
    Use {
        /// Model id.
        id: String,
    },
    /// Turn semantic search off (or answers, with --answers). The model files stay.
    Off {
        /// Turn answers from the answer model off instead of semantic search.
        #[arg(long)]
        answers: bool,
    },
    /// Delete an installed model (turns semantic search off when it was in use).
    Remove {
        /// Model id.
        id: String,
    },
    /// What semantic search does now.
    Status,
    /// The answer model in preflight: off, mcp (the MCP server, default) or all (also the
    /// CLI), and how long preflight waits for it before it asks you.
    Preflight {
        /// off, mcp or all. Without it, the current setting is shown.
        mode: Option<String>,
        /// Milliseconds preflight waits before it asks you (default 250, at most 7000).
        #[arg(long)]
        budget: Option<u64>,
    },
}

fn mode_or_budget_given(
    new: &semantic::answer_model::preflight::Settings,
    old: &semantic::answer_model::preflight::Settings,
) -> bool {
    new != old
}

fn mb(bytes: u64) -> String {
    format!("{} MB", (bytes + 500_000) / 1_000_000)
}

fn default_id(id: Option<String>) -> String {
    id.unwrap_or_else(|| semantic::recommended().id.to_string())
}

pub async fn run(action: Option<ModelCommands>, json: bool) -> Result<(), String> {
    match action.unwrap_or(ModelCommands::Status) {
        ModelCommands::List => {
            let value = semantic::list_json();
            if json {
                return print_json(&value);
            }
            let mut last_kind = String::new();
            for m in value["models"].as_array().into_iter().flatten() {
                let kind = m["kind"].as_str().unwrap_or("embedding").to_string();
                if kind != last_kind {
                    if !last_kind.is_empty() {
                        println!();
                    }
                    println!(
                        "{}",
                        if kind == "generative" {
                            "Writes answers (answer models for ax answer, AX Admin and preflight)"
                        } else {
                            "Search by meaning (embedding models; they cannot write text)"
                        }
                    );
                    last_kind = kind;
                }
                let state = if m["active"] == true {
                    "ACTIVE"
                } else if m["installed"] == true {
                    "installed (activate: ax model use <id>)"
                } else {
                    "not installed"
                };
                let star = if m["recommended"] == true {
                    "  (recommended)"
                } else {
                    ""
                };
                println!("  {}{star}", m["id"].as_str().unwrap_or(""));
                println!(
                    "    {} · {} · {} · {} · {state}",
                    m["name"].as_str().unwrap_or(""),
                    mb(m["sizeBytes"].as_u64().unwrap_or(0)),
                    m["speed"].as_str().unwrap_or(""),
                    m["license"].as_str().unwrap_or(""),
                );
                println!("    {}", m["languages"].as_str().unwrap_or(""));
            }
            println!();
            if let Some(dir) = value["modelsDir"].as_str() {
                println!("Folder: {dir}");
            }
            println!(
                "Source: GitHub release models-1 ({}); Hugging Face only as a fallback",
                semantic::GITHUB_RELEASE_BASE
            );
            if value["embedderBuilt"] != true {
                println!("Note: this ax is built without the semantic feature.");
            }
            if value["answerBuilt"] != true {
                println!("Note: this ax is built without the answer feature.");
            }
            println!(
                "Turn on: ax model pull {} --use   (search by meaning)",
                semantic::recommended().id
            );
            println!(
                "         ax model pull {} --use   (answers)",
                semantic::recommended_of(semantic::ModelKind::Generative).id
            );
            println!();
            println!("{}", semantic::AGENT_NOTE);
            Ok(())
        }
        ModelCommands::Check { id } => {
            let value = download::check(&default_id(id)).await?;
            if json {
                return print_json(&value);
            }
            println!("Reachability for {}", value["model"].as_str().unwrap_or(""));
            for line in reachability_lines(&value) {
                println!("  {line}");
            }
            if value["reachable"] != true {
                println!();
                println!("Neither source answers. Copy the files from another computer and run:");
                println!("  ax model pull <id> --from <folder>");
            }
            Ok(())
        }
        ModelCommands::Pull { id, from, use_it } => {
            let id = default_id(id);
            let spec = semantic::spec(&id)?;
            let manifest = match from {
                Some(folder) => {
                    if !json {
                        println!("Copying {} from {} ...", spec.id, folder.display());
                    }
                    let folder2 = folder.clone();
                    tokio::task::spawn_blocking(move || {
                        semantic::import_from_folder(spec.id, &folder2)
                    })
                    .await
                    .map_err(|e| e.to_string())??
                }
                None => {
                    let bar = if json {
                        indicatif::ProgressBar::hidden()
                    } else {
                        indicatif::ProgressBar::new(spec.size_bytes())
                    };
                    bar.set_style(
                        indicatif::ProgressStyle::with_template(
                            "{msg} [{bar:30}] {bytes}/{total_bytes} {bytes_per_sec}",
                        )
                        .unwrap_or_else(|_| indicatif::ProgressStyle::default_bar())
                        .progress_chars("=> "),
                    );
                    bar.set_message(format!("Downloading {}", spec.id));
                    let shown = bar.clone();
                    let result = download::pull(spec.id, move |p| {
                        shown.set_position(p.bytes);
                        if p.phase == download::Phase::Verifying {
                            shown.set_message(format!("Checking {}", spec.id));
                        }
                    })
                    .await;
                    bar.finish_and_clear();
                    result?
                }
            };
            if use_it {
                semantic::use_model(spec.id)?;
            }
            if json {
                return print_json(&json!({
                    "installed": manifest,
                    "status": semantic::status_json(),
                }));
            }
            println!(
                "Installed {} from {} ({} files, SHA-256 checked).",
                spec.id,
                manifest.source,
                manifest.sha256.len()
            );
            if use_it && spec.kind == semantic::ModelKind::Generative {
                println!("Answers come from {}.", spec.name);
            } else if use_it {
                println!("Semantic search is on with {}.", spec.name);
            } else {
                println!("Turn it on with: ax model use {}", spec.id);
            }
            Ok(())
        }
        ModelCommands::Use { id } => {
            let spec = semantic::use_model(&id)?;
            if json {
                return print_json(&semantic::status_json());
            }
            if spec.kind == semantic::ModelKind::Generative {
                println!("Answers come from {}.", spec.name);
                println!("{}", semantic::AGENT_NOTE);
                return Ok(());
            }
            println!("Semantic search is on with {}.", spec.name);
            if !semantic::embedder_built() {
                println!(
                    "Note: this ax is built without the semantic feature; search stays lexical."
                );
            }
            println!("Memories get their vectors on the next search (a few dozen per search).");
            Ok(())
        }
        ModelCommands::Off { answers: true } => {
            let was_on = semantic::answer_model::turn_off()?;
            if json {
                return print_json(
                    &json!({ "turnedOff": was_on, "status": semantic::status_json() }),
                );
            }
            println!("Answers from the model are off. The model files stay.");
            Ok(())
        }
        ModelCommands::Off { answers: false } => {
            let was_on = semantic::turn_off()?;
            if json {
                return print_json(
                    &json!({ "turnedOff": was_on, "status": semantic::status_json() }),
                );
            }
            if was_on {
                println!("Semantic search is off. The model files stay; `ax model use <id>` turns it on again.");
            } else {
                println!("Semantic search was already off.");
            }
            Ok(())
        }
        ModelCommands::Remove { id } => {
            let removed = semantic::remove(&id)?;
            if json {
                return print_json(&json!({ "removed": removed, "id": id }));
            }
            if removed {
                println!("Removed {id}.");
            } else {
                println!("{id} was not installed.");
            }
            Ok(())
        }
        ModelCommands::Preflight { mode, budget } => {
            use semantic::answer_model::preflight::{self as step, Mode};
            let mut settings = step::settings();
            if let Some(mode) = mode {
                settings.mode = match mode.as_str() {
                    "off" => Mode::Off,
                    "mcp" => Mode::Mcp,
                    "all" => Mode::All,
                    other => return Err(format!("mode must be off, mcp or all, not '{other}'")),
                };
            }
            if let Some(ms) = budget {
                settings.budget_ms = ms;
            }
            if mode_or_budget_given(&settings, &step::settings()) {
                step::set_settings(&settings)?;
            }
            let settings = step::settings();
            if json {
                return print_json(&serde_json::to_value(&settings).map_err(|e| e.to_string())?);
            }
            println!(
                "Answer model in preflight: {} (waits {} ms before it asks)",
                match settings.mode {
                    Mode::Off => "off",
                    Mode::Mcp => "in the MCP server",
                    Mode::All => "in the MCP server and the CLI",
                },
                settings.budget_ms
            );
            Ok(())
        }
        ModelCommands::Status => {
            let value = semantic::status_json();
            if json {
                return print_json(&value);
            }
            match value["state"].as_str() {
                Some("on") => println!(
                    "Semantic search: on ({})",
                    value["modelName"].as_str().unwrap_or("")
                ),
                _ => println!("Semantic search: off"),
            }
            match value["answer"]["state"].as_str() {
                Some("on") => println!(
                    "Answers: on ({}{})",
                    value["answer"]["modelName"].as_str().unwrap_or(""),
                    if value["answer"]["loaded"] == true {
                        ", loaded"
                    } else {
                        ""
                    }
                ),
                _ => println!("Answers: off"),
            }
            let installed: Vec<&str> = value["installed"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            println!(
                "Installed: {}",
                if installed.is_empty() {
                    "none".to_string()
                } else {
                    installed.join(", ")
                }
            );
            if let Some(dir) = value["modelsDir"].as_str() {
                println!("Folder: {dir}");
            }
            if let Some(note) = value["note"].as_str() {
                println!("Note: {note}");
            }
            Ok(())
        }
    }
}

fn print_json(value: &Value) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| json!({}).to_string())
    );
    Ok(())
}

/// One line per source of `ax model check`: GitHub is the source; Hugging Face is a
/// fallback that is only asked (and only a problem) when GitHub does not answer.
pub(crate) fn reachability_lines(value: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    for s in value["sources"].as_array().into_iter().flatten() {
        let github = s["source"].as_str() == Some("github");
        let name = if github {
            "GitHub      "
        } else {
            "Hugging Face"
        };
        let error = s["error"].as_str().unwrap_or("unknown error");
        out.push(if s["needed"] == false {
            format!("{name}  fallback, not needed")
        } else if s["reachable"] == true && github {
            format!("{name}  reachable ({} ms), the source", s["millis"])
        } else if s["reachable"] == true {
            format!("{name}  reachable ({} ms), used as fallback", s["millis"])
        } else if github {
            format!("{name}  blocked: {error}")
        } else {
            format!("{name}  fallback also blocked: {error}")
        });
    }
    out
}

#[cfg(test)]
mod reachability_tests {
    use super::reachability_lines;
    use serde_json::json;

    #[test]
    fn a_blocked_hugging_face_is_no_problem_when_github_answers() {
        let ok = json!({"sources": [
            {"source": "github", "reachable": true, "needed": true, "millis": 120},
            {"source": "huggingface", "reachable": null, "needed": false},
        ]});
        assert_eq!(
            reachability_lines(&ok),
            [
                "GitHub        reachable (120 ms), the source",
                "Hugging Face  fallback, not needed"
            ]
        );
        let down = json!({"sources": [
            {"source": "github", "reachable": false, "needed": true, "error": "dns error"},
            {"source": "huggingface", "reachable": false, "needed": true, "error": "blocked"},
        ]});
        assert_eq!(
            reachability_lines(&down),
            [
                "GitHub        blocked: dns error",
                "Hugging Face  fallback also blocked: blocked"
            ]
        );
    }
}
