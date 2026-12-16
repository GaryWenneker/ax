//! Who caused a tool call, and whether it belongs in AX's activity storage.
//!
//! ax-admin observes AX: it reads status, logs, memories and the graph to show
//! them, and it polls while a page is open. Those reads are not AX activity.
//! A client marks its requests with [`EVENT_SOURCE_HEADER`]` = observer`; the
//! remote server then keeps that client's read-only calls out of the call log,
//! the session index, transcript notes, telemetry and the verbose trace.
//!
//! An operation an observer starts (a sync, an index run, a save) is AX
//! activity and is recorded exactly once, as the tool call it is. Security
//! audit rows are written by their own paths and never depend on the source.
//!
//! The marker is a request header any client can send. It only ever hides
//! read-only calls, so a client cannot use it to hide a change it makes.
//! Unknown tools and unknown actions count as operations.

use serde_json::Value;

/// Request header that names the event source of a remote MCP request.
pub const EVENT_SOURCE_HEADER: &str = "x-ax-event-source";
/// Header value of a management or monitoring client such as ax-admin.
pub const OBSERVER: &str = "observer";

/// Who caused a tool call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EventSource {
    /// An agent, IDE, CLI or any client that does not say otherwise.
    #[default]
    Agent,
    /// A management client that watches AX (ax-admin).
    Observer,
}

impl EventSource {
    /// The source a request names in [`EVENT_SOURCE_HEADER`]. Anything other
    /// than `observer` is an ordinary client.
    pub fn from_header(value: Option<&str>) -> Self {
        match value {
            Some(v) if v.trim().eq_ignore_ascii_case(OBSERVER) => Self::Observer,
            _ => Self::Agent,
        }
    }
}

/// Tools that only read, whatever their arguments.
const READ_ONLY_TOOLS: &[&str] = &[
    "ax_affected",
    "ax_agents",
    "ax_api",
    "ax_cache_status",
    "ax_callees",
    "ax_callers",
    "ax_context",
    "ax_cycles",
    "ax_expand",
    "ax_explore",
    "ax_files",
    "ax_graph",
    "ax_guard",
    "ax_history",
    // Starts and reads answer jobs in memory; writes nothing to the project.
    "ax_answer",
    "ax_impact",
    "ax_insights",
    "ax_logs",
    "ax_neural_model_list",
    "ax_neural_model_status",
    "ax_neural_status",
    "ax_node",
    "ax_optimization_advice",
    "ax_path",
    "ax_recall",
    "ax_report",
    "ax_rules",
    "ax_search",
    "ax_skill",
    "ax_status",
];

/// Whether this call only reads. Tools with actions read only with a listed
/// read action; a missing action counts when the tool's default is a read.
/// Everything else, including a tool this list does not know, is an operation.
pub fn read_only_call(name: &str, args: &Value) -> bool {
    if READ_ONLY_TOOLS.contains(&name) {
        return true;
    }
    let action = args.get("action").and_then(Value::as_str);
    match name {
        // Reading model use is a read. Asking for a transcript import is an
        // operation the caller starts.
        "ax_cost" | "ax_tool_economics" => {
            args.get("import").and_then(Value::as_bool) != Some(true)
        }
        "ax_settings" => matches!(action, None | Some("get")),
        "ax_sessions" => matches!(action, None | Some("list" | "get" | "context")),
        "ax_session" => matches!(action, None | Some("get")),
        "ax_durable" => matches!(action, Some("read" | "search" | "doc_get")),
        "ax_memory_manage" => matches!(action, Some("list" | "get" | "cleanup")),
        "ax_project_memory" => matches!(action, None | Some("list" | "get" | "preflight")),
        "ax_artifact" => {
            !action.is_some_and(|a| crate::intel_tool::ARTIFACT_WRITE_ACTIONS.contains(&a))
        }
        "ax_intel" => !action.is_some_and(|a| crate::intel_tool::INTEL_WRITE_ACTIONS.contains(&a)),
        "ax_specs" => matches!(action, None | Some("list" | "get" | "plan")),
        "ax_budget" => matches!(action, None | Some("check")),
        "ax_offline" => matches!(
            action,
            None | Some(
                "status"
                    | "list"
                    | "inspect"
                    | "validate"
                    | "conflicts"
                    | "doctor"
                    | "clients"
                    | "settings"
            )
        ),
        "ax_neural_model" => !crate::model_tool::writes(args),
        "ax_policy_manage" => action == Some("get"),
        "ax_seeding" => {
            matches!(
                action,
                None | Some("list" | "plan" | "export" | "integrations" | "instructions")
            ) || (action == Some("import")
                && args.get("dryRun").and_then(Value::as_bool) == Some(true))
        }
        "ax_policy_index" => matches!(action, Some("history" | "shared" | "export" | "sources")),
        "ax_policy_capture" => matches!(action, None | Some("propose")),
        "ax_lsp" => matches!(action, None | Some("status")),
        // P07-C01-B F07: the dataset reads, and a dataset build preview.
        // P08-R04: hardware, train_status and feasibility only read; train,
        // train_cancel and evaluate (it writes reports) are operations.
        "ax_learned_memory" => {
            matches!(
                action,
                None | Some(
                    "status"
                        | "show"
                        | "conflicts"
                        | "dataset_list"
                        | "dataset_show"
                        | "dataset_validate"
                        | "hardware"
                        | "train_status"
                        | "feasibility"
                        | "list"
                        | "affected"
                )
            ) || (matches!(action, Some("dataset_build" | "sweep"))
                && args.get("dryRun").and_then(Value::as_bool) == Some(true))
        }
        _ => false,
    }
}

/// Whether a call from `source` goes into AX activity storage.
pub fn records_activity(source: EventSource, name: &str, args: &Value) -> bool {
    source == EventSource::Agent || !read_only_call(name, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_observer_value_marks_an_observer() {
        assert_eq!(
            EventSource::from_header(Some("observer")),
            EventSource::Observer
        );
        assert_eq!(
            EventSource::from_header(Some(" Observer ")),
            EventSource::Observer
        );
        for other in [
            None,
            Some(""),
            Some("agent"),
            Some("admin"),
            Some("observer2"),
        ] {
            assert_eq!(EventSource::from_header(other), EventSource::Agent);
        }
    }

    #[test]
    fn dashboard_reads_are_read_only() {
        for (name, args) in [
            ("ax_status", json!({})),
            ("ax_logs", json!({"limit": 50})),
            ("ax_rules", json!({})),
            ("ax_explore", json!({"query": "x"})),
            ("ax_settings", json!({})),
            ("ax_settings", json!({"action": "get"})),
            ("ax_sessions", json!({"action": "list"})),
            ("ax_session", json!({})),
            ("ax_memory_manage", json!({"action": "list"})),
            ("ax_specs", json!({})),
            ("ax_budget", json!({"action": "check"})),
            ("ax_policy_manage", json!({"action": "get"})),
            ("ax_policy_index", json!({"action": "history"})),
            ("ax_durable", json!({"action": "read"})),
            // P05: the integrations action only reads; changes go through apply.
            ("ax_seeding", json!({"action": "integrations"})),
            ("ax_learned_memory", json!({})),
            (
                "ax_learned_memory",
                json!({"action": "show", "id": "knw_1"}),
            ),
            ("ax_learned_memory", json!({"action": "conflicts"})),
            // P07-C01-B F07: dataset reads and a build preview.
            ("ax_learned_memory", json!({"action": "dataset_list"})),
            (
                "ax_learned_memory",
                json!({"action": "dataset_show", "version": "ds_1"}),
            ),
            (
                "ax_learned_memory",
                json!({"action": "dataset_validate", "version": "ds_1"}),
            ),
            (
                "ax_learned_memory",
                json!({"action": "dataset_build", "dryRun": true}),
            ),
            // P08-R04: the training and evaluation reads.
            ("ax_learned_memory", json!({"action": "hardware"})),
            ("ax_learned_memory", json!({"action": "train_status"})),
            (
                "ax_learned_memory",
                json!({"action": "train_status", "job": "job_1"}),
            ),
            ("ax_learned_memory", json!({"action": "feasibility"})),
            // P13: the paged record list and the instruction check read.
            ("ax_learned_memory", json!({"action": "list", "limit": 10})),
            ("ax_seeding", json!({"action": "instructions"})),
            // P14: the lineage read and a sweep preview.
            (
                "ax_learned_memory",
                json!({"action": "affected", "sourceId": "memory:m1"}),
            ),
            (
                "ax_learned_memory",
                json!({"action": "sweep", "dryRun": true}),
            ),
            ("ax_cost", json!({})),
            ("ax_cost", json!({"sessionId": "s1", "import": false})),
            ("ax_tool_economics", json!({})),
        ] {
            assert!(read_only_call(name, &args), "{name} {args}");
        }
    }

    #[test]
    fn operations_and_unknown_calls_are_not_read_only() {
        for (name, args) in [
            ("ax_sync", json!({})),
            ("ax_index", json!({"force": true})),
            ("ax_remember", json!({"title": "t"})),
            ("ax_settings", json!({"action": "set"})),
            ("ax_session", json!({"action": "add"})),
            ("ax_memory_manage", json!({"action": "forget"})),
            ("ax_memory_manage", json!({})),
            ("ax_specs", json!({"action": "approve"})),
            ("ax_budget", json!({"action": "set"})),
            ("ax_policy_manage", json!({"action": "save"})),
            ("ax_policy_index", json!({})),
            ("ax_policy_capture", json!({"action": "save"})),
            ("ax_durable", json!({})),
            ("ax_durable", json!({"action": "append"})),
            ("ax_seeding", json!({"action": "apply"})),
            ("ax_seeding", json!({"action": "repair"})),
            (
                "ax_learned_memory",
                json!({"action": "consolidate", "dryRun": true}),
            ),
            ("ax_learned_memory", json!({"action": "resolve"})),
            ("ax_learned_memory", json!({"action": "dataset_build"})),
            (
                "ax_learned_memory",
                json!({"action": "dataset_build", "dryRun": false}),
            ),
            ("ax_learned_memory", json!({"action": "train"})),
            (
                "ax_learned_memory",
                json!({"action": "train_cancel", "job": "job_1"}),
            ),
            ("ax_learned_memory", json!({"action": "evaluate"})),
            ("ax_learned_memory", json!({"action": "sweep"})),
            ("ax_preflight", json!({})),
            ("ax_stash", json!({})),
            ("ax_future_tool", json!({})),
            ("ax_settings", json!({"action": "something_new"})),
            ("ax_cost", json!({"import": true})),
            ("ax_tool_economics", json!({"import": true})),
        ] {
            assert!(!read_only_call(name, &args), "{name} {args}");
        }
    }

    #[test]
    fn agents_record_everything_and_observers_only_operations() {
        let read = json!({});
        assert!(records_activity(EventSource::Agent, "ax_status", &read));
        assert!(!records_activity(EventSource::Observer, "ax_status", &read));
        assert!(records_activity(EventSource::Observer, "ax_sync", &read));
        assert!(records_activity(EventSource::Observer, "ax_unknown", &read));
    }
}
