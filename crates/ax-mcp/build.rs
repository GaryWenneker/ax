//! Stamps the program with the commit it was built from and when it was built,
//! so "when was this version built?" has an answer (`ax version`, ax_status,
//! the MCP serverInfo). Reruns when the checked-out commit, the git index or
//! this crate's sources change; a source change in another crate alone keeps
//! the earlier stamp.
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-env-changed=AX_BUILD_COMMIT");
    for name in ["HEAD", "index"] {
        if let Some(path) = git(&["rev-parse", "--git-path", name]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    if let Some(head) = git(&["symbolic-ref", "-q", "HEAD"]) {
        if let Some(path) = git(&["rev-parse", "--git-path", &head]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    let commit = std::env::var("AX_BUILD_COMMIT").ok().or_else(|| {
        let hash = git(&["rev-parse", "--short=9", "HEAD"])?;
        let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some();
        Some(if dirty { format!("{hash}-dirty") } else { hash })
    });
    let commit_time = git(&["show", "-s", "--format=%cI", "HEAD"]).unwrap_or_default();
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    println!(
        "cargo:rustc-env=AX_BUILD_COMMIT={}",
        commit.unwrap_or_default()
    );
    println!("cargo:rustc-env=AX_BUILD_COMMIT_TIME={commit_time}");
    println!("cargo:rustc-env=AX_BUILD_EPOCH={secs}");
}
