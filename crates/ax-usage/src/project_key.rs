//! One key per project in the usage store, whatever path form a caller has.
//!
//! On Windows `std::fs::canonicalize` returns verbatim paths (`\\?\C:\dev\x`,
//! `\\?\UNC\server\share\x`), while other code paths keep the plain form
//! (`C:\dev\x`). Both name the same project, so the call log stores and
//! matches the plain form only.

/// `project` without a Windows verbatim prefix: `\\?\C:\x` becomes `C:\x`
/// and `\\?\UNC\server\share` becomes `\\server\share`. Any other text is
/// returned unchanged.
pub fn project_key(project: &str) -> String {
    if let Some(rest) = project.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    match project.strip_prefix(r"\\?\") {
        Some(rest) => rest.to_string(),
        None => project.to_string(),
    }
}

/// Rewrites call-log rows written with a verbatim project path to the plain
/// form. Running it again changes nothing.
pub(crate) const MIGRATION_PROJECT_KEYS: &[&str] = &[
    r"UPDATE mcp_call_log SET project = '\\' || substr(project, 9) WHERE substr(project, 1, 8) = '\\?\UNC\'",
    r"UPDATE mcp_call_log SET project = substr(project, 5) WHERE substr(project, 1, 4) = '\\?\'",
];

#[cfg(test)]
mod tests {
    use super::project_key;

    #[test]
    fn verbatim_and_plain_paths_give_one_key() {
        assert_eq!(project_key(r"\\?\C:\dev\site"), r"C:\dev\site");
        assert_eq!(project_key(r"C:\dev\site"), r"C:\dev\site");
        assert_eq!(project_key(r"\\?\UNC\srv\share\x"), r"\\srv\share\x");
        assert_eq!(project_key("/Users/me/x"), "/Users/me/x");
        assert_eq!(project_key(""), "");
    }
}
