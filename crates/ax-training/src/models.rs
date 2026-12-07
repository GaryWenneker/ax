//! Allowed base model descriptors (P08.C, plan decision 4).
//!
//! The machine config lists the base models a job may use
//! (`learnedMemory.training.baseModels`). A descriptor names a model by id,
//! **exact** revision (a 40- or 64-digit lowercase hex hash, never a branch
//! or tag), licence id, local path, parameter count and format.
//!
//! - Nothing is downloaded: the path must be a local, absolute path that
//!   exists (a file or a directory). URL schemes are refused.
//! - The licence must be on [`KNOWN_LICENCES`], a short allow-list of open
//!   licence ids; `unknown` and anything else are refused.
//! - [`select`] is the one way a job picks a model: listed, shape-valid and
//!   present on disk, or refused.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, TrainingError};

/// Licence ids a base model may carry (lowercase, SPDX-like). A model whose
/// licence is not listed here, including `unknown`, is refused.
pub const KNOWN_LICENCES: &[&str] = &[
    "apache-2.0",
    "mit",
    "bsd-2-clause",
    "bsd-3-clause",
    "isc",
    "mpl-2.0",
    "cc0-1.0",
    "cc-by-4.0",
    "cc-by-sa-4.0",
    "openrail",
    "openrail-m",
];

/// The licence id that is always refused.
pub const UNKNOWN_LICENCE: &str = "unknown";

/// Longest model id.
pub const MAX_MODEL_ID_LEN: usize = 128;

string_enum! {
    /// The on-disk format of a base model.
    pub enum ModelFormat {
        Safetensors => "safetensors",
        Gguf => "gguf",
        Mlx => "mlx",
    }
}

/// One allowed base model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BaseModelDescriptor {
    pub id: String,
    /// The exact revision: 40 or 64 lowercase hex digits.
    pub revision: String,
    /// A licence id from [`KNOWN_LICENCES`].
    pub licence: String,
    /// Absolute local path of the model (file or directory).
    pub path: PathBuf,
    /// Parameter count.
    pub parameters: u64,
    pub format: ModelFormat,
}

fn invalid(message: String) -> TrainingError {
    TrainingError::Invalid(message)
}

/// Whether `text` is an exact revision: 40 or 64 lowercase hex digits.
pub fn is_exact_revision(text: &str) -> bool {
    (text.len() == 40 || text.len() == 64)
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `licence` is on the allow-list. `unknown` never is.
pub fn is_known_licence(licence: &str) -> bool {
    licence != UNKNOWN_LICENCE && KNOWN_LICENCES.contains(&licence)
}

/// Whether `text` starts with a URL scheme (`name:` followed by `//` or a
/// non-separator). A Windows drive letter (`C:\`, `C:/`) is not a scheme.
pub fn has_url_scheme(text: &str) -> bool {
    if text.contains("://") {
        return true;
    }
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    let scheme_like = !scheme.is_empty()
        && scheme.as_bytes()[0].is_ascii_alphabetic()
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
    if !scheme_like {
        return false;
    }
    let drive_letter = scheme.len() == 1 && (rest.starts_with('\\') || rest.starts_with('/'));
    !drive_letter
}

fn valid_model_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_MODEL_ID_LEN
        && id.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
        && !id.split('/').any(|part| part.is_empty() || part == "..")
}

impl BaseModelDescriptor {
    /// Check everything that needs no file system: id, exact revision,
    /// licence, path form (absolute, no URL scheme) and parameter count.
    pub fn validate_shape(&self) -> Result<()> {
        if !valid_model_id(&self.id) {
            return Err(invalid(format!(
                "base model id must be 1 to {MAX_MODEL_ID_LEN} characters of letters, digits, '-', '_', '.' and '/' segments"
            )));
        }
        if !is_exact_revision(&self.revision) {
            return Err(invalid(format!(
                "base model {}: revision must be an exact hash (40 or 64 lowercase hex digits), not a branch or tag",
                self.id
            )));
        }
        if self.licence == UNKNOWN_LICENCE {
            return Err(TrainingError::Prohibited(format!(
                "base model {}: the licence is unknown; a model with an unknown licence is refused",
                self.id
            )));
        }
        if !is_known_licence(&self.licence) {
            return Err(TrainingError::Prohibited(format!(
                "base model {}: licence {:?} is not on the allow-list ({})",
                self.id,
                self.licence,
                KNOWN_LICENCES.join(", ")
            )));
        }
        let text = self.path.to_string_lossy();
        if has_url_scheme(&text) {
            return Err(invalid(format!(
                "base model {}: path must be a local path; URLs are refused and nothing is downloaded",
                self.id
            )));
        }
        if !self.path.is_absolute() {
            return Err(invalid(format!(
                "base model {}: path must be absolute",
                self.id
            )));
        }
        if self.parameters == 0 {
            return Err(invalid(format!(
                "base model {}: parameters must be greater than 0",
                self.id
            )));
        }
        Ok(())
    }

    /// [`Self::validate_shape`] plus: the local path exists and is a file
    /// or a directory. Reads metadata only; never downloads.
    pub fn validate(&self) -> Result<()> {
        self.validate_shape()?;
        validate_local_path(&self.id, &self.path)
    }
}

fn validate_local_path(id: &str, path: &Path) -> Result<()> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() || meta.is_dir() => Ok(()),
        Ok(_) => Err(invalid(format!(
            "base model {id}: the local path is neither a file nor a directory"
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(TrainingError::NotFound(
            format!("base model {id}: the local path does not exist; nothing is downloaded"),
        )),
        Err(error) => Err(TrainingError::Io(format!(
            "base model {id}: the local path cannot be read: {}",
            error.kind()
        ))),
    }
}

/// The listed model `id`, validated ([`BaseModelDescriptor::validate`]).
/// `not_found` when it is not listed.
pub fn select<'a>(models: &'a [BaseModelDescriptor], id: &str) -> Result<&'a BaseModelDescriptor> {
    let model = models.iter().find(|model| model.id == id).ok_or_else(|| {
        TrainingError::NotFound(format!(
            "base model {id} is not listed in learnedMemory.training.baseModels"
        ))
    })?;
    model.validate()?;
    Ok(model)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";

    pub(crate) fn descriptor(path: &Path) -> BaseModelDescriptor {
        BaseModelDescriptor {
            id: "org/small-model".into(),
            revision: REVISION.into(),
            licence: "apache-2.0".into(),
            path: path.to_path_buf(),
            parameters: 1_500_000_000,
            format: ModelFormat::Safetensors,
        }
    }

    #[test]
    fn exact_revisions_only() {
        assert!(is_exact_revision(REVISION));
        assert!(is_exact_revision(&"a".repeat(64)));
        let upper = REVISION.to_uppercase();
        for bad in ["main", "v1.0", "", &REVISION[..39], upper.as_str()] {
            assert!(!is_exact_revision(bad), "{bad}");
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let mut model = descriptor(dir.path());
        model.revision = "main".into();
        assert_eq!(
            model.validate_shape().expect_err("branch").code(),
            "invalid"
        );
    }

    #[test]
    fn licences_from_the_allow_list_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut model = descriptor(dir.path());
        assert!(model.validate().is_ok());
        for bad in ["unknown", "proprietary", "Apache-2.0", ""] {
            model.licence = bad.into();
            assert_eq!(model.validate_shape().expect_err(bad).code(), "prohibited");
        }
    }

    #[test]
    fn local_paths_only_and_never_downloaded() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut model = descriptor(dir.path());
        for url in [
            "https://example.invalid/model",
            "hf://org/model",
            "s3:bucket/model",
            "file:///tmp/model",
        ] {
            model.path = PathBuf::from(url);
            assert_eq!(model.validate_shape().expect_err(url).code(), "invalid");
        }
        assert!(!has_url_scheme("C:\\models\\m"));
        assert!(!has_url_scheme("/opt/models/m"));
        model.path = PathBuf::from("relative/model");
        assert_eq!(
            model.validate_shape().expect_err("relative").code(),
            "invalid"
        );
        model.path = dir.path().join("missing");
        assert!(model.validate_shape().is_ok());
        assert_eq!(model.validate().expect_err("missing").code(), "not_found");
        let file = dir.path().join("model.safetensors");
        std::fs::write(&file, b"weights").expect("write");
        model.path = file;
        assert!(model.validate().is_ok());
    }

    #[test]
    fn ids_and_parameters() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut model = descriptor(dir.path());
        for bad in ["", "../x", "a//b", "/abs", "a b", "x:y"] {
            model.id = bad.into();
            assert_eq!(model.validate_shape().expect_err(bad).code(), "invalid");
        }
        model.id = "ok-model".into();
        model.parameters = 0;
        assert_eq!(model.validate_shape().expect_err("zero").code(), "invalid");
    }

    #[test]
    fn select_requires_a_listed_present_model() {
        let dir = tempfile::tempdir().expect("tempdir");
        let models = vec![descriptor(dir.path())];
        assert!(select(&models, "org/small-model").is_ok());
        assert_eq!(
            select(&models, "other").expect_err("unlisted").code(),
            "not_found"
        );
    }
}
