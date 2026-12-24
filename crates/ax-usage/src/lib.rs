//! Context-token savings metrics stored in `~/.ax/usage.db`.

mod activity;
pub mod recording;
pub use recording::no_record;
mod advice;
pub mod agent_activity;
mod background;
pub mod bridge;
mod budget;
pub mod budget_limits;
mod cache_status;
pub mod call_links;
pub mod call_summary;
pub mod claude_ai_import;
pub mod cli_session;
pub mod context_authority;
mod context_cache;
mod context_export;
mod context_plan;
pub mod context_reset;
mod continuity;
mod cost;
mod cost_report;
mod cursor_state;
pub mod delivery;
mod domain_log;
mod durable;
pub mod history_use;
pub mod local_settings;
mod log_brand;
mod mcp_audit;
mod mcp_verbose_log;
pub mod offline;
pub mod offline_sessions;
pub mod open_link;
mod output_format;
mod period;
pub mod plan_limits;
pub mod preflight_quality;
mod pricing;
mod pricing_fetch;
mod pricing_sync;
pub mod project_key;
pub mod project_store;
/// The shared redactor; it lives in ax-utils so the orchestrator uses it too.
mod redact {
    pub(crate) use ax_utils::redact::{redact_json, redact_text};
}
pub mod envelope;
pub mod replay_validation;
pub mod replication;
mod retention;
mod reuse_cache;
pub mod rule_violations;
mod savings;
mod session_recovery;
mod session_registry;
pub use session_registry::{
    clean_summary, delete_session, deleted_sessions, first_asks, is_session_deleted,
    last_turn_started, remove_session_rows, undelete_session,
};
mod session_turns;
mod spec_documents;
mod spec_hierarchy;
mod spec_registry;
mod store;
pub mod subscription_plan;
mod tokenizer;
mod tool_trace;
mod transcript_import;
mod turn_lifecycle;
pub mod vendor_quota;
mod working_context;

pub use activity::{
    event_to_json, list_activity, project_cli_sessions, record_activity, record_cli_command,
    session_cli_turns, ActivityEvent, ActivityRecord, ActivitySource, ActivityStatus, CliSession,
    CliTurn, TokenMetrics, ACTIVITY_SCHEMA_VERSION,
};
pub use advice::{
    advise_calls, call_log_advice, sort_advice, tool_call_stats_in, AdviceItem, ToolCallStats,
    ADVICE_WINDOW_DAYS, LARGE_ANSWER_TOKENS, MIN_FAILED_CALLS, SOURCE_CALL_LOG, SOURCE_READ_GUARD,
};
pub use background::{track_background_writes, wait_for_background_writes};
pub use budget::{
    banner, budget_month_json, budget_reset_message, budget_reset_now_ms, cycle_stats, daily_plan,
    display_amount, effective_reset, format_money, fx_known, global_config_path, level_for,
    load_settings, load_settings_with_diagnostics, monthly_budget_usd, parse_billing, parse_mode,
    parse_settings, parse_settings_with_diagnostics, price_band, project_budget,
    project_budget_since, save_global_budget, save_global_budget_reset, save_project_budget,
    save_project_budget_reset, save_project_context_budget, simulate, validate_budget_patch,
    with_detected_plan, working_schedule, Billing, BillingSource, BudgetDecision, BudgetLevel,
    BudgetMode, BudgetSectionPatch, BudgetSettings, BudgetSnapshot, Currency, CycleStats,
    DailyPlan, DaySpend, PriceBand, Simulation,
};
pub use cache_status::{
    cache_group_key, format_cache_status_lines, format_context_store_line, load_cache_status,
    CacheStatusSnapshot,
};
pub use cli_session::{
    detect_cli_agent, mint_cli_session_id, process_binding, process_session, CliBinding,
};
pub use context_cache::{
    cache_enabled, cache_project_reply, cache_threshold, expand_project_cached, format_catalog,
    format_session_ledger, note_session_event, project_scope, project_session_activity,
    session_ledger, spawn_note_session_event, stash_project_text, tool_chunks_from_jsonl,
    CacheOutcome, CatalogEntry, ExpandPage, ProjectSessionActivity, StashReceipt,
};
pub use context_export::{
    load_export_input, validate_context_export, CoverageReport, DecisionInput, ExportBundle,
    ExportInput, FailureInput, IdentityInput, RefInput, Section, TurnInput,
};
pub use context_plan::{
    compare_snapshots, cycle_efficiency, efficiency, optional_room, select_context,
    snapshot_from_parts, ContextBlock, ContextChange, ContextClass, ContextEfficiency,
    ContextSnapshot, CycleEfficiency, MEMORY_RESERVE_TOKENS,
};
pub use continuity::{
    continuity_prompt, copy_identifier, gate_failures, render_report, same_mode, score,
    seal_checkpoint, validate_continuity, Arm, Checkpoint, CopyKind, KnowledgeItem, Scenario,
    SessionIdentity, TestMode, TestReference, ValidationReport,
};
pub use cost::{calculate, Cost, CostComponent, CostConfidence, CostUsage};
pub use cost_report::{
    budget_check, budget_status, build_report, collect_report, color_cost_banner, format_summary,
    load_events, month_budget, month_usage, month_usage_json, month_usage_line, quote_recorded,
    today_iso, CostReport, RecordedUsage,
};
pub use cursor_state::{
    active_cursor_session_path, bound_cursor_session_path, cursor_state_vscdb_path,
    import_cursor_composer_state, normalize_cursor_model, parse_composer_data,
    parse_composer_input_tokens, parse_composer_model_config, read_active_cursor_session,
    read_bound_cursor_session, read_recent_cursor_session, write_active_cursor_session,
    write_bound_cursor_session, ComposerStateRow,
};
pub use domain_log::{
    log_action, log_cli, log_domain_event, log_embed, log_lsp, log_memory, log_plugin, log_policy,
    log_share, log_ship, log_ship_ci, log_workspace,
};
pub use durable::{
    add_turns_from_conversations, durable_project_apply, format_conversation_hits,
    note_project_tool_if_open, read_chat, search_conversations, ConversationSearch,
};
pub use log_brand::{format_ax_mcp_trace, format_ax_tagged, AX_LOG_ICON};
pub use mcp_audit::{
    audit_project, cursor_project_slug, find_cursor_transcripts, format_markdown_report,
    latest_snapshot_path, load_latest_snapshot, persist_snapshot, AuditOptions, EnrichmentMetrics,
    Finding, QualitySnapshot, ToolMix, DEFAULT_WINDOW_MINUTES,
};
pub use mcp_verbose_log::{
    append_verbose_log, current_log_path, has_older_log_day, label_log_line, list_dated_log_files,
    mcp_verbose_log_path, migrate_legacy_log, nearest_dated_log_before, path_for_date,
    previous_calendar_day, read_log_for_day, read_merged_verbose_log, read_ship_timezone,
    replicated_log_files, replicated_log_origin, rotation_calendar_date, verbose_enabled,
    LEGACY_LOG_NAME,
};
pub use output_format::{
    load_output_format, load_output_format_from, parse_output_format, render_mcp_output,
    save_output_format, save_output_format_at, McpOutputFormat,
};
pub use period::{resolve_period, UsagePeriod};
pub use pricing::{
    input_cost_usd, invalidate_price_cache, price_as_of, price_for_cost, price_for_model,
    price_for_model_with_source, pricing_config_path, pricing_info, reference_pricing,
    reference_pricing_with_source, refresh_price_cache_from_db, ModelPricing, PricingInfo,
};
pub use pricing_fetch::{
    aa_api_key, SOURCE_ARTIFICIAL_ANALYSIS, SOURCE_CODING_AGENTS, SOURCE_OPENROUTER,
};
pub use pricing_sync::{
    builtin_catalog_rows, catalog_with_builtin_rows, ensure_daily_pricing_sync, list_coding_agents,
    list_latest_prices, merge_builtin_catalog_rows, price_history, pricing_status,
    spawn_ensure_daily_pricing_sync, sync_pricing, CodingAgentRow, PricingCatalogRow,
    PricingHistoryPoint, PricingStatus, PricingSyncReport, SourceSyncStatus,
};
pub use project_key::project_key;
pub use project_store::{
    active_store_path, all_history_pools, backups_dir, history_db_path, known_project_roots,
    open_history_pool, open_project_pool, project_ax_dir, project_store_enabled,
    HISTORY_DB_FILENAME,
};
pub use retention::{
    parse_retention_settings, prune_verbose_logs, read_retention_settings, RetentionLimit,
    RetentionSettings,
};
pub use reuse_cache::{
    conversation_key, format_session_context, index_fingerprint, index_matches, render_hit,
    reuse_cacheable, reuse_enabled, reuse_lookup, reuse_record_hit, reuse_session_entries,
    reuse_store, session_from_args, ContextEntry, IndexHashes, IndexView, ReuseCandidate, ReuseHit,
    HOOK_SESSION_MAX_AGE, SESSION_CONTEXT_TOKENS,
};
pub use savings::{
    cli_mcp_tool, current_assumptions, estimate_savings, flush_cli_call, format_mcp_call_log,
    import_agent_logs, is_internal_tool, is_savings_eligible_tool, mcp_call_count, mcp_call_entry,
    mcp_call_log_limit, mcp_call_noise, mcp_call_window, parse_cursor_hook_model,
    parse_cursor_hook_session_id, query_call_token_detail, query_savings_summary, recent_mcp_calls,
    record_mcp_call, record_session_model_tag, request_preview_of, spawn_record_mcp_call,
    stash_cli_call_links, stash_cli_output, stash_cli_result, CallTokenDetail, ImportResult,
    McpCallLogEntry, McpCallNoise, McpCallRecord, SavingsAssumptions, SavingsEstimate,
    SavingsQuery, SavingsSummary, TranscriptSource, MCP_CALL_LOG_DEFAULT_LIMIT,
    MCP_CALL_LOG_MAX_LIMIT, PREVIEW_MAX_BYTES,
};
pub use session_recovery::{
    session_doctor, session_repair, session_repair_with_options, RecoveryAction, RecoveryFinding,
    RecoveryReport, RepairOptions, REPAIR_VERSION,
};
pub use session_registry::{
    checked_session_id, checkpoint, derive_status, end_session, fill_origins, get_session,
    link_session_spec, list_sessions, matches_filter, provisional_title, record_turn_end,
    record_turn_start, register_session, resume_session, session_json, session_turn_records,
    spoken_text, RegisterSession, SessionFilter, SessionRecord, SessionStatus, TurnRecord,
    TurnStart, ABANDONED_AFTER_MS, INTERRUPTED_AFTER_MS,
};
pub use session_turns::{
    context_part_of, group_session_calls, group_session_turns, session_calls, session_calls_many,
    session_context, session_index_events, session_turns, session_turns_many, ContextPart,
    ContextTool, SessionCall, SessionContext, SessionIndexEvent, SessionTurn,
};
pub use spec_documents::{classify_documents_from_json, import_spec_from_json, ListedPlan};
pub use spec_hierarchy::{
    alternative_plan_from_json, approve_for_member, approve_from_json, bind_approval_actor,
    capture_plan_draft, compare_plan_from_json, confirm_compatibility_from_json,
    confirm_plan_compatibility, create_alternative_plan, create_hierarchy_from_json,
    create_spec_with_plan, create_workstream, dry_run_legacy, ensure_hierarchy_schema, gated_list,
    gated_preflight_block, hierarchy_enabled, hierarchy_flag_from_json, import_review_from_json,
    import_review_ids, import_spec_without_plan, link_policy_from_json, link_session,
    link_session_from_json, list_hierarchy_from_json, list_plan_revisions, mark_execution_ready,
    provenance_from_json, revise_plan, revise_plan_from_json, revise_spec, revise_spec_from_json,
    select_plan, select_plan_from_json, selected_plans, set_hierarchy_flag, specs_for_session,
    ApprovalRequest, CreatedSpecPlan, LegacyReport, NewAlternativePlan, NewSpecPlan,
    NewSpecWithoutPlan, NewWorkstream, PlanEdit, PlanSelection,
};
pub use spec_registry::{
    approve_revision, approved_revision, capture_finished_plan, check_linked_files,
    delivered_version, ensure_spec_schema, import_plan_mode_files, import_workspace_plans,
    is_plan_request, list_revisions, list_specs, on_turn_finished, record_delivery, revision,
    save_revision, session_has_bound_spec, show_spec, spec_context_block, spec_pointer_for,
    sync_markdown, SpecHistoryRow, SpecListItem, SpecPointer, SpecRevision,
};
pub use store::{open_pool, usage_db_path};
pub mod chat_import;
pub mod chat_sources;
pub mod subject_chats;
pub mod system_ask;
pub mod topic_search;
pub mod tracker;
pub mod work_overview;
pub use tokenizer::{
    count_file_tokens, count_tokens, token_cache_status, tokenize_text, tokenizer_available,
    truncate_utf8, warm_tokenizer, TokenCacheStatus, TokenizeResult, FILE_TOKEN_CACHE_CAPACITY,
    TOKENIZE_MAX_INPUT_BYTES, TOKENIZE_MAX_TOKENS,
};
pub use tool_trace::{log_tool_error, log_tool_inbound, log_tool_outbound, ToolTrace};
pub use transcript_import::{
    project_savings_line, project_savings_month, refresh_agent_logs, ImportStatus,
    IMPORT_FORCED_WAIT, IMPORT_MAX_AGE, IMPORT_READ_WAIT,
};
pub use turn_lifecycle::{
    turn_begin, turn_checkpoint, turn_event, turn_fail, turn_finish, turn_status, ReportedWork,
    SemanticMemoryInput, TurnEventInput, TurnFinishInput, TurnFinishReceipt, TurnSnapshot,
    TurnState, TURN_SOURCE_CLI,
};
pub use working_context::{
    fork_working_context, handoff_working_context, list_project_working_contexts,
    project_working_context, session_activity, session_activity_many, session_nudge,
    working_context_apply, working_context_block, SessionActivitySummary, StoredWorkingContext,
    WorkingContext, NUDGE_AFTER_TURNS, WORKING_CONTEXT_TOKENS,
};
