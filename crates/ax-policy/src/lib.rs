pub mod agent_discovery;
pub mod agent_export;
pub mod agents;
pub mod agents_share;
pub mod audit;
pub mod bootstrap;
pub mod builtin_packs;
pub mod capture;
pub mod config;
pub mod emoji;
pub mod format;
pub mod freshness;
pub mod global_level;
pub mod global_payload;
pub mod guard;
pub mod hierarchy;
pub mod history;
pub mod host_export;
pub mod ide_loaded;
pub mod ide_seed;
pub mod index;
pub mod links;
pub mod matcher;
pub mod migrate;
pub mod pack;
pub mod parse;
pub mod paths;
pub mod private_agents;
pub mod provenance;
pub mod relevance;
pub mod review;
pub mod revisions;
pub mod seed;
pub mod seeding;
pub mod shared;
pub mod shared_sources;
pub mod skill_groups;
pub mod stack_catalog;
pub mod stacks;
pub mod store;
pub mod types;
mod write_lock;
pub mod zip_package;

pub use agent_discovery::{
    agent_name_from, found_agents, missing_skill_hint, read_found_agent, FoundAgent, FoundRead,
    SOURCE_COPILOT_USER,
};
pub use agent_export::{reached_through_link, AgentExport, UnmanagedAgent, IDE_AGENTS_DIR};
pub use agents::{
    adopt_export, agent_export_state, agent_version, agents_folder, delete_agent,
    earlier_revisions, export_agents, get_agent, get_agent_versioned, import_agent,
    import_agent_with_history, import_found_agent, index_agents, is_valid_agent_name, list_agents,
    parse_agent, parse_version_conflict, save_agent, save_agent_based_on, serialize_agent,
    set_agent_enabled, AgentFrontmatter, AgentIndexResult, AgentList, DeletedAgent, ExportItem,
    ImportedRevision, PolicyAgent, SavedAgent, AGENT_NAME_RULE, ORCHESTRATION_ONLY_KEYS,
};
pub use agents_share::{
    agents_dir, agents_share_violations, ensure_ax_share_gitignore, inactive_dir,
    is_git_export_candidate, legacy_policy_dir, link_cursor_skills_to_agents,
    migrate_legacy_policy_to_agents, relocate_agents_dir, relocate_rule_file, relocate_skill_dir,
    resolve_shareable_write_dir, set_agents_dir,
};
pub use bootstrap::{answer, apply, manifest, verify, BootstrapReport, AX_SEED_VERSION};
pub use builtin_packs::{
    install_builtin_pack, list_builtin_packs, BuiltinPackInfo, BuiltinPackInstallResult,
};
pub use capture::{
    capture_interview_questions, detect_directive, finalize_proposal, interview_instruction_text,
    propose_rule_from_prompt, resolve_unique_id, CaptureInterviewQuestion, CaptureProposal,
};
pub use config::{
    agents_dir_name, configured_agents_dir, effective_storage, find_policy_root,
    load_policy_config, load_policy_roots, policy_storage_status, policy_sync_enabled,
    read_project_agent_mode, read_project_connected_ides, read_project_ides,
    validate_agents_dir_name, write_global_policy_storage, write_project_agent_mode,
    write_project_agents_dir, write_project_connected_ides, write_project_ides,
    write_project_policy_storage, write_project_policy_sync, write_project_require_review,
    write_project_stacks, PolicyConfig, PolicyRoot, PolicyStorage, PolicyStorageStatus,
    DEFAULT_AGENTS_DIR,
};
pub use format::{build_preflight_meta, format_inject_block};
pub use freshness::{ensure_policy_fresh, PolicyFreshness};
pub use guard::{guard_operation, guard_operation_with_extra_skills, guard_with_context};
pub use hierarchy::{
    ensure_private_gitignore, ensure_scope_dirs, find_workspace_root, policy_dir_for_scope,
    policy_layer_dirs, policy_layers, PolicyLayer,
};
pub use host_export::{
    host_report, import_from_host, sync_private, sync_project, HostFile, HostImportReport, HostItem,
};
pub use ide_seed::{
    seed_ide_agent_workflow, seed_ide_agent_workflow_with_force, sync_ide_bootstrap,
    sync_ide_bootstrap_with_force, verify_ide_bootstrap, IdeSeedResult, ANY_TOOL_SENTENCE,
    CONVERSATION_CACHE_SENTENCE, MEMORY_PROCEDURE_SENTENCE, OFFLINE_PROCEDURE_SENTENCE,
    SESSION_ID_SENTENCE, WORKING_CONTEXT_SENTENCE,
};
pub use index::{
    enrich_rule_row, enrich_skill_row, ensure_policy_ready, export_policy_to_files,
    export_policy_to_files_filtered, get_rule, get_skill, import_policy_from_files, index_policy,
    list_rules, list_rules_enriched, list_skills, list_skills_enriched, policy_exists,
    policy_exists_filesystem, policy_has_content, policy_status, policy_tools_enabled,
    rule_row_to_doc, skill_row_to_doc, ExportResult, ImportMode,
};
pub use matcher::{
    find_skill, match_policy, match_policy_with_extra_skills, max_inject_chars, merge_skills,
};
pub use migrate::{
    exclusive_to_database, import_migrate_candidates, migrate_interview_instruction,
    migrate_rule_questions, migrate_skill_questions, migrate_to_database,
    remove_ax_policy_file_sources, scan_policy_candidates, MigrateApplyResult, MigrateCandidate,
    MigratePlan, MigrateSkipped,
};
pub use pack::{
    default_pack_path, export_pack, import_pack, import_pack_with_options, import_pack_with_origin,
    pack_status, PackExportResult, PackImportResult, PackStatus,
};
pub use parse::{
    parse_rule_file, parse_skill_file, serialize_rule, serialize_rule_stub, serialize_skill,
    serialize_skill_stub, split_frontmatter,
};
pub use paths::{
    ensure_policy_dirs, ensure_scaffold, is_stub_body, policy_root, resolve_source_path, rules_dir,
    skills_dir, STUB_BODY_MARKER,
};
pub use private_agents::{
    delete_private_agent, get_private_agent, list_private_agents, parse_private_agent,
    save_private_agent, set_private_agent_enabled, PrivateAgent, SavedPrivateAgent, PRIVATE_SCOPE,
};
pub use review::{
    approve_pending, approve_pending_kind, ensure_pending_dirs, list_in_place_pending,
    list_pending, list_pending_report, list_review, pending_details, pending_diff, reject_pending,
    reject_pending_kind, show_pending, show_pending_kind, verify_pending_snapshot, InvalidPending,
    PendingDiff, PendingItem, PendingQueue, ReviewActionResult,
};
pub use revisions::{
    agent_revisions, get_revision, list_revisions, record_agent_revision, record_if_changed,
    record_restore_writes, AgentRevision, PolicyRevision, SOURCE_RESTORE, SOURCE_SAVE,
};
pub use seed::{
    check_cursor_rule_duplicates, global_db_seed_skills, global_db_seed_skills_disabled,
    global_db_seed_skills_enabled, restore_removed_item, restore_removed_project_item,
    seed_cursor_skills, seed_default_policy, seed_global_cursor_skills, seed_global_policy,
    seed_global_policy_opted_in, seed_global_policy_skills, seed_global_policy_with_force,
    seed_project_cursor_skills, sync_instructions, sync_instructions_with_force, verify_content,
    verify_instructions, InstructionCheck, RestoredItem, SeedResult, SyncResult,
};
pub use skill_groups::{
    catalog as skill_group_catalog, catalog_json as skill_groups_json, resolve_skill_group,
};
pub use stacks::{
    apply as apply_stacks, catalog as stack_catalog_list, detect as detect_stacks,
    parse_stack_choice, read_configured_stacks, remove as remove_stack, replace_selection,
    resolve as resolve_stacks, status as stack_status, upgrade as upgrade_stacks,
    ApplyReport as StackApplyReport, DetectedStack, StackInfo, StackStatus,
};
pub use store::{open_rw_pool, PolicyStore};
pub use types::*;
pub use zip_package::{
    build_policy_zip, decision_key, default_restore_action, diff_policy_zip_item,
    preview_policy_zip, restore_policy_zip, slug_package_filename, ItemDiff, PackSpec, PreviewItem,
    RestoreAction, RestoreResult, ZipPkgError, ZipPreview, ZIP_PACKAGE_MAX_BYTES,
};
