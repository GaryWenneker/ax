//! Texts earlier ax versions wrote without a stamp, as fingerprints
//! ([`super::managed::legacy_fingerprint`]), for the CLI-only family
//! (`AX_CLI_START` blocks and the `ax-cli` files).
//!
//! Both the CLI-only installer (`ax_installer::cli_only`, which refreshes
//! them) and the MCP-mode seeding (`crate::ide_seed`, which removes them when
//! a project switches to MCP mode, P05 decision 3) read these lists, so they
//! live here, next to the managed-block code.
//!
//! Sources: every release tag since CLI-only mode (v8.4.0) and every later
//! commit that changed a template before the templates took placeholders
//! (P03-R01), from the history of `crates/ax-installer/src/templates/`.
//! Revisions with placeholders were never released and are not listed; a
//! file they wrote is the user's to remove by hand (it is reported as kept).
//! P15-C01b: main kept writing unstamped templates without placeholders; its
//! texts up to the merge of main f0748efa are listed too (`(main)` entries,
//! from every main commit since the previous merge base that changed a
//! template; only f7cc46d6 changed them).

/// The text between the markers of every CLI-only block ax wrote before
/// blocks carried a stamp: the `AGENTS.md` / `.claude/CLAUDE.md` snippet and
/// the Windsurf / Gemini snippet.
pub const CLI_BLOCKS: &[u64] = &[
    0x02c9_d0c3_0ac9_6709, // v10.0.0:agents_snippet
    0x0bd1_01ea_dd6c_08b1, // v8.4.0:agents_snippet
    0x689d_3cb4_5fc8_e244, // v8.4.2:windsurf_snippet (= gemini, = v8.4.5)
    0x6d80_b967_088e_7588, // 5717401a:windsurf_snippet (= gemini)
    0x85dc_4025_5cf0_b4df, // 5717401a:agents_snippet
    0xae19_ffba_9654_0e00, // v8.4.5:agents_snippet
    0xc283_5e96_bf6a_1a42, // v10.0.0:windsurf_snippet (= gemini)
    0xee77_7c71_e770_cdad, // 92a1cf9f:agents_snippet
    0x91a9_8bc9_7fa0_d554, // f7cc46d6 (main):agents_snippet
    0x3de4_4a99_d2df_658f, // f7cc46d6 (main):windsurf_snippet (= gemini)
];

/// The whole `.github/copilot-instructions.md` and `.clinerules` files
/// earlier CLI-only installs wrote over the user's file (the text without
/// its trailing whitespace).
pub const CLI_WHOLE_SHARED_FILES: &[u64] = &[
    0x015e_34e9_dddc_eaba, // v10.0.0:cline_rules
    0x3ec8_0537_b1be_5afb, // v8.4.0:copilot_instructions
    0x4888_acde_c250_4325, // 5717401a:copilot_instructions
    0x48f6_d82a_f85e_0d06, // v10.0.0:copilot_instructions
    0x4b08_1bbf_b7cf_f0f2, // 5717401a:cline_rules
    0x656c_72c3_4692_a0ed, // v8.4.5:copilot_instructions
    0x8c35_3b4c_ea25_50e9, // v8.4.5:cline_rules
    0xa392_e58a_de36_5032, // 92a1cf9f:copilot_instructions
    0xd4d2_ddef_f6b5_9a00, // v8.4.2:cline_rules
    0x78e2_3365_28b5_d789, // f7cc46d6 (main):copilot_instructions
    0xc21c_5b58_9cb2_6dc9, // f7cc46d6 (main):cline_rules
];

/// `.cursor/rules/ax-cli.mdc` as earlier CLI-only installs wrote it.
pub const CLI_CURSOR_RULE: &[u64] = &[
    0x782b_b8e5_b952_4a71, // v8.4.0
    0xce7f_e72e_a6fb_30ea, // v8.4.5
    0xc320_44df_78b9_6813, // v9.0.3
    0x7c3a_5a7e_f66d_9f2f, // 5717401a
    0x7d9a_a02c_9699_bec6, // f7cc46d6 (main)
];

/// `.continue/rules/ax-cli.md` as earlier CLI-only installs wrote it.
pub const CLI_CONTINUE_RULE: &[u64] = &[
    0xe950_8e12_c1f7_a7ca, // v8.4.2
    0x8276_e621_75b6_b2fb, // v8.4.5
    0x9471_cd43_2956_faf8, // v9.0.3
    0x14e3_4af9_05b4_7160, // 5717401a
    0xcdb1_746c_7156_cba3, // f7cc46d6 (main)
];

/// `.claude/rules/ax-cli.md` as earlier CLI-only installs wrote it.
pub const CLI_CLAUDE_RULE: &[u64] = &[
    0xd232_36b6_0088_eab5, // v8.4.2
    0xfaba_debd_6500_5f0b, // v8.4.5
    0xf36b_24f3_e751_2628, // v9.0.3
    0x142e_c899_6593_9043, // 5717401a
    0xdb92_4de0_9953_e4a6, // 92a1cf9f
    0x5bea_2fb8_68fc_c78d, // f7cc46d6 (main)
];

/// `.agents/skills/ax-cli/SKILL.md` as earlier CLI-only installs wrote it.
pub const CLI_AGENTS_SKILL: &[u64] = &[
    0xf6c4_2fa0_8413_5ea3, // v8.4.0
    0xa728_2c31_2c96_132a, // v8.4.5
    0x3fd7_88a7_18e6_d253, // v9.0.3
    0xefd8_cc20_bba1_5f2c, // 5717401a
    0x3aa1_6a4c_591a_9b05, // fcf17028
    0x1290_e5d4_6688_2cbe, // 92a1cf9f
    0xd6a6_1b89_556b_4305, // f7cc46d6 (main)
];

/// `.github/skills/ax-cli/SKILL.md` as earlier CLI-only installs wrote it.
pub const CLI_COPILOT_SKILL: &[u64] = &[
    0x0ec7_5063_c913_e96e, // v8.4.0
    0xb245_22e3_3b61_f5a6, // v8.4.2
    0xd3ef_aa37_dc8b_c747, // v8.4.5
    0x577c_4d02_8fbd_c0bc, // v9.0.3
    0x374d_3095_bf8a_dd6f, // f7cc46d6 (main)
];

/// `.agents/skills/ax-model-wait/SKILL.md` as main's CLI-only installs wrote
/// it (unstamped, from f7cc46d6 up to the merge of main f0748efa).
pub const CLI_MODEL_WAIT_SKILL: &[u64] = &[
    0x5320_6b39_07bb_a28b, // f7cc46d6 (main) .. f0748efa
];

/// P03-C01-F06: the v8.4.5 Windsurf and Gemini snippets carried this
/// lifecycle paragraph after their end marker, so ax wrote it outside the
/// block and no later refresh removed it. A refresh or removal of the block
/// takes it out when it follows the end marker exactly like this (after one
/// blank line); any other text there is the user's and stays.
pub const CLI_LIFECYCLE_AFTER_END: &str = "CLI lifecycle (no MCP): `ax preflight` or `ax turn begin` → `ax explore` / `ax query` / `ax node` → `ax policy guard <path>` before writes → `ax policy capture` / `ax policy skill` as needed → `ax sync` after edits → `ax remember` / `ax recall` as needed → `ax turn finish`.";

/// `content` without the stray [`CLI_LIFECYCLE_AFTER_END`] paragraph right
/// after the first CLI-only end marker, when it is there exactly (separated
/// by one blank line, followed by a line break or the end of the file).
/// `None` when there is nothing to take out.
pub fn without_lifecycle_after_end(content: &str) -> Option<String> {
    let end_marker = super::managed::AX_CLI_MARKERS.end;
    let (_, end) = super::managed::block_range(content, &super::managed::AX_CLI_MARKERS)?;
    debug_assert!(content[..end].ends_with(end_marker));
    let after = &content[end..];
    for sep in ["\n\n", "\r\n\r\n"] {
        let Some(rest) = after.strip_prefix(sep) else {
            continue;
        };
        let Some(tail) = rest.strip_prefix(CLI_LIFECYCLE_AFTER_END) else {
            continue;
        };
        let tail = if tail.is_empty() || tail.starts_with('\n') || tail.starts_with("\r\n") {
            tail
        } else {
            continue;
        };
        return Some(format!("{}{tail}", &content[..end]));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_list_has_duplicates() {
        for list in [
            CLI_BLOCKS,
            CLI_WHOLE_SHARED_FILES,
            CLI_CURSOR_RULE,
            CLI_CONTINUE_RULE,
            CLI_CLAUDE_RULE,
            CLI_AGENTS_SKILL,
            CLI_COPILOT_SKILL,
            CLI_MODEL_WAIT_SKILL,
        ] {
            let mut sorted = list.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), list.len());
        }
    }

    #[test]
    fn the_stray_v8_4_5_lifecycle_paragraph_is_taken_out_exactly() {
        let block = "<!-- AX_CLI_START -->\n## AX CLI-only\n<!-- AX_CLI_END -->";
        let stray = format!("# Rules\n\n{block}\n\n{CLI_LIFECYCLE_AFTER_END}\n");
        assert_eq!(
            without_lifecycle_after_end(&stray).unwrap(),
            format!("# Rules\n\n{block}\n")
        );
        let at_end = format!("{block}\n\n{CLI_LIFECYCLE_AFTER_END}");
        assert_eq!(without_lifecycle_after_end(&at_end).unwrap(), block);
        // The user's own text after the block stays.
        for kept in [
            format!("{block}\n\nOur own paragraph.\n"),
            format!("{block}\n\n{CLI_LIFECYCLE_AFTER_END} And ours.\n"),
            format!("{block}\n{CLI_LIFECYCLE_AFTER_END}\n"),
        ] {
            assert_eq!(without_lifecycle_after_end(&kept), None, "{kept}");
        }
        assert_eq!(without_lifecycle_after_end("no block"), None);
    }
}
