#!/usr/bin/env python3
"""Hand-written mutants for the remote admin settings (docs/specs/remote-admin-settings/SPEC.md).

    python3 tools/remote_admin_settings_mutants.py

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

LIB = ["cargo", "test", "-p", "ax-mcp", "--lib", "settings_tool"]
REMOTE = ["cargo", "test", "-p", "ax-mcp", "--test", "remote_admin"]
NODE = ["node", "--experimental-strip-types", "--test", "src/settingsModel.test.ts", "src/leaveGuard.test.ts", "src/pages.test.ts", "src/accessModel.test.ts"]
ACCESS_LIB = ["cargo", "test", "-p", "ax-mcp", "--lib", "access_tool"]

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
    ("settings are described as read-only", SERVER, '| "ax_policy_capture"\n                            | "ax_settings"', '| "ax_policy_capture"', REMOTE, "."),
    # Access (docs/specs/remote-admin-access/SPEC.md, slice A)
    ("anyone may give or change ownership", ACCESS, "if touches_owner && !actor.is_owner() {", "if false && touches_owner && !actor.is_owner() {", ACCESS_LIB, "."),
    ("a credential that is no member counts as an owner", ACCESS, "self.role == Some(MemberRole::Owner)", "self.role != Some(MemberRole::Admin)", ACCESS_LIB, "."),
    ("a caller may disable its own member", ACCESS, 'if status == "disabled" && actor.member_id.as_deref() == Some(id) {', 'if false && status == "disabled" && actor.member_id.as_deref() == Some(id) {', ACCESS_LIB, "."),
    ("a caller may revoke the client it is connected with", ACCESS, "if actor.client_id.as_deref() == Some(client_id) {", "if false && actor.client_id.as_deref() == Some(client_id) {", ACCESS_LIB, "."),
    ("members are managed without admin:team", ACCESS, 'a if a.starts_with("members.") => Some((TEAM, actor.team)),', 'a if a.starts_with("members.") => Some((TEAM, true)),', ACCESS_LIB, "."),
    ("tokens are managed without admin:clients", ACCESS, "Some((CLIENTS, actor.clients))", "Some((CLIENTS, true))", ACCESS_LIB, "."),
    ("a denial is not recorded as a denial", ACCESS, '"authorization.denied",\n            "scope",', '"authorization.checked",\n            "scope",', ACCESS_LIB, "."),
    ("a status change resets the roles", ACCESS, "access::update_member_roles(pool, id, &current.roles, status)", "access::update_member_roles(pool, id, &[MemberRole::Member], status)", ACCESS_LIB, "."),
    ("the tool is offered to every client token", ACCESS, "        self.team || self.clients || self.nodes\n", "        true\n", REMOTE, "."),
    ("the tool is offered without the admin grant", SERVER, "None => admin.then(|| crate::access_tool::Actor::project_admin(principal.id.clone())),", "None => Some(crate::access_tool::Actor::project_admin(principal.id.clone())),", REMOTE, "."),
    ("an owner's row is open to everyone", ACCESS_MODEL, "return !isOwner(member) || info.caller.role === 'owner';", "return true;", NODE, UI),
    ("a client may carry any scope", ACCESS_MODEL, "return info.roles.find((r) => r.id === member?.role)?.scopes ?? [];", "return info.scopes;", NODE, UI),
    ("the last owner can be removed", ACCESS_MODEL, "return isOwner(member) && member.active && !members.some(", "return false && isOwner(member) && member.active && !members.some(", NODE, UI),
    ("a member can be left without a role", ACCESS_MODEL, "if (next.length === 0) return [...current];", "", NODE, UI),
    ("every setting is sent, changed or not", MODEL, ".filter((key) => draft[key] !== server[key])", ".filter(() => true)", NODE, UI),
    ("a dependent row is always shown", MODEL, "return !def.when || draft[def.when.key] === def.when.equals;", "return true;", NODE, UI),
    ("a number outside the range passes the check", MODEL, "value < min || value > max", "value < min && value > max", NODE, UI),
    ("a clean page holds the navigation", GUARD, "if (!guard || guard.page !== from || !guard.dirty()) return false;", "if (!guard || guard.page !== from) return false;", NODE, UI),
    ("a page in the background holds navigation between other pages", GUARD, "if (!guard || guard.page !== from || !guard.dirty()) return false;", "if (!guard || !guard.dirty()) return false;", NODE, UI),
]

RAN_AND_FAILED = re.compile(r"test result: FAILED|^ℹ fail [1-9]", re.M)
RAN_AND_PASSED = re.compile(r"test result: ok\. [1-9]|^ℹ fail 0", re.M)


def run(command, cwd):
    done = subprocess.run(command, cwd=ROOT / cwd, capture_output=True, text=True)
    return done.returncode, done.stdout + done.stderr


def main():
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
