//! Reads and one-step writes of the files ax shares with their owner: an
//! agent's settings, hooks and config in the home folder.
//!
//! Every project's `ax init` edits these files. A plain write empties the
//! file first and fills it after. A second `ax init` that reads it in between
//! sees an empty file, takes it for a new one and writes its own entry alone:
//! the owner's other settings are gone.

use std::fs;
use std::io::{self, Read};
use std::path::Path;

/// The text of `path`, read while another `ax init` may be replacing the
/// file. Windows refuses an open for a moment during a replace;
/// [`ax_utils::fs_safe::open_shared`] waits that out. Every failure is returned, so
/// the caller can tell a missing file from one that could not be read.
pub(crate) fn read_whole(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    ax_utils::fs_safe::open_shared(path)?.read_to_string(&mut text)?;
    Ok(text)
}

/// Writes `bytes` to `path` in one step: a reader sees the old content or the
/// new, never an empty or half-written file.
///
/// A link stays a link, as with a plain write: the bytes go to the file it
/// points at.
pub(crate) fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let linked = fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink());
    if !linked {
        return ax_utils::atomic_write(path, bytes);
    }
    match fs::canonicalize(path) {
        Ok(target) => ax_utils::atomic_write(&target, bytes),
        // The link points at a file that is not there yet. Nothing can read
        // that half-written, and a plain write creates it where the link says.
        Err(e) if e.kind() == io::ErrorKind::NotFound => fs::write(path, bytes),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_tells_a_missing_file_from_one_that_is_not_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert_eq!(
            read_whole(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        fs::write(&path, "model = \"o3\"\n").unwrap();
        assert_eq!(read_whole(&path).unwrap(), "model = \"o3\"\n");
        fs::write(&path, b"caf\xe9").unwrap();
        assert_eq!(
            read_whole(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn a_new_file_and_an_existing_file_get_the_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        write_whole(&path, b"one\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\n");
        write_whole(&path, b"two\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "two\n");
        let left: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["config.toml"], "a temporary file was left behind");
    }

    /// A settings file kept in a dotfiles folder is a link. Replacing the link
    /// by a file would leave the dotfiles folder with the old text.
    #[cfg(unix)]
    #[test]
    fn a_linked_file_stays_a_link_and_its_target_gets_the_text() {
        let dir = tempfile::tempdir().unwrap();
        let dotfiles = dir.path().join("dotfiles");
        fs::create_dir_all(&dotfiles).unwrap();
        let target = dotfiles.join("settings.json");
        fs::write(&target, "old").unwrap();
        let link = dir.path().join("settings.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        write_whole(&link, b"new").unwrap();

        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        assert_eq!(fs::read_to_string(&link).unwrap(), "new");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_file_that_is_not_there_yet_creates_that_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("later.json");
        let link = dir.path().join("settings.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        write_whole(&link, b"new").unwrap();

        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
    }
}
