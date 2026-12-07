//! CLI reference (spec P03.D): finding the `ax` executable, `ax tool <name>`
//! with JSON arguments, the native subcommands the registry maps, output, and
//! exit codes.
//!
//! Sources mirrored here:
//! - executable lookup: `ax-installer/src/ax_command.rs` (`AX_BIN`, PATH,
//!   `install_locations`);
//! - `ax tool`: `ax-cli/src/commands/tool_cmd.rs` (name prefixing,
//!   `--args`/`--args-stdin`, `--session`, `--path`, `--json`, `--list`, and
//!   `isError` turning into an error);
//! - exit codes: `ax-cli/src/main.rs` (`error_exit`: an error marked with a
//!   taxonomy code exits with `ErrorCode::cli_exit_code`, an unmarked `Err`
//!   exits 1; clap usage errors; the deferred status), `tool_cmd.rs`
//!   (`reply_failure`/`rpc_failure` map the cause of a failed call) and
//!   `ax-cli/src/commands/mcp.rs` (`ax mcp audit` exits 2 on critical
//!   findings).

use ax_capability::deferred::DEFERRED_ERROR;
use ax_capability::{Capability, ErrorCode, CAPABILITIES};

use super::super::{sections, Transport};
use super::{exceptions_section, feature_on, ids, list_line, meaning, no_features, FEATURE_OFF};

/// The label of the native subcommand bullet (tests find the line by it).
pub(crate) const NATIVE_LABEL: &str = "- Native subcommands";

/// The command that lists the tools `ax tool` can call.
pub const LIST_COMMAND: &str = "ax tool --list";

/// The command that prints this reference for the build it runs in
/// (`ax-cli/src/commands/instructions_cmd.rs`): `--transport
/// mcp|cli|rest|all` and `--json`.
pub const REFERENCE_COMMAND: &str = "ax instructions";

const REMOTE_ONLY: &str =
    "remote-only: served only by a configured remote host, so `ax tool` cannot call it";

/// Whether the CLI can reach the tool at all, whatever the features.
fn served(cap: &Capability) -> bool {
    cap.cli.tool || cap.cli.native.is_some()
}

/// Why the CLI cannot reach the tool with these features.
pub fn unavailable_reason(
    cap: &Capability,
    feature_enabled: &dyn Fn(&str) -> bool,
) -> Option<&'static str> {
    if !served(cap) {
        Some(REMOTE_ONLY)
    } else if !feature_on(cap, feature_enabled) {
        Some(FEATURE_OFF)
    } else {
        None
    }
}

fn reachable<'a>(
    feature_enabled: &'a dyn Fn(&str) -> bool,
) -> impl Iterator<Item = &'static Capability> + 'a {
    CAPABILITIES
        .iter()
        .filter(move |c| unavailable_reason(c, feature_enabled).is_none())
}

/// The command line for one tool; `None` when the CLI cannot reach it.
pub fn invocation(cap: &Capability) -> Option<String> {
    match (cap.cli.tool, cap.cli.native) {
        (true, Some(native)) => Some(format!(
            "ax tool {} --args '<json-object>' (native subcommand: ax {native})",
            cap.id
        )),
        (true, None) => Some(format!("ax tool {} --args '<json-object>'", cap.id)),
        (false, Some(native)) => Some(format!("ax {native}")),
        (false, None) => None,
    }
}

/// Tools the CLI cannot reach with these features.
pub fn exceptions(feature_enabled: &dyn Fn(&str) -> bool) -> Vec<&'static str> {
    CAPABILITIES
        .iter()
        .filter(|c| unavailable_reason(c, feature_enabled).is_some())
        .map(|c| c.id)
        .collect()
}

pub fn discovery_text() -> String {
    discovery_text_for(&no_features)
}

pub fn discovery_text_for(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::from("### Discovery (CLI)\n");
    out.push_str(
        "- Find the `ax` executable in this order: the absolute path in `AX_BIN`; the first `ax` on `PATH`; a well-known install location. Unix: `~/.local/bin/ax`, `~/.cargo/bin/ax`, `/opt/homebrew/bin/ax`, `/usr/local/bin/ax`. Windows: `$AX_SLIM_INSTALL_DIR/bin/ax.exe`, `%LOCALAPPDATA%/ax-slim/bin/ax.exe`, `~/.cargo/bin/ax.exe`.\n",
    );
    out.push_str(
        "- The installer writes the path it resolved into agent configs and hooks; use that path when one is written there.\n",
    );
    out.push_str(&format!(
        "- `{LIST_COMMAND}` prints the tools the project's MCP server lists for `{}` (`--json` for the raw reply). A tool missing from that list is still callable by name.\n",
        super::mcp::LIST_METHOD
    ));
    let via_tool = ids(reachable(feature_enabled).filter(|c| c.cli.tool));
    list_line(&mut out, "Callable through `ax tool <name>`", &via_tool);
    if let Some(command) = capabilities_command(feature_enabled) {
        out.push_str(&format!(
            "- `{command}` reports, per capability and action, its state here (available, disabled, unsupported, deferred, unavailable or prohibited), its mapping on each transport and the resolved transport order. It only reports: when a transport is unavailable or forbidden, switch to the next one yourself.\n"
        ));
    }
    out.push_str(&learned_memory_lines(feature_enabled));
    out
}

/// The discovery command of the registry (`ax_capabilities`), with
/// `--json`, when the CLI reaches it with these features.
pub fn capabilities_command(feature_enabled: &dyn Fn(&str) -> bool) -> Option<String> {
    let cap = ax_capability::get(CAPABILITIES_TOOL)?;
    if unavailable_reason(cap, feature_enabled).is_some() {
        return None;
    }
    cap.cli.native.map(|native| format!("ax {native} --json"))
}

/// The registry's discovery capability.
pub(crate) const CAPABILITIES_TOOL: &str = "ax_capabilities";

/// The `ax learned-memory` command of every action of `ax_learned_memory`,
/// from its action table, and its deferred operations (P12 decision 9).
/// The seeded Learned Memory section names the same commands
/// (`sections::learned_memory_cli_command`), so the clap check of this
/// reference covers them.
fn learned_memory_lines(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let Some(cap) = ax_capability::get(sections::LEARNED_MEMORY_TOOL) else {
        return String::new();
    };
    if unavailable_reason(cap, feature_enabled).is_some() {
        return String::new();
    }
    let commands: Vec<String> = cap
        .actions
        .iter()
        .filter(|a| !ax_capability::is_deferred_learned_memory_action(a.name))
        .filter_map(|a| {
            sections::learned_memory_cli_command(a).map(|c| format!("`{c}` (`{}`)", a.name))
        })
        .collect();
    let mut out = String::new();
    if let Some(native) = cap.cli.native {
        list_line(
            &mut out,
            &format!(
                "`ax {native}` per action of {} (from its action table; each takes `--json`)",
                cap.id
            ),
            &commands,
        );
    }
    let deferred = sections::deferred_text(cap.id, Transport::Cli);
    if !deferred.is_empty() {
        out.push_str(&format!(
            "- Deferred operations of {}, not built (no such command exists; ax answers `{}`, exit {}): {deferred}.\n",
            cap.id,
            DEFERRED_ERROR.as_str(),
            DEFERRED_ERROR.cli_exit_code()
        ));
    }
    out
}

/// `ax <native>` (tool id) for every reachable tool with a native subcommand.
fn native_items(feature_enabled: &dyn Fn(&str) -> bool) -> Vec<String> {
    reachable(feature_enabled)
        .filter_map(|c| {
            c.cli
                .native
                .map(|native| format!("`ax {native}` ({})", c.id))
        })
        .collect()
}

pub fn invocation_text() -> String {
    invocation_text_for(&no_features)
}

pub fn invocation_text_for(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::from("### Invocation (CLI)\n");
    out.push_str(
        "- `ax tool <name> --args '<json-object>'` sends a real MCP `tools/call` through the MCP server's own pipeline, in process. A name without the tool prefix gets it, and then `-` becomes `_`: `ax tool explore` is `ax tool ax_explore`, `ax tool cache-status` is `ax tool ax_cache_status`.\n",
    );
    out.push_str(
        "- `--args-stdin` reads the JSON object from stdin instead of `--args`. The arguments must be a JSON object; none means `{}`.\n",
    );
    out.push_str(
        "- `--session <id>` names the chat (default: `AX_SESSION`, then the current CLI session); `--path <dir>` selects the project.\n",
    );
    out.push_str(
        "- Output: the reply's text parts; `--json` prints the whole MCP reply (`content`, `structuredContent`, `isError`).\n",
    );
    let natives = native_items(feature_enabled);
    let label = format!(
        "{} (same purpose, own flags; see `--help`)",
        NATIVE_LABEL.trim_start_matches("- ")
    );
    list_line(&mut out, &label, &natives);
    out
}

pub fn errors_text() -> String {
    errors_text_for(&no_features)
}

pub fn errors_text_for(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::from("### Exit codes (CLI)\n");
    out.push_str("- 0: success.\n");
    out.push_str(
        "- 1: failure. A command error whose cause has no taxonomy code, with the message on stderr. `ax tool` exits 1 when the reply has `isError: true` and its cause is not known (the reply is printed first).\n",
    );
    out.push_str(
        "- 2: a usage error from the argument parser, and `ax mcp audit` when it finds critical issues.\n",
    );
    let additive: Vec<String> = ErrorCode::ALL
        .iter()
        .filter(|c| c.cli_exit_code() > 2)
        .map(|c| format!("{} `{}` ({})", c.cli_exit_code(), c.as_str(), meaning(*c)))
        .collect();
    let kept: Vec<String> = ErrorCode::ALL
        .iter()
        .filter(|c| c.cli_exit_code() <= 2)
        .map(|c| format!("`{}` keeps {}", c.as_str(), c.cli_exit_code()))
        .collect();
    out.push_str(&format!(
        "- Taxonomy exit codes, from the capability registry: a command error with a known cause exits with its code: {}; {}. Commands that do not know the cause still exit 1, so treat every non-zero exit other than 2 as failure and read the message.\n",
        additive.join(", "),
        kept.join(", ")
    ));
    out.push_str(&format!(
        "- `ax tool` maps the cause of a failed call: an `isError: true` reply exits with the code in its error data (else the code of its error text); a request refused before the tool ran exits with its error data code, rejected arguments `{}` ({}), an unknown method `{}` ({}); `--args` that is not a JSON object is `{}` ({}).\n",
        ErrorCode::Invalid.as_str(),
        ErrorCode::Invalid.cli_exit_code(),
        ErrorCode::Unsupported.as_str(),
        ErrorCode::Unsupported.cli_exit_code(),
        ErrorCode::Invalid.as_str(),
        ErrorCode::Invalid.cli_exit_code(),
    ));
    out.push_str(
        "- Refusals today (BLOCKED: report and stop; never retry over another transport): `ax policy guard <path>` prints each violation as `<rule id>: <message>` on stderr and exits 1; `ax tool ax_guard` replies `\"allowed\": false` with `violations`",
    );
    if let Some(codes) = super::intelligence_denials(feature_enabled) {
        out.push_str(&format!(
            "; `ax intelligence` and `ax tool ax_intelligence` fail with the error code {codes}"
        ));
    }
    out.push_str(".\n");
    out
}

pub fn exceptions_text(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    exceptions_section("CLI", &|cap| unavailable_reason(cap, feature_enabled))
}

/// The CLI section: discovery, invocation, exit codes, exceptions.
pub fn reference(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::from("## ax on the command line\n\n");
    out.push_str(&discovery_text_for(feature_enabled));
    out.push('\n');
    out.push_str(&invocation_text_for(feature_enabled));
    out.push('\n');
    out.push_str(&errors_text_for(feature_enabled));
    out.push('\n');
    out.push_str(&exceptions_text(feature_enabled));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_native_line_starts_with_its_label() {
        let text = invocation_text_for(&|_| true);
        assert!(text.lines().any(|l| l.starts_with(NATIVE_LABEL)));
    }

    #[test]
    fn invocation_uses_the_registry_native() {
        for cap in CAPABILITIES {
            let line = invocation(cap);
            match cap.cli.native {
                Some(native) => {
                    let line = line.expect("a native subcommand is reachable");
                    assert!(
                        line.ends_with(&format!("ax {native})")) || line == format!("ax {native}")
                    );
                }
                None => {
                    if let Some(line) = line {
                        assert!(!line.contains("native"), "{}", cap.id);
                    }
                }
            }
        }
    }

    #[test]
    fn exit_codes_0_1_2_keep_their_meaning() {
        let text = errors_text();
        assert!(text.contains("- 0: success."));
        assert!(text.contains("- 1: failure."));
        assert!(text.contains("- 2: a usage error"));
        // P04-R02 wired the taxonomy exit codes into the CLI (`error_exit`,
        // `ax tool`), so the text no longer calls them reserved; it states
        // the codes the CLI now exits with.
        assert!(!text.contains("not yet emitted"));
        assert!(text.contains("a command error with a known cause exits with its code"));
        for code in ErrorCode::ALL {
            assert!(
                text.contains(&format!("`{}`", code.as_str())),
                "{} missing",
                code.as_str()
            );
        }
        assert!(text.contains("`ax tool` maps the cause of a failed call"));
    }
}
