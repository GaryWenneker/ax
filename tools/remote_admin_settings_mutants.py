#!/usr/bin/env python3
"""Hand-written mutants for the remote admin settings (docs/specs/remote-admin-settings/SPEC.md).

    python3 tools/remote_admin_settings_mutants.py            # every mutant
    python3 tools/remote_admin_settings_mutants.py "D: "      # only the mutants whose name contains the text

Each mutant is one plausible bug. It is applied, the named test command runs,
and the mutant counts as killed only when tests ran and failed: a build error
or a command that did not report a failing test is a survivor. The file is
restored and compared byte for byte afterwards. The run starts with a control:
every command must pass on the unmodified source.
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
UI = "crates/ax-admin/web-ui"
TOOL = "crates/ax-mcp/src/settings_tool.rs"
SERVER = "crates/ax-mcp/src/remote/server.rs"
MODEL = f"{UI}/src/settingsModel.ts"
GUARD = f"{UI}/src/leaveGuard.ts"
ACCESS = "crates/ax-mcp/src/access_tool.rs"
ACCESS_MODEL = f"{UI}/src/accessModel.ts"
KEYS = "crates/ax-mcp/src/remote/api_keys.rs"
AUTH = "crates/ax-mcp/src/remote/auth.rs"
KEYS_MODEL = f"{UI}/src/apiKeysModel.ts"
REPL_TOOL = "crates/ax-replication-setup/src/tool.rs"
REPL_SETUP = "crates/ax-replication-setup/src/setup.rs"
REPL_MCP = "crates/ax-mcp/src/remote/replication.rs"
REPL_MODEL = f"{UI}/src/replicationModel.ts"
THEME_MODEL = f"{UI}/src/themeModel.ts"
CONNECT_MODEL = f"{UI}/src/connectModel.ts"
DESIGN_CSS = f"{UI}/src/styles/design.css"
EXPORT = "crates/ax-mcp/src/remote/knowledge_export.rs"
KNOWLEDGE_MODEL = f"{UI}/src/knowledgeModel.ts"
NEURAL_MODEL = f"{UI}/src/neuralModel.ts"
PLUGINS = "crates/ax-mcp/src/remote/plugins.rs"
PLUGINS_MODEL = f"{UI}/src/pluginsModel.ts"
VAULT = "crates/ax-mcp/src/remote/vault_folders.rs"
REVIEW = "crates/ax-mcp/src/remote/policy_review.rs"
REVIEW_MODEL = f"{UI}/src/reviewModel.ts"
VAULT_LIST = "crates/ax-memory/src/vault_folders.rs"
VAULT_MODEL = f"{UI}/src/vaultModel.ts"

LIB = ["cargo", "test", "-p", "ax-mcp", "--lib", "settings_tool"]
REMOTE = ["cargo", "test", "-p", "ax-mcp", "--test", "remote_admin"]
NODE = ["node", "--experimental-strip-types", "--test", "src/settingsModel.test.ts", "src/leaveGuard.test.ts", "src/pages.test.ts", "src/accessModel.test.ts", "src/apiKeysModel.test.ts", "src/replicationModel.test.ts"]
ACCESS_LIB = ["cargo", "test", "-p", "ax-mcp", "--lib", "access_tool"]
KEYS_LIB = ["cargo", "test", "-p", "ax-mcp", "--lib", "remote::api_keys"]
REPL = ["cargo", "test", "-p", "ax-replication-setup", "--features", "test-fake-node"]
REPL_REMOTE = ["cargo", "test", "-p", "ax-mcp", "--features", "replication", "--test", "remote_admin", "replication"]
D_REMOTE = ["cargo", "test", "-p", "ax-mcp", "--features", "replication", "--test", "remote_admin", "settings_report"]
D_NODE = ["node", "--experimental-strip-types", "--test", "src/settingsModel.test.ts", "src/themeModel.test.ts", "src/connectModel.test.ts"]
E_REMOTE = ["cargo", "test", "-p", "ax-mcp", "--test", "remote_admin", "--", "knowledge_export", "neural_status"]
E_LIB = ["cargo", "test", "-p", "ax-mcp", "--lib", "remote::knowledge_export"]
E_NODE = ["node", "--experimental-strip-types", "--test", "src/knowledgeModel.test.ts", "src/neuralModel.test.ts"]
F_REMOTE = ["cargo", "test", "-p", "ax-mcp", "--test", "remote_admin", "plugins_are_listed"]
F_LIB = ["cargo", "test", "-p", "ax-mcp", "--lib", "remote::plugins"]
F_NODE = ["node", "--experimental-strip-types", "--test", "src/pluginsModel.test.ts"]
H_REMOTE = ["cargo", "test", "-p", "ax-mcp", "--test", "remote_admin", "vault_folders"]
H_LIB = ["cargo", "test", "-p", "ax-mcp", "--lib", "remote::vault_folders"]
H_NODE = ["node", "--experimental-strip-types", "--test", "src/vaultModel.test.ts"]
L_REMOTE = ["cargo", "test", "-p", "ax-mcp", "--test", "remote_admin", "--", "plugins_are_listed", "knowledge_is_published", "the_server_is_stopped"]
L_NODE = ["node", "--experimental-strip-types", "--test", "src/pluginsModel.test.ts", "src/knowledgeModel.test.ts", "src/settingsModel.test.ts", "src/serverModel.test.ts"]
I_REMOTE = ["cargo", "test", "-p", "ax-mcp", "--test", "remote_admin", "received_rules"]
I_NODE = ["node", "--experimental-strip-types", "--test", "src/reviewModel.test.ts"]
REPL_LIB = ["cargo", "test", "-p", "ax-mcp", "--features", "replication", "--lib", "remote::replication"]

# (name, file, original text, mutated text, command, working directory)
MUTANTS = [
    ("budget accepts one token above the maximum", TOOL, "(MIN_BUDGET..=MAX_BUDGET).contains(tokens)", "(MIN_BUDGET..=MAX_BUDGET + 1).contains(tokens)", LIB, "."),
    ("review language is filed under ship.toml", TOOL, "key != BUDGET && key != LANGUAGE", "key != BUDGET", LIB, "."),
    ("an unknown key is ignored", TOOL, 'other => return Err(format!("unknown setting {other:?}")),', "_ => {}", LIB, "."),
    ("a broken ship.toml is replaced by defaults", TOOL, '.map_err(|_| ".ax/ship.toml is not valid; fix it before changing settings".to_string()),', ".or_else(|_| Ok(ShipConfig::default())),", LIB, "."),
    ("any text is taken as a variable name", TOOL, "if first && name.len() <= 64", "if !name.is_empty() || first && name.len() <= 64", LIB, "."),
    ("a branch name may contain spaces", TOOL, "c.is_whitespace() || ", "", LIB, "."),
    ("null does not clear the budget", TOOL, 'context.remove("budgetTokens");', "", LIB, "."),
    ("settings are offered without the admin grant", SERVER, 'const CONTEXT_TOOLS: &[&str] = &[', 'const CONTEXT_TOOLS: &[&str] = &[\n    "ax_settings",', REMOTE, "."),
    ("settings are described as read-only", SERVER, '| "ax_policy_capture"\n                        | "ax_settings"', '| "ax_policy_capture"', REMOTE, "."),
    # Access (docs/specs/remote-admin-access/SPEC.md, slice A)
    ("anyone may give or change ownership", ACCESS, "if touches_owner && !actor.is_owner() {", "if false && touches_owner && !actor.is_owner() {", ACCESS_LIB, "."),
    ("a client token of another role counts as an owner", ACCESS, "self.owner_rights || self.role == Some(MemberRole::Owner)", "self.owner_rights || self.role != Some(MemberRole::Member)", ACCESS_LIB, "."),
    ("the admin grant loses an owner's rights", ACCESS, "self.owner_rights || self.role == Some(MemberRole::Owner)", "self.role == Some(MemberRole::Owner)", ACCESS_LIB, "."),
    ("an active token can be removed", "crates/ax-global-db/src/access.rs", "\"DELETE FROM client_credentials WHERE id = ? AND revoked_at IS NOT NULL\"", "\"DELETE FROM client_credentials WHERE id = ?\"", ACCESS_LIB, "."),
    ("a caller may disable its own member", ACCESS, 'if status == "disabled" && actor.member_id.as_deref() == Some(id) {', 'if false && status == "disabled" && actor.member_id.as_deref() == Some(id) {', ACCESS_LIB, "."),
    ("a caller may revoke the client it is connected with", ACCESS, "if actor.client_id.as_deref() == Some(client_id) {", "if false && actor.client_id.as_deref() == Some(client_id) {", ACCESS_LIB, "."),
    ("members are managed without admin:team", ACCESS, 'a if a.starts_with("members.") => Some((TEAM, actor.team)),', 'a if a.starts_with("members.") => Some((TEAM, true)),', ACCESS_LIB, "."),
    ("tokens are managed without admin:clients", ACCESS, "Some((CLIENTS, actor.clients))", "Some((CLIENTS, true))", ACCESS_LIB, "."),
    ("a denial is not recorded as a denial", ACCESS, '"authorization.denied",\n            "scope",', '"authorization.checked",\n            "scope",', ACCESS_LIB, "."),
    ("a status change resets the roles", ACCESS, "access::update_member_roles(pool, id, &current.roles, status)", "access::update_member_roles(pool, id, &[MemberRole::Member], status)", ACCESS_LIB, "."),
    ("the tool is offered to every client token", ACCESS, "        self.team || self.clients || self.nodes\n", "        true\n", REMOTE, "."),
    ("the tool is offered without the admin grant", SERVER, "None => admin.then(|| crate::access_tool::Actor::project_admin(principal.id.clone())),", "None => Some(crate::access_tool::Actor::project_admin(principal.id.clone())),", REMOTE, "."),
    ("an owner's row is open to everyone", ACCESS_MODEL, "return !isOwner(member) || info.caller.owner;", "return true;", NODE, UI),
    ("a client may carry any scope", ACCESS_MODEL, "return info.roles.find((r) => r.id === member?.role)?.scopes ?? [];", "return info.scopes;", NODE, UI),
    ("the last owner can be removed", ACCESS_MODEL, "return isOwner(member) && member.active && !members.some(", "return false && isOwner(member) && member.active && !members.some(", NODE, UI),
    ("a member can be left without a role", ACCESS_MODEL, "if (next.length === 0) return [...current];", "", NODE, UI),
    # API keys (docs/specs/remote-admin-access/SPEC.md, slice B)
    ("a key of any project can be changed from here", KEYS, "if key.projects.len() != 1 || key.projects[0] != caller.project {", "if false {", KEYS_LIB, "."),
    ("a key that also covers another project can be changed", KEYS, "if key.projects.len() != 1 || key.projects[0] != caller.project {", "if key.projects[0] != caller.project {", KEYS_LIB, "."),
    ("a caller hands out the admin grant it does not hold", KEYS, "if admin && !caller.admin {", "if false {", KEYS_LIB, "."),
    ("a caller hands out write access it does not hold", KEYS, "if write && !caller.write {", "if false {", KEYS_LIB, "."),
    ("a caller changes a key that holds more than it does", KEYS, "if (key.admin && !caller.admin) || (key.write && !caller.write) {", "if false {", KEYS_LIB, "."),
    ("the caller removes the key it is connected with", KEYS, "if caller.key_id.as_deref() == Some(id.as_str()) {", "if false {", KEYS_LIB, "."),
    ("the caller takes the admin grant from its own key", KEYS, "Some(id.as_str()) && key.admin && !admin {", "Some(id.as_str()) && key.admin && !admin && false {", KEYS_LIB, "."),
    ("admin without write is accepted", KEYS, "if admin && !write {", "if false {", KEYS_LIB, "."),
    ("the running server changes although saving failed", KEYS, "self.save(path, &text)?;", "let _ = self.save(path, &text);", KEYS_LIB, "."),
    ("the running server keeps the old keys after a change", KEYS, "= Arc::new(after.api_keys);", "= Arc::new(before.api_keys);", KEYS_LIB, "."),
    ("the hash of a key is listed", KEYS, '"id": k.id,\n                    "projects": k.projects,', '"id": k.id,\n                    "sha256": k.sha256,\n                    "projects": k.projects,', KEYS_LIB, "."),
    ("keys of other projects are listed", KEYS, ".filter(|k| k.projects.contains(&caller.project))", ".filter(|_| true)", KEYS_LIB, "."),
    ("the number of keys is unbounded", KEYS, "if keys.len() >= MAX_KEYS {", "if false {", KEYS_LIB, "."),
    ("a new key gets no write access when asked for it", KEYS, '"projects": [project], "write": write});', '"projects": [project], "write": false});', KEYS_LIB, "."),
    ("the temporary file is left behind when saving fails", KEYS, "let _ = std::fs::remove_file(&temporary);", "", KEYS_LIB, "."),
    ("a refusal is not audited", KEYS, "        if let Some(reason) = denied {", "        if let Some(reason) = denied.filter(|_| false) {", KEYS_LIB, "."),
    ("API keys are offered without the admin grant", SERVER, "        None => admin,\n    };\n    allowed.then(||", "        None => true,\n    };\n    allowed.then(||", REMOTE, "."),
    ("every client token may manage API keys", SERVER, "Some(client) => crate::access_tool::Actor::client(client).clients,", "Some(_) => true,", REMOTE, "."),
    ("a removed key keeps working until a restart", AUTH, "for key in self.api_keys.current().iter() {", "for key in self.config.api_keys.iter() {", REMOTE, "."),
    ("a client token counts as holding the admin grant", SERVER, "        write: principal.can_write(project),\n        admin,", "        write: principal.can_write(project),\n        admin: true,", REMOTE, "."),
    ("the connected key can be lowered in the page", KEYS_MODEL, "  if (key?.current && key.admin && !admin) return false;\n", "", NODE, UI),
    ("a level above the caller's own can be chosen", KEYS_MODEL, "  if ((admin && !data.can.admin) || (write && !data.can.write)) return false;\n", "", NODE, UI),
    ("the connected key can be removed in the page", KEYS_MODEL, "return !key.current && lockReason(data, key) === null;", "return lockReason(data, key) === null;", NODE, UI),
    ("a key of other projects is open in the page", KEYS_MODEL, "if (key.projects.length !== 1 || key.projects[0] !== data.project) {", "if (key.projects[0] !== data.project) {", NODE, UI),
    ("anything truthy counts as write access", KEYS_MODEL, "write: k.write === true,", "write: Boolean(k.write),", NODE, UI),
    ("an existing name passes the check", KEYS_MODEL, "if (existing.some((k) => k.id === id)) return 'A key with this name already exists.';", "", NODE, UI),
    # Replication setup (docs/specs/remote-admin-access/SPEC-C.md)
    ("a token with only admin:nodes connects a replica", REPL_TOOL, 'if role == "replica" && !caller.admin {', "if false {", REPL, "."),
    ("a token with only admin:nodes reads the credential", REPL_TOOL, "            if !caller.admin {", "            if false {", REPL, "."),
    ("a new credential is handed to any caller", REPL_TOOL, "Some(credential) if caller.admin => {", "Some(credential) if caller.admin || true => {", REPL, "."),
    ("an answer carries the paths of the server machine", REPL_TOOL, 'status["settings"] = json!(setup::saved_summary(root)?);', "", REPL, "."),
    ("a refusal is not recorded as a refusal", REPL_TOOL, 'event: "replication.denied",', 'event: "replication.checked",', REPL, "."),
    ("automatic start ignores a deliberate stop", REPL_SETUP, "    if !saved.enabled {", "    if false {", REPL, "."),
    ("a port below 1024 is accepted", REPL_SETUP, "if request.port != 0 && request.port < 1024 {", "if false {", REPL, "."),
    ("a change does not take the lock", REPL_SETUP, "    file.try_lock_exclusive()\n", "    Ok::<(), std::io::Error>(())\n", REPL, "."),
    ("stop leaves the service to be started again automatically", REPL_SETUP, "saved.enabled = false;", "saved.enabled = true;", REPL, "."),
    ("replication is offered by a server that cannot run it", SERVER, "    state.replication.as_ref()?;\n", "", REPL_REMOTE, "."),
    ("every client token gets replication", SERVER, "Some(client) => crate::access_tool::Actor::client(client).nodes,", "Some(_) => true,", REPL_REMOTE, "."),
    ("replication is offered without the admin grant", SERVER, "        None => admin,\n    };\n    allowed.then_some", "        None => true,\n    };\n    allowed.then_some", REPL_REMOTE, "."),
    ("a client token counts as the admin grant for replication", SERVER, "allowed.then_some(super::replication::Caller { admin })", "allowed.then_some(super::replication::Caller { admin: true })", REPL_REMOTE, "."),
    ("a change is cancelled together with its request", REPL_MCP, "tokio::spawn(work).await.ok()", "Some(work.await)", REPL_LIB, "."),
    ("a port below 1024 passes the form", REPL_MODEL, "return value >= 1024 && value <= 65535 ? null", "return value >= 1 && value <= 65535 ? null", NODE, UI),
    ("a cut-off credential passes the form", REPL_MODEL, "  if (token.length < 32) return 'The credential is at least 32 characters. Copy it in full from the Primary.';\n", "", NODE, UI),
    ("an address for other nodes is sent without a port", REPL_MODEL, "  if (form.address && !form.port.trim()) return 'Enter a port: other nodes connect to this address.';\n", "", NODE, UI),
    ("replicas are offered as Primaries", REPL_MODEL, "c.role === 'primary' && text(c.advertised_url)", "text(c.advertised_url)", NODE, UI),
    ("anything truthy unlocks the credential", REPL_MODEL, "credential: can.credential === true", "credential: Boolean(can.credential)", NODE, UI),
    ("a stopped node is shown as a failed sync", REPL_MODEL, "if (!status.running) return { label: 'stopped'", "if (!status.running && !status.syncFailed) return { label: 'stopped'", NODE, UI),
    ("every setting is sent, changed or not", MODEL, ".filter((key) => draft[key] !== server[key])", ".filter(() => true)", NODE, UI),
    ("a dependent row is always shown", MODEL, "return !def.when || draft[def.when.key] === def.when.equals;", "return true;", NODE, UI),
    ("a number outside the range passes the check", MODEL, "value < min || value > max", "value < min && value > max", NODE, UI),
    ("a clean page holds the navigation", GUARD, "if (!guard || guard.page !== from || !guard.dirty()) return false;", "if (!guard || guard.page !== from) return false;", NODE, UI),
    ("a page in the background holds navigation between other pages", GUARD, "if (!guard || guard.page !== from || !guard.dirty()) return false;", "if (!guard || !guard.dirty()) return false;", NODE, UI),
    # The remaining settings, slice D (docs/specs/remote-admin-settings-rest/SPEC-D.md)
    ("D: port 0 is accepted", TOOL, ".filter(|port| *port >= 1)", ".filter(|_| true)", LIB, "."),
    ("D: the port changes under a running Command Center", TOOL, ".is_some_and(port_in_use);", ".is_some_and(|_| false);", LIB, "."),
    ("D: a running Command Center blocks every save", TOOL, "    if before.get(WEB_PORT) != after.get(WEB_PORT) {", "    if true {", LIB, "."),
    ("D: the found repositories can be overwritten", TOOL, 'GIT_ROOTS => return Err(format!("{key} is read-only")),', "GIT_ROOTS => {}", LIB, "."),
    ("D: the repositories are shown on one line", TOOL, 'ship.ship.git_roots.join("\\n")', 'ship.ship.git_roots.join(", ")', LIB, "."),
    ("D: the repositories row is not marked read-only", TOOL, '                entry["readOnly"] = json!(true);\n', "", LIB, "."),
    ("D: the server says nothing about itself", SERVER, 'settings_call = name == "ax_settings";', "settings_call = false;", D_REMOTE, "."),
    ("D: the server facts carry the signing key address", SERVER, '            "sign_in": sign_in,\n', '            "sign_in": sign_in,\n            "jwks_uri": config.oauth.jwks_uri,\n', D_REMOTE, "."),
    ("D: the sign-in provider is reported as its full address", SERVER, ".and_then(|issuer| issuer.host_str().map(str::to_owned));", ".map(|issuer| issuer.to_string());", D_REMOTE, "."),
    ("D: every server claims it can replicate", SERVER, "    let replication = state.replication.is_some();", "    let replication = true;", D_REMOTE, "."),
    ("D: a read-only row counts as a change", MODEL, "schema.filter((def) => !def.readOnly).map((def) => def.key)", "schema.map((def) => def.key)", D_NODE, UI),
    ("D: anything truthy makes a row read-only", MODEL, "if (raw.readOnly === true) def.readOnly = true;", "if (raw.readOnly) def.readOnly = true;", D_NODE, UI),
    ("D: half an answer is shown as server facts", MODEL, "  if (!publicUrl || !project || !projectUrl) return null;\n", "", D_NODE, UI),
    ("D: anything truthy means replication can run", MODEL, "replication: raw.replication === true,", "replication: Boolean(raw.replication),", D_NODE, UI),
    ("D: an unknown stored theme is light", THEME_MODEL, "return THEMES.find((def) => def.id === value)?.id ?? DEFAULT_THEME;", "return THEMES.find((def) => def.id === value)?.id ?? 'light';", D_NODE, UI),
    ("D: the chosen theme is not remembered", THEME_MODEL, "        env.storage().setItem(THEME_KEY, next);", "        void next;", D_NODE, UI),
    ("D: the same theme again wakes every listener", THEME_MODEL, "if (!next || next === current) return;", "if (!next) return;", D_NODE, UI),
    ("D: dim text is too pale on the light theme", THEME_MODEL, "'text-dim': '#566156'", "'text-dim': '#8a958c'", D_NODE, UI),
    ("D: the stylesheet drifts from the checked colors", DESIGN_CSS, "  --text-dim: #566156;", "  --text-dim: #8a958c;", D_NODE, UI),
    ("D: white text on a pale light accent", THEME_MODEL, "lime: { accent: '#3a6b00', dim: '#47800a', ink: '#ffffff' }", "lime: { accent: '#8fc94f', dim: '#47800a', ink: '#ffffff' }", D_NODE, UI),
    ("D: an IDE entry carries a credential header", CONNECT_MODEL, "return { mcpServers: { [name]: { url } } };", "return { mcpServers: { [name]: { url, headers: { Authorization: 'Bearer KEY' } } } };", D_NODE, UI),
    ("D: the VS Code entry uses the Cursor shape", CONNECT_MODEL, "return { servers: { [name]: { type: 'http', url } } };", "return { mcpServers: { [name]: { url } } };", D_NODE, UI),
    ("D: any text from the server is shown as the address", CONNECT_MODEL, " && /^https?:\\/\\//i.test(reported)", "", D_NODE, UI),
    # The remaining settings, slice E (docs/specs/remote-admin-settings-rest/SPEC-E.md)
    ("E: any text is saved as the policy storage", TOOL, "let mode = one_of(key, value, STORAGES)?;", "let mode = value.as_str().unwrap_or_default().to_string();", LIB, "."),
    ("E: policy sync is filed under the policy section", TOOL, '.insert("policySync".into(), json!(on));', '.insert("sync".into(), json!(on));', LIB, "."),
    ("E: policy settings are written to ship.toml", TOOL, ' && !key.starts_with("policy.")', "", LIB, "."),
    ("E: the global config beats the project", TOOL, "let layers = [ax_json.get(\"policy\"), global_policy.as_ref()];", "let layers = [global_policy.as_ref(), ax_json.get(\"policy\")];", LIB, "."),
    ("E: a refused folder name is shown as stored", TOOL, ".and_then(|name| ax_policy::validate_agents_dir_name(name).ok())", ".map(str::to_string)", LIB, "."),
    ("E: any credential exports the knowledge", SERVER, "fn knowledge_export_allowed(\n    client: Option<&ax_global_db::access::ClientPrincipal>,\n    admin: bool,\n) -> bool {\n    client.is_none() && admin\n", "fn knowledge_export_allowed(\n    client: Option<&ax_global_db::access::ClientPrincipal>,\n    admin: bool,\n) -> bool {\n    client.is_none()\n", E_REMOTE, "."),
    ("E: a refused export is not recorded", SERVER, '                    "knowledge.denied",', '                    "knowledge.checked",', E_REMOTE, "."),
    ("E: an export is not recorded", EXPORT, 'event: "knowledge.exported",', 'event: "knowledge.checked",', E_REMOTE, "."),
    ("E: a call may carry more than an action", EXPORT, '        .find(|key| !matches!(key.as_str(), "action" | "session" | "dry_run" | "no_push"))', "        .find(|_| false)", E_REMOTE, "."),
    ("E: an export goes ahead with a folder outside the project", EXPORT, "            checked_dir(&config, root)?;\n", "", E_REMOTE, "."),
    ("E: the neural status is offered to every credential", SERVER, 'const CONTEXT_TOOLS: &[&str] = &[', 'const CONTEXT_TOOLS: &[&str] = &[\n    "ax_neural_status",', E_REMOTE, "."),
    ("E: two exports of one project run at once", EXPORT, ".insert(project.to_string())\n", ".insert(project.to_string())\n            .max(true)\n", E_LIB, "."),
    ("E: a finished export keeps the project locked", EXPORT, "            .remove(&self.project);", "            .len();", E_LIB, "."),
    ("E: an error names the project folder", EXPORT, 'clean = clean.replace(&text, "<project>");', "let _ = &text;", E_LIB, "."),
    ("E: a folder outside the project counts as usable", EXPORT, '"usable": dir.is_ok(),', '"usable": true,', E_LIB, "."),
    ("E: a folder named index.md counts as a bundle", EXPORT, "let bundle = index.is_some_and(|index| index.is_file());", "let bundle = index.is_some_and(|index| index.exists());", E_LIB, "."),
    ("E: export is offered while it is switched off", KNOWLEDGE_MODEL, "if (!status.enabled) return { tone: 'warn', label: 'switched off in ax.json', canExport: false,", "if (!status.enabled) return { tone: 'warn', label: 'switched off in ax.json', canExport: true,", E_NODE, UI),
    ("E: the check is offered without a bundle", KNOWLEDGE_MODEL, "label: 'no bundle yet', canExport: true, canValidate: false", "label: 'no bundle yet', canExport: true, canValidate: true", E_NODE, UI),
    ("E: anything truthy counts as a bundle", KNOWLEDGE_MODEL, "bundle: raw.bundle === true,", "bundle: Boolean(raw.bundle),", E_NODE, UI),
    ("E: the dangling link count hides links beyond the list", KNOWLEDGE_MODEL, "danglingLinkCount: Math.max(count(raw.danglingLinkCount) ?? 0, danglingLinks.length),", "danglingLinkCount: danglingLinks.length,", E_NODE, UI),
    ("E: the question does not say a bundle is replaced", KNOWLEDGE_MODEL, "message: bundle ? `The bundle in ${outDir} on that machine is replaced.` :", "message: false ? `The bundle in ${outDir} on that machine is replaced.` :", E_NODE, UI),
    ("E: anything truthy means ranking is active", NEURAL_MODEL, "ranking: raw.rankingActive === true,", "ranking: Boolean(raw.rankingActive),", E_NODE, UI),
    ("E: a capability is active whatever its status", NEURAL_MODEL, "active: value.status === 'active',", "active: Boolean(value.status),", E_NODE, UI),
    # The remaining settings, slice F (docs/specs/remote-admin-settings-rest/SPEC-F.md)
    ("F: any credential reads the plugins", SERVER, "fn plugins_allowed(client: Option<&ax_global_db::access::ClientPrincipal>, admin: bool) -> bool {\n    client.is_none() && admin\n", "fn plugins_allowed(client: Option<&ax_global_db::access::ClientPrincipal>, admin: bool) -> bool {\n    client.is_none() || admin\n", F_REMOTE, "."),
    ("F: every plugin is shown as trusted", PLUGINS, "store.is_some_and(|store| ax_plugins::trust::is_trusted_in(store, plugin));", "store.is_some();", F_LIB, "."),
    ("F: a program plugin is called WebAssembly", PLUGINS, 'if plugin.manifest.wasm.is_some() {', 'if plugin.manifest.command.is_some() {', F_LIB, "."),
    ("F: the trusted count counts every plugin", PLUGINS, '.filter(|p| p["trusted"] == json!(true))', ".filter(|_| true)", F_LIB, "."),
    ("F: anything truthy shows a plugin as trusted", PLUGINS_MODEL, "trusted: p.trusted === true,", "trusted: Boolean(p.trusted),", F_NODE, UI),
    ("F: the list keeps the order of the answer", PLUGINS_MODEL, "    .sort((a, b) => a.name.localeCompare(b.name));", "    .slice();", F_NODE, UI),
    ("F: an unknown kind is shown as a program", PLUGINS_MODEL, "KINDS[text(p.mode)] ?? 'Unknown kind'", "KINDS[text(p.mode)] ?? 'Program'", F_NODE, UI),
    ("F: one untrusted plugin is summed up as trusted", PLUGINS_MODEL, "${trusted === 1 ? 'trusted' : 'not trusted'} to run.", "${trusted !== 1 ? 'trusted' : 'not trusted'} to run.", F_NODE, UI),
    # The remaining settings, slice H (docs/specs/remote-admin-settings-rest/SPEC-H.md)
    ("H: any credential manages the vault folders", SERVER, "fn vault_folders_allowed(\n    client: Option<&ax_global_db::access::ClientPrincipal>,\n    admin: bool,\n) -> bool {\n    client.is_none() && admin\n", "fn vault_folders_allowed(\n    client: Option<&ax_global_db::access::ClientPrincipal>,\n    admin: bool,\n) -> bool {\n    client.is_none() || admin\n", H_REMOTE, "."),
    ("H: a refused call is not recorded", SERVER, '                    "vault.denied",', '                    "vault.checked",', H_REMOTE, "."),
    ("H: adding a folder leaves no trace", VAULT, '                event: "vault.added",', '                event: "vault.listed",', H_REMOTE, "."),
    ("H: the audit row of an added folder has no path", VAULT, 'details: json!({ "path": added.path, "index": added.index }),', 'details: json!({ "index": added.index }),', H_REMOTE, "."),
    ("H: a folder is saved without the Command Center's checks", VAULT, "            let list = validate(list)?;\n", "", H_REMOTE, "."),
    ("H: a relative path is accepted", VAULT_LIST, "        if !folder.path.is_absolute() {", "        if false {", H_REMOTE, "."),
    ("H: a name is used twice in another case", VAULT_LIST, "        if !seen.insert(folder.name.to_lowercase()) {", "        if !seen.insert(folder.name.clone()) {", H_REMOTE, "."),
    ("H: a folder is added but never imported", VAULT, "            if added.index {\n", "            if false {\n", H_REMOTE, "."),
    ("H: a folder with indexing off is synced", VAULT, "            if !folder.index {\n                return Err", "            if false {\n                return Err", H_REMOTE, "."),
    ("H: indexing off keeps the memories", VAULT, 'out["removedMemories"] = json!(forget(pool, &folder.name).await?);', 'out["removedMemories"] = json!(0);', H_REMOTE, "."),
    ("H: a removed folder keeps its memories", VAULT, "            let removed = if folder.index {\n                forget(pool, &folder.name).await?", "            let removed = if false {\n                forget(pool, &folder.name).await?", H_REMOTE, "."),
    ("H: a removed folder stays on the list", VAULT, "            let folder = list.remove(at.ok_or(\"no such folder\")?);\n            save(root, &list).map_err(|e| e.to_string())?;", "            let folder = list.remove(at.ok_or(\"no such folder\")?);", H_REMOTE, "."),
    ("H: a missing folder is listed as present", VAULT, '"exists": folder.path.is_dir(),', '"exists": true,', H_LIB, "."),
    ("H: any text counts as index on", VAULT, "        _ => Err(\"index must be true or false\".into()),", "        _ => Ok(true),", H_LIB, "."),
    ("H: anything truthy shows a folder as imported", VAULT_MODEL, "index: f.index === true,", "index: Boolean(f.index),", H_NODE, UI),
    ("H: a relative path passes the form", VAULT_MODEL, "return absolute ? null : 'Enter an absolute path, such as /srv/notes or C:\\\\notes.';", "return null;", H_NODE, UI),
    ("H: the same name in another case passes the form", VAULT_MODEL, "existing.some((f) => f.name.toLowerCase() === trimmed.toLowerCase())", "existing.some((f) => f.name === trimmed)", H_NODE, UI),
    ("H: removing an imported folder does not mention its memories", VAULT_MODEL, "    message: folder.index\n", "    message: !folder.index\n", H_NODE, UI),
    ("H: skipped files are left out of the summary", VAULT_MODEL, "    report.skipped > 0 ? `${report.skipped} skipped (too large or unreadable)` : '',\n", "", H_NODE, UI),
    # Slice L: four limits lifted (docs/specs/remote-admin-settings-rest/SPEC-L.md)
    ("L: the plugins tool takes any argument", PLUGINS, '        .find(|key| !matches!(key.as_str(), "action" | "name" | "session"))', "        .find(|_| false)", L_REMOTE, "."),
    ("L: the list hides what a plugin runs", PLUGINS, '                "runs": runs(&plugin.manifest),\n', "", L_REMOTE, "."),
    ("L: untrust trusts", PLUGINS, "    if trust {\n        ax_plugins::trust::trust_in(store, &plugin)", "    if true {\n        ax_plugins::trust::trust_in(store, &plugin)", L_REMOTE, "."),
    ("L: a change of trust is recorded as nothing", PLUGINS, '        event: if trust {\n            "plugin.trusted"\n        } else {\n            "plugin.untrusted"\n        },', '        event: "plugin.listed",', L_REMOTE, "."),
    ("L: the audit row of a trusted plugin does not say what runs", PLUGINS, 'details: json!({ "runs": runs(&plugin.manifest) }),', "details: json!({}),", L_REMOTE, "."),
    ("L: a refused trust is not recorded", SERVER, '                    "plugin.denied",', '                    "plugin.checked",', L_REMOTE, "."),
    ("L: the plugins tool is described as read-only", SERVER, '                        | "ax_vault_folders"\n                        | "ax_plugins"\n                        | "ax_server"\n                );\n            // ax_remember', '                        | "ax_vault_folders"\n                        | "ax_server"\n                );\n            // ax_remember', L_REMOTE, "."),
    ("L: a rename saves the name and moves nothing", TOOL, "    if changed.contains(&POLICY_DIR) {\n", "    if false {\n", LIB, "."),
    ("L: a failed move still saves the other values", TOOL, '            .map_err(|problem| format!("{POLICY_DIR} {problem}"))?;', "            .ok();", LIB, "."),
    ("L: any text is taken as the folder name", TOOL, 'let name = ax_policy::validate_agents_dir_name(text(key, value)?)\n                .map_err(|problem| format!("{key} {problem}"))?;', "let name = value.as_str().unwrap_or(\"x\").trim().to_string();", LIB, "."),
    ("L: publish runs while it is switched off", EXPORT, "            if !config.azdo_wiki.enabled {", "            if false {", L_REMOTE, "."),
    ("L: a dry run is recorded as a publication", EXPORT, "            if !report.dry_run {", "            if true {", L_REMOTE, "."),
    ("L: a git error shows the wiki remote", EXPORT, '.map_err(|message| scrub(&message, root).replace(&remote, "<wiki remote>"))?;', ".map_err(|message| scrub(&message, root))?;", L_REMOTE, "."),
    ("L: status says a remote is set when none is", EXPORT, '"remote": !config.azdo_wiki.remote.trim().is_empty(),', '"remote": true,', E_LIB, "."),
    ("L: any text counts as a dry run", EXPORT, '        Some(_) => Err(format!("{name} must be true or false")),', "        Some(_) => Ok(true),", L_REMOTE, "."),
    ("L: any credential stops the server", SERVER, "fn server_stop_allowed(\n    client: Option<&ax_global_db::access::ClientPrincipal>,\n    admin: bool,\n) -> bool {\n    client.is_none() && admin\n", "fn server_stop_allowed(\n    client: Option<&ax_global_db::access::ClientPrincipal>,\n    admin: bool,\n) -> bool {\n    client.is_none() || admin\n", L_REMOTE, "."),
    ("L: the server stops without the confirmation", SERVER, '                if args.get("confirm") != Some(&Value::Bool(true)) {', "                if false {", L_REMOTE, "."),
    ("L: the stop is not recorded", SERVER, '                    "server.stopped",', '                    "server.checked",', L_REMOTE, "."),
    ("L: the stop is answered and never happens", SERVER, "                if shutdown.send(true).is_err() {", "                if false {", L_REMOTE, "."),
    ("L: the question before trust hides what runs", PLUGINS_MODEL, "    message: `${what}: ${row.runs || '(its manifest names no command)'}`,", "    message: `${what}.`,", L_NODE, UI),
    ("L: saving the same folder name asks to move it", MODEL, "  if (to === from) return null;\n", "", L_NODE, UI),
    ("L: an empty folder name is not the default", MODEL, "  const to = next.trim() || '.agents';", "  const to = next.trim();", L_NODE, UI),
    ("L: anything truthy offers a publish", KNOWLEDGE_MODEL, "raw.wiki.enabled === true && raw.wiki.remote === true", "Boolean(raw.wiki.enabled) && Boolean(raw.wiki.remote)", L_NODE, UI),
    ("L: a preview is summed up as a publication", KNOWLEDGE_MODEL, "  if (result.dryRun) return `A publish would copy", "  if (false) return `A publish would copy", L_NODE, UI),
    ("L: anything truthy counts as stopping", f"{UI}/src/serverModel.ts", "raw.stopping === true", "Boolean(raw.stopping)", L_NODE, UI),
    ("L: the stop question leaves out the other projects", f"{UI}/src/serverModel.ts", "const scope = projects > 1 ?", "const scope = projects > 99 ?", L_NODE, UI),
    # Slice I: review of received rules and skills (docs/specs/remote-admin-settings-rest/SPEC-I.md)
    ("I: any credential decides on received rules", SERVER, "fn policy_review_allowed(\n    client: Option<&ax_global_db::access::ClientPrincipal>,\n    admin: bool,\n) -> bool {\n    client.is_none() && admin\n", "fn policy_review_allowed(\n    client: Option<&ax_global_db::access::ClientPrincipal>,\n    admin: bool,\n) -> bool {\n    client.is_none() || admin\n", I_REMOTE, "."),
    ("I: a refused review is not recorded", SERVER, '                    "policy.review_denied",', '                    "policy.review_checked",', I_REMOTE, "."),
    ("I: a decision on a text that changed goes through", REVIEW, '    if shown["incomingContent"].as_str() != Some(expected) {', "    if false {", I_REMOTE, "."),
    ("I: an approval ignores the active version", REVIEW, '        if shown["currentContent"].as_str() != current {', "        if false {", I_REMOTE, "."),
    ("I: reject approves", REVIEW, "    let decision = if approve {\n", "    let decision = if true {\n", I_REMOTE, "."),
    ("I: the queue carries the received texts", REVIEW, '            object.remove("incomingContent");\n', "", I_REMOTE, "."),
    ("I: an item names the path of its staged file", REVIEW, '        object.remove("path");\n', "", I_REMOTE, "."),
    ("I: unreadable staged files are hidden", REVIEW, '"invalid": invalid }))', '"invalid": Vec::<Value>::new() }))', I_REMOTE, "."),
    ("I: an approval is recorded as a rejection", REVIEW, "        event: if approve {\n", "        event: if !approve {\n", I_REMOTE, "."),
    ("I: a decision without the shown text is taken", REVIEW, '        .ok_or("expected_incoming is required: decide on the text that show returned")?;', '        .unwrap_or(shown["incomingContent"].as_str().unwrap_or(""));', I_REMOTE, "."),
    ("I: an approval does not send the active text", REVIEW_MODEL, "    ...(item.current === null ? {} : { expected_current: item.current }),\n", "", I_NODE, UI),
    ("I: an unknown effect is shown as new", REVIEW_MODEL, "(raw.effect as Effect) : 'unknown',", "(raw.effect as Effect) : 'new',", I_NODE, UI),
    ("I: an item without its text can be decided on", REVIEW_MODEL, "if (!row || !isRecord(raw) || typeof raw.incomingContent !== 'string') return null;", "if (!row || !isRecord(raw)) return null;", I_NODE, UI),
    ("I: rejecting a new item says the active version stays", REVIEW_MODEL, "item.current === null ? 'Nothing becomes active.' : 'The active version stays as it is.'", "item.current !== null ? 'Nothing becomes active.' : 'The active version stays as it is.'", I_NODE, UI),
    ("I: an unreadable file without an id is listed", REVIEW_MODEL, "    .filter((row) => text(row.id))\n    .map((row) => ({ kind: text(row.kind), id: text(row.id), error:", "    .map((row) => ({ kind: text(row.kind), id: text(row.id), error:", I_NODE, UI),
]

RAN_AND_FAILED = re.compile(r"test result: FAILED|^ℹ fail [1-9]", re.M)
RAN_AND_PASSED = re.compile(r"test result: ok\. [1-9]|^ℹ fail 0", re.M)


def run(command, cwd):
    done = subprocess.run(command, cwd=ROOT / cwd, capture_output=True, text=True)
    return done.returncode, done.stdout + done.stderr


def main():
    only = sys.argv[1] if len(sys.argv) > 1 else ""
    global MUTANTS
    MUTANTS = [m for m in MUTANTS if only in m[0]]
    if not MUTANTS:
        print(f"FAIL no mutant name contains {only!r}")
        return 1
    for command, cwd in {(tuple(m[4]), m[5]) for m in MUTANTS}:
        code, out = run(list(command), cwd)
        if code != 0 or not RAN_AND_PASSED.search(out):
            print(f"FAIL control: {' '.join(command)} does not pass on the unmodified source")
            print(out[-2000:])
            return 1
    print(f"control: {len({tuple(m[4]) for m in MUTANTS})} test commands pass unmodified")

    survivors = 0
    for name, file, old, new, command, cwd in MUTANTS:
        path = ROOT / file
        original = path.read_text(encoding="utf-8")
        if original.count(old) != 1:
            print(f"FAIL {name}: the text to mutate occurs {original.count(old)} times in {file}")
            return 1
        try:
            path.write_text(original.replace(old, new), encoding="utf-8")
            code, out = run(command, cwd)
        finally:
            path.write_text(original, encoding="utf-8")
        if path.read_text(encoding="utf-8") != original:
            print(f"FAIL {name}: {file} was not restored")
            return 1
        if code != 0 and RAN_AND_FAILED.search(out):
            print(f"killed    {name}")
        else:
            survivors += 1
            why = "the build failed, no test ran" if code != 0 else "every test passed"
            print(f"SURVIVED  {name} ({why})")
    print(f"{len(MUTANTS) - survivors}/{len(MUTANTS)} mutants killed")
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
