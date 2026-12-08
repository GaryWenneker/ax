//! Loading case files and the fixture manifest, behind the held-out split
//! guard. Round R01 owns the guard and the file loaders; R05 adds
//! materialising the fixture into temporary project stores and applying its
//! event timeline (purge, revoke, supersession) up to a case's `as_of_ms`.
//!
//! **Held-out guard** (plan decision 3): the held-out split loads only when
//! the caller asks for it (`--split heldout`) **and** the process
//! environment has `AX_BENCH_HELDOUT=1`. Anything else is
//! [`LoadError::HeldoutRefused`]. The guard runs before the file is opened,
//! and a dev request for a file named as held-out is refused too, so an
//! implementer working on the dev split cannot read held-out cases by
//! accident.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::schema::{hash_bytes, CaseFile, FixtureManifest, Split, HASH_ALGORITHM};

/// The environment variable that must be `1` to load the held-out split.
pub const HELDOUT_ENV: &str = "AX_BENCH_HELDOUT";

/// The only value of [`HELDOUT_ENV`] that opens the held-out split.
pub const HELDOUT_ENV_VALUE: &str = "1";

/// A file whose name contains this is treated as held-out data whatever
/// split the request names.
pub const HELDOUT_FILE_MARKER: &str = "heldout";

/// Why loading failed.
#[derive(Debug)]
pub enum LoadError {
    /// The held-out guard refused the request.
    HeldoutRefused {
        reason: String,
    },
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Parse {
        path: PathBuf,
        message: String,
    },
    Invalid {
        path: PathBuf,
        message: String,
    },
    /// A fixture file is missing or its hash differs from the manifest.
    HashMismatch {
        path: PathBuf,
        expected: String,
        actual: String,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::HeldoutRefused { reason } => {
                write!(f, "held-out split refused: {reason}")
            }
            LoadError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            LoadError::Parse { path, message } => {
                write!(f, "{}: cannot parse: {message}", path.display())
            }
            LoadError::Invalid { path, message } => {
                write!(f, "{}: invalid: {message}", path.display())
            }
            LoadError::HashMismatch {
                path,
                expected,
                actual,
            } => write!(
                f,
                "{}: hash {actual} does not match the manifest ({expected})",
                path.display()
            ),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LoadError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl LoadError {
    pub fn is_heldout_refused(&self) -> bool {
        matches!(self, LoadError::HeldoutRefused { .. })
    }
}

/// The guard itself, pure: `requested` is the `--split` value and
/// `env_value` the value of [`HELDOUT_ENV`] (`None` when unset).
pub fn check_split_access(requested: Split, env_value: Option<&str>) -> Result<(), LoadError> {
    match requested {
        Split::Dev => Ok(()),
        Split::Heldout if env_value == Some(HELDOUT_ENV_VALUE) => Ok(()),
        Split::Heldout => Err(LoadError::HeldoutRefused {
            reason: format!("--split heldout also needs {HELDOUT_ENV}={HELDOUT_ENV_VALUE}"),
        }),
    }
}

/// [`check_split_access`] with [`HELDOUT_ENV`] read from the process.
pub fn check_split_access_from_env(requested: Split) -> Result<(), LoadError> {
    let value = std::env::var(HELDOUT_ENV).ok();
    check_split_access(requested, value.as_deref())
}

/// Whether `path` names held-out data by its file name.
pub fn is_heldout_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().contains(HELDOUT_FILE_MARKER))
}

/// Loads the case file at `path` for `requested`, reading [`HELDOUT_ENV`]
/// from the process.
pub fn load_cases(path: &Path, requested: Split) -> Result<CaseFile, LoadError> {
    let value = std::env::var(HELDOUT_ENV).ok();
    load_cases_with_env(path, requested, value.as_deref())
}

/// Loads the case file at `path` for `requested`, with the guard's
/// environment value passed in (tests pass it so they never set process
/// environment).
///
/// Order: the split guard, then the file-name check, then reading; after
/// parsing, the file's split and every case's split must equal
/// `requested`, and [`CaseFile::validate`] must pass.
pub fn load_cases_with_env(
    path: &Path,
    requested: Split,
    env_value: Option<&str>,
) -> Result<CaseFile, LoadError> {
    check_split_access(requested, env_value)?;
    if requested != Split::Heldout && is_heldout_path(path) {
        return Err(LoadError::HeldoutRefused {
            reason: format!(
                "{} is held-out data and the request is for the {requested} split",
                path.display()
            ),
        });
    }
    let text = std::fs::read_to_string(path).map_err(|source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let file: CaseFile = serde_json::from_str(&text).map_err(|e| LoadError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    if file.split != requested {
        // A held-out file under another name: refuse without returning it.
        return Err(if file.split == Split::Heldout {
            LoadError::HeldoutRefused {
                reason: format!("{} holds the held-out split", path.display()),
            }
        } else {
            LoadError::Invalid {
                path: path.to_path_buf(),
                message: format!("the file is split {}, requested {requested}", file.split),
            }
        });
    }
    file.validate().map_err(|message| LoadError::Invalid {
        path: path.to_path_buf(),
        message,
    })?;
    Ok(file)
}

/// Reads and parses `MANIFEST.json`.
pub fn load_manifest(path: &Path) -> Result<FixtureManifest, LoadError> {
    let text = std::fs::read_to_string(path).map_err(|source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let manifest: FixtureManifest = serde_json::from_str(&text).map_err(|e| LoadError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    if manifest.hash_algorithm != HASH_ALGORITHM {
        return Err(LoadError::Invalid {
            path: path.to_path_buf(),
            message: format!("hash_algorithm {}", manifest.hash_algorithm),
        });
    }
    Ok(manifest)
}

/// Checks every file of `manifest` under `root` against its hash and size.
pub fn verify_manifest(root: &Path, manifest: &FixtureManifest) -> Result<(), LoadError> {
    for entry in &manifest.files {
        let path = root.join(&entry.path);
        let bytes = std::fs::read(&path).map_err(|source| LoadError::Io {
            path: path.clone(),
            source,
        })?;
        let actual = hash_bytes(&bytes);
        if actual != entry.hash || bytes.len() as u64 != entry.bytes {
            return Err(LoadError::HashMismatch {
                path,
                expected: entry.hash.clone(),
                actual,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Case, Category, CASE_SCHEMA_VERSION};

    fn write_case_file(dir: &Path, name: &str, split: Split) -> PathBuf {
        // Synthetic test data in a temporary directory; not held-out data.
        let file = CaseFile {
            schema_version: CASE_SCHEMA_VERSION,
            set_id: "guard-test".into(),
            split,
            fixture_version: "fixture-test".into(),
            cases: vec![Case {
                id: "t-1".into(),
                category: Category::SingleFact,
                split,
                project: "alpha".into(),
                principal: "alpha-reader".into(),
                query: "q".into(),
                files: Vec::new(),
                as_of_ms: None,
                relevant: vec!["m-1".into()],
                forbidden: Vec::new(),
                latest: None,
                expect_abstain: false,
            }],
        };
        let path = dir.join(name);
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        path
    }

    #[test]
    fn heldout_refused_without_flag_and_env() {
        let dir = tempfile::tempdir().unwrap();
        let heldout = write_case_file(dir.path(), "cases-heldout-test.json", Split::Heldout);
        let disguised = write_case_file(dir.path(), "cases-other.json", Split::Heldout);
        let dev = write_case_file(dir.path(), "cases-dev-test.json", Split::Dev);

        // The guard alone.
        assert!(check_split_access(Split::Dev, None).is_ok());
        for env in [None, Some(""), Some("0"), Some("true"), Some("yes")] {
            let err = check_split_access(Split::Heldout, env).unwrap_err();
            assert!(err.is_heldout_refused(), "env {env:?}");
        }
        assert!(check_split_access(Split::Heldout, Some("1")).is_ok());

        // Flag without env.
        let err = load_cases_with_env(&heldout, Split::Heldout, None).unwrap_err();
        assert!(err.is_heldout_refused());
        // Env without flag: a dev request for a held-out file.
        let err = load_cases_with_env(&heldout, Split::Dev, Some("1")).unwrap_err();
        assert!(err.is_heldout_refused());
        // Neither.
        let err = load_cases_with_env(&heldout, Split::Dev, None).unwrap_err();
        assert!(err.is_heldout_refused());
        // A held-out file under a dev-looking name, requested as dev.
        let err = load_cases_with_env(&disguised, Split::Dev, Some("1")).unwrap_err();
        assert!(err.is_heldout_refused());
        // The guard runs before the file is opened.
        let missing = dir.path().join("does-not-exist.json");
        let err = load_cases_with_env(&missing, Split::Heldout, None).unwrap_err();
        assert!(err.is_heldout_refused());

        // Flag and env together load it; dev loads without either.
        let loaded = load_cases_with_env(&heldout, Split::Heldout, Some("1")).unwrap();
        assert_eq!(loaded.split, Split::Heldout);
        let loaded = load_cases_with_env(&dev, Split::Dev, None).unwrap();
        assert_eq!(loaded.cases.len(), 1);
        // A dev file asked for as held-out is a mismatch, not a load.
        let err = load_cases_with_env(&dev, Split::Heldout, Some("1")).unwrap_err();
        assert!(matches!(err, LoadError::Invalid { .. }));
    }
}
