//! Every `ax …` command the generated agent instructions name exists in this
//! build's clap tree (AX-SPEC-INTELLIGENCE-001, P03.H).
//!
//! The texts come from `ax_policy::instructions`: the transport references,
//! the workflows, the managed sections (fallback order included), the compact
//! bootstrap and the shared fragments. A command is walked down the real
//! `Cli::command()` tree word by word; every `--flag` it names must be an
//! argument of the command it reaches. Feature-gated subcommands are checked
//! under this build's features.

use std::collections::BTreeSet;

use ax_policy::instructions::{self, reference, workflow, Audiences, Transport};
use clap::CommandFactory;

use super::Cli;

/// Whether a registry feature is built into this binary.
fn built(feature: &str) -> bool {
    match feature {
        "intelligence" => cfg!(feature = "intelligence"),
        "replication" => cfg!(feature = "replication"),
        "orchestration" => cfg!(feature = "orchestration"),
        other => panic!("the registry names an unknown feature {other}"),
    }
}

/// `Cli::command()` needs more stack than a test thread has by default.
fn on_big_stack(test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

/// Every generated text that may name a CLI command, with a name.
fn texts() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for t in Transport::ALL {
        let l = t.label();
        out.push((format!("reference {l}"), reference::reference(t, &built)));
        out.push((format!("workflows {l}"), instructions::render_all(t)));
        out.push((format!("turn order {l}"), instructions::turn_order(t)));
        out.push((format!("memory {l}"), instructions::memory_procedure(t)));
        out.push((format!("directive {l}"), instructions::directive_capture(t)));
        out.push((
            format!("sections {l}"),
            instructions::managed_sections(t, Audiences::WITH_INTERNAL),
        ));
        out.push((
            format!("tool reference {l}"),
            instructions::tool_reference(t, &built),
        ));
    }
    out.push(("fallback order".into(), instructions::fallback_order()));
    out.push((
        "fallback order (this build)".into(),
        instructions::fallback_order_for(&built),
    ));
    out.push((
        "compact bootstrap".into(),
        instructions::compact_bootstrap(),
    ));
    out.push((
        "compact bootstrap (this build)".into(),
        instructions::compact_bootstrap_for(&built),
    ));
    out.push(("cli lifecycle".into(), instructions::cli_lifecycle()));
    out.push((
        "reference document".into(),
        instructions::reference_document(&Transport::ALL, &built),
    ));
    out.push((
        "offline procedure".into(),
        instructions::offline_procedure().to_string(),
    ));
    for (name, text) in workflow::FRAGMENTS {
        out.push((format!("fragment {name}"), text.to_string()));
    }
    // C01-F05: the seeded templates, as `ax instructions --integration`
    // prints them for every integration in both modes.
    for name in reference::vendors::integration_names() {
        for surface in ax_policy::manual_bootstrap(None, name).unwrap_or_default() {
            out.push((format!("seeded {name} mcp {}", surface.path), surface.text));
        }
        for surface in ax_installer::cli_only::manual_bootstrap(None, name).unwrap_or_default() {
            out.push((
                format!("seeded {name} cli-only {}", surface.path),
                surface.text,
            ));
        }
    }
    out.push((
        "learned memory section".into(),
        instructions::sections::LEARNED_MEMORY_SECTION.to_string(),
    ));
    out.push((
        "learned memory cli section".into(),
        instructions::sections::LEARNED_MEMORY_CLI_SECTION.to_string(),
    ));
    // P08-SV-F05: the training text, seeded only where training is enabled.
    out.push((
        "learned memory training section".into(),
        instructions::sections::LEARNED_MEMORY_TRAINING_SECTION.to_string(),
    ));
    out.push((
        "learned memory training cli section".into(),
        instructions::sections::LEARNED_MEMORY_TRAINING_CLI_SECTION.to_string(),
    ));
    out
}

fn is_word(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_lowercase())
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The `ax …` commands in `text`: code spans that start with `ax `, the
/// rendered workflow invocations (`Use: ax …`) and every
/// `native subcommand: ax …`. Spans such as `ax MCP unreachable` are prose,
/// not commands: their first word is not a command word.
fn commands(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|span| span.starts_with("ax "))
        .map(str::to_string)
        .collect();
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once("Use: ") {
            let command = rest.split(" (native subcommand: ").next().unwrap_or(rest);
            if command.starts_with("ax ") {
                out.push(command.to_string());
            }
        }
    }
    let marker = "native subcommand: ";
    for (at, _) in text.match_indices(marker) {
        let rest = &text[at + marker.len()..];
        let end = rest.find(')').unwrap_or(rest.len());
        out.push(rest[..end].to_string());
    }
    out.retain(|c| {
        c.split_whitespace()
            .nth(1)
            .is_some_and(|w| is_word(w) || w.starts_with("--"))
    });
    out
}

/// Walk `command` down the clap tree from `root`. Words that name a
/// subcommand descend; the first word that does not (a placeholder, a tool
/// name, a value) ends the walk, which is only allowed where the command
/// takes positional values. Every `--flag` must be an argument of the
/// command reached.
fn check(root: &clap::Command, command: &str) -> Result<(), String> {
    let mut words = command.split_whitespace();
    if words.next() != Some("ax") {
        return Err(format!("`{command}` does not start with ax"));
    }
    let mut cmd = root;
    let mut path = vec!["ax".to_string()];
    let mut walking = true;
    for word in words {
        if let Some(flag) = word.strip_prefix("--") {
            walking = false;
            let flag = flag.split('=').next().unwrap_or(flag);
            if matches!(flag, "help" | "version") {
                continue;
            }
            if !cmd.get_arguments().any(|a| a.get_long() == Some(flag)) {
                return Err(format!("`{command}`: `{}` has no --{flag}", path.join(" ")));
            }
            continue;
        }
        if !walking {
            continue;
        }
        if is_word(word) {
            if let Some(sub) = cmd.find_subcommand(word) {
                cmd = sub;
                path.push(word.to_string());
                continue;
            }
            if cmd.has_subcommands() && cmd.get_positionals().next().is_none() {
                return Err(format!(
                    "`{command}`: `{}` has no subcommand `{word}`",
                    path.join(" ")
                ));
            }
        }
        walking = false;
    }
    if path.len() == 1 {
        return Err(format!("`{command}` names no subcommand"));
    }
    Ok(())
}

#[test]
fn every_command_the_instructions_name_is_in_the_clap_tree() {
    on_big_stack(|| {
        let root = Cli::command();
        let mut checked = BTreeSet::new();
        let mut failures = Vec::new();
        for (name, text) in texts() {
            for command in commands(&text) {
                if let Err(e) = check(&root, &command) {
                    failures.push(format!("{name}: {e}"));
                }
                checked.insert(command);
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
        // The parse found the commands it should.
        for expected in [
            "ax preflight",
            "ax tool --list",
            "ax policy guard <path>",
            "ax turn finish --outcome-stdin",
            "ax mcp remote serve --config <file>",
            "ax doctor --capabilities",
            "ax instructions --transport all",
            // P06-R06-F04: the Learned Memory section names its commands.
            "ax learned-memory status",
            "ax learned-memory consolidate --dry-run",
            "ax learned-memory show <id>",
            "ax learned-memory conflicts --state open",
            "ax learned-memory conflicts resolve <id> --resolution <text>",
            // P07-C01-B F06: and its dataset commands.
            "ax learned-memory dataset list",
            "ax learned-memory dataset show <dataset_version>",
            "ax learned-memory dataset validate <dataset_version>",
            "ax learned-memory dataset build --dry-run",
            // P08-R04: and its training and evaluation commands.
            "ax learned-memory hardware",
            "ax learned-memory train --dry-run",
            "ax learned-memory train status",
            "ax learned-memory train cancel <job_id>",
            "ax learned-memory evaluate --dataset <dataset_version>",
            "ax learned-memory feasibility",
            // P14-R07: and the deletion contract's lineage read and run.
            "ax learned-memory affected <source-id>",
            "ax learned-memory sweep --dry-run",
        ] {
            assert!(
                checked.contains(expected),
                "{expected} not found: {checked:#?}"
            );
        }
    });
}

#[test]
fn every_native_subcommand_in_the_cli_reference_exists_in_this_build() {
    on_big_stack(|| {
        let root = Cli::command();
        let text = reference::reference(Transport::Cli, &built);
        let line = text
            .lines()
            .find(|l| l.starts_with("- Native subcommands"))
            .expect("the native subcommand line");
        let natives: Vec<&str> = line
            .split('`')
            .skip(1)
            .step_by(2)
            .filter_map(|span| span.strip_prefix("ax "))
            .collect();
        assert!(natives.len() >= 10, "{line}");
        for native in natives {
            let mut cmd = &root;
            for word in native.split_whitespace() {
                cmd = cmd
                    .find_subcommand(word)
                    .unwrap_or_else(|| panic!("`ax {native}` is not a subcommand"));
            }
        }
    });
}

#[test]
fn feature_gated_subcommands_follow_the_build() {
    on_big_stack(|| {
        let root = Cli::command();
        let named = reference::reference(Transport::Cli, &built).contains("`ax intelligence`");
        let present = root.find_subcommand("intelligence").is_some();
        assert_eq!(present, cfg!(feature = "intelligence"));
        assert_eq!(named, present, "the CLI reference and the build disagree");
        // With every feature on the reference names it: a build with the
        // feature must therefore have it (checked above in that build).
        assert!(reference::reference(Transport::Cli, &|_| true).contains("`ax intelligence`"));
    });
}

#[test]
fn the_tool_flags_the_cli_reference_names_exist() {
    on_big_stack(|| {
        let root = Cli::command();
        let tool = root.find_subcommand("tool").expect("ax tool");
        let text = reference::cli::invocation_text_for(&built);
        let mut flags = Vec::new();
        for span in text.split('`').skip(1).step_by(2) {
            if let Some(flag) = span.strip_prefix("--") {
                flags.push(flag.split_whitespace().next().unwrap_or(flag).to_string());
            }
        }
        assert!(flags.len() >= 4, "{flags:?}");
        for flag in flags {
            assert!(
                flag == "help"
                    || tool
                        .get_arguments()
                        .any(|a| a.get_long() == Some(flag.as_str())),
                "ax tool has no --{flag}"
            );
        }
    });
}

#[test]
fn the_checker_refuses_what_does_not_exist() {
    on_big_stack(|| {
        let root = Cli::command();
        for bad in [
            "ax no-such-command",
            "ax policy no-such-subcommand",
            "ax recall --no-such-flag",
            "ax turn finish --outcome-file",
        ] {
            assert!(check(&root, bad).is_err(), "{bad}");
        }
        for good in [
            "ax tool ax_explore --args '{}'",
            "ax history --depth archive",
        ] {
            assert!(check(&root, good).is_ok(), "{good}");
        }
    });
}

/// P03-R05-F03: `ax instructions` takes every transport name the reference
/// knows, and `--json`.
#[test]
fn the_instructions_command_takes_every_transport() {
    use clap::Parser;
    on_big_stack(|| {
        for name in ["mcp", "cli", "rest", "all"] {
            assert!(Transport::named(name).is_some(), "{name}");
            for args in [
                vec!["ax", "instructions", "--transport", name],
                vec!["ax", "instructions", "--transport", name, "--json"],
            ] {
                assert!(
                    Cli::try_parse_from(args.iter().copied()).is_ok(),
                    "{args:?}"
                );
            }
        }
        assert!(Cli::try_parse_from(["ax", "instructions"]).is_ok());
        assert!(Cli::try_parse_from(["ax", "instructions", "--transport", "grpc"]).is_err());
    });
}

/// P12-R03: `ax capabilities` (the native mapping of `ax_capabilities`) and
/// `ax instructions --parity` are in the clap tree with their flags.
#[test]
fn capabilities_and_the_parity_matrix_have_their_commands() {
    use clap::Parser;
    on_big_stack(|| {
        let root = Cli::command();
        for good in [
            "ax capabilities",
            "ax capabilities --json",
            "ax capabilities --capability ax_status --operation health --json",
            "ax instructions --parity",
            "ax instructions --parity --json",
        ] {
            assert!(check(&root, good).is_ok(), "{good}");
            assert!(
                Cli::try_parse_from(good.split_whitespace()).is_ok(),
                "{good}"
            );
        }
        assert!(
            Cli::try_parse_from(["ax", "instructions", "--parity", "--integration", "cursor"])
                .is_err()
        );
    });
}

/// Every CLI mapping of the generated parity matrix names a command of this
/// clap tree, and no deferred operation has one (P12 decision 3: no
/// fabricated commands).
#[test]
fn every_cli_mapping_of_the_parity_matrix_is_in_the_clap_tree() {
    on_big_stack(|| {
        let root = Cli::command();
        let mut failures = Vec::new();
        let mut checked = 0;
        for op in ax_mcp::capabilities::parity_matrix() {
            let cli = &op["cli"];
            let texts: Vec<String> = match cli["kind"].as_str() {
                Some("mapping") => cli["mappings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|m| m["mapping"].as_str().map(str::to_owned))
                    .collect(),
                Some("command") => cli["commands"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c.as_str().map(str::to_owned))
                    .collect(),
                _ => Vec::new(),
            };
            for text in texts {
                checked += 1;
                if let Err(e) = check(&root, &text) {
                    failures.push(format!("{}: {e}", op["id"]));
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
        assert!(checked >= 15, "{checked}");
        for deferred in ax_mcp::capabilities::deferred_operations()
            .into_iter()
            .chain(ax_mcp::capabilities::unsupported_operations())
        {
            let words = deferred["proposedCli"].as_str().expect("proposed words");
            assert!(
                check(&root, &format!("ax {words}")).is_err(),
                "deferred `ax {words}` must not be a command"
            );
        }
    });
}
