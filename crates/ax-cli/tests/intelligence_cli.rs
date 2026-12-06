//! `ax intelligence` through the real binary, with a home directory of its own.
//! Spec: docs/specs/ax-intelligence/SPEC.md, scenarios A1, A2, K1, D2, D4.

mod common;

use std::ffi::OsStr;
use std::path::Path;

use common::run_ax_env;

/// Run `ax` with an isolated home, an in-memory credential store and no
/// telemetry or update check.
fn ax(home: &Path, root: &Path, args: &[&str], stdin: Option<&str>) -> (i32, String, String) {
    run_ax_env(
        root,
        args,
        stdin,
        &[
            ("AX_HOME_DIR", home.as_os_str()),
            ("HOME", home.as_os_str()),
            ("AX_INTELLIGENCE_SECRET_STORE", OsStr::new("memory")),
            ("AX_TELEMETRY", OsStr::new("0")),
            ("AX_NO_UPDATE_CHECK", OsStr::new("1")),
        ],
    )
}

#[cfg(not(feature = "intelligence"))]
#[test]
fn a1_a_build_without_the_feature_has_no_intelligence_command() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let (code, _out, err) = ax(home.path(), root.path(), &["intelligence", "status"], None);
    assert_ne!(code, 0);
    assert!(
        err.contains("unrecognized subcommand") || err.contains("invalid"),
        "{err}"
    );
    let (_, help, _) = ax(home.path(), root.path(), &["--help"], None);
    assert!(
        !help.to_lowercase().contains("intelligence  "),
        "the command is not listed"
    );
}

#[cfg(feature = "intelligence")]
mod with_feature {
    use super::*;
    use serde_json::Value;

    fn json(home: &Path, root: &Path, args: &[&str]) -> (i32, Value) {
        let mut all = vec!["intelligence", "--json"];
        all.extend_from_slice(args);
        let (code, out, err) = ax(home, root, &all, None);
        let value = serde_json::from_str(&out)
            .unwrap_or_else(|error| panic!("not JSON ({error}): {out}\nstderr: {err}"));
        (code, value)
    }

    #[test]
    fn a2_status_on_a_fresh_machine_is_off_and_writes_nothing() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let (code, status) = json(home.path(), root.path(), &["status"]);
        assert_eq!(code, 0);
        assert_eq!(
            (status["enabled"].clone(), status["level"].clone()),
            (Value::Bool(false), 0.into())
        );
        assert_eq!(status["schema"]["user"], 0);
        assert!(!home.path().join(".ax").join("config.json").exists());
        assert!(!home.path().join(".ax").join("intelligence.db").exists());
        assert_eq!(
            std::fs::read_dir(root.path()).unwrap().count(),
            0,
            "nothing appears in the project"
        );
    }

    #[test]
    fn k1_readable_and_json_output_and_exit_codes() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let (code, out, _) = ax(home.path(), root.path(), &["intelligence", "status"], None);
        assert_eq!(code, 0);
        assert!(
            out.contains("enabled: false") && out.contains("level: 0"),
            "{out}"
        );
        assert!(
            !out.trim_start().starts_with('{'),
            "the readable form is not JSON"
        );

        let (code, enabled) = json(home.path(), root.path(), &["enable"]);
        assert_eq!(
            (code, enabled["enabled"].clone(), enabled["level"].clone()),
            (0, Value::Bool(true), 1.into())
        );
        let config: Value = serde_json::from_str(
            &std::fs::read_to_string(home.path().join(".ax").join("config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(config["intelligence"]["enabled"], true);

        // An invalid change: exit 1, the error body on stdout with --json, a message on stderr.
        let (code, out, err) = ax(
            home.path(),
            root.path(),
            &["intelligence", "--json", "set", "level", "--set", "level=9"],
            None,
        );
        assert_eq!(code, 1);
        let body: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(body["error"]["code"], "config_invalid");
        assert!(err.contains("config_invalid"), "{err}");
        let (code, out, err) = ax(
            home.path(),
            root.path(),
            &["intelligence", "launch", "missiles"],
            None,
        );
        assert_eq!((code, out.as_str()), (1, ""));
        assert!(err.contains("is not an action"), "{err}");
        let (code, _, err) = ax(home.path(), root.path(), &["intelligence"], None);
        assert_eq!(code, 1);
        assert!(err.contains("name an action"), "{err}");
        let (code, _, err) = ax(
            home.path(),
            root.path(),
            &["intelligence", "status", "--set", "novalue"],
            None,
        );
        assert_eq!(code, 1);
        assert!(err.contains("KEY=VALUE"), "{err}");
    }

    #[test]
    fn providers_budgets_and_analyses_work_from_the_command_line() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let (code, _) = json(
            home.path(),
            root.path(),
            &[
                "provider",
                "add",
                "--set",
                "name=local",
                "--set",
                "type=ollama",
                "--set",
                "enabled=true",
            ],
        );
        assert_eq!(code, 0);
        let (_, providers) = json(home.path(), root.path(), &["provider", "list"]);
        assert_eq!(
            (
                providers["providers"][0]["name"].clone(),
                providers["providers"][0]["local"].clone()
            ),
            ("local".into(), Value::Bool(true))
        );

        let (code, budgets) = json(
            home.path(),
            root.path(),
            &["budget", "set", "--set", "limit=10"],
        );
        assert_eq!(code, 0);
        assert_eq!(
            (
                budgets["budgets"][0]["limit"].clone(),
                budgets["budgets"][0]["currency"].clone()
            ),
            (10.0.into(), "EUR".into())
        );
        let (_, simulation) = json(
            home.path(),
            root.path(),
            &[
                "budget",
                "simulate",
                "--set",
                "inputPrice=1",
                "--set",
                "outputPrice=4",
            ],
        );
        assert_eq!(simulation["rows"].as_array().unwrap().len(), 16);

        // An analysis reads its input from a file.
        let input = root.path().join("context.json");
        std::fs::write(&input, r#"{"task": "fix the login handler", "blocks": [{"id": "r", "class": "mandatory", "text": "CRITICAL: x"}, {"id": "m", "text": "The login handler refreshes the token."}, {"id": "n", "text": "Badges are square."}]}"#).unwrap();
        let (code, plan) = json(
            home.path(),
            root.path(),
            &["context", "analyse", "--input", input.to_str().unwrap()],
        );
        assert_eq!(code, 0);
        assert_eq!(plan["relevant_context_ids"], serde_json::json!(["r", "m"]));
        // ... or from standard input.
        let (code, out, _) = ax(
            home.path(),
            root.path(),
            &["intelligence", "--json", "agent", "match", "--input", "-"],
            Some(r#"{"needs": ["headless_cli"], "installed": ["codex"]}"#),
        );
        assert_eq!(code, 0);
        assert!(out.contains("\"target\": \"codex\""), "{out}");
        let (code, _, err) = ax(
            home.path(),
            root.path(),
            &[
                "intelligence",
                "context",
                "analyse",
                "--input",
                "/no/such/file.json",
            ],
            None,
        );
        assert_eq!(code, 1);
        assert!(err.contains("/no/such/file.json"), "{err}");
    }

    #[test]
    fn d2_d4_a_credential_is_set_from_standard_input_and_never_shown() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let canary = "sk-CANARY-7f3a9c0b1d2e4f56a7b8";
        let (code, out, err) = ax(
            home.path(),
            root.path(),
            &["intelligence", "--json", "credential", "set", "work"],
            Some(&format!("{canary}\n")),
        );
        assert_eq!(code, 0, "{err}");
        let answer: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            (
                answer["name"].clone(),
                answer["value"].clone(),
                answer["reference"].clone()
            ),
            ("work".into(), "****".into(), "keychain:work".into())
        );
        assert!(!format!("{out}{err}").contains("CANARY"));

        // A literal key in a provider is refused, and not echoed.
        let (code, out, err) = ax(
            home.path(),
            root.path(),
            &[
                "intelligence",
                "--json",
                "provider",
                "add",
                "--set",
                "name=p",
                "--set",
                "type=openai",
                "--set",
                &format!("credentialRef={canary}"),
            ],
            None,
        );
        assert_eq!(code, 1);
        assert!(!format!("{out}{err}").contains("CANARY"), "{out}{err}");
        // An empty value is refused.
        let (code, _, _) = ax(
            home.path(),
            root.path(),
            &["intelligence", "credential", "set", "empty"],
            Some("\n"),
        );
        assert_eq!(code, 1);
        // Nothing with the canary was written under the home directory.
        fn scan(dir: &Path, needle: &[u8]) -> bool {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .any(|entry| {
                    let path = entry.path();
                    if path.is_dir() {
                        scan(&path, needle)
                    } else {
                        std::fs::read(&path)
                            .map(|bytes| bytes.windows(needle.len()).any(|window| window == needle))
                            .unwrap_or(false)
                    }
                })
        }
        assert!(!scan(home.path(), b"CANARY") && !scan(root.path(), b"CANARY"));
    }

    #[test]
    fn the_command_is_listed_in_help() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let (code, help, _) = ax(home.path(), root.path(), &["intelligence", "--help"], None);
        assert_eq!(code, 0);
        for needed in [
            "Off by default",
            "credential list | set NAME",
            "ax intelligence status",
            "exits with status 1",
        ] {
            assert!(help.contains(needed), "missing {needed:?} in help");
        }
    }
}
