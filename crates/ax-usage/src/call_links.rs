//! What ties one call-log row to the user's request: the prompt a call carries,
//! the earlier call a follow-up continues, and how much of a preflight reply had
//! no relation to the prompt.
//!
//! The same reading works on the arguments of an MCP call, on the command line
//! of a CLI call, and on the request preview an older row kept, so rows written
//! before ax stored these columns still show their prompt and their link.

use serde_json::Value;

/// A call that continues an earlier one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowUp {
    /// `ax_preflight` with `modelJob` (CLI `--model-job`): the earlier preflight
    /// answered `<ax_model_pending job="…">`.
    ModelJob(String),
    /// `ax_expand` of an id an earlier reply carried.
    Expand(String),
}

impl FollowUp {
    /// The text the origin call's reply carries, as a SQL `LIKE` pattern
    /// (escape character `\`).
    pub fn like_pattern(&self) -> String {
        match self {
            FollowUp::ModelJob(job) => format!("%job=\"{}\"%", like_escape(job)),
            FollowUp::Expand(id) => format!("%{}%", like_escape(id)),
        }
    }

    /// Only these tools can be the origin.
    pub fn origin_tool(&self) -> Option<&'static str> {
        match self {
            FollowUp::ModelJob(_) => Some("ax_preflight"),
            FollowUp::Expand(_) => None,
        }
    }
}

/// The prompt and the follow-up link of one call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallLinks {
    pub prompt: Option<String>,
    pub follow_up: Option<FollowUp>,
}

/// The CLI command a tool's call is written as.
fn cli_command(tool: &str) -> Option<&'static str> {
    match tool {
        "ax_preflight" => Some("preflight"),
        "ax_answer" => Some("answer"),
        "ax_expand" => Some("expand"),
        "ax_turn" => Some("turn"),
        _ => None,
    }
}

fn text_arg(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Links of an MCP call, from its arguments.
pub fn links_from_args(tool: &str, args: &Value) -> CallLinks {
    match tool {
        "ax_preflight" => match text_arg(args, "modelJob") {
            Some(job) => CallLinks {
                prompt: None,
                follow_up: Some(FollowUp::ModelJob(job)),
            },
            None => CallLinks {
                prompt: text_arg(args, "prompt"),
                follow_up: None,
            },
        },
        "ax_answer" => CallLinks {
            prompt: text_arg(args, "question"),
            follow_up: None,
        },
        "ax_turn" => CallLinks {
            prompt: (args.get("action").and_then(Value::as_str) == Some("begin"))
                .then(|| text_arg(args, "prompt"))
                .flatten(),
            follow_up: None,
        },
        "ax_expand" => CallLinks {
            prompt: None,
            follow_up: text_arg(args, "id").map(FollowUp::Expand),
        },
        _ => CallLinks::default(),
    }
}

/// Links of a CLI call, from its arguments (the program name left out). Each
/// item may hold spaces (a real argv) or be one word of a joined command line.
pub fn links_from_argv(tool: &str, argv: &[String]) -> CallLinks {
    let Some(command) = cli_command(tool) else {
        return CallLinks::default();
    };
    let Some(start) = argv.iter().position(|a| a == command) else {
        return CallLinks::default();
    };
    let rest = &argv[start + 1..];
    match command {
        "preflight" => match flag_value(rest, "--model-job") {
            Some(job) => CallLinks {
                prompt: None,
                follow_up: Some(FollowUp::ModelJob(first_word(&job))),
            },
            None => CallLinks {
                prompt: flag_value(rest, "--prompt"),
                follow_up: None,
            },
        },
        "turn" => CallLinks {
            prompt: (rest.first().map(String::as_str) == Some("begin"))
                .then(|| flag_value(rest, "--prompt"))
                .flatten(),
            follow_up: None,
        },
        "answer" => CallLinks {
            prompt: positional(rest, &["--path"]),
            follow_up: None,
        },
        "expand" => CallLinks {
            prompt: None,
            follow_up: positional(rest, &["--path", "--session", "--offset", "--limit"])
                .map(|id| FollowUp::Expand(first_word(&id))),
        },
        _ => CallLinks::default(),
    }
}

/// Links of an older row, from the request preview it kept: the JSON arguments
/// of an MCP call or the command line of a CLI call.
pub fn links_from_preview(tool: &str, preview: &str) -> CallLinks {
    let trimmed = preview.trim();
    if trimmed.starts_with('{') {
        if let Ok(args) = serde_json::from_str::<Value>(trimmed) {
            return links_from_args(tool, &args);
        }
    }
    let words: Vec<String> = trimmed.split_whitespace().map(str::to_string).collect();
    links_from_argv(tool, &words)
}

/// The share of a preflight reply with no relation to the prompt (`noise.ratio`),
/// when the result carries it.
pub fn noise_ratio_of(result: &Value) -> Option<f64> {
    let ratio = |v: &Value| v.get("noise")?.get("ratio")?.as_f64();
    ratio(result)
        .or_else(|| result.get("structuredContent").and_then(ratio))
        .filter(|r| r.is_finite())
        .map(|r| r.clamp(0.0, 1.0))
}

/// The model jobs a reply leaves pending (`job="pf_…"`).
pub fn pending_jobs(reply: &str) -> Vec<String> {
    let mut jobs = Vec::new();
    let mut rest = reply;
    while let Some(at) = rest.find("job=\"") {
        rest = &rest[at + 5..];
        let Some(end) = rest.find('"') else { break };
        let job = &rest[..end];
        if !job.is_empty() && !jobs.iter().any(|j| j == job) {
            jobs.push(job.to_string());
        }
        rest = &rest[end..];
    }
    jobs
}

/// `value` with SQL `LIKE` wildcards escaped by `\`.
pub fn like_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn is_flag(word: &str) -> bool {
    word.starts_with("--") && word.len() > 2
}

/// The value of `flag`: `--flag=value`, or the words after `--flag` up to the
/// next flag.
fn flag_value(words: &[String], flag: &str) -> Option<String> {
    let eq = format!("{flag}=");
    for (i, word) in words.iter().enumerate() {
        if let Some(value) = word.strip_prefix(&eq) {
            let mut parts = vec![value.to_string()];
            parts.extend(words[i + 1..].iter().take_while(|w| !is_flag(w)).cloned());
            return non_empty(parts.join(" "));
        }
        if word == flag {
            let parts: Vec<&str> = words[i + 1..]
                .iter()
                .take_while(|w| !is_flag(w))
                .map(String::as_str)
                .collect();
            return non_empty(parts.join(" "));
        }
    }
    None
}

/// The words that are not a flag or a flag's value.
fn positional(words: &[String], valued: &[&str]) -> Option<String> {
    let mut out = Vec::new();
    let mut skip = false;
    for word in words {
        if skip {
            skip = false;
            continue;
        }
        if is_flag(word) {
            skip = valued.contains(&word.as_str());
            continue;
        }
        out.push(word.as_str());
    }
    non_empty(out.join(" "))
}

fn first_word(value: &str) -> String {
    value.split_whitespace().next().unwrap_or(value).to_string()
}

fn non_empty(value: String) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn argv(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn a_preflight_prompt_is_read_from_arguments_and_command_lines() {
        let links = links_from_args(
            "ax_preflight",
            &json!({"prompt": " fix the login ", "files": []}),
        );
        assert_eq!(links.prompt.as_deref(), Some("fix the login"));
        assert_eq!(links.follow_up, None);

        let real = vec![
            "preflight".to_string(),
            "--prompt".to_string(),
            "admin polish: rows --and more".to_string(),
            "--session".to_string(),
            "axs_1".to_string(),
        ];
        assert_eq!(
            links_from_argv("ax_preflight", &real).prompt.as_deref(),
            Some("admin polish: rows --and more")
        );
        let joined = links_from_preview(
            "ax_preflight",
            "preflight --prompt admin polish: the call log --session axs_1",
        );
        assert_eq!(joined.prompt.as_deref(), Some("admin polish: the call log"));
        let eq = links_from_preview("ax_preflight", "preflight --prompt=fix it --json");
        assert_eq!(eq.prompt.as_deref(), Some("fix it"));
    }

    #[test]
    fn a_model_job_call_is_a_follow_up_without_a_prompt() {
        let cli = links_from_preview(
            "ax_preflight",
            "preflight --model-job pf_7a33fb711537 --skip",
        );
        assert_eq!(cli.prompt, None);
        assert_eq!(
            cli.follow_up,
            Some(FollowUp::ModelJob("pf_7a33fb711537".into()))
        );
        let mcp = links_from_preview(
            "ax_preflight",
            "{\n  \"modelJob\": \"pf_1\",\n  \"prompt\": \"ignored\"\n}",
        );
        assert_eq!(mcp.follow_up, Some(FollowUp::ModelJob("pf_1".into())));
        assert_eq!(mcp.prompt, None);
        assert_eq!(
            FollowUp::ModelJob("pf_1".into()).like_pattern(),
            "%job=\"pf\\_1\"%"
        );
    }

    #[test]
    fn answer_turn_and_expand_calls_are_read() {
        assert_eq!(
            links_from_args("ax_answer", &json!({"question": "why?"}))
                .prompt
                .as_deref(),
            Some("why?")
        );
        assert_eq!(
            links_from_argv(
                "ax_answer",
                &argv("answer --path /p why does it fail --json")
            )
            .prompt
            .as_deref(),
            Some("why does it fail")
        );
        assert_eq!(
            links_from_args("ax_turn", &json!({"action": "begin", "prompt": "go"}))
                .prompt
                .as_deref(),
            Some("go")
        );
        assert_eq!(
            links_from_args("ax_turn", &json!({"action": "finish", "prompt": "go"})).prompt,
            None
        );
        assert_eq!(
            links_from_args("ax_expand", &json!({"id": "ctx_9"})).follow_up,
            Some(FollowUp::Expand("ctx_9".into()))
        );
        assert_eq!(
            links_from_argv("ax_expand", &argv("expand ctx_9 --limit 20")).follow_up,
            Some(FollowUp::Expand("ctx_9".into()))
        );
        assert_eq!(
            links_from_args("ax_explore", &json!({"query": "x"})),
            CallLinks::default()
        );
    }

    #[test]
    fn noise_and_pending_jobs_are_read_from_a_result() {
        assert_eq!(
            noise_ratio_of(&json!({"noise": {"ratio": 0.12, "noiseChars": 12, "totalChars": 100}})),
            Some(0.12)
        );
        assert_eq!(
            noise_ratio_of(&json!({"structuredContent": {"noise": {"ratio": 1.4}}})),
            Some(1.0)
        );
        assert_eq!(noise_ratio_of(&json!({"text": "x"})), None);
        assert_eq!(
            pending_jobs("<ax_model_pending job=\"pf_a\" wait=\"3\"/> job=\"pf_a\" job=\"pf_b\""),
            ["pf_a", "pf_b"]
        );
    }
}
