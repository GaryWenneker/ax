//! The GitHub Action (`action.yml`) runs `packaging/github-action/gate.sh`.
//! These tests run that script the way a runner does: in a shallow, detached
//! checkout of a pull request branch, with the files and variables a job has.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{
    ax_bin, git, isolate, isolated_home, price_crate_with_a_changed_tax, run_ax_env, write_file,
};

/// One job on a runner: the checkout and the files GitHub gives a step.
struct Job {
    dir: tempfile::TempDir,
    checkout: PathBuf,
}

/// How the step ended.
struct Step {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Job {
    /// A pull request whose branch makes `with_tax` compute `tax`, checked out
    /// as `actions/checkout` leaves it: one commit deep, detached, and with no
    /// branch of the base. `seed` can add files to the base commit.
    fn pull_request(tax: &str, seed: impl FnOnce(&Path)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = root.join("source");
        std::fs::create_dir_all(&source).unwrap();
        seed(&source);
        price_crate_with_a_changed_tax(&source, tax);
        git(root, &["clone", "-q", "--bare", "source", "origin.git"]);
        let origin = format!("file://{}", root.join("origin.git").display());
        git(
            root,
            &[
                "clone", "-q", "--depth", "1", "--branch", "change", &origin, "calc",
            ],
        );
        let checkout = root.join("calc");
        git(&checkout, &["checkout", "-q", "--detach"]);
        git(&checkout, &["branch", "-q", "-D", "change"]);
        std::fs::create_dir_all(root.join("runner-temp")).unwrap();
        Self { dir, checkout }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Run the gate step in `folder` with the inputs in `envs`.
    fn run_in(&self, folder: &Path, envs: &[(&str, &str)]) -> Step {
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/github-action/gate.sh");
        let mut cmd = Command::new("bash");
        isolate(&mut cmd, isolated_home());
        cmd.arg(script)
            .current_dir(folder)
            .env("RUNNER_OS", "Linux")
            .env("RUNNER_TEMP", self.file("runner-temp"))
            .env("GITHUB_WORKSPACE", &self.checkout)
            .env("GITHUB_OUTPUT", self.file("output.txt"))
            .env("GITHUB_STEP_SUMMARY", self.file("summary.md"))
            .env("GITHUB_PATH", self.file("path.txt"))
            .env("AX_GATE_PR_BASE", "main")
            // The job sets no token of its own.
            .env_remove("GH_TOKEN")
            .env_remove("GITHUB_TOKEN")
            // The crate builds outside the checkout and asks the network for nothing.
            .env("CARGO_TARGET_DIR", self.file("cargo-target"))
            .env("CARGO_NET_OFFLINE", "true");
        for (name, value) in envs {
            cmd.env(name, value);
        }
        let out = cmd.output().expect("bash runs the gate script");
        Step {
            code: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    fn run(&self, envs: &[(&str, &str)]) -> Step {
        self.run_in(&self.checkout, envs)
    }

    /// The step with the `ax` these tests were built with as its `ax-bin`.
    fn run_with_this_ax(&self, envs: &[(&str, &str)]) -> Step {
        let ax = ax_bin();
        let mut all = vec![("AX_GATE_BIN", ax.to_str().expect("a UTF-8 path"))];
        all.extend_from_slice(envs);
        self.run(&all)
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.file(name)).unwrap_or_default()
    }

    /// Everything git sees in the checkout that is not committed: changed,
    /// untracked and ignored files. `Cargo.lock` is cargo's, written when the
    /// impacted test runs.
    fn uncommitted(&self) -> Vec<String> {
        let out = Command::new("git")
            .args([
                "status",
                "--porcelain=v1",
                "--ignored",
                "--untracked-files=all",
            ])
            .current_dir(&self.checkout)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|line| !line.ends_with(" Cargo.lock"))
            .map(str::to_owned)
            .collect()
    }

    /// Folders in the checkout with nothing in them, outside `.git`.
    fn empty_folders(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
            let entries: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
            if entries.is_empty() {
                found.push(dir.to_path_buf());
            }
            for entry in entries {
                let path = entry.path();
                if path.is_dir() && entry.file_name() != ".git" {
                    walk(&path, found);
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.checkout, &mut found);
        found
    }
}

/// Write an installer that stands in for `install-slim.sh`. It records how it
/// was called in `install.log`, the token it was given in
/// `installer-token.txt`, and puts `ax_script` in the folder it is told to
/// install in.
fn installer(job: &Job, ax_script: &str) -> PathBuf {
    let path = job.file("installer.sh");
    let text = format!(
        "#!/bin/sh\n\
         while [ $# -gt 0 ]; do\n\
           case \"$1\" in --bin-dir) bin=\"$2\"; shift 2 ;; *) shift ;; esac\n\
         done\n\
         printf 'version=%s verify=%s home=%s\\n' \"$AX_VERSION\" \"$AX_VERIFY\" \"$HOME\" >'{log}'\n\
         printf '%s\\n' \"${{GH_TOKEN:-none}}\" >'{token}'\n\
         cat >\"$bin/ax\" <<'AX'\n\
         #!/bin/sh\n\
         {ax_script}\n\
         AX\n\
         chmod +x \"$bin/ax\"\n",
        log = job.file("install.log").display(),
        token = job.file("installer-token.txt").display(),
    );
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn a_pull_request_is_gated_against_its_base_and_the_checkout_is_left_as_it_was() {
    // The project tracks agent files of its own, which `ax init` extends.
    let job = Job::pull_request("cents / 5 + cents", |source| {
        write_file(source, "AGENTS.md", "# Agents\n\nNotes of the team.\n");
        write_file(
            source,
            ".claude/CLAUDE.md",
            "# Claude\n\nRules of the team.\n",
        );
    });
    // An earlier step of the job changed a tracked file.
    let agents = "# Agents\n\nNotes of the team.\n\nStamped by an earlier step.\n";
    write_file(&job.checkout, "AGENTS.md", agents);
    let before = job.uncommitted();
    // The installed program is a release newer than the last one without the
    // fix; everything but its version is the ax these tests were built with.
    let ax = format!(
        "if [ \"$1\" = version ]; then echo 'ax 2026.99.0'; else exec '{}' \"$@\"; fi",
        ax_bin().display()
    );
    let installer = installer(&job, &ax);

    let step = job.run(&[
        ("AX_GATE_INSTALLER", installer.to_str().unwrap()),
        ("AX_GATE_VERSION", "2026.99.0"),
    ]);

    assert_eq!(step.code, 0, "{}\n{}", step.stdout, step.stderr);
    let output = job.read("output.txt");
    for line in [
        "ax-version=2026.99.0",
        "base=origin/main",
        "passed=true",
        "affected-count=1",
        "src/price_test.rs",
    ] {
        assert!(
            output.lines().any(|l| l == line),
            "no line {line:?} in:\n{output}"
        );
    }
    let summary = job.read("summary.md");
    assert!(
        summary.starts_with("## ax quality gate: passed\n"),
        "{summary}"
    );
    assert!(
        summary.contains("Test files affected by the change: 1"),
        "{summary}"
    );
    assert!(
        step.stderr
            .contains("test price_test::tax_is_a_fifth ... ok"),
        "the impacted test ran:\n{}",
        step.stderr
    );

    // The installer got the release with its `v`, the default check, a home of
    // its own, and the folder that later steps find `ax` in.
    let log = job.read("install.log");
    let temp = job.file("runner-temp");
    assert!(
        log.starts_with(&format!(
            "version=v2026.99.0 verify=auto home={}",
            temp.display()
        )),
        "{log}"
    );
    let on_path = job.read("path.txt");
    assert!(
        on_path.starts_with(&temp.display().to_string()) && on_path.trim_end().ends_with("/bin"),
        "{on_path}"
    );

    // Nothing of ax is left, and the earlier step's edit is still there.
    assert_eq!(job.uncommitted(), before);
    assert_eq!(
        std::fs::read_to_string(job.checkout.join("AGENTS.md")).unwrap(),
        agents
    );
    assert_eq!(job.empty_folders(), Vec::<PathBuf>::new());
}

#[test]
fn a_failing_impacted_test_fails_the_step() {
    let job = Job::pull_request("cents + cents / 4", |_| {});
    let before = job.uncommitted();

    let step = job.run_with_this_ax(&[]);

    assert_eq!(step.code, 1, "{}\n{}", step.stdout, step.stderr);
    let output = job.read("output.txt");
    assert!(output.lines().any(|l| l == "passed=false"), "{output}");
    assert!(
        job.read("summary.md")
            .starts_with("## ax quality gate: failed\n"),
        "{}",
        job.read("summary.md")
    );
    assert!(
        step.stderr
            .contains("::error title=ax quality gate::The gate failed."),
        "{}",
        step.stderr
    );
    assert!(
        step.stderr
            .contains("test price_test::tax_is_a_fifth ... FAILED"),
        "{}",
        step.stderr
    );
    assert_eq!(job.uncommitted(), before);
    assert_eq!(job.empty_folders(), Vec::<PathBuf>::new());
}

#[test]
fn a_base_that_is_not_there_fails_the_step_instead_of_passing() {
    let job = Job::pull_request("cents + cents / 4", |_| {});

    let step = job.run_with_this_ax(&[("AX_GATE_BASE", "release/9")]);

    assert_eq!(step.code, 2, "{}\n{}", step.stdout, step.stderr);
    assert!(
        step.stderr
            .contains("The base 'release/9' is not a branch of origin and not a commit"),
        "{}",
        step.stderr
    );
    assert!(!job.checkout.join(".ax").exists());
    assert!(!job
        .read("output.txt")
        .lines()
        .any(|l| l.starts_with("passed=")));
}

#[test]
fn a_release_from_before_the_fix_is_refused() {
    let job = Job::pull_request("cents + cents / 4", |_| {});
    // The gate of this release reports no impacted test here and passes.
    let installer = installer(&job, "echo 'ax 2026.13.14'");

    let step = job.run(&[
        ("AX_GATE_INSTALLER", installer.to_str().unwrap()),
        ("AX_GATE_VERSION", "v2026.13.14"),
    ]);

    assert_eq!(step.code, 2, "{}\n{}", step.stdout, step.stderr);
    assert!(
        step.stderr.contains("Use a release newer than 2026.13.14."),
        "{}",
        step.stderr
    );
    assert!(
        job.read("output.txt")
            .lines()
            .any(|line| line == "ax-version=2026.13.14"),
        "a job can tell which release was refused"
    );
    assert!(!job.checkout.join(".ax").exists());
}

#[test]
fn a_release_that_still_writes_the_folder_name_is_refused_whatever_its_version() {
    let job = Job::pull_request("cents + cents / 4", |_| {});
    // A release that names a later version and still has the defect: its
    // report writes the changed path with the folder of the checkout in front
    // and its gate passes without having matched any code.
    let ax = format!(
        "if [ \"$1\" = version ]; then echo 'ax 2026.99.0'; \
         elif [ \"$1\" = ship ]; then '{ax}' \"$@\" | sed 's|\"src/price.rs\"|\"calc/src/price.rs\"|'; \
         else exec '{ax}' \"$@\"; fi",
        ax = ax_bin().display()
    );
    let installer = installer(&job, &ax);

    let step = job.run(&[("AX_GATE_INSTALLER", installer.to_str().unwrap())]);

    assert_eq!(step.code, 2, "{}\n{}", step.stdout, step.stderr);
    assert!(
        step.stderr.contains(
            "reports the changed file 'src/price.rs' as 'calc/src/price.rs', so its gate matched no code"
        ),
        "{}",
        step.stderr
    );
    assert!(!job
        .read("output.txt")
        .lines()
        .any(|l| l.starts_with("passed=")));
    assert!(!job.checkout.join(".ax").exists());
}

#[test]
fn without_cleanup_the_index_stays_for_later_steps() {
    let job = Job::pull_request("cents / 5 + cents", |_| {});

    let step = job.run_with_this_ax(&[("AX_GATE_CLEANUP", "false")]);

    assert_eq!(step.code, 0, "{}\n{}", step.stdout, step.stderr);
    assert!(job.checkout.join(".ax/ax.db").is_file());
}

#[test]
fn a_folder_inside_a_repository_is_refused() {
    let job = Job::pull_request("cents / 5 + cents", |_| {});

    let step = job.run_in(&job.checkout.join("src"), &[]);

    assert_eq!(step.code, 2, "{}\n{}", step.stdout, step.stderr);
    assert!(
        step.stderr
            .contains("The gate runs in the root of a repository"),
        "{}",
        step.stderr
    );
    assert!(!job.checkout.join(".ax").exists());
}

#[test]
fn a_project_that_was_initialized_before_the_step_keeps_its_settings() {
    let job = Job::pull_request("cents / 5 + cents", |_| {});
    let (code, out, err) = run_ax_env(
        &job.checkout,
        &[
            "init",
            ".",
            "--non-interactive",
            "--no-hooks",
            "--mode",
            "cli",
        ],
        None,
        &[],
    );
    assert_eq!(code, 0, "ax init failed:\n{out}\n{err}");
    let settings = job.checkout.join(".ax/ship.toml");
    let before = std::fs::read_to_string(&settings).unwrap();

    let step = job.run_with_this_ax(&[]);

    assert_eq!(step.code, 0, "{}\n{}", step.stdout, step.stderr);
    let output = job.read("output.txt");
    for line in ["base=origin/main", "passed=true", "affected-count=1"] {
        assert!(
            output.lines().any(|l| l == line),
            "no line {line:?} in:\n{output}"
        );
    }
    // The step named the base in the settings for its own run only.
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
    assert!(job.checkout.join(".ax/ax.db").is_file());
}

#[test]
fn a_version_that_is_not_a_release_name_is_refused() {
    let job = Job::pull_request("cents / 5 + cents", |_| {});
    let installer = installer(&job, "echo 'ax 2026.99.0'");

    let step = job.run(&[
        ("AX_GATE_INSTALLER", installer.to_str().unwrap()),
        ("AX_GATE_VERSION", "v1 --bin-dir /tmp"),
    ]);

    assert_eq!(step.code, 2, "{}\n{}", step.stdout, step.stderr);
    assert!(
        step.stderr.contains("The input 'version' names a release"),
        "{}",
        step.stderr
    );
    assert_eq!(job.read("install.log"), "", "the installer did not run");
}

#[test]
fn the_affected_test_files_go_to_the_command_of_the_project() {
    let job = Job::pull_request("cents / 5 + cents", |_| {});
    let ran = job.file("ran.txt");

    let step = job.run_with_this_ax(&[
        ("AX_GATE_AFFECTED_COMMAND", "printf '%s\\n' >\"$RAN\""),
        ("RAN", ran.to_str().unwrap()),
    ]);

    assert_eq!(step.code, 0, "{}\n{}", step.stdout, step.stderr);
    // The command got the files as arguments, in a checkout ax has left again.
    assert_eq!(
        std::fs::read_to_string(&ran).unwrap(),
        "src/price_test.rs\n"
    );
    let output = job.read("output.txt");
    assert!(
        output.lines().any(|l| l == "affected-passed=true"),
        "{output}"
    );
    assert!(
        job.read("summary.md")
            .contains("The affected test files passed."),
        "{}",
        job.read("summary.md")
    );
    assert_eq!(job.empty_folders(), Vec::<PathBuf>::new());
}

#[test]
fn the_token_reaches_the_installer_and_not_what_the_project_runs() {
    let job = Job::pull_request("cents / 5 + cents", |_| {});
    let seen = job.file("seen-by-the-project.txt");
    // A release that is new enough: it answers `version` itself and is this
    // build of ax for everything else.
    let ax = format!(
        "if [ \"$1\" = version ]; then echo 'ax 2026.99.0'; else exec '{ax}' \"$@\"; fi",
        ax = ax_bin().display()
    );
    let installer = installer(&job, &ax);

    let step = job.run(&[
        ("AX_GATE_INSTALLER", installer.to_str().unwrap()),
        ("AX_GATE_GITHUB_TOKEN", "token-of-the-job"),
        // The step starts this command as it starts the project's tests:
        // after the installer, with the environment it has by then.
        (
            "AX_GATE_AFFECTED_COMMAND",
            "printf '%s %s %s\\n' \"${AX_GATE_GITHUB_TOKEN:-none}\" \"${GH_TOKEN:-none}\" \"${GITHUB_TOKEN:-none}\" >\"$SEEN\"; true",
        ),
        ("SEEN", seen.to_str().unwrap()),
    ]);

    assert_eq!(step.code, 0, "{}\n{}", step.stdout, step.stderr);
    assert_eq!(job.read("installer-token.txt"), "token-of-the-job\n");
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        "none none none\n",
        "the project's commands do not inherit the token"
    );
}

#[test]
fn a_failing_affected_command_fails_a_step_whose_gate_passed() {
    let job = Job::pull_request("cents / 5 + cents", |_| {});

    let step = job.run_with_this_ax(&[("AX_GATE_AFFECTED_COMMAND", "false")]);

    assert_eq!(step.code, 1, "{}\n{}", step.stdout, step.stderr);
    let output = job.read("output.txt");
    for line in ["passed=true", "affected-passed=false"] {
        assert!(
            output.lines().any(|l| l == line),
            "no line {line:?} in:\n{output}"
        );
    }
    assert!(
        job.read("summary.md")
            .starts_with("## ax quality gate: failed\n"),
        "{}",
        job.read("summary.md")
    );
    assert!(
        step.stderr
            .contains("::error title=ax quality gate::The affected test files failed."),
        "{}",
        step.stderr
    );
}
