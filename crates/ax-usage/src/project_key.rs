//! One key per project in the usage store, whatever path form a caller has.
//!
//! On Windows `std::fs::canonicalize` returns verbatim paths (`\\?\C:\dev\x`,
//! `\\?\UNC\server\share\x`), while other code paths keep the plain form
//! (`C:\dev\x`). Both name the same project. The rest of the usage store keys a
//! project by [`project_scope`](crate::context_cache::project_scope), the
//! canonical (verbatim) form, so the call log stores and matches that form too.

/// `project` in the verbatim form `project_scope` gives on Windows: `C:\x`
/// becomes `\\?\C:\x` and `\\server\share` becomes `\\?\UNC\server\share`.
/// A verbatim path, a device path (`\\.\`) and any non-Windows path are
/// returned unchanged.
pub fn project_key(project: &str) -> String {
    if project.starts_with(r"\\?\") || project.starts_with(r"\\.\") {
        return project.to_string();
    }
    if let Some(rest) = project.strip_prefix(r"\\") {
        return format!(r"\\?\UNC\{rest}");
    }
    let bytes = project.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == br":\" {
        return format!(r"\\?\{project}");
    }
    project.to_string()
}

/// Rewrites call-log rows written with a plain Windows project path to the
/// verbatim form. Running it again changes nothing.
pub(crate) const MIGRATION_PROJECT_KEYS: &[&str] = &[
    r"UPDATE mcp_call_log SET project = '\\?\UNC\' || substr(project, 3) WHERE substr(project, 1, 2) = '\\' AND substr(project, 1, 4) NOT IN ('\\?\', '\\.\')",
    r"UPDATE mcp_call_log SET project = '\\?\' || project WHERE substr(project, 2, 2) = ':\' AND substr(project, 1, 1) GLOB '[A-Za-z]'",
];

#[cfg(test)]
mod tests {
    use super::project_key;

    #[test]
    fn verbatim_and_plain_paths_give_one_key() {
        assert_eq!(project_key(r"\\?\C:\dev\site"), r"\\?\C:\dev\site");
        assert_eq!(project_key(r"C:\dev\site"), r"\\?\C:\dev\site");
        assert_eq!(project_key(r"\\?\UNC\srv\share\x"), r"\\?\UNC\srv\share\x");
        assert_eq!(project_key(r"\\srv\share\x"), r"\\?\UNC\srv\share\x");
        assert_eq!(project_key(r"\\.\pipe\x"), r"\\.\pipe\x");
        assert_eq!(project_key("/Users/me/x"), "/Users/me/x");
        assert_eq!(project_key(""), "");
    }

    #[cfg(windows)]
    #[test]
    fn the_key_is_what_project_scope_gives() {
        let dir = tempfile::tempdir().unwrap();
        let scope = crate::context_cache::project_scope(dir.path());
        assert_eq!(project_key(&scope), scope);
    }
}
