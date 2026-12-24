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
        "description": "MANDATORY first call each turn, never skip; pass the full user prompt. Returns matched rules, skills, memories and the inject block. A durable directive (je moet/altijd/nooit/always/never/must/@rule) sets directiveDetected with a captureProposal: ask its questions, then ax_policy_capture(action=save) once the user confirms. Works without existing policy.",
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
                "branch": {
                    "type": "string",
                    "description": "Your git branch, when ax runs in another checkout (a worktree, the remote server)"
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
                "ctx": {
                    "type": "string",
                    "description": "<ax_ctx> id of your last preflight in this context window: held bodies come back as references. Omit after compaction, /clear or in a subagent"
                },
                "used": {
                    "anyOf": [
                        { "type": "array", "items": { "type": "string" } },
                        { "type": "string" }
                    ],
                    "description": "Names from the last preflight's `blocks` you used; weighs blocks per project"
                },
                "modelJob": { "type": "string" },
                "choice": { "type": "string", "enum": ["wait", "skip"] },
                "modelWaitMs": { "type": "integer" }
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
        "description": "Propose or save a policy rule from a directive in the prompt (je moet, always, never, @rule). propose returns questions to ask; save only after yes. save also takes kind skill or agent (item: frontmatter, body).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "prompt": { "type": "string", "description": "The user prompt (propose)" },
                "files": { "type": "array", "items": { "type": "string" } },
                "action": { "type": "string", "enum": ["propose", "save"], "description": "propose (default) needs prompt; save needs rule" },
                "kind": { "type": "string", "enum": ["rule", "skill", "agent"] },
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
        "description": "Pre-write guard for CRITICAL policy rules; prefer path+operation. Checks built-in encoding/secrets rules and CRITICAL rules with a directive line `guard: forbid-path: \"<glob>\"`, `guard: forbid-content:` or `guard: require-content: \"<substring or /regex/>\"` (scoped by the rule's globs), or `guard: require-skill: \"<name>\"` (exists, approved, alwaysApply).",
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
            // Every tool takes it; only preflight spends a description on it.
            let project_path = if preflight {
                json!({"type":"string", "description":"Must match this server's project"})
            } else {
                json!({"type":"string"})
            };
            props.insert("projectPath".into(), project_path);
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
                json!({ "type": "boolean", "description": "Skip the chat cache" }),
            );
        }
        let name = tool["name"].as_str().unwrap_or_default();
        let chat_state = cacheable
            || matches!(
                name,
                "ax_preflight" | "ax_session" | "ax_durable" | "ax_track"
            );
        if let (true, Some(props)) = (
            chat_state,
            tool["inputSchema"]["properties"].as_object_mut(),
        ) {
            props.insert(
                "session".to_string(),
                json!({ "type": "string", "description": "Id from <ax_chat>" }),
            );
        }
    }
}

pub(crate) fn extra_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "ax_node",
            "description": "A symbol's full numbered source (up to 400 lines) plus direct callers and callees. Use instead of Read for a function, class or method.",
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
        json!({ "name": "ax_search", "description": "FTS symbol search. semantic=true also ranks symbols by meaning with the active search-by-meaning model (a `meaning` block; off without a model). CLI: ax query --meaning", "inputSchema": { "type": "object", "properties": { "query": { "type": "string" }, "limit": { "type": "number", "description": "Max results (default 20, maximum 100)" }, "semantic": { "type": "boolean", "description": "Also find symbols by meaning (natural-language queries, Dutch or English). Symbols are embedded in the background; the block says how many are indexed." } }, "required": ["query"] } }),
        json!({ "name": "ax_status", "description": "Index stats and staleness", "inputSchema": { "type": "object", "properties": {} } }),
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
                    "billing": { "type": "string", "enum": ["api", "subscription"], "description": "set: how model calls are paid. subscription: list prices are an API-equivalent value, not spend, and are not compared with the budget" },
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
            "name": "ax_bridge",
            "description": "Messages and tasks between agents (ax.bridge v2, usage.db). You are the agent your MCP client name maps to. inbox: your unread, P1 first; read: one (default next unread) plus your receipt; ack: receipts only; send: validate and append; thread, tasks, findings: state; export/import: v1 folder or .zip; push/pull: sync with the ax remote server. approval.grant, approval.deny and task.move are refused: only AX Admin writes them.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["send", "inbox", "read", "ack", "thread", "tasks", "findings", "export", "import", "push", "pull"], "description": "Default inbox" },
                    "to": { "type": "string", "description": "send: agent id, or any" },
                    "type": { "type": "string", "description": "send: task.request, task.accept, task.progress, task.result, finding.report, finding.status, question.ask, ..." },
                    "thread": { "type": "string", "description": "send, thread, export: thread id (a task's is its T-NNN)" },
                    "payload": { "type": "object", "description": "send: the type's fields; task.request gets the next T-NNN" },
                    "priority": { "type": "string", "enum": ["P1", "P2", "P3"] },
                    "inReplyTo": { "type": "string", "description": "send: message id answered" },
                    "requiresApproval": { "type": "boolean" },
                    "references": { "type": "object", "description": "send: v1 references" },
                    "attachments": { "type": "array", "items": { "type": "object", "properties": { "file": { "type": "string" }, "description": { "type": "string" } }, "required": ["file"] }, "description": "send: local files, 20 MB each" },
                    "message": { "type": "string", "description": "read: message id or #seq" },
                    "messages": { "type": "array", "items": { "type": "string" }, "description": "ack: ids or #seq" },
                    "all": { "type": "boolean", "description": "ack: every unread" },
                    "since": { "type": "number", "description": "export: after this seq" },
                    "target": { "type": "string", "description": "export: .zip or new folder" },
                    "source": { "type": "string", "description": "import: v1 root, mailbox or .zip" },
                    "remote": { "type": "string", "description": "push/pull: remote MCP URL (default AX_BRIDGE_REMOTE or the ax mcp remote login sign-in)" },
                    "keyEnv": { "type": "string", "description": "push/pull: env var with an API key" }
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
                    "before": { "type": "number", "description": "Continue after an earlier page: pass its nextBefore. With offset: only calls older than this id (the list as it was first read)" },
                    "offset": { "type": "number", "description": "A window of the list: skip this many calls (newest first). The answer then carries total, the number of calls that match" },
                    "outcome": { "type": "string", "enum": ["all", "failed", "saving"], "description": "With offset: only failed calls, or only calls that saved tokens" },
                    "tool": { "type": "string", "description": "Only calls of this tool, for example ax_explore" },
                    "fromSession": { "type": "string", "description": "Only calls of this session: an id from ax_sessions or a row's sessionId" },
                    "callId": { "type": "integer", "description": "One call by its id, with what the caller sent and what ax answered (secrets masked). A page of the log carries no bodies." },
                    "summary": {
                        "type": "object",
                        "description": "Totals instead of a page: tokens saved, sent and without ax, per tool, busiest tools and a timeline, over every call of the period. Internal calls are left out.",
                        "properties": {
                            "since": { "type": "number", "description": "Every call at or after this time (Unix milliseconds)" },
                            "until": { "type": "number", "description": "Before this time (Unix ms)" },
                            "latest": { "type": "number", "description": "The latest this many calls" },
                            "buckets": { "type": "number", "description": "Time slices of the timeline (default 24)" }
                        }
                    },
                    "quality": {
                        "type": "object",
                        "description": "Preflight quality instead of a page: per ax_preflight call the share of injected items the turn used, unused and duplicate characters, fetches it missed, tokens and ms",
                        "properties": {
                            "since": { "type": "number", "description": "Calls at or after this time (Unix ms; default 30 days)" },
                            "offset": { "type": "number" },
                            "limit": { "type": "number" },
                            "before": { "type": "number", "description": "Only calls older than this id" },
                            "trend": { "type": "string", "enum": ["day", "week"], "description": "Averages per day or week instead of rows" },
                            "byAgent": { "type": "boolean", "description": "With trend: one series per agent or client" },
                            "violations": { "type": "string", "enum": ["emoji"], "description": "Rule violations per agent and turn instead" },
                            "callId": { "type": "integer", "description": "One preflight call with each item used or unused and the missing fetches" },
                            "items": { "type": "boolean", "description": "Per rule and skill over the period: sent as body or name, used, opened, missed, chars" },
                            "until": { "type": "number" },
                            "agent": { "type": "string" },
                            "kind": { "type": "string", "enum": ["rule", "skill"] }
                        }
                    }
                }
            }
        }),
        json!({
            "name": "ax_policy_manage",
            "description": "Manage this project's own rules, skills and agents: get one (frontmatter + body), save (create or replace), set_enabled, or delete. pending lists every rule and skill that waits for approval: received files in the review queue (origin queue) and items whose own frontmatter says status: pending (origin inPlace); kind is optional there. approve and reject (kind rule or skill, id) decide one: a queue file becomes active or is dropped; an item pending in place gets status approved, or rejected (kept, skipped by the matcher). Project scope only: other scopes, rootId and external sources are refused. The change is visible to the next ax_rules, ax_skill, ax_agents and ax_preflight. For kind agent: an enabled agent is also written to .claude/agents/<name>.md when that file is absent or was written by Ax, and import (id) takes over a file found there. import with source and path (from ax_agents found) brings in an agent file from the project's or the user's Claude Code folder or from another client's agent folder: a file outside .claude/agents is copied, one inside it moves to .claude/agents/<name>.md.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["get", "save", "set_enabled", "delete", "import", "pending", "approve", "reject", "import_host"] },
                    "host": { "type": "string", "enum": ["copilot", "claude"], "description": "import_host: move this host's own skills and agents into ax (user: personal folders; dryRun)" },
                    "user": { "type": "boolean" },
                    "dryRun": { "type": "boolean" },
                    "kind": { "type": "string", "enum": ["rule", "skill", "agent"], "description": "Required except for pending; approve and reject take rule or skill" },
                    "id": { "type": "string", "description": "Rule id, skill name or agent name (get, set_enabled, delete, import, approve, reject)" },
                    "enabled": { "type": "boolean", "description": "New state (set_enabled)" },
                    "source": { "type": "string", "description": "import, kind agent: the source of a found file (project, user or a client id), with path" },
                    "path": { "type": "string", "description": "import, kind agent: the path of a found file, as ax_agents found gives it" },
                    "name": { "type": "string", "description": "import with path: the agent's name in policy, when the name from the file is taken or unwanted" },
                    "replace": { "type": "boolean", "description": "import with path: replace the stored agent of this name (a new version of it)" },
                    "scope": { "type": "string", "enum": ["project", "private_user"], "description": "kind agent: private_user is your personal agent (~/.ax/private_policy/agents); import from source copilot-user or user is personal by default" },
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
                "required": ["action"]
            }
        }),
        json!({
            "name": "ax_seeding",
            "description": "Which optional bundled skills and rules this project uses. ax works without any of them. list (default): every bundled item with its state (enabled, disabled, available), modified/missing/conflict flags, dependencies and the profile. plan: what a request would change, without changing anything. apply: carry the request out (writes or removes files, re-indexes; a file the user changed is moved to .ax/policy-inactive/, never deleted). export: the selection as JSON. import: plan (dryRun) or apply an exported selection. A request is a profile (clean, recommended, full, custom, existing) or select (exact ids), then enable/disable ids, enableAll/disableAll (rule, skill or all), withDeps, cascade.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "plan", "apply", "export", "import"] },
                    "scope": { "type": "string", "enum": ["project", "machine"], "description": "project (default) or this machine's ~/.ax" },
                    "kind": { "type": "string", "enum": ["rule", "skill"], "description": "list: only this kind; plan/apply: how bare ids resolve" },
                    "profile": { "type": "string", "enum": ["clean", "recommended", "full", "custom", "existing"] },
                    "select": { "type": "array", "items": { "type": "string" }, "description": "Exactly these ids enabled (rule:<id>, skill:<name> or a bare id)" },
                    "enable": { "type": "array", "items": { "type": "string" } },
                    "disable": { "type": "array", "items": { "type": "string" } },
                    "enableAll": { "type": "string", "enum": ["rule", "skill", "all"] },
                    "disableAll": { "type": "string", "enum": ["rule", "skill", "all"] },
                    "withDeps": { "type": "boolean", "description": "Enable what newly enabled items need" },
                    "cascade": { "type": "boolean", "description": "Switch off what needs an item that is switched off" },
                    "selection": { "type": "object", "description": "import: an object written by export" },
                    "dryRun": { "type": "boolean", "description": "import: plan only" }
                }
            }
        }),
        json!({
            "name": "ax_agents",
            "description": "Agent definitions of this project (policy, next to rules and skills). Without name: every agent (name, description, model, tools, enabled, and whether .claude/agents/<name>.md is written, absent or in conflict) the files in .claude/agents that Ax does not manage, and found: agent files in the Claude Code folders of the project and the user and in other clients' agent folders that policy does not hold (source, path, the name it would get, state new, conflict or unreadable). With name: that agent with its body. private: your personal agents (scope private_user), with their generated host copies and shadows (a project agent has the name). Read-only; change agents with ax_policy_manage kind=agent.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Agent to load; omit to list all agents" },
                    "scope": { "type": "string", "enum": ["project", "private_user"], "description": "With name: private_user loads your personal agent" }
                }
            }
        }),
        json!({
            "name": "ax_project_memory",
            "description": "One Markdown note per topic in .ax/memory/ (outside git, per person) plus an index; preflight shows the index and the notes a prompt is about. list, get, preflight (what a prompt gets), set (topic, body, description), append (dated line; decisions land here), delete. CLI: ax notes",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "get", "preflight", "set", "append", "delete"] },
                    "topic": { "type": "string", "description": "e.g. release-flow" },
                    "body": { "type": "string", "description": "set: the whole note; append: the line to add" },
                    "description": { "type": "string", "description": "set/append: one line for the index" },
                    "prompt": { "type": "string", "description": "preflight: the prompt to show the block for" }
                }
            }
        }),
        json!({
            "name": "ax_artifact",
            "description": "Versioned documents in .ax/artifacts/<slug>/ (outside git), with attachments. create writes v1, update a new version; list, search, get, attachment, diff, restore, delete. Preflight lists the topic's artifacts",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "search", "get", "attachment", "create", "update", "diff", "restore", "delete"] },
                    "attachments": { "type": "array", "items": { "type": "object" }, "description": "[{path}] or [{name, dataBase64}]" },
                    "removeAttachments": { "type": "array", "items": { "type": "string" } },
                    "name": { "type": "string" },
                    "base64": { "type": "boolean" },
                    "slug": { "type": "string" },
                    "title": { "type": "string" },
                    "kind": { "type": "string", "enum": ["plan", "report", "overview", "spec", "review", "notes", "document"] },
                    "topic": { "type": "string", "description": "Project note topic" },
                    "body": { "type": "string", "description": "The whole text (Markdown)" },
                    "note": { "type": "string", "description": "update: what changed" },
                    "version": { "type": "number", "description": "get/restore: the version" },
                    "from": { "type": "number" },
                    "to": { "type": "number" },
                    "query": { "type": "string" },
                    "limit": { "type": "number" },
                    "offset": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "ax_intel",
            "description": "Project intelligence of this project (.ax/intel, outside git, per person): ax keeps every finished turn with a summary it writes itself (and a better one from the local answer model when one is on) and proposes memories. overview: every topic with its note, artifacts and pending proposals. topic (topic): note, memories, artifacts, recent turns. turns (query, limit, offset): kept turns, newest first. earlier_work (prompt): the preflight block for a prompt. resume (branch, limit, session, prompt): where work in this project was left, the feature the chat starts on first when its branch or its prompt (a branch, a pull request or a spec it names) tells one, then the latest sessions with how each ended, the request a session stopped at when that got no outcome, what the person asked last, its commits and files, the ones on the branch or on the files changed now first, then the ones about what the prompt asks; a new chat gets it once in preflight. resume (sessionId, limit): the last turns of that one session in full, 6 unless limit says otherwise. features (limit): every feature the kept turns worked on, the newest first, with its turns, the turns the person asked for, corrections, sessions, commits, files, days and the spec it is bound to; a feature is the branch a turn names, or for a turn kept before turns named one the branch of the pull request that merged one of its commits. feature (name): one feature in full, where it stands (the request it stopped at, how its last turn ended, what the person asked, commits, files, sessions) and what it took; with history.actions on also its checks by the exit status of each one's last run. how (tool, limit): how a tool was run in this project, each kept command line with its runs and how many passed and failed by exit status. fix (query, limit): kept failures whose error reads like query, each with the run of the same check that passed next in its session. restore (path, limit): the text agents replaced in a file in the last 30 days, newest first; it shows and never writes. how and fix need the setting history.actions (commands or edits), restore needs edits. subject (prompt): what every kept turn and recorded chat holds on the subject a prompt names, however long ago: the sessions and chats that worked on it, when, what was asked and how each ended, with the ids to read in full; a subject is a name the prompt holds that few turns hold, that the history writes as a path or a file name, and that a session worked on in three turns or more; preflight gives it as the section subject_history, page by page over the turns of a chat. asked (prompt): what the person asked before in other chats that reads like a prompt, from every kept turn and recorded chat, each with how it ended and the id to read it in full; a request is like the prompt when the two share words that are enough of both, endings and function words left out; preflight gives it as the section asked_before, each request once per chat. estimate (prompt, limit): the features most like a plan by their words and what they took, counts and no forecast. rebuild_prepare (name, dir, worktrees) and rebuild_score (dir): the rebuild test, a merged feature is built again from the commit before it in two checkouts (old/ with the released ax, new/ with the new one) that a person runs by hand, and the score counts what each took. proposals (status, origin): proposed memories. scan_sessions (vendor, dryRun, force, importTurns): durable facts from every agent's session-state folders (checkpoints, plans, notes, memories, Codex's memory database; read only) become pending proposals, deduplicated; ax runs it itself every 6 h. propose (kind, title, body, trigger, topic): add one; a duplicate (same trigger, title or nearly the same words) is not added. accept (id): save it as a memory with its trigger, or merge it into the vault memory it repeats. dismiss (id), edit (id, title, body, trigger, topic). dedupe (apply): merge duplicate vault memories, keeping the newest and linking the others. promote (turn): add durable lines (a directive the user stated, approved specs and rules, vault decisions with a trigger) to the topic notes, each with its source; ax runs this itself after every turn. import_host (from vscode-copilot, dir, dryRun): the VS Code Copilot memory tool's files become pending proposals; the files are only read. CLI: ax intel",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["overview", "topic", "turns", "earlier_work", "resume", "features", "feature", "how", "fix", "restore", "subject", "asked", "estimate", "rebuild_prepare", "rebuild_score", "proposals", "scan_sessions", "propose", "accept", "dismiss", "edit", "dedupe", "promote", "import_host"] },
                    "name": { "type": "string", "description": "feature, rebuild_prepare: a branch, a pull request number or a part of a branch name" },
                    "tool": { "type": "string", "description": "how: a program such as cargo, npm or git" },
                    "path": { "type": "string", "description": "restore: a file of the project" },
                    "worktrees": { "type": "boolean", "description": "rebuild_prepare: make a checkout per arm (default true)" },
                    "origin": { "type": "string", "description": "proposals: model, agent or session-state" },
                    "vendor": { "type": "string", "description": "scan_sessions: one vendor (default all)" },
                    "dryRun": { "type": "boolean" },
                    "force": { "type": "boolean", "description": "scan_sessions: read unchanged files again" },
                    "importTurns": { "type": "boolean", "description": "scan_sessions: import new chat turns first" },
                    "turn": { "type": "string", "description": "promote: the kept turn whose directive to add" },
                    "from": { "type": "string", "enum": ["vscode-copilot"] },
                    "dir": { "type": "string", "description": "import_host: read this folder instead. rebuild_prepare, rebuild_score: the folder of the rebuild" },
                    "topic": { "type": "string" },
                    "prompt": { "type": "string", "description": "earlier_work: the prompt. resume: the chat's first prompt. subject: the prompt that names the subject. asked: the request to find earlier requests like. estimate: the text of the plan" },
                    "branch": { "type": "string", "description": "resume: a branch other than the one checked out" },
                    "sessionId": { "type": "string", "description": "resume: one session (its id or the start of it); gives its last turns in full" },
                    "id": { "type": "string", "description": "accept/dismiss/edit: the proposal id" },
                    "kind": { "type": "string", "enum": ["decision", "fix", "lesson", "convention", "preference"] },
                    "title": { "type": "string" },
                    "body": { "type": "string" },
                    "trigger": { "type": "string", "description": "The trigger name the memory gets (ax_recall cue)" },
                    "status": { "type": "string", "enum": ["pending", "accepted", "merged", "dismissed", "all"] },
                    "apply": { "type": "boolean", "description": "dedupe: merge (default: only list the groups)" },
                    "query": { "type": "string" },
                    "limit": { "type": "number" },
                    "offset": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "ax_memory_manage",
            "description": "Browse and maintain this project's memories. list: newest first with a one-line summary (no bodies), filtered by kind, scope, text (title, body or tags), fromSession and enabled; it also returns kinds, the number of matches per kind. get: one memory with its body. cleanup: suggestions only, the memories not consulted by a search, recall or pre-flight for idleDays (default 180), longest first, with their uses; nothing is removed. update (title, body, tags, kind), set_enabled and forget change it; forget removes it for good. The change shows in the next ax_recall.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "get", "cleanup", "update", "set_enabled", "forget"] },
                    "id": { "type": "string", "description": "Memory id (get, update, set_enabled, forget)" },
                    "limit": { "type": "number", "description": "list: rows per page (default 50, maximum 100); cleanup: suggestions (default 50, maximum 500)" },
                    "idleDays": { "type": "number", "description": "cleanup: suggest memories not consulted for at least this many days (default 180)" },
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
            "name": "ax_delivery",
            "description": "What a finished turn delivered, as it was stored: manifest (the session's base commit, the commit and tree at the end of the turn, every request and output so far, the patch and the changed files, each with its sha256), artifact (the original bytes of one of them, by role and index) and replay (rebuild the delivered tree in a new directory and verify its tree id; the session and the working tree stay as they are). A manifest is written once at turn finish and never changed. CLI: ax delivery manifest|artifact|replay",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["manifest", "artifact", "replay"], "description": "Default manifest" },
                    "fromSession": { "type": "string", "description": "The session of the turn (sessionId also works locally; remote MCP keeps that name for the caller's own chat)" },
                    "sessionId": { "type": "string", "description": "Same as fromSession, local only" },
                    "turnId": { "type": "string", "description": "The turn; its manifest covers the session up to it" },
                    "role": { "type": "string", "enum": ["user_request", "assistant_output", "patch", "changes", "file"], "description": "artifact: which kind" },
                    "index": { "type": "number", "description": "artifact: position within the role, from 0. Default 0" },
                    "sha256": { "type": "string", "description": "artifact: refuse when the artifact has another sha256" },
                    "encoding": { "type": "string", "enum": ["text", "base64"], "description": "artifact: how the reply text holds the bytes. Default text, refused for bytes that are not UTF-8" },
                    "destination": { "type": "string", "description": "replay: absolute path of a new or empty directory" },
                    "baseCommit": { "type": "string", "description": "replay: refuse when the delivery started from another commit" },
                    "finalCommit": { "type": "string", "description": "replay: refuse when the delivery ended with another commit" }
                },
                "required": ["sessionId", "turnId"]
            }
        }),
        json!({
            "name": "ax_sessions",
            "description": "The agents' sessions in this project, from the session registry: list (newest first: status, source, title, objective, turn count, memories, agent; completed sessions and sessions without an objective included), get one session with its turns, memories, notes and integrity warnings, context (the tokens ax put into one session's context, by part and tool, up to a moment), end or resume a session (notes, turns and memories are kept), doctor (find sessions and turns that are on disk or in older stores but not registered; read only), repair (register them, with a backup; dryRun to preview; closeStale fails CLI turns open for more than 6 hours; dropDangling clears a finished turn's reference to a memory that is gone; running it twice changes nothing), delete (remove a session and its turns and leave a tombstone, so activity, doctor and the chat's next call do not bring it back; call log and memories stay) and undelete (remove the tombstone). Only sessions of this project are shown.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "get", "context", "end", "resume", "doctor", "repair", "delete", "undelete"], "description": "Default list" },
                    "id": { "type": "string", "description": "get, context, end, resume, delete, undelete: the session id" },
                    "turnId": { "type": "string", "description": "resume: the recorded turn to resume at; another turn is refused" },
                    "until": { "type": "number", "description": "context: count only calls up to this time (Unix milliseconds), for example a call's time from ax_logs" },
                    "limit": { "type": "number", "description": "list: rows per page (default 50, maximum 100); get: turns per page (maximum 500)" },
                    "offset": { "type": "number", "description": "list: rows to skip; get: turns to skip" },
                    "status": { "type": "string", "enum": ["active", "completed", "interrupted", "abandoned"], "description": "list: only sessions in this lifecycle state" },
                    "text": { "type": "string", "description": "list: only sessions with every one of these words in their id, objective, title, agent or source" },
                    "agent": { "type": "string", "description": "list: only sessions of this agent" },
                    "source": { "type": "string", "description": "list: only sessions registered from cli, mcp, api, hook or recovered" },
                    "spec": { "type": "string", "description": "list: only sessions linked to this spec id" },
                    "plan": { "type": "string", "description": "list: only sessions linked to this plan id" },
                    "since": { "type": "number", "description": "list: only sessions active at or after this time (Unix milliseconds)" },
                    "createdBefore": { "type": "number", "description": "list: only sessions created at or before this time (Unix milliseconds)" },
                    "dryRun": { "type": "boolean", "description": "repair: report what would change without writing" },
                    "closeStale": { "type": "boolean", "description": "repair: also fail CLI turns left open for more than 6 hours" },
                    "dropDangling": { "type": "boolean", "description": "repair: also clear finished turns' references to memories that are gone from the vault" }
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
                    "action": {"type":"string", "enum":["index","audit","history","restore","shared","export","adopt","resolve","trash","trash-restore","sources","source-add","source-remove","source-sync"], "description":"audit compares hashes. history lists removal events. restore writes one removed rule or skill back; pass id. shared lists agents, skills and rules shared through the repository (the clients' folders), the shared global locations in ~/.ax and the server items passed in external, with source, author and conflicts. export gives this project's rules, skills and agents as file text, for colleagues who pull them from this server. adopt copies one shared item into the project's team policy (never replaces a different file without overwrite). resolve settles one conflict (kind, id): body is the chosen or merged text, keep lists the project files that get it (each keeps its own frontmatter), trash lists project files to move to .ax/trash/policy, ignore (the hashes of its texts) hides it until a text changes, unignore shows it again. trash lists what was trashed; trash-restore puts one batch back (id). sources lists the shared global locations; source-add registers a folder or git address (location, name), source-remove forgets one (id), source-sync pulls now (id, or all)."},
                    "id": {"type":"string", "description":"Rule id or template path for action=restore; item id for adopt; location id for source-remove and source-sync"},
                    "kind": {"type":"string", "enum":["rule","skill","agent"], "description":"adopt: what the item is"},
                    "text": {"type":"string", "description":"adopt: the item's file text (server items)"},
                    "source": {"type":"string", "description":"adopt: the global location id the item is in (instead of text)"},
                    "path": {"type":"string", "description":"adopt: the item's path inside that global location"},
                    "overwrite": {"type":"boolean", "description":"adopt: replace a project file with a different text"},
                    "location": {"type":"string", "description":"source-add: a folder or git address (no credentials)"},
                    "name": {"type":"string", "description":"source-add: a name for people"},
                    "sync": {"type":"boolean", "description":"shared: pull the git locations now instead of when due"},
                    "external": {"type":"array", "items":{"type":"object"}, "description":"shared: items AX Admin pulled from shared ax servers (kind, id, text, sourceId, sourceName, syncedAt)"},
                    "force": { "type": "boolean", "description": "Force re-import from filesystem into database mode" }
                }
            }
        }),
        json!({ "name": "ax_files", "description": "Project file listing; action=table returns every file as one compact table; action=exclusions lists what the index scan leaves out (built-in folders, ax.json exclude, git ignore files)", "inputSchema": { "type": "object", "properties": { "action": { "type": "string", "enum": ["list", "table", "exclusions"], "description": "list (default): indexed files; table: all files in one structured answer (folders and languages named once, rows refer to them by position), for a page that shows the whole list; exclusions: folders and patterns excluded from the index" } } } }),
        json!({ "name": "ax_context", "description": "Build task context", "inputSchema": { "type": "object", "properties": { "task": { "type": "string" } }, "required": ["task"] } }),
        json!({
            "name": "ax_durable",
            "description": "This chat's durable transcript, documents and tasks. append/read/search; compact summarizes and hides older entries from read (search still finds them); fork copies up to an entry; handoff starts from a note; doc_put/doc_get hold JSON state; task_* steps survive a restart; hook names an event written into the transcript.",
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
            "name": "ax_track",
            "description": "Work tracker: cached PR and work item state with history, across chats (local, no network). get (key): snapshot + age, stale past maxAgeMin. history (key, types). list (kind, status, own, waitingOfficeHours, olderThanMin). put (key, snapshot, fetchedUtc): store a fetch; an unchanged field stores nothing, a change one event. event (key, type, data): own action. Fetch fresh before a final verdict or a write. CLI: ax track",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["get", "history", "list", "put", "event"] },
                    "key": { "type": "string", "description": "pr:<repo>/<id> or wi:<project>/<id>; a read may leave out the scope" },
                    "snapshot": { "type": "object", "description": "PR: status, isDraft, title, author, isOwn, sourceBranch, targetBranch, lastSourceCommit, reviewers[{name,vote}], threads{active,resolved,human}, workItems, createdUtc, sourceUpdated, url. WI: state, title, workItemType, assignee, parent, iteration, area, changedDate, url. No comment text" },
                    "fetchedUtc": { "type": "string" },
                    "type": { "type": "string", "enum": ["review_request_sent", "reminder_sent", "thread_replied", "comment_posted", "pr_published", "commit_pushed", "vote_cast", "work_item_updated", "note"] },
                    "data": { "type": "object", "description": "event: channel, postId, threadId, commit, vote, reviewer, url, note, at" },
                    "types": { "type": "array", "items": { "type": "string" } },
                    "kind": { "type": "string", "enum": ["pr", "wi"] },
                    "status": { "type": "string" },
                    "own": { "type": "boolean" },
                    "waitingOfficeHours": { "type": "number" },
                    "olderThanMin": { "type": "number" },
                    "maxAgeMin": { "type": "number" },
                    "limit": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "ax_session",
            "description": "This chat's working context: objective, facts, files, symbols, decisions, open questions. Chat facts stay here, not in the vault. Preflight shows it every turn, or one line when you pass its hash as known_context. CLI: ax session. turn (prompt, outcome): keeps a finished turn when no IDE hook or ax turn does (the remote server); add branch, files, commits (\"<hash> <subject>\" each), spec (specs/<folder>), step, and elsewhere=true when you did not work in the checkout ax runs in.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["get", "add", "update", "compact", "clear", "fork", "handoff", "end", "resume", "turn"], "description": "Default get. add appends; update replaces the sections sent; compact replaces all and needs every section; clear drops the notes. fork copies them to a new session; handoff starts one from your note. end completes the session, keeping everything; resume reopens it." },
                    "prompt": { "type": "string" },
                    "outcome": { "type": "string" },
                    "objective": { "type": "string" },
                    "facts": { "type": "array", "items": { "type": "string" } },
                    "files": { "type": "array", "items": { "type": "string" } },
                    "symbols": { "type": "array", "items": { "type": "string" } },
                    "decisions": { "type": "array", "items": { "type": "string" } },
                    "open_questions": { "type": "array", "items": { "type": "string" } }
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
            "description": "Whole-graph insights: Leiden communities (subsystems), god nodes (most-connected concepts) and surprising cross-community connections.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "resolution": { "type": "number", "description": "Cluster granularity; higher = more, smaller communities (default 1.0)" },
                    "godLimit": { "type": "number", "description": "Max god nodes to return (default 20)" },
                    "surprisingLimit": { "type": "number", "description": "Max surprising connections to return (default 20)" },
                    "communityLimit": { "type": "number", "description": "Largest communities to return (default all)" }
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
                    "body": { "type": "string", "description": "What to remember and why; omit with action" },
                    "title": { "type": "string", "description": "Short title (defaults to first line of body)" },
                    "kind": { "type": "string", "enum": ["decision", "bug_fix", "architecture", "convention", "note"] },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Related project-relative file paths" },
                    "triggers": { "type": "array", "items": { "type": "string" }, "description": "Exact cue names (CLI: --trigger). Suggested triggers in the reply are not stored unless passed." },
                    "action": { "type": "string", "enum": ["confirm", "useful", "wrong", "purge"], "description": "Acts on the memory id: confirm a candidate (CLI: --confirm ID), useful/wrong feedback, purge deletes it permanently." },
                    "id": { "type": "string", "description": "Memory id the action applies to" },
                    "topic": { "type": "string", "description": "Also add the title to this ax_project_memory note" },
                    "operationId": { "type": "string", "description": "Idempotency key and memory id (CLI: --operation-id); a retry or an offline copy with this event_id stores nothing new." }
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
            "description": "Context-cache and file-token-cache counts. Safe any time; no bodies, paths or file contents.",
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
            "description": "When did I change X, or what was done in a period? Dated turns, chats and commits, newest first. depth=archive adds old graph changes and logs. id: one turn in full. conversations=true: every session's requests and answers. action=sources/import(vendor)/import_status/coverage/default_project(path|clear): agent chats here; import(path)/assign/drop: claude.ai export.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "File path, symbol name, or topic" },
                    "previous": { "type": "string", "description": "The previous question; a follow-up without its own topic refines it" },
                    "since": { "type": "string", "description": "YYYY-MM-DD or period (last week, gisteren, a month ago)" },
                    "period": { "type": "string", "description": "Same as since" },
                    "until": { "type": "string" },
                    "conversations": { "type": "boolean" },
                    "first": { "type": "boolean", "description": "Only where history starts: first turn or commit" },
                    "kind": { "type": "string", "description": "user, assistant" },
                    "limit": { "type": "number" },
                    "id": { "type": "string", "description": "Turn id, or a commit hash: the commit with its message, files and diff" },
                    "diffChars": { "type": "number", "description": "Commit id: diff characters (default 60000)" },
                    "ids": { "type": "array", "items": { "type": "string" }, "description": "Commit hashes: changed files and line counts per commit; folder picks the repo" },
                    "depth": { "type": "string", "enum": ["hot", "archive", "backup"] },
                    "format": { "type": "string", "enum": ["text", "json"] },
                    "agent": { "type": "string" },
                    "fromSession": { "type": "string" },
                    "folder": { "type": "string", "description": "Path text" },
                    "commit": { "type": "string", "description": "Hash or subject text" },
                    "allProjects": { "type": "boolean" },
                    "cursor": { "type": "string" },
                    "action": { "type": "string", "enum": ["sources", "import", "import_status", "unassigned", "assign", "drop", "default_project", "coverage"] },
                    "clear": { "type": "boolean" },
                    "vendor": { "type": "string", "description": "all, claude, codex, cursor-cli, copilot-cli, cursor-ide, vscode-copilot, gemini (comma list)" },
                    "jobId": { "type": "string" },
                    "offset": { "type": "number", "description": "import_status: preview rows from here (with limit)" },
                    "path": { "type": "string", "description": "Commit id: only this file's diff; import: the export file" },
                    "dataBase64": { "type": "string" },
                    "project": { "type": "string" },
                    "dryRun": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "ax_tool_economics",
            "description": "Estimated model use and cost. usage: this month per model, from agent sessions on this machine. report: one Pi session recorded by the Ax adapter. No prompts or tool output.",
            "inputSchema": { "type": "object", "properties": { "sessionId": { "type": "string" } } }
        }),
        json!({
            "name": "ax_optimization_advice",
            "description": "Where a cheaper call would have done: file reads or searches the graph could answer, plus 30 days of call log (answers over 2000 tokens, tools failing repeatedly). Each item: tool, alternative, advice, avoidable tokens. Advisory only.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_cost",
            "description": "Estimated model cost. usage: this month's model use and cost. import: folders read; import=true reads transcripts now. savings: this project's graph savings this month. report: one Pi session. action=limits: plan limits according to Claude (week, 5h; recorded by `ax statusline`) over range, with resets, the same week in ax's transcript tokens, and the top threads by token share. CLI: ax costs limits",
            "inputSchema": { "type": "object", "properties": {
                "sessionId": { "type": "string" },
                "import": { "type": "boolean" },
                "wait": { "type": "boolean", "description": "false: answer now; a stale import runs on" },
                "action": { "type": "string", "enum": ["usage", "limits"], "description": "usage (default) or limits" },
                "range": { "type": "string", "description": "limits: 24h, 7d, 30d (default), 90d or all" } } }
        }),
        json!({
            "name": "ax_recall",
            "description": "Fetch a memory by exact cue first (cue); free text (query) is the fallback. depth=archive: old turns and engrams, not injected. id: full body and cues.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "cue": { "type": "string", "description": "Exact trigger, title, or tag. CLI: --cue" },
                    "id": { "type": "string", "description": "Stable memory ID for a complete body and its cues. CLI: --id" },
                    "depth": { "type": "string", "enum": ["hot", "archive", "backup"], "description": "hot skips the archive; archive is only it; backup: snapshots" },
                    "limit": { "type": "number" },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Open files that boost a memory naming them" },
                    "countText": { "type": "string", "description": "Counts memories holding this exact text" },
                    "all": { "type": "boolean", "description": "With kind: all of it, uncapped" },
                    "since": { "type": "string", "description": "Date or period" },
                    "until": { "type": "string" },
                    "fromSession": { "type": "string" }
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
        crate::model_tool::schema(),
        crate::answer_tool::schema(),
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
                "agentId": { "type": "string" }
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
                "agentId": { "type": "string" }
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
                "turnId": { "type": "string" }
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
