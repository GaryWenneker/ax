//! JSON schemas of the MCP tools that `ToolHandler::list_tools` advertises.
//! Moved out of `tools.rs`, which holds the handlers.

use serde_json::{json, Value};

pub(crate) fn explore_tool() -> Value {
    json!({
        "name": "ax_explore",
        "description": "Semantic search + graph traversal with numbered source and call spine",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": { "type": "string" },
                "limit": { "type": "number" },
                "depth": { "type": "number" },
                "includeCode": { "type": "boolean" },
                "maxLinesPerSnippet": { "type": "number" },
                "maxSourceChars": { "type": "number" }
            },
            "required": ["query"]
        }
    })
}

pub(crate) fn preflight_tool() -> Value {
    json!({
        "name": "ax_preflight",
        "description": "MANDATORY first tool call each turn — never skip. Returns matched rules, skills, memories, and inject block. Detects durable directives (je moet/altijd/nooit/always/never/must/@rule): sets directiveDetected=true and returns a ready captureProposal (rule + interview questions) — ask the questions, then ax_policy_capture(action=save) after the user confirms. Works even with no existing policy. Pass the full user prompt.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "prompt": { "type": "string" },
                "files": {
                    "anyOf": [
                        { "type": "array", "items": { "type": "string" } },
                        { "type": "string" }
                    ]
                },
                "projectPath": {
                    "type": "string",
                    "description": "Optional project root when cwd differs from the MCP --path index (monorepos). Resolves to the nearest ax root."
                },
                "known_context": {
                    "type": "string",
                    "description": "The <ax_working_context> hash you already have; when it is still current, preflight sends one unchanged line instead of the notes"
                },
                "contextMode": {
                    "type": "string",
                    "enum": ["auto", "off", "compact", "expanded"],
                    "description": "Opt in to deterministic source retrieval during preflight; no model is called"
                },
                "externalChatId": {
                    "type": "string",
                    "description": "Your client's chat id"
                }
            }
        }
    })
}

pub(crate) fn rules_tool() -> Value {
    json!({
        "name": "ax_rules",
        "description": "List or match policy rules",
        "inputSchema": {
            "type": "object",
            "properties": {
                "prompt": { "type": "string" },
                "files": { "type": "array", "items": { "type": "string" } }
            }
        }
    })
}

pub(crate) fn capture_tool() -> Value {
    json!({
        "name": "ax_policy_capture",
        "description": "Propose or save a policy rule from directive language in the user prompt (je moet, always, never, @rule). Propose returns interview questions (level, triggers, globs, alwaysApply, priority). Ask user each question; save only after yes — persisted to ax.db in database mode.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "prompt": { "type": "string", "description": "The user prompt (propose)" },
                "files": { "type": "array", "items": { "type": "string" } },
                "action": { "type": "string", "enum": ["propose", "save"], "description": "propose (default) needs prompt; save needs rule" },
                "rule": {
                    "type": "object",
                    "properties": {
                        "frontmatter": { "type": "object" },
                        "body": { "type": "string" }
                    }
                }
            }
        }
    })
}

pub(crate) fn skill_tool() -> Value {
    json!({
        "name": "ax_skill",
        "description": "Load a named skill workflow by name. Without name: list every skill (metadata, no bodies).",
        "inputSchema": {
            "type": "object",
            "properties": { "name": { "type": "string", "description": "Skill to load; omit to list all skills" } }
        }
    })
}

pub(crate) fn guard_tool() -> Value {
    json!({
        "name": "ax_guard",
        "description": "Pre-write guard for CRITICAL policy rules. Prefer path+operation; also accepts paths[] and action=edit|write|delete. Checks built-in encoding/secrets rules, plus any CRITICAL rule whose body contains a `guard: forbid-path: \"<glob>\"`, `guard: forbid-content: \"<substring or /regex/>\"` (scoped by that rule's globs when it has any), `guard: require-content: \"<substring or /regex/>\"` (scoped by that rule's globs), or `guard: require-skill: \"<name>\"` (skill must exist, be approved, and have alwaysApply) directive line.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Relative file path (preferred)" },
                "paths": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Alternate to path — guard each path"
                },
                "file": { "type": "string", "description": "Alias for path" },
                "operation": { "type": "string", "enum": ["write", "delete"] },
                "action": {
                    "type": "string",
                    "description": "Alias for operation (edit/write → write, delete → delete)"
                },
                "content": { "type": "string", "description": "Proposed file content for new files (UTF-8 check)" },
                "contentBase64": { "type": "string", "description": "Base64-encoded proposed content" }
            },
            "description": "Pass path, paths or file."
        }
    })
}

pub(crate) fn advertise_fresh(tools: &mut [Value]) {
    for tool in tools.iter_mut() {
        let preflight = tool["name"] == "ax_preflight";
        if let Some(props) = tool["inputSchema"]["properties"].as_object_mut() {
            props.insert(
                "projectPath".into(),
                json!({"type":"string", "description":"Must match this server's project"}),
            );
            if preflight {
                props.insert("context_epoch".into(), json!({"type":"string", "description":"Change after compaction; echo session.contextEpoch"}));
                props.insert("context_reset".into(), json!({"type":"boolean", "description":"Resend required policy and notes after context loss"}));
                props.insert(
                    "window_id".into(),
                    json!({"type":"string", "description":"IDE window binding for session hooks"}),
                );
            }
        }
        let cacheable = tool["name"].as_str().is_some_and(ax_usage::reuse_cacheable);
        if let (true, Some(props)) = (cacheable, tool["inputSchema"]["properties"].as_object_mut())
        {
            props.insert(
                "fresh".to_string(),
                json!({ "type": "boolean", "description": "Skip the per-conversation cache and rerun the query" }),
            );
        }
        let name = tool["name"].as_str().unwrap_or_default();
        let chat_state = cacheable || matches!(name, "ax_preflight" | "ax_session" | "ax_durable");
        if let (true, Some(props)) = (
            chat_state,
            tool["inputSchema"]["properties"].as_object_mut(),
        ) {
            props.insert(
                "session".to_string(),
                json!({ "type": "string", "description": "The session id preflight printed in <ax_chat>; keeps this chat's cache and notes" }),
            );
        }
    }
}

#[cfg(feature = "intelligence")]
fn intelligence_tool_definition() -> Value {
    let actions: Vec<&str> = ax_intelligence::dispatch::READ_ACTIONS
        .iter()
        .chain(ax_intelligence::dispatch::WRITE_ACTIONS)
        .chain(ax_intelligence::actions::READ_ACTIONS)
        .chain(ax_intelligence::actions::WRITE_ACTIONS)
        .copied()
        .collect();
    json!({
        "name": "ax_intelligence",
        "description": "AX Intelligence, optional and off by default. One action per call: status, providers, capabilities, budgets, usage, cache, audit, and the analyses (context, memory, spec, plan, replay, code). An analysis reads the data passed in `args` and returns findings or proposals; it changes nothing. A credential value is never passed here.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": actions },
                "args": { "type": "object", "description": "Arguments of the action" }
            },
            "required": ["action"]
        }
    })
}

/// Every tool definition: the core tools [`crate::tools::ToolHandler::list_tools`]
/// advertises plus the extras, without the `AX_MCP_TOOLS` discovery filter
/// and whether or not the project has policy.
pub(crate) fn catalog() -> Vec<Value> {
    let mut tools = vec![
        explore_tool(),
        preflight_tool(),
        capture_tool(),
        rules_tool(),
        skill_tool(),
        guard_tool(),
    ];
    tools.extend(extra_tools());
    tools
}

pub(crate) fn extra_tools() -> Vec<Value> {
    #[allow(unused_mut)]
    let mut tools = base_extra_tools();
    #[cfg(feature = "intelligence")]
    tools.push(intelligence_tool_definition());
    tools
}

fn base_extra_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "ax_node",
            "description": "Open a symbol from the index: full numbered source (up to 400 lines) plus direct callers and callees for the best matches. Use this instead of Read for a function, class, or method.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Symbol name or qualified name" },
                    "limit": { "type": "number", "description": "Max matches (default 3, maximum 50)" },
                    "maxLinesPerSnippet": { "type": "number", "description": "Source lines per match (default 400, maximum 2000)" },
                    "mode": { "type": "string", "enum": ["signature"], "description": "signature: path, lines, and declaration only" },
                    "maxSourceChars": { "type": "number", "description": "Source chars per match (default 24000, maximum 200000)" }
                },
                "required": ["name"]
            }
        }),
        json!({ "name": "ax_search", "description": "FTS symbol search", "inputSchema": { "type": "object", "properties": { "query": { "type": "string" }, "limit": { "type": "number", "description": "Max results (default 20, maximum 100)" } }, "required": ["query"] } }),
        json!({ "name": "ax_status", "description": "Index stats and staleness", "inputSchema": { "type": "object", "properties": {} } }),
        // P12 decision 5: unlisted (registry `Discovery::Unlisted`), so the
        // default `tools/list` payload does not change.
        json!({
            "name": "ax_capabilities",
            "description": "Discovery, read-only: every ax capability and action with its version, remote tier and client scope, idempotency, error codes, the mapping or stated exception per transport (MCP, CLI, REST), its state in this build and configuration (available, disabled, unsupported, deferred, unavailable, prohibited) and the resolved transport order; also the parity operations of the three transports and the deferred operations. Without a filter: one summary row per capability. With capability or operation: full rows. CLI: ax capabilities.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "capability": { "type": "string", "description": "A tool id (ax_...): only that capability, in full" },
                    "operation": { "type": "string", "description": "A parity operation id (preflight, working_context, sessions, turns, memory, rules, skills, specifications, plans, graph, architecture, learned_memory, discovery, health, sync), an action of the capability given, or a deferred action" }
                }
            }
        }),
        json!({
            "name": "ax_budget",
            "description": "Local budget decision (allow, warn, or deny) with the stored settings and month-to-date spend. Does not block a provider API call. deny is advice for an integration that asked. action=set stores the monthly budget in the project's ax.json. action=reset restarts counting from now: earlier spend this month is no longer compared with the budget, and nothing is deleted; undo=true removes the reset.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["check", "set", "reset"], "description": "check (default) reads the decision; set changes the project's budget; reset restarts budget counting from now" },
                    "undo": { "type": "boolean", "description": "reset: true removes the reset, so the whole month counts again" },
                    "monthly": { "type": "number", "description": "set: monthly budget, a positive amount in the budget currency" },
                    "currency": { "type": "string", "enum": ["USD", "EUR"], "description": "set: budget currency" },
                    "usdPerEur": { "type": "number", "description": "set: USD per 1 EUR; needed before a EUR budget is compared with spend" },
                    "workingDays": { "type": "number", "description": "set: working days per month (1 to 23)" },
                    "enabled": { "type": "boolean", "description": "set: false switches the budget check off; saving switches it on otherwise" }
                }
            }
        }),
        json!({
            "name": "ax_offline",
            "description": "Offline event spool (.ax/offline). Read: status, list (filters), inspect, validate, conflicts, doctor, clients (last known state of uploading clients), settings. sync imports pending events; import takes a client's uploaded events and returns receipts; retry, resolve (retry or dismiss) and prune handle the queue; configure changes the project's offline settings. Applying a destructive event is CLI-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["status", "list", "inspect", "validate", "conflicts", "doctor", "clients", "settings", "sync", "import", "retry", "resolve", "prune", "configure"], "description": "Default status" },
                    "folder": { "type": "string", "enum": ["pending", "processing", "conflicts", "rejected", "synced"], "description": "list: default pending" },
                    "filter": { "type": "object", "description": "list: exact values of projectId, agent, sessionId, turnId, specId, planId, stepId, eventType, receiptStatus" },
                    "eventId": { "type": "string", "description": "inspect, retry, resolve" },
                    "resolution": { "type": "string", "enum": ["retry", "dismiss"], "description": "resolve" },
                    "note": { "type": "string", "description": "resolve: kept in the audit trail" },
                    "events": { "type": "array", "items": { "type": "object", "properties": { "eventId": { "type": "string" }, "body": { "type": "string", "description": "Exact event JSON text" } }, "required": ["eventId", "body"] }, "description": "import: at most 100" },
                    "client": { "type": "object", "description": "import: the client's own counts (client_id, label, pending, processing, conflicts, rejected, oldest_pending_age_seconds)" },
                    "values": { "type": "object", "description": "configure: offline keys to set; null removes one" },
                    "dryRun": { "type": "boolean", "description": "prune: only list" },
                    "limit": { "type": "number", "description": "list, validate, conflicts: default 50, maximum 500" }
                }
            }
        }),
        json!({
            "name": "ax_settings",
            "description": "Read or change the project settings an admin manages: MCP output, context budget, timezone, review comment language, and the ship target branch, test runner, index scope and PR provider, the Command Center dashboard port, policy sync, review and default storage, the name of the rules folder (saving another name moves that folder on the server), and (read-only) the git repositories it found. get returns every value with its schema. set changes only the keys in values and writes nothing when one value is invalid.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["get", "set"], "description": "Default get" },
                    "values": { "type": "object", "description": "For set: setting key to new value, for example {\"ship.target_branch\": \"main\"}" }
                }
            }
        }),
        json!({
            "name": "ax_logs",
            "description": "Read-only MCP call log of this project, newest first: time, tool, transport, outcome, duration, response size and the session (chat) the call belongs to. Contains no arguments or result bodies.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "number", "description": "Rows per page (default 100, maximum 500)" },
                    "before": { "type": "number", "description": "Continue after an earlier page: pass its nextBefore" },
                    "tool": { "type": "string", "description": "Only calls of this tool, for example ax_explore" },
                    "fromSession": { "type": "string", "description": "Only calls of this session: an id from ax_sessions or a row's sessionId" }
                }
            }
        }),
        json!({
            "name": "ax_policy_manage",
            "description": "Manage this project's own rules, skills and agents: get one (frontmatter + body), save (create or replace), set_enabled, or delete. Project scope only: other scopes, rootId and external sources are refused. The change is visible to the next ax_rules, ax_skill, ax_agents and ax_preflight. For kind agent: an enabled agent is also written to .claude/agents/<name>.md when that file is absent or was written by Ax, and import (id) takes over a file found there.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["get", "save", "set_enabled", "delete", "import"] },
                    "kind": { "type": "string", "enum": ["rule", "skill", "agent"] },
                    "id": { "type": "string", "description": "Rule id, skill name or agent name (get, set_enabled, delete, import)" },
                    "enabled": { "type": "boolean", "description": "New state (set_enabled)" },
                    "create": { "type": "boolean", "description": "save, kind agent: a new agent; refused with exists when the id is taken. Not with basedOn." },
                    "basedOn": { "type": "integer", "description": "save, kind agent: the version you read (get returns it as version). A save is refused with conflict when another version is stored." },
                    "item": {
                        "type": "object",
                        "description": "save: frontmatter (rule: id, level, ...; skill: name, description, ...; agent: name, description, tools, model, maxTurns, ...) and body. scope must be project or absent.",
                        "properties": {
                            "frontmatter": { "type": "object" },
                            "body": { "type": "string" }
                        },
                        "required": ["frontmatter", "body"]
                    }
                },
                "required": ["action", "kind"]
            }
        }),
        json!({
            "name": "ax_seeding",
            "description": "Which optional bundled skills and rules this project uses. ax works without any of them. list (default): every bundled item with its state (enabled, disabled, available), modified/missing/conflict flags, dependencies and the profile. plan: what a request would change, without changing anything. apply: carry the request out (writes or removes files, re-indexes; a file the user changed is moved to .ax/policy-inactive/, never deleted). export: the selection as JSON. import: plan (dryRun) or apply an exported selection. list also names orphaned internal items (internal, no longer managed for this audience); disable switches one off, and remove_internal removes the unchanged copies ax wrote of them (dryRun: only report; a changed file is kept). A request is a profile (clean, recommended, full, custom, existing) or select (exact ids), then enable/disable ids, enableAll/disableAll (rule, skill or all), enableGroups/disableGroups (list shows the groups), withDeps, cascade. integrations: the project's integrations (ides, mode); apply with ides and/or mode records them. instructions: check the agent instruction files the project selected (AGENTS.md and each integration's surfaces) per surface (label, ok, issues; ax policy sync). repair: create missing instruction files and update unchanged ax blocks (ax policy sync --fix); it never forces: a block or file the user edited is reported under kept, not replaced.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "plan", "apply", "export", "import", "remove_internal", "integrations", "instructions", "repair"] },
                    "scope": { "type": "string", "enum": ["project", "machine"], "description": "project (default) or this machine's ~/.ax" },
                    "kind": { "type": "string", "enum": ["rule", "skill"], "description": "list: only this kind; plan/apply: how bare ids resolve" },
                    "profile": { "type": "string", "enum": ["clean", "recommended", "full", "custom", "existing"] },
                    "select": { "type": "array", "items": { "type": "string" }, "description": "Exactly these ids enabled (rule:<id>, skill:<name> or a bare id)" },
                    "enable": { "type": "array", "items": { "type": "string" } },
                    "disable": { "type": "array", "items": { "type": "string" } },
                    "enableAll": { "type": "string", "enum": ["rule", "skill", "all"] },
                    "disableAll": { "type": "string", "enum": ["rule", "skill", "all"] },
                    "enableGroups": { "type": "array", "items": { "type": "string" }, "description": "Enable these groups and what they need" },
                    "disableGroups": { "type": "array", "items": { "type": "string" } },
                    "ides": { "type": "array", "items": { "type": "string" }, "description": "apply: record these integration ids" },
                    "mode": { "type": "string", "enum": ["mcp", "cli-only"], "description": "apply: record how agents reach ax" },
                    "withDeps": { "type": "boolean", "description": "Enable what newly enabled items need" },
                    "cascade": { "type": "boolean", "description": "Switch off what needs an item that is switched off" },
                    "selection": { "type": "object", "description": "import: an object written by export" },
                    "dryRun": { "type": "boolean", "description": "import: plan only; remove_internal: report only; repair: write nothing and answer as instructions" }
                }
            }
        }),
        json!({
            "name": "ax_learned_memory",
            "description": "Learned memory: knowledge derived from confirmed memories and approved spec and plan revisions, with exact lineage, in a separate store on this machine. Off unless the machine enables memoryProviders.providers.learned; while off only status and hardware work and other actions fail with prohibited. status: on or off, limits and store counts. consolidate: derive or refresh records (dryRun: report only; refreshAll: recompute every record). show: one record with its lineage, conflicts and near-duplicates. conflicts: contradictions waiting for a person (state open or resolved). resolve: record a resolution of one conflict, then refresh. dataset_list: reflection datasets with state and counts. dataset_show: one dataset's state, manifest summary and quality report (items: also return up to that many items with question and answer, at most 200). dataset_validate: re-verify a dataset's manifest, items, reflections and evidence. dataset_build: generate question and answer items from verified records with local templates (no model) and write a versioned dataset (seed; dryRun: report only); datasets never leave this machine. Training (optional, off by default; needs learnedMemory.training and an external trainer configured on the machine): hardware: this machine, training support per method and why training is off. train: start one job on a dataset (version, default the newest built; model; seed; hyperparameters) in the background and return its job_id; it produces a draft adapter that nothing activates (dryRun: return the plan of `ax learned-memory train --dry-run` instead; nothing starts). train_status: the jobs, or one job (job) with its events. train_cancel: cancel a job (job). evaluate: score a dataset's held-out items with the retrieval baseline (version) and record the feasibility gate, which stays not_measured until a learned model is measured. feasibility: the recorded gate and the stored evaluations. list: one page of the records you may read, in id order (status, type, after, limit up to 200, default 50); next is the after of the next page, hidden counts the records skipped because you may not read them. affected (admin): the ids of the records, reflections, datasets and draft adapters that depend on one source (sourceId); ids only, never text. sweep (admin): apply the deletion contract: consolidate, revoke datasets and mark their draft adapters revoked, purge past retention and VACUUM (dryRun: report only; the model step is deferred). The operations that are not built are not actions: naming a deferred one (models_list, models_activate, models_rollback, query, benchmark, enable, disable) or an unsupported one (doctor) fails with unsupported and says why (ax_capabilities lists them). Records you may not read are not found; invalidated and quarantined records have no text. Advisory only: the sources stay authoritative.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["status", "consolidate", "show", "conflicts", "resolve", "dataset_list", "dataset_show", "dataset_validate", "dataset_build", "hardware", "train", "train_status", "train_cancel", "evaluate", "feasibility", "list", "affected", "sweep"], "description": "Default status" },
                    "dryRun": { "type": "boolean", "description": "consolidate, dataset_build, sweep: report what would change without writing; train: return the plan (job id, checks, the trainer request) without starting a job" },
                    "refreshAll": { "type": "boolean", "description": "consolidate: recompute every record from its sources" },
                    "id": { "type": "string", "description": "show: the knowledge id (knw_...)" },
                    "state": { "type": "string", "enum": ["open", "resolved"], "description": "conflicts: only this state; omit for both" },
                    "conflictId": { "type": "string", "description": "resolve: the conflict id" },
                    "resolution": { "type": "string", "description": "resolve: what was decided, at most 2000 characters" },
                    "version": { "type": "string", "description": "dataset_show, dataset_validate: the dataset version (ds_...); train, evaluate: the dataset, default the newest built one" },
                    "items": { "type": "integer", "minimum": 0, "maximum": 200, "description": "dataset_show: also return up to this many items with their text (default 0)" },
                    "seed": { "type": "integer", "minimum": 0, "description": "dataset_build: generation and partition seed (default 0); train: training seed (default 0)" },
                    "model": { "type": "string", "description": "train: a base model id from learnedMemory.training.baseModels; default the only one configured" },
                    "hyperparameters": { "type": "object", "description": "train: hyperparameters passed to the trainer (default {})" },
                    "job": { "type": "string", "description": "train_status (optional), train_cancel: the job id (job_...)" },
                    "status": { "type": "string", "enum": ["active", "stale", "conflicted", "invalidated", "quarantined"], "description": "list: only records in this status" },
                    "type": { "type": "string", "description": "list: only records of this knowledge type (for example decision)" },
                    "after": { "type": "string", "description": "list: the next of the previous page" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "description": "list: records per page (default 50)" },
                    "sourceId": { "type": "string", "description": "affected: the source as <kind>:<id> (memory:<id>, spec_revision:<id>, plan_revision:<id>, code_relationship:<id>, session_outcome:<id>)" }
                }
            }
        }),
        json!({
            "name": "ax_agents",
            "description": "Agent definitions of this project (policy, next to rules and skills). Without name: every agent (name, description, model, tools, enabled, and whether .claude/agents/<name>.md is written, absent or in conflict) and the files in .claude/agents that Ax does not manage. With name: that agent with its body. Read-only; change agents with ax_policy_manage kind=agent.",
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string", "description": "Agent to load; omit to list all agents" } }
            }
        }),
        json!({
            "name": "ax_memory_manage",
            "description": "Browse and maintain this project's memories. list: newest first with a one-line summary (no bodies), filtered by kind, scope, text (title, body or tags), fromSession and enabled; it also returns kinds, the number of matches per kind. get: one memory with its body. update (title, body, tags, kind), set_enabled and forget change it; forget removes it for good. The change shows in the next ax_recall.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "get", "update", "set_enabled", "forget"] },
                    "id": { "type": "string", "description": "Memory id (get, update, set_enabled, forget)" },
                    "limit": { "type": "number", "description": "list: rows per page (default 50, maximum 100)" },
                    "offset": { "type": "number", "description": "list: rows to skip" },
                    "kind": { "type": "string", "description": "list: only this kind; update: the new kind" },
                    "scope": { "type": "string", "enum": ["kept", "automatic", "all"], "description": "list: kept = memories kept on purpose; automatic = records ax writes by itself (turn, doc, graph_diff, activity, file_change); all (default) = both" },
                    "text": { "type": "string", "description": "list: case-insensitive text in the title, body or tags" },
                    "fromSession": { "type": "string", "description": "list: only memories stored in this session" },
                    "enabled": { "type": "boolean", "description": "list: only on (true) or off (false) memories; set_enabled: the new state" },
                    "title": { "type": "string", "description": "update: new title" },
                    "body": { "type": "string", "description": "update: new body" },
                    "tags": { "type": "array", "items": { "type": "string" }, "description": "update: new tags (replace the old ones)" }
                },
                "required": ["action"]
            }
        }),
        json!({
            "name": "ax_sessions",
            "description": "The agents' sessions in this project, from the session registry: list (newest first: status, source, title, objective, turn count, memories, agent; completed sessions and sessions without an objective included), get one session with its turns, memories, notes and integrity warnings, context (the tokens ax put into one session's context, by part and tool, up to a moment), end or resume a session (notes, turns and memories are kept), doctor (find sessions and turns that are on disk or in older stores but not registered; read only) and repair (register them, with a backup; dryRun to preview; running it twice changes nothing). Only sessions of this project are shown.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "get", "context", "end", "resume", "doctor", "repair"], "description": "Default list" },
                    "id": { "type": "string", "description": "get, context, end, resume: the session id" },
                    "until": { "type": "number", "description": "context: count only calls up to this time (Unix milliseconds), for example a call's time from ax_logs" },
                    "limit": { "type": "number", "description": "list: rows per page (default 50, maximum 100)" },
                    "offset": { "type": "number", "description": "list: rows to skip" },
                    "status": { "type": "string", "enum": ["active", "completed", "interrupted", "abandoned"], "description": "list: only sessions in this lifecycle state" },
                    "agent": { "type": "string", "description": "list: only sessions of this agent" },
                    "source": { "type": "string", "description": "list: only sessions registered from cli, mcp, api, hook or recovered" },
                    "spec": { "type": "string", "description": "list: only sessions linked to this spec id" },
                    "plan": { "type": "string", "description": "list: only sessions linked to this plan id" },
                    "since": { "type": "number", "description": "list: only sessions active at or after this time (Unix milliseconds)" },
                    "createdBefore": { "type": "number", "description": "list: only sessions created at or before this time (Unix milliseconds)" },
                    "dryRun": { "type": "boolean", "description": "repair: report what would change without writing" }
                }
            }
        }),
        json!({
            "name": "ax_specs",
            "description": "The specs and plans registered in this project: list them, read one spec's revisions (get) or a plan's revisions (plan), save an edited body as a new draft revision (save, needs basedOn), approve a revision as a person (approve), or register the finished plans in this project's own agent plan folders (import). Approval is the human agreement agents build against.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "get", "plan", "save", "approve", "import"], "description": "Default list" },
                    "id": { "type": "string", "description": "get, save, approve: the spec id; plan: the plan id" },
                    "basedOn": { "type": "integer", "description": "save: the version the edit starts from" },
                    "body": { "type": "string", "description": "save: the full new Markdown body" },
                    "version": { "type": "integer", "description": "approve: the revision to approve" }
                }
            }
        }),
        json!({
            "name": "ax_index",
            "description": "Re-index the project. Default is incremental sync (same as ax_sync). Pass force=true to clear and full-index.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "force": { "type": "boolean", "description": "When true, clear the index and rebuild from scratch" }
                }
            }
        }),
        json!({
            "name": "ax_sync",
            "description": "Incremental index sync (changed files only). Prefer this after local edits; use ax_index with force=true for a full rebuild.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_lsp",
            "description": "Language server bridge: action=status lists discovered LSP servers; action=enrich resolves Exact edges via language servers (same as ax lsp enrich).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["status", "enrich"], "description": "Default status" },
                    "limit": { "type": "number", "description": "Max unresolved refs to enrich (enrich only, default 200)" }
                }
            }
        }),
        json!({
            "name": "ax_ship",
            "description": "Run the quality-gate pipeline (same as ax ship --evaluate / --ci). Returns the ShipReport JSON. For mode=ci, isError is set when the gate fails — never exits the MCP process.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["evaluate", "ci"], "description": "Default evaluate" }
                }
            }
        }),
        json!({
            "name": "ax_policy_index",
            "description": "Re-index / import policy rules and skills from .ax/policy/ into the project store (same as ax policy index). Always available so empty DB projects can bootstrap after files exist.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": {"type":"string", "enum":["index","audit","history","restore"], "description":"audit compares hashes. history lists removal events. restore writes one removed rule or skill back; pass id."},
                    "id": {"type":"string", "description":"Rule id or template path for action=restore"},
                    "force": { "type": "boolean", "description": "Force re-import from filesystem into database mode" }
                }
            }
        }),
        json!({ "name": "ax_files", "description": "Project file listing; action=exclusions lists what the index scan leaves out (built-in folders, ax.json exclude, git ignore files)", "inputSchema": { "type": "object", "properties": { "action": { "type": "string", "enum": ["list", "exclusions"], "description": "list (default): indexed files; exclusions: folders and patterns excluded from the index" } } } }),
        json!({ "name": "ax_context", "description": "Build task context", "inputSchema": { "type": "object", "properties": { "task": { "type": "string" } }, "required": ["task"] } }),
        json!({
            "name": "ax_durable",
            "description": "Durable transcript, documents, and tasks for this chat. append/read/search store the conversation. compact writes a summary and hides older entries from read; search still finds them. fork reads the parent up to an entry and copies documents. handoff starts a new transcript from a note. doc_put/doc_get store JSON state. task_start, task_checkpoint, task_resume, and task_finish keep a step that survives a restart. hook records a name that is written into the transcript when that event runs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["append", "read", "search", "compact", "fork", "handoff", "doc_put", "doc_get", "task_start", "task_checkpoint", "task_resume", "task_finish", "hook"] },
                    "kind": { "type": "string" },
                    "body": {},
                    "query": { "type": "string" },
                    "summary": { "type": "string" },
                    "first_kept": { "type": "number" },
                    "at": { "type": "number" },
                    "note": { "type": "string" },
                    "task": { "type": "string" },
                    "phase": { "type": "string" },
                    "checkpoint": { "type": "object" },
                    "input": { "type": "object" },
                    "result": {},
                    "event": { "type": "string" },
                    "name": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "ax_session",
            "description": "Read or update this conversation's working context: the small snapshot of objective, facts, files, symbols, decisions, and open questions. Facts for this chat stay here; they do not go into the vault. CLI: ax session. Preflight shows it every turn, or one unchanged line when you pass its hash as known_context. Actions: get (default), add, update, compact, clear, fork, handoff, end, resume. fork copies the notes to a new session. handoff stores the note you send as a new session. end marks the session completed and keeps its notes, turns and memories; resume makes it active again; clear only drops the notes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["get", "add", "update", "compact", "clear", "fork", "handoff", "end", "resume"], "description": "Default get. compact replaces the whole snapshot and requires every section. add appends. update replaces the sections you send. fork copies the notes. handoff starts a new session from the note you send. end completes the session without deleting anything; resume reopens it." },
                    "objective": { "type": "string" },
                    "facts": { "type": "array", "items": { "type": "string" } },
                    "files": { "type": "array", "items": { "type": "string" } },
                    "symbols": { "type": "array", "items": { "type": "string" } },
                    "decisions": { "type": "array", "items": { "type": "string" } },
                    "open_questions": { "type": "array", "items": { "type": "string" } },
                    "externalChatId": { "type": "string", "description": "Your client's chat id" }
                }
            }
        }),
        json!({ "name": "ax_callers", "description": "Find callers", "inputSchema": { "type": "object", "properties": { "symbol": { "type": "string" }, "depth": { "type": "number", "description": "Hops to follow (default 3, maximum 6)" } }, "required": ["symbol"] } }),
        json!({ "name": "ax_callees", "description": "Find callees", "inputSchema": { "type": "object", "properties": { "symbol": { "type": "string" }, "depth": { "type": "number", "description": "Hops to follow (default 3, maximum 6)" } }, "required": ["symbol"] } }),
        json!({ "name": "ax_impact", "description": "Impact radius", "inputSchema": { "type": "object", "properties": { "symbol": { "type": "string" }, "depth": { "type": "number", "description": "Hops to follow (default 3, maximum 6)" } }, "required": ["symbol"] } }),
        json!({
            "name": "ax_cycles",
            "description": "List call-graph cycles (non-trivial SCCs on Calls/References edges).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "number", "description": "Max cycles to return (default 50, maximum 500)" }
                }
            }
        }),
        json!({
            "name": "ax_path",
            "description": "Shortest Calls/References path between two symbols.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "from": { "type": "string" },
                    "to": { "type": "string" }
                },
                "required": ["from", "to"]
            }
        }),
        json!({
            "name": "ax_api",
            "description": "Public API surface for a module or path prefix (exported symbols).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "module": { "type": "string", "description": "Module name or path prefix, e.g. ax-mcp or crates/ax-mcp" },
                    "limit": { "type": "number", "description": "Max symbols (default 200, maximum 500)" }
                },
                "required": ["module"]
            }
        }),
        json!({
            "name": "ax_insights",
            "description": "Whole-graph insights: Leiden communities (subsystems), god nodes (most-connected concepts), and surprising cross-community connections. Use to understand overall architecture before diving in.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "resolution": { "type": "number", "description": "Cluster granularity; higher = more, smaller communities (default 1.0)" },
                    "godLimit": { "type": "number", "description": "Max god nodes to return (default 20)" },
                    "surprisingLimit": { "type": "number", "description": "Max surprising connections to return (default 20)" },
                    "communityLimit": { "type": "number", "description": "Return only this many of the largest communities (default all); numCommunities still counts all" }
                }
            }
        }),
        json!({
            "name": "ax_graph",
            "description": "The force-directed graph behind the Architecture map: the top nodes by degree with their Leiden community and the edges between them. action=slice (default; limit, origin, recompute), as_of (at: unix ms, from graph history), recent (since: unix ms, nodes created since), domain (the .ax/domain-graph.json overlay), export (format: json|dot|graphml|gexf|cypher|mermaid|plantuml), node (id: one node with callers, callees and source).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["slice", "as_of", "recent", "domain", "export", "node"], "description": "Default slice" },
                    "limit": { "type": "number", "description": "Nodes, top by degree (default 600, maximum 3000; recent: maximum 200)" },
                    "origin": { "type": "string", "description": "Replicated system id; empty is this system" },
                    "recompute": { "type": "boolean", "description": "slice: recompute communities first" },
                    "at": { "type": "number", "description": "as_of: unix time in milliseconds" },
                    "since": { "type": "number", "description": "recent: unix time in milliseconds" },
                    "format": { "type": "string", "description": "export: json|dot|graphml|gexf|cypher|mermaid|plantuml" },
                    "id": { "type": "string", "description": "node: the node id" }
                }
            }
        }),
        json!({
            "name": "ax_report",
            "description": "Generate a full Markdown architecture report (god nodes, communities, surprising connections, dead code, unresolved refs, suggested questions). Returns { markdown }.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "resolution": { "type": "number", "description": "Cluster granularity (default 1.0)" }
                }
            }
        }),
        json!({ "name": "ax_affected", "description": "Affected test files", "inputSchema": { "type": "object", "properties": { "files": { "type": "array", "items": { "type": "string" } } } } }),
        json!({
            "name": "ax_diagnostics",
            "description": "Diagnostics bridge: feed in LSP/linter/compiler diagnostics gathered by the agent (e.g. Cursor's Problems panel / ReadLints, tsc, ruff) and get back graph-correlated context — which of those files intersect CRITICAL-guarded paths, and which tests the graph says are impacted. ax cannot read editor state itself; call this after gathering diagnostics client-side.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "diagnostics": {
                        "type": "array",
                        "description": "One entry per diagnostic",
                        "items": {
                            "type": "object",
                            "properties": {
                                "path": { "type": "string", "description": "Relative file path" },
                                "line": { "type": "number" },
                                "severity": { "type": "string", "enum": ["error", "warning", "info"] },
                                "message": { "type": "string" },
                                "source": { "type": "string", "description": "Origin, e.g. tsc, eslint, ruff, rustc" }
                            },
                            "required": ["path", "message"]
                        }
                    }
                },
                "required": ["diagnostics"]
            }
        }),
        json!({
            "name": "ax_remember",
            "description": "Store a durable project memory (decision, bug fix, architecture choice, convention) with a trigger name. Pass triggers (CLI: ax remember --trigger NAME, repeatable). Confirm a candidate with action=confirm and id (CLI: ax remember --confirm ID). The old engram stays. Recalled by cue before explore, and by free text as a fallback.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "body": { "type": "string", "description": "The memory content — what to remember and why. Omit when action is confirm." },
                    "title": { "type": "string", "description": "Short title (defaults to first line of body)" },
                    "kind": { "type": "string", "enum": ["decision", "bug_fix", "architecture", "convention", "note"] },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Related project-relative file paths" },
                    "triggers": { "type": "array", "items": { "type": "string" }, "description": "Exact cue names. CLI: --trigger NAME. The reply includes suggested_triggers; those names are not stored unless you pass them." },
                    "action": { "type": "string", "enum": ["confirm", "useful", "wrong", "purge", "status"], "description": "Acts on the memory named by id instead of storing one. confirm enables a candidate long-term memory (CLI: ax remember --confirm ID); useful and wrong record feedback; purge deletes the memory permanently. status: did the write with operationId take effect? Check before a retry." },
                    "id": { "type": "string", "description": "Memory id the action applies to" },
                    "operationId": { "type": "string", "description": "Idempotency key, also the memory id (CLI: --operation-id). Retrying with the same id stores nothing new; an offline copy with this event_id is recognised as already imported." }
                }
            }
        }),
        json!({
            "name": "ax_expand",
            "description": "Read a cached oversized MCP reply by id. offset and limit are character indexes. Default limit is 8000 characters, clamped to 12000.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Cache id from an [ax context cache] stub (cc_…)" },
                    "offset": { "type": "number", "description": "Character offset into the stored body (default 0)" },
                    "limit": { "type": "number", "description": "Max characters to return (default 8000, max 12000)" }
                },
                "required": ["id"]
            }
        }),
        json!({
            "name": "ax_cache_status",
            "description": "Context-cache and file-token-cache status. Safe to call at any time. Returns counts only — no stored bodies, paths, or file contents. Also writes the two lines to the MCP verbose log so Logging can group them.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": { "type": "string", "description": "Session id. Omit to use the active Cursor session." }
                }
            }
        }),
        json!({
            "name": "ax_stash",
            "description": "Store arbitrary text (a chat slice or another tool result) in the context cache. Returns an id. The body is not echoed. Read it later with ax_expand.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string" },
                    "label": { "type": "string", "description": "Short label stored as the tool name (default stash)" }
                },
                "required": ["text"]
            }
        }),
        json!({
            "name": "ax_history",
            "description": "When did I change X? Dated agent turns (prompt, outcome, files, commits) and git commits that touched a file, symbol, or topic, newest first. Pass depth=archive for old graph changes, logs, and demoted turns (CLI: ax history --depth archive). Preflight does not contain those hits. Pass id for one turn's full outcome.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "File path, symbol name, or topic" },
                    "since": { "type": "string", "description": "YYYY-MM-DD" },
                    "limit": { "type": "number" },
                    "id": { "type": "string", "description": "Turn memory id from an earlier listing" },
                    "depth": { "type": "string", "enum": ["hot", "archive", "backup"], "description": "archive searches the permanent engram tier; backup searches zstd JSONL snapshots. CLI: --depth" }
                }
            }
        }),
        json!({
            "name": "ax_tool_economics",
            "description": "Model use and its estimated cost. usage: this month's model calls, tokens and cost per model, from the agent sessions recorded on this machine. report: tool and model economics of one Pi session recorded by the Ax adapter. Estimates only. Does not include prompts or tool output.",
            "inputSchema": { "type": "object", "properties": { "sessionId": { "type": "string" } } }
        }),
        json!({
            "name": "ax_optimization_advice",
            "description": "Savings advice: where a cheaper call would have done. Combines advice stored when the read guard or the agent runtime saw a file read or search the graph could answer, with the last 30 days of this project's call log (answers over 2000 tokens, tools that fail repeatedly). Each item names the tool, the alternative, one sentence of advice and the avoidable tokens. Advisory. Ax does not replace the tool.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_cost",
            "description": "Estimated model cost, using the existing Ax price catalog. usage: this month's model calls, tokens and cost per model, from the agent sessions recorded on this machine. report: one recorded Pi session. Unknown rates stay unknown.",
            "inputSchema": { "type": "object", "properties": { "sessionId": { "type": "string" } } }
        }),
        json!({
            "name": "ax_recall",
            "description": "Fetch a memory by exact cue before explore (cue, CLI: ax recall --cue NAME). Free text is the fallback (query, CLI: ax recall QUERY). depth=archive searches old turns and engrams and is not injected by preflight (CLI: --depth archive). id returns the full body and its cues (CLI: ax recall --id ID).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "cue": { "type": "string", "description": "Exact trigger, title, or tag. CLI: --cue" },
                    "id": { "type": "string", "description": "Stable memory ID for a complete body and its cues. CLI: --id" },
                    "depth": { "type": "string", "enum": ["hot", "archive", "backup"], "description": "hot skips the archive. archive is only the archive. backup searches snapshots. CLI: --depth" },
                    "limit": { "type": "number" },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Open files that boost a memory naming them" }
                }
            }
        }),
        json!({
            "name": "ax_neural_status",
            "description": "Required Neural layer: ranks every preflight; ax.json cannot turn it off. Measured token delta, rank latency, precision, promoted models. Memory stays hash-v1. CLI: ax neural status",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_search",
            "description": "Semantic search. No hits until a bake-off admits a model; hash-v1 recall is unchanged. CLI: ax neural search",
            "inputSchema": { "type": "object", "properties": { "query": { "type": "string" } } }
        }),
        json!({
            "name": "ax_neural_rank",
            "description": "Rank context blocks as preflight does. Hard-required blocks stay first; repeated text is dropped. CLI: ax neural rank",
            "inputSchema": { "type": "object", "properties": {
                "query": { "type": "string" },
                "blocks": { "type": "array", "items": { "type": "object", "properties": {
                    "id": { "type": "string" },
                    "class": { "type": "string", "enum": ["hard_required", "high_value", "optional"] },
                    "text": { "type": "string" } } } } } }
        }),
        json!({
            "name": "ax_neural_predict",
            "description": "Skills, rules, memories, and files predicted for a task from this project's feedback. Labeled predicted; below minimum_confidence is dropped. CLI: ax neural predict",
            "inputSchema": { "type": "object", "properties": { "task": { "type": "string" } } }
        }),
        json!({
            "name": "ax_neural_explain",
            "description": "Locked fusion weights, the zero semantic blend, and GNN status. CLI: ax neural explain",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_feedback",
            "description": "Append one execution feedback row. Needs neural.learning.feedback_collection; secret-shaped text is refused. Success does not mark context useful. CLI: ax neural feedback",
            "inputSchema": { "type": "object", "properties": {
                "executionId": { "type": "string" }, "taskCategory": { "type": "string" },
                "outcome": { "type": "string" },
                "contextIds": { "type": "array", "items": { "type": "string" } },
                "skillIds": { "type": "array", "items": { "type": "string" } },
                "ruleIds": { "type": "array", "items": { "type": "string" } },
                "retryCount": { "type": "integer" }, "inputTokens": { "type": "integer" },
                "outputTokens": { "type": "integer" } },
                "required": ["executionId", "taskCategory", "outcome"] }
        }),
        json!({
            "name": "ax_neural_graph",
            "description": "Suggest missing links from this project's edges and successful feedback, stored with provenance predicted. Never writes edges. Passed edges give a preview. CLI: ax neural graph",
            "inputSchema": { "type": "object", "properties": {
                "edges": { "type": "array", "items": { "type": "object", "properties": {
                    "source": { "type": "string" }, "target": { "type": "string" } } } } } }
        }),
        json!({
            "name": "ax_neural_model_list",
            "description": "Registered Neural models. CLI: ax neural models",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_model_status",
            "description": "Promoted checksum for a model id. CLI: ax neural model-status",
            "inputSchema": { "type": "object", "properties": { "modelId": { "type": "string" } } }
        }),
        json!({
            "name": "ax_neural_register",
            "description": "Register a model artifact by checksum. Registering does not promote. CLI: ax neural register",
            "inputSchema": { "type": "object", "properties": {
                "modelId": { "type": "string" }, "version": { "type": "string" },
                "checksum": { "type": "string" }, "modelType": { "type": "string" },
                "datasetVersion": { "type": "string" }, "platforms": { "type": "string" },
                "metrics": { "type": "object" } },
                "required": ["modelId", "version", "checksum"] }
        }),
        json!({
            "name": "ax_neural_benchmark",
            "description": "Bake-off of the fused hash-v1 pipeline on the built-in coding fixture, in a temporary database. Per-family hits and measured latency. CLI: ax neural benchmark",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_benchmark_abc",
            "description": "Phase 2 A/B/C retrieval metrics (BM25, Ax fusion, Neural lexical) on the built-in coding fixture. Temporary database; production ranking unchanged. CLI: ax neural benchmark-abc",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_embed_bakeoff",
            "description": "Phase 3 embedding-runtime bake-off: measured hash/lexical/(blake3); ONNX/Candle reported not_built until linked and configured. CLI: ax neural embed-bakeoff",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_agent_eval",
            "description": "Phase 6 fixture agent-eval: context P/R across Ax/Neural/prediction arms. Live LLM task success stays not_measured. CLI: ax neural agent-eval",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_learn",
            "description": "Offline ranking-prior learning with train/validation split from project feedback. Never auto-promotes. CLI: ax neural learn",
            "inputSchema": { "type": "object", "properties": {
                "seed": { "type": "integer" },
                "validationRatio": { "type": "number" },
                "datasetVersion": { "type": "string" },
                "modelVersion": { "type": "string" },
                "rows": { "type": "array" } } }
        }),
        json!({
            "name": "ax_neural_evaluate",
            "description": "Leave-one-out evaluation of predictions on the built-in coding fixture. Stores precision and coverage for status. CLI: ax neural evaluate",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_share",
            "description": "Share packet for neural.mode and the distribution keys. Never sent; raw feedback and source stay out. CLI: ax neural share",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_promote",
            "description": "Explicit model promotion; needs explicit. Only the installed ONNX model (onnx-minilm-l6-v2) can be promoted: ax runs it through the bake-off and its file must have the registered checksum. Any other model is refused, whatever metrics it was registered with. CLI: ax neural promote",
            "inputSchema": { "type": "object", "properties": { "modelId": { "type": "string" }, "version": { "type": "string" }, "explicit": { "type": "boolean" } }, "required": ["modelId", "version"] }
        }),
        json!({
            "name": "ax_neural_rollback",
            "description": "Select the previous promoted checksum. CLI: ax neural rollback",
            "inputSchema": { "type": "object", "properties": { "modelId": { "type": "string" } }, "required": ["modelId"] }
        }),
        json!({
            "name": "ax_spec_create",
            "description": "Create a specification and its first plan in one transaction. The same JSON is POST /api/specs/with-plan and `ax spec-create`. A repeat with the same spec, plan, session, and turn returns the first result.",
            "inputSchema": { "type": "object", "properties": {
                "projectId": { "type": "string" },
                "specId": { "type": "string" },
                "specTitle": { "type": "string" },
                "specBody": { "type": "string" },
                "planId": { "type": "string" },
                "planTitle": { "type": "string" },
                "planBody": { "type": "string" },
                "sessionId": { "type": "string" },
                "turnId": { "type": "string" },
                "agentId": { "type": "string" }
            }, "required": ["projectId", "specId", "specTitle", "specBody", "planId", "planTitle", "planBody", "sessionId", "turnId"] }
        }),
        json!({
            "name": "ax_spec_plan",
            "description": "Add another plan under an existing specification. Same JSON as POST /api/specs/alternative-plan and `ax spec-plan`.",
            "inputSchema": { "type": "object", "properties": {
                "projectId": { "type": "string" },
                "specId": { "type": "string" },
                "planId": { "type": "string" },
                "planTitle": { "type": "string" },
                "planBody": { "type": "string" },
                "sessionId": { "type": "string" },
                "turnId": { "type": "string" },
                "agentId": { "type": "string" },
                "operationId": { "type": "string", "description": "Idempotency key: a retry with the same id returns the first result and writes nothing. Look it up with ax_remember action=status." }
            }, "required": ["projectId", "specId", "planId", "planTitle", "planBody", "sessionId", "turnId"] }
        }),
        json!({
            "name": "ax_spec_revise",
            "description": "Append a plan revision. Same JSON as POST /api/specs/plan-revision and `ax spec-revise`. A stale basedOn returns a conflict.",
            "inputSchema": { "type": "object", "properties": {
                "planId": { "type": "string" },
                "basedOn": { "type": "integer" },
                "body": { "type": "string" },
                "sessionId": { "type": "string" },
                "turnId": { "type": "string" },
                "agentId": { "type": "string" },
                "operationId": { "type": "string", "description": "Idempotency key: a retry with the same id returns the first result and writes nothing. Look it up with ax_remember action=status." }
            },             "required": ["planId", "basedOn", "body", "sessionId", "turnId"] }
        }),
        json!({
            "name": "ax_spec_amend",
            "description": "Append a spec revision. The previous body stays. A stale basedOn returns conflict plus base, head, and incoming. Same JSON as POST /api/specs/spec-revision and `ax spec-amend`.",
            "inputSchema": { "type": "object", "properties": {
                "specId": { "type": "string" },
                "basedOn": { "type": "integer" },
                "body": { "type": "string" },
                "sessionId": { "type": "string" },
                "turnId": { "type": "string" },
                "operationId": { "type": "string", "description": "Idempotency key: a retry with the same id returns the first result and writes nothing. Look it up with ax_remember action=status." }
            }, "required": ["specId", "basedOn", "body", "sessionId", "turnId"] }
        }),
        json!({
            "name": "ax_spec_link",
            "description": "Link a session to a specification. Same JSON as POST /api/specs/session-link and `ax spec-link`. Repeating the link returns the same spec ids.",
            "inputSchema": { "type": "object", "properties": {
                "sessionId": { "type": "string" },
                "specId": { "type": "string" }
            }, "required": ["sessionId", "specId"] }
        }),
        json!({
            "name": "ax_spec_select",
            "description": "Select a plan version for a workstream. Same JSON as POST /api/specs/plan-selection and `ax spec-select`.",
            "inputSchema": { "type": "object", "properties": {
                "workstreamId": { "type": "string" },
                "planId": { "type": "string" },
                "planVersion": { "type": "integer" },
                "sessionId": { "type": "string" },
                "turnId": { "type": "string" }
            }, "required": ["workstreamId", "planId", "planVersion", "sessionId", "turnId"] }
        }),
        json!({
            "name": "ax_spec_compare",
            "description": "Compare two revisions of one plan. Same JSON as POST /api/specs/plan-compare and `ax spec-compare`.",
            "inputSchema": { "type": "object", "properties": {
                "planId": { "type": "string" },
                "left": { "type": "integer" },
                "right": { "type": "integer" }
            }, "required": ["planId", "left", "right"] }
        }),
        json!({
            "name": "ax_spec_tree",
            "description": "List specifications and their plans for one project. Same JSON as POST /api/specs/tree and `ax spec-tree`.",
            "inputSchema": { "type": "object", "properties": {
                "projectId": { "type": "string" }
            }, "required": ["projectId"] }
        }),
        json!({
            "name": "ax_spec_provenance",
            "description": "Read the session, turn, and spec revision a plan revision was written against. Same JSON as POST /api/specs/provenance and `ax spec-provenance`.",
            "inputSchema": { "type": "object", "properties": {
                "planId": { "type": "string" },
                "version": { "type": "integer" }
            }, "required": ["planId", "version"] }
        }),
        json!({
            "name": "ax_spec_approve",
            "description": "Agents cannot approve. This tool always refuses. A human uses POST /api/specs/member-approval or `ax spec-approve`, and the role is read from membership.",
            "inputSchema": { "type": "object", "properties": {
                "projectId": { "type": "string" },
                "artifactKind": { "type": "string" },
                "artifactId": { "type": "string" },
                "version": { "type": "integer" },
                "actorMemberId": { "type": "string" },
                "reason": { "type": "string" }
            }, "required": ["projectId", "artifactKind", "artifactId", "version", "actorMemberId", "reason"] }
        }),
        json!({
            "name": "ax_spec_flag",
            "description": "Read or set hierarchy_v2. Omit enabled to read. Same JSON as POST /api/specs/flag and `ax spec-flag`. Off restores the flat list, the old preflight block, and spec capture.",
            "inputSchema": { "type": "object", "properties": {
                "enabled": { "type": "boolean" }
            } }
        }),
        json!({
            "name": "ax_spec_review",
            "description": "List finished plans waiting for a parent spec. Same JSON as GET /api/specs/review and `ax spec-review`.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_spec_policy",
            "description": "Link a spec or plan to one policy revision by id. Stores the revision hash, not the policy body. Same JSON as POST /api/specs/policy-link and `ax spec-policy`.",
            "inputSchema": { "type": "object", "properties": {
                "artifactKind": { "type": "string" },
                "artifactId": { "type": "string" },
                "policyRevisionId": { "type": "integer" },
                "contentHash": { "type": "string" }
            },             "required": ["artifactKind", "artifactId", "policyRevisionId"] }
        }),
        json!({
            "name": "ax_spec_compatibility",
            "description": "Record that a plan selection was checked after its owning spec was approved with a new hash. Same JSON as POST /api/specs/compatibility and `ax spec-compatibility`.",
            "inputSchema": { "type": "object", "properties": {
                "selectionId": { "type": "string" }
            }, "required": ["selectionId"] }
        }),
    ]
}
