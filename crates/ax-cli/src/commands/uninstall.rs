/// `ax uninstall`: ax's MCP entries from every agent config, and ax's
/// agent instructions in the current project unless `keep_instructions`
/// (only unmodified ax content goes; kept files are listed).
pub fn run(keep_instructions: bool) -> Result<(), String> {
    crate::installer::run_uninstall(keep_instructions)?;
    Ok(())
}
