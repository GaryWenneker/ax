//! The relevance gate of an interactive preflight.
//!
//! Every block a preflight can send is scored against the prompt and the open
//! files ([`ax_policy::relevance`]). A block below the threshold is left out
//! and named once in a `Left out:` line with how to fetch it. A CRITICAL or
//! always-apply rule that has nothing to do with the prompt keeps a one-line
//! pointer instead of its body. What is kept is counted, so the reply carries
//! a noise figure: the share of its characters in blocks unrelated to the
//! prompt.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ax_policy::relevance::{self, Feedback, Item, Query, Score};
use ax_policy::types::{MatchResult, MatchedRule, MatchedSkill, PolicyRuleRow, PolicySkillRow};
use serde_json::{json, Value};

/// Non-critical rules a preflight sends with their bodies at most.
pub const MAX_PROMOTED_RULES: usize = 4;
/// CRITICAL rules a preflight sends with their bodies at most; the others
/// that relate less become pointers.
pub const MAX_CRITICAL_BODIES: usize = 12;
/// Rules or skills a preflight adds by relevance alone (not matched by a trigger).
pub const MAX_RELEVANCE_ADDS: usize = 8;
/// Turns older than this need a strong match to be sent.
pub const RECENT_TURN_MS: i64 = 14 * 24 * 3_600_000;

/// A block left out, with how to fetch it.
#[derive(Debug, Clone, PartialEq)]
pub struct LeftOut {
    pub name: String,
    pub fetch: String,
}

/// A rule kept as a pointer: id, level and title.
#[derive(Debug, Clone, PartialEq)]
pub struct Pointer {
    pub id: String,
    pub level: String,
    pub title: String,
    /// An always-apply rule: its title stays in the inject; other pointers
    /// are only named in the left-out line.
    pub always: bool,
}

/// What the gate decided for the policy.
#[derive(Debug, Clone)]
pub struct PolicySelection {
    /// Sent with bodies in the required block.
    pub required: MatchResult,
    /// Sent as optional blocks (the budget may drop them).
    pub optional: MatchResult,
    /// CRITICAL / always-apply rules and skills unrelated to the prompt.
    pub pointers: Vec<Pointer>,
}

#[derive(Debug, Clone, Default)]
pub struct Gate {
    pub query: Query,
    pub enabled: bool,
    feedback: Feedback,
    pub left_out: Vec<LeftOut>,
    /// Block name, characters, related to the prompt.
    pieces: Vec<(String, usize, bool)>,
    /// Blocks every reply carries whatever the prompt (the always-apply rule
    /// pointers): policy overhead, sized but never noise.
    overhead: Vec<(String, usize)>,
    /// Names of the blocks sent with content (for feedback).
    pub shown: BTreeSet<String>,
    /// Why each rule or skill was kept: `rule:<id>` → `words+topics`.
    pub reasons: Vec<(String, String)>,
    /// The prompt asks for a change (or names files): rules about how to change
    /// code go with it. A question gets their names only.
    pub change: bool,
    /// The prompt in lower case, for the `notWhen:` phrases of rules and skills.
    prompt_lc: String,
}

/// Words a question opens with, Dutch and English. A prompt that is a question
/// (and names no open files) gets rules about how to make a change by name
/// only: Preflight quality showed their bodies unused in question turns.
const QUESTION_WORDS: &[&str] = &[
    "wat", "wanneer", "welke", "welk", "waar", "waarom", "hoe", "wie", "waarmee", "waarvoor",
    "what", "when", "which", "where", "why", "how", "who", "whose",
];

/// A question also when it says "can you change", "kun je ... maken": a
/// request phrased as a question still asks for a change.
const CHANGE_WORDS: &[&str] = &[
    "maak",
    "maken",
    "bouw",
    "bouwen",
    "voeg",
    "toevoegen",
    "pas",
    "aanpassen",
    "fix",
    "fixen",
    "wijzig",
    "wijzigen",
    "verander",
    "schrijf",
    "schrijven",
    "verwijder",
    "verwijderen",
    "implementeer",
    "refactor",
    "herstel",
    "repareer",
    "verbeter",
    "add",
    "make",
    "change",
    "write",
    "remove",
    "delete",
    "implement",
    "rename",
    "create",
    "edit",
    "polish",
];

/// Whether `prompt` asks for a change rather than an answer: anything that is
/// not a plain question (one ending in `?` or opening with a question word)
/// without a verb of change.
pub fn asks_for_change(prompt: &str) -> bool {
    let lower = prompt.trim().to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let question =
        lower.ends_with('?') || words.first().is_some_and(|w| QUESTION_WORDS.contains(w));
    !question || words.iter().any(|w| CHANGE_WORDS.contains(w))
}

fn empty_result() -> MatchResult {
    MatchResult {
        rules: Vec::new(),
        skills: Vec::new(),
        inject: String::new(),
    }
}

/// The first `# ` heading of a body, or its first line.
pub fn title_of(body: &str) -> String {
    let line = body
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("# "))
        .or_else(|| body.lines().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or("");
    let line = line.trim_start_matches('#').trim();
    ax_utils::truncate_chars(line, 90, "…")
}

impl Gate {
    pub fn new(prompt: &str, files: &[String], feedback: Feedback, enabled: bool) -> Self {
        Self {
            query: Query::new(prompt, files),
            enabled,
            feedback,
            // A question about a rule needs the rules it is about (round 15, H2).
            change: asks_for_change(prompt)
                || crate::tools::asks_about_rules(prompt)
                || !files.is_empty(),
            prompt_lc: prompt.to_lowercase(),
            ..Self::default()
        }
    }

    /// The score of `item`, weighted by what agents of this project used.
    pub fn score(&self, key: &str, item: &Item<'_>) -> Score {
        let mut s = relevance::score(&self.query, item);
        if !self.query.is_empty() {
            s.score = (s.score * self.feedback.weight(key)).min(1.0);
        }
        s
    }

    fn related(&self, key: &str, item: &Item<'_>) -> bool {
        !self.enabled || self.score(key, item).related()
    }

    /// Count a block that is sent; `related` false makes its characters noise.
    pub fn count(&mut self, name: &str, chars: usize, related: bool) {
        if chars > 0 {
            self.pieces.push((name.to_string(), chars, related));
        }
        if related {
            self.shown.insert(name.to_string());
        }
    }

    /// Count a block that goes with every reply whatever the prompt (the
    /// `<ax_policy_refs>` pointers of always-apply rules). It is policy
    /// overhead: in the size, never in the noise.
    pub fn count_overhead(&mut self, name: &str, chars: usize) {
        if chars > 0 {
            self.overhead.push((name.to_string(), chars));
        }
    }

    pub fn leave_out(&mut self, name: impl Into<String>, fetch: impl Into<String>) {
        let name = name.into();
        if !self.left_out.iter().any(|l| l.name == name) {
            self.left_out.push(LeftOut {
                name,
                fetch: fetch.into(),
            });
        }
    }

    /// Keep a text section when it relates to the prompt; otherwise name it
    /// in the left-out line. `labels` are its name-like parts (titles, tags).
    pub fn keep(&mut self, name: &str, labels: &[&str], text: &str, fetch: &str) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        let item = Item {
            name,
            labels: labels.to_vec(),
            text,
            ..Item::default()
        };
        if self.related(name, &item) {
            self.count(name, text.len(), true);
            true
        } else {
            self.leave_out(name, fetch);
            false
        }
    }

    /// Keep the entry lines (`- …`) of a list block that relate to the
    /// prompt; header and closing lines stay. `None` (and a left-out entry)
    /// when no entry is left.
    pub fn filter_lines(&mut self, name: &str, text: &str, fetch: &str) -> Option<String> {
        self.filter_lines_at(name, text, fetch, relevance::THRESHOLD)
    }

    /// [`Gate::filter_lines`] with the score an entry needs to stay.
    pub fn filter_lines_at(
        &mut self,
        name: &str,
        text: &str,
        fetch: &str,
        min: f32,
    ) -> Option<String> {
        if !self.enabled {
            return Some(text.to_string());
        }
        // Per `## ` section: its heading and prose stay only with a kept entry
        // (round 19: empty "## decisions" and a section's intro went along).
        let mut kept: Vec<&str> = Vec::new();
        let mut head: Vec<&str> = Vec::new();
        let mut head_out = true;
        let mut entries = 0usize;
        for line in text.lines() {
            let trimmed = line.trim_start();
            if line.starts_with("## ") {
                head = vec![line];
                head_out = false;
                continue;
            }
            if !trimmed.starts_with("- ") {
                if head_out {
                    if !line.trim().is_empty() || kept.last().is_some_and(|l| !l.trim().is_empty())
                    {
                        kept.push(line);
                    }
                } else {
                    head.push(line);
                }
                continue;
            }
            let item = Item {
                labels: vec![trimmed],
                ..Item::default()
            };
            if self.score(name, &item).score >= min {
                if !head_out {
                    if kept.last().is_some_and(|l| !l.trim().is_empty()) {
                        kept.push("");
                    }
                    kept.extend(head.drain(..).filter(|l| !l.trim().is_empty()));
                    head_out = true;
                }
                kept.push(line);
                entries += 1;
            }
        }
        if entries == 0 {
            self.leave_out(name, fetch);
            return None;
        }
        let out = kept.join("\n");
        self.count(name, out.len(), true);
        Some(out)
    }

    /// A rule body cut to what the prompt concerns: the part before the first
    /// `## ` heading always stays (title and the rule itself); a later section
    /// stays when it relates to the prompt, the others are named in one line.
    /// Preflight quality scored most sections of long rules unused.
    pub fn trim_body(&self, id: &str, body: &str) -> String {
        let mut sections: Vec<(Option<String>, String)> = vec![(None, String::new())];
        let mut fence = false;
        for line in body.lines() {
            if line.trim_start().starts_with("```") {
                fence = !fence;
            }
            if !fence && line.starts_with("## ") {
                sections.push((Some(line[3..].trim().to_string()), String::new()));
            }
            let last = sections.last_mut().expect("one section");
            last.1.push_str(line);
            last.1.push('\n');
        }
        if sections.len() <= 2 {
            return body.to_string();
        }
        let mut out = String::new();
        let mut left = Vec::new();
        for (heading, text) in &sections {
            let keep = match heading {
                None => true,
                Some(h) => {
                    // Not the rule's id: every section would share it.
                    let item = Item {
                        labels: vec![h.as_str()],
                        text,
                        ..Item::default()
                    };
                    relevance::score(&self.query, &item).related()
                }
            };
            if keep {
                out.push_str(text);
            } else if let Some(h) = heading {
                left.push(h.clone());
            }
        }
        if !left.is_empty() {
            out.push_str(&format!(
                "\n(Also in this rule: {}. `ax_rules name={id}` shows them.)\n",
                left.join("; ")
            ));
        }
        out
    }

    /// Choose what of the policy is sent with bodies, as optional blocks, as
    /// pointers or not at all. Rules and skills the prompt relates to but no
    /// trigger matched are added (at most [`MAX_RELEVANCE_ADDS`]). At most
    /// [`MAX_CRITICAL_BODIES`] CRITICAL bodies and [`MAX_PROMOTED_RULES`]
    /// other rule bodies go out, the closest first; the rest of the CRITICAL
    /// ones become pointers.
    pub fn select_policy(
        &mut self,
        result: &MatchResult,
        rule_rows: &[PolicyRuleRow],
        skill_rows: &[PolicySkillRow],
    ) -> PolicySelection {
        let critical = |r: &MatchedRule| r.always_apply || r.level.eq_ignore_ascii_case("CRITICAL");
        if !self.enabled {
            let (required_rules, optional_rules): (Vec<_>, Vec<_>) =
                result.rules.iter().cloned().partition(|r| critical(r));
            let (required_skills, optional_skills): (Vec<_>, Vec<_>) =
                result.skills.iter().cloned().partition(|s| s.always_apply);
            return PolicySelection {
                required: MatchResult {
                    rules: required_rules,
                    skills: required_skills,
                    inject: String::new(),
                },
                optional: MatchResult {
                    rules: optional_rules,
                    skills: optional_skills,
                    inject: String::new(),
                },
                pointers: Vec::new(),
            };
        }
        let prompt_lc = self.prompt_lc.clone();
        let mut sel = PolicySelection {
            required: empty_result(),
            optional: empty_result(),
            pointers: Vec::new(),
        };
        let rule_score = |gate: &Gate, row: Option<&PolicyRuleRow>, id: &str, body: &str| {
            let title = title_of(body);
            let (tags, triggers): (Vec<&str>, Vec<&str>) = match row {
                Some(row) => (
                    row.tags.iter().map(String::as_str).collect(),
                    row.triggers.iter().map(String::as_str).collect(),
                ),
                None => (Vec::new(), Vec::new()),
            };
            let mut labels = triggers;
            labels.push(&title);
            gate.score(
                &format!("rule:{id}"),
                &Item {
                    name: id,
                    categories: tags,
                    labels,
                    text: body,
                },
            )
        };
        let mut scored: Vec<(f32, MatchedRule)> = Vec::new();
        for m in &result.rules {
            let row = rule_rows.iter().find(|r| r.id == m.id);
            let s = rule_score(self, row, &m.id, &m.body);
            let glob_hit = m.reason.contains("glob:");
            // The emoji rule is about the answer itself, whatever the prompt.
            let every_answer = m.id == ax_policy::emoji::RULE_ID;
            if s.related() || glob_hit || every_answer {
                self.reasons.push((
                    format!("rule:{}", m.id),
                    if glob_hit {
                        "glob".into()
                    } else if every_answer {
                        "every answer".into()
                    } else {
                        s.reason()
                    },
                ));
            }
            scored.push((
                if glob_hit || every_answer {
                    1.0
                } else {
                    s.score
                },
                m.clone(),
            ));
        }
        // Rules no trigger matched but the prompt is about.
        let mut added: Vec<(f32, MatchedRule)> = Vec::new();
        for row in rule_rows {
            if !row.enabled
                || !ax_policy::matcher::is_approved_status(&row.status)
                || result.rules.iter().any(|r| r.id == row.id)
                || ax_policy::matcher::excluded_by_not_when(&row.properties, &prompt_lc).is_some()
            {
                continue;
            }
            let s = rule_score(self, Some(row), &row.id, &row.body);
            if s.related() {
                added.push((
                    s.score,
                    MatchedRule {
                        id: row.id.clone(),
                        level: row.level.clone(),
                        score: (s.score * 100.0) as i32,
                        reason: format!("relevance:{}", s.reason()),
                        always_apply: false,
                        body: row.body.clone(),
                        properties: row.properties.clone(),
                    },
                ));
            }
        }
        added.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
        added.truncate(MAX_RELEVANCE_ADDS);
        for (_, rule) in &added {
            let reason = rule.reason.trim_start_matches("relevance:").to_string();
            self.reasons.push((format!("rule:{}", rule.id), reason));
        }
        scored.extend(added);
        // Critical first, then by score, so the closest rules get the bodies.
        scored.sort_by(|a, b| {
            critical(&b.1)
                .cmp(&critical(&a.1))
                .then(b.0.total_cmp(&a.0))
                .then(a.1.id.cmp(&b.1.id))
        });
        let (mut critical_bodies, mut promoted) = (0usize, 0usize);
        for (score, rule) in scored {
            // A question: a rule about how to make a change goes by name only
            // (a glob or every-answer rule scores 1.0 and stays).
            // A question: only the rule about the answer itself keeps its body;
            // every other rule, always-apply and glob ones too, goes by name
            // (Preflight quality: unused in question turns).
            if !self.change && rule.id != ax_policy::emoji::RULE_ID {
                if rule.always_apply {
                    sel.pointers.push(Pointer {
                        title: title_of(&rule.body),
                        always: true,
                        id: rule.id,
                        level: rule.level,
                    });
                    continue;
                }
                let fetch = format!("ax_rules name={}", rule.id);
                self.leave_out(format!("rule {}", rule.id), fetch);
                continue;
            }
            let related = score >= relevance::THRESHOLD;
            match (related, critical(&rule)) {
                (true, true) if critical_bodies < MAX_CRITICAL_BODIES => {
                    critical_bodies += 1;
                    sel.required.rules.push(rule);
                }
                (true, false) if promoted < MAX_PROMOTED_RULES => {
                    promoted += 1;
                    sel.required.rules.push(rule);
                }
                (true, false) => sel.optional.rules.push(rule),
                (_, true) => sel.pointers.push(Pointer {
                    title: title_of(&rule.body),
                    always: rule.always_apply,
                    id: rule.id,
                    level: rule.level,
                }),
                (false, false) => {
                    let fetch = format!("ax_rules name={}", rule.id);
                    self.leave_out(format!("rule {}", rule.id), fetch);
                }
            }
        }
        // Skills.
        let skill_score = |gate: &Gate, row: Option<&PolicySkillRow>, name: &str, text: &str| {
            let (tags, triggers): (Vec<&str>, Vec<&str>) = match row {
                Some(row) => (
                    row.tags.iter().map(String::as_str).collect(),
                    row.triggers.iter().map(String::as_str).collect(),
                ),
                None => (Vec::new(), Vec::new()),
            };
            gate.score(
                &format!("skill:{name}"),
                &Item {
                    name,
                    categories: tags,
                    labels: triggers,
                    text,
                },
            )
        };
        for s in &result.skills {
            let row = skill_rows.iter().find(|r| r.name == s.name);
            let text = format!("{}\n{}", s.description, s.body);
            let score = skill_score(self, row, &s.name, &text);
            let related = score.related();
            if related {
                self.reasons
                    .push((format!("skill:{}", s.name), score.reason()));
            }
            match (related, s.always_apply) {
                (true, true) => sel.required.skills.push(s.clone()),
                (true, false) => sel.optional.skills.push(s.clone()),
                (false, true) => sel.pointers.push(Pointer {
                    id: s.name.clone(),
                    level: "skill".into(),
                    title: ax_utils::truncate_chars(&s.description, 90, "…"),
                    always: s.always_apply,
                }),
                (false, false) => {
                    self.leave_out(
                        format!("skill {}", s.name),
                        format!("ax_skill name={}", s.name),
                    );
                }
            }
        }
        // Skills the prompt is about by name, tags or triggers (not by text alone).
        let mut extra: Vec<(f32, MatchedSkill, String)> = Vec::new();
        for row in skill_rows {
            if !row.enabled
                || !ax_policy::matcher::is_approved_status(&row.status)
                || result.skills.iter().any(|s| s.name == row.name)
                || ax_policy::matcher::excluded_by_not_when(&row.properties, &prompt_lc).is_some()
            {
                continue;
            }
            let s = skill_score(self, Some(row), &row.name, "");
            if s.score >= 0.6 {
                extra.push((
                    s.score,
                    MatchedSkill {
                        name: row.name.clone(),
                        score: (s.score * 100.0) as i32,
                        reason: format!("relevance:{}", s.reason()),
                        description: row.description.clone(),
                        body: row.body.clone(),
                        always_apply: false,
                        properties: row.properties.clone(),
                    },
                    s.reason(),
                ));
            }
        }
        extra.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.name.cmp(&b.1.name)));
        for (_, skill, reason) in extra.into_iter().take(2) {
            self.reasons.push((format!("skill:{}", skill.name), reason));
            sel.optional.skills.push(skill);
        }
        for rule in sel.required.rules.iter_mut() {
            if rule.id != ax_policy::emoji::RULE_ID {
                rule.body = self.trim_body(&rule.id, &rule.body);
            }
        }
        sel
    }

    /// The pointer list for CRITICAL rules the prompt is not about.
    pub fn pointer_block(pointers: &[Pointer]) -> String {
        if pointers.is_empty() {
            return String::new();
        }
        let mut out = String::from(
            "<ax_policy_refs note=\"Still apply, not about this prompt. Body: ax_rules name=<id>.\">\n",
        );
        // Id and title, without the level: the titled list with levels was
        // 73% noise by an independent judge (2026-12-20); the title stays
        // because a short always-apply rule is its title.
        for p in pointers {
            out.push_str(&format!(
                "- {}: {}\n",
                p.id,
                ax_utils::truncate_chars(&p.title, 60, "…")
            ));
        }
        out.push_str("</ax_policy_refs>\n");
        out
    }

    /// One line naming every block left out, with how to fetch it.
    pub fn left_out_line(&self) -> String {
        if self.left_out.is_empty() {
            return String::new();
        }
        let items: Vec<String> = self
            .left_out
            .iter()
            .map(|l| format!("{} ({})", l.name, l.fetch))
            .collect();
        format!(
            "<ax_left_out>Left out as unrelated to this prompt: {}.</ax_left_out>",
            items.join("; ")
        )
    }

    /// The noise of a reply of `total_chars`: characters of sent blocks
    /// unrelated to the prompt, and their share. Policy overhead (the rule
    /// pointers) is reported apart and is not noise.
    pub fn noise(&self, total_chars: usize) -> Value {
        let noise: usize = self
            .pieces
            .iter()
            .filter(|(_, _, related)| !related)
            .map(|(_, chars, _)| chars)
            .sum();
        let total = total_chars.max(1);
        let ratio = (noise as f64 / total as f64).min(1.0);
        let overhead: usize = self.overhead.iter().map(|(_, chars)| chars).sum();
        json!({
            "ratio": (ratio * 1000.0).round() / 1000.0,
            "noiseChars": noise,
            "totalChars": total_chars,
            "overheadChars": overhead,
            "overheadBlocks": self.overhead.iter().map(|o| o.0.clone()).collect::<Vec<_>>(),
            "noiseBlocks": self.pieces.iter().filter(|p| !p.2).map(|p| p.0.clone()).collect::<Vec<_>>(),
            "leftOut": self.left_out.iter().map(|l| l.name.clone()).collect::<Vec<_>>(),
        })
    }
}

/// Whether the relevance gate is on for the project: on unless the project's
/// `ax.json` says `"preflight": { "relevanceGate": false }` or the
/// environment sets `AX_PREFLIGHT_GATE=0`.
pub fn gate_enabled(root: &Path) -> bool {
    if std::env::var("AX_PREFLIGHT_GATE").is_ok_and(|v| v.trim() == "0") {
        return false;
    }
    std::fs::read(root.join("ax.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
        .and_then(|v| {
            v.pointer("/preflight/relevanceGate")
                .and_then(Value::as_bool)
        })
        .unwrap_or(true)
}

/// An approved spec under `docs/specs/<id>/SPEC.md` that concerns the prompt.
#[derive(Debug, Clone, PartialEq)]
pub struct SpecHit {
    pub id: String,
    pub path: String,
    pub title: String,
    pub goal: String,
    pub score: f32,
    /// `rule:<id>` when a sent rule names the spec, else `topic`.
    pub via: String,
}

struct SpecHead {
    id: String,
    path: String,
    title: String,
    goal: String,
    labels: String,
}

/// Whether a spec's status line (or frontmatter) says it is approved.
pub fn spec_is_approved(head: &str) -> bool {
    for line in head.lines().take(40) {
        let lower = line.trim().to_ascii_lowercase();
        if lower.starts_with("status:") {
            let status = lower.trim_start_matches("status:").replace('*', "");
            let status = status.trim();
            return status.contains("approved")
                && !status.contains("not approved")
                && !status.starts_with("draft");
        }
    }
    false
}

fn read_spec_head(root: &Path, id: &str) -> Option<SpecHead> {
    use std::io::Read;
    let rel = format!("docs/specs/{id}/SPEC.md");
    let mut file = std::fs::File::open(root.join(&rel)).ok()?;
    let mut buf = vec![0u8; 8192];
    let n = file.read(&mut buf).ok()?;
    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
    if !spec_is_approved(&head) {
        return None;
    }
    let title = head
        .lines()
        .find(|l| l.starts_with("# "))
        .map(|l| {
            l.trim_start_matches("# ")
                .trim_start_matches("SPEC:")
                .trim()
                .to_string()
        })
        .unwrap_or_else(|| id.to_string());
    let mut goal = String::new();
    let mut in_goal = false;
    for line in head.lines() {
        if line.starts_with("## ") {
            if in_goal {
                break;
            }
            in_goal = line.to_ascii_lowercase().contains("goal");
            continue;
        }
        if in_goal && !line.trim().is_empty() {
            goal.push_str(line.trim());
            goal.push(' ');
        }
    }
    let scope = head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("scope:"))
        .unwrap_or("");
    let scenarios: Vec<&str> = head
        .lines()
        .filter(|l| l.trim_start().starts_with("Scenario"))
        .collect();
    // The scope line often names what a spec does *not* change ("no server,
    // MCP or Rust change"), so it only counts as text, like the goal.
    let labels = format!("{title}\n{}", scenarios.join("\n"));
    Some(SpecHead {
        id: id.to_string(),
        path: rel,
        title,
        goal: format!(
            "{} {}",
            goal.trim(),
            scope
                .trim_start_matches(|c: char| c != ':')
                .trim_start_matches(':')
                .trim()
        ),
        labels,
    })
}

/// Approved specs for this prompt: every spec a sent rule names
/// (`docs/specs/<id>/SPEC.md` in its body), then at most `topic_limit` specs
/// whose title, goal, scope and scenarios are closest to the prompt.
pub fn matching_specs(
    root: &Path,
    gate: &Gate,
    rule_bodies: &[(String, String)],
    topic_limit: usize,
) -> Vec<SpecHit> {
    let mut hits: Vec<SpecHit> = Vec::new();
    for (rule, body) in rule_bodies {
        let mut rest = body.as_str();
        while let Some(at) = rest.find("docs/specs/") {
            let tail = &rest[at + "docs/specs/".len()..];
            let id: String = tail
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            rest = tail;
            if id.is_empty() || hits.iter().any(|h| h.id == id) {
                continue;
            }
            if let Some(head) = read_spec_head(root, &id) {
                // Named by a sent rule, and the prompt still touches it.
                let item = Item {
                    name: &head.id,
                    labels: vec![head.labels.as_str()],
                    text: &head.goal,
                    ..Item::default()
                };
                let s = gate.score(&format!("spec:{}", head.id), &item);
                if gate.enabled && s.words.is_empty() && s.topics.is_empty() {
                    continue;
                }
                hits.push(SpecHit {
                    id: head.id,
                    path: head.path,
                    title: head.title,
                    goal: head.goal,
                    score: 1.0,
                    via: rule.clone(),
                });
            }
        }
    }
    if !gate.enabled || topic_limit == 0 {
        return hits;
    }
    let Ok(dir) = std::fs::read_dir(root.join("docs").join("specs")) else {
        return hits;
    };
    let mut ranked: Vec<(f32, usize, SpecHead, String)> = Vec::new();
    for entry in dir.flatten() {
        let id = entry.file_name().to_string_lossy().into_owned();
        if hits.iter().any(|h| h.id == id) {
            continue;
        }
        let Some(head) = read_spec_head(root, &id) else {
            continue;
        };
        let item = Item {
            name: &head.id,
            labels: vec![head.labels.as_str()],
            text: &head.goal,
            ..Item::default()
        };
        let s = gate.score(&format!("spec:{}", head.id), &item);
        // A spec needs two prompt words in its title, scope or scenarios: one
        // shared word ("admin") is true of too many specs.
        if s.related() && s.words.len() >= 2 && !s.topics.is_empty() {
            let words = relevance::words(&format!("{} {}", head.labels, head.goal));
            let shared = gate.query.words.intersection(&words).count();
            ranked.push((s.score, shared, head, s.reason()));
        }
    }
    ranked.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then(b.0.total_cmp(&a.0))
            .then(a.2.id.cmp(&b.2.id))
    });
    // One by topic when a rule already named a spec, else `topic_limit`.
    let limit = if hits.is_empty() { topic_limit } else { 1 };
    for (score, _, head, reason) in ranked.into_iter().take(limit) {
        hits.push(SpecHit {
            id: head.id,
            path: head.path,
            title: head.title,
            goal: head.goal,
            score,
            via: format!("topic:{reason}"),
        });
    }
    hits
}

/// "Earlier on this topic": the approved specs this work touches, with when
/// and by whom they were approved (from their Vault decision), a short
/// summary and where to read each one.
pub fn earlier_block(hits: &[SpecHit], decisions: &[Option<ax_memory::MemoryRow>]) -> String {
    if hits.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "<ax_earlier note=\"Earlier on this topic: what was decided before. Follow it instead of designing from scratch; ask the user when the work seems to need something else. More: ax_history / ax_recall with the topic, ax_specs action=get.\">\n",
    );
    for (i, h) in hits.iter().enumerate() {
        let goal = ax_utils::truncate_chars(&h.goal, 220, "…");
        let decided = decisions
            .get(i)
            .and_then(Option::as_ref)
            .map(|m| {
                let when = m
                    .tags
                    .iter()
                    .find_map(|t| t.strip_prefix("approved:"))
                    .map(|d| format!("approved {d}"))
                    .unwrap_or_else(|| "approved".into());
                format!("{when}; Vault decision {}", &m.id[..m.id.len().min(8)])
            })
            .unwrap_or_else(|| "approved".into());
        out.push_str(&format!(
            "- spec {} ({decided}): {}. {} Read {}\n",
            h.id, h.title, goal, h.path
        ));
    }
    out.push_str("</ax_earlier>\n");
    out
}

fn feedback_path(root: &Path) -> PathBuf {
    root.join(".ax").join("preflight-feedback.json")
}

/// The project's block feedback (see [`Feedback`]).
pub fn load_feedback(root: &Path) -> Feedback {
    std::fs::read(feedback_path(root))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

/// Record that `shown` blocks were sent and `used` blocks were used.
///
/// Only a caller that reports what it used (`used`) gives evidence: without
/// that report nothing is recorded, so blocks are never demoted just because
/// agents do not send feedback.
pub fn record_feedback(root: &Path, shown: &[String], used: &[String]) {
    if !root.join(".ax").is_dir() || used.is_empty() {
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let _ = ax_utils::update_locked(&feedback_path(root), |raw| {
        let mut fb: Feedback = raw
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        fb.record(shown, used, now);
        serde_json::to_vec(&fb)
            .map(Some)
            .map_err(|e| std::io::Error::other(e.to_string()))
    });
}

/// The block names an agent says it used: `used` as an array or a comma list.
pub fn used_arg(params: &Value) -> Vec<String> {
    match params.get("used") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(list)) => list
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether a turn row is recent enough, or close enough to the prompt, to send.
pub fn turn_is_current(created_at: i64, score: f32, now_ms: i64) -> bool {
    let created_ms = if created_at < 100_000_000_000 {
        created_at * 1000
    } else {
        created_at
    };
    now_ms - created_ms <= RECENT_TURN_MS || score >= 0.65
}

/// The policy text for a prompt hook: the same choice preflight makes (bodies
/// of the rules the prompt concerns, names of the rest in one line), so an
/// agent that never calls preflight does not get every always-apply rule in
/// full on each prompt (Preflight quality: tens of KB unused per turn).
pub async fn hook_policy(
    ax: &ax_core::Ax,
    prompt: &str,
    files: &[String],
    result: &MatchResult,
) -> String {
    if !gate_enabled(ax.project_root()) || prompt.trim().is_empty() {
        return result.inject.clone();
    }
    let rows = ax.policy_rows().await.ok();
    let (rule_rows, skill_rows) = rows
        .as_ref()
        .map(|(r, k)| (r.as_slice(), k.as_slice()))
        .unwrap_or((&[], &[]));
    let mut gate = Gate::new(prompt, files, load_feedback(ax.project_root()), true);
    let sel = gate.select_policy(result, rule_rows, skill_rows);
    for p in &sel.pointers {
        gate.leave_out(format!("rule {}", p.id), format!("ax_rules name={}", p.id));
    }
    for r in &sel.optional.rules {
        gate.leave_out(format!("rule {}", r.id), format!("ax_rules name={}", r.id));
    }
    for s in &sel.optional.skills {
        gate.leave_out(
            format!("skill {}", s.name),
            format!("ax_skill name={}", s.name),
        );
    }
    let mut out = String::new();
    if !sel.required.rules.is_empty() || !sel.required.skills.is_empty() {
        out.push_str(&ax_policy::format_inject_block(
            &sel.required.rules,
            &sel.required.skills,
            usize::MAX,
        ));
    }
    out.push_str(&gate.left_out_line());
    out
}

/// [`learn_from_quality`] once at a time per process, off the request path.
pub fn spawn_learn(root: &Path) {
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if RUNNING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let root = root.to_path_buf();
    tokio::spawn(async move {
        learn_from_quality(&root).await;
        RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
    });
}

fn learned_path(root: &Path) -> PathBuf {
    root.join(".ax").join("preflight-feedback-learned.json")
}

/// Calls looked at per preflight: each one reads its turn's transcript.
const LEARN_PER_CALL: usize = 8;

/// Feed what Preflight quality saw into the gate's weights: for each scored
/// preflight of this project (hook or MCP) since the last one learned from,
/// every rule, skill and memory it sent counts as shown, and the ones the turn
/// used (by the agent's own transcript) as used. A block sent turn after turn
/// and never used drops below the threshold; one that is used rises.
pub async fn learn_from_quality(root: &Path) {
    if !root.join(".ax").is_dir() {
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let last: i64 = std::fs::read_to_string(learned_path(root))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let project = root.display().to_string();
    let since = now - 14 * 24 * 3_600_000;
    let Ok(rows) = ax_usage::preflight_quality::quality_rows_since(&project, since, 400).await
    else {
        return;
    };
    // Oldest first; a turn still running (under two minutes old) waits.
    let mut new: Vec<_> = rows
        .into_iter()
        .filter(|r| r.id > last && r.at < now - 120_000)
        .collect();
    new.sort_by_key(|r| r.id);
    // The first time: start from the newest calls, not two weeks back.
    if last == 0 && new.len() > 60 {
        new.drain(..new.len() - 60);
    }
    new.truncate(LEARN_PER_CALL);
    let Some(newest) = new.last().map(|r| r.id) else {
        return;
    };
    let mut fb = load_feedback(root);
    for row in &new {
        if !row.quality.observed || row.quality.evidence != "transcript" {
            continue;
        }
        let Ok(Some(detail)) = ax_usage::preflight_quality::quality_call(&project, row.id).await
        else {
            continue;
        };
        let key = |v: &ax_usage::preflight_quality::ItemVerdict| match v.kind.as_str() {
            "rule" | "ref" => Some(format!("rule:{}", v.id)),
            "skill" => Some(format!("skill:{}", v.id)),
            "memory" => Some(format!("memory:{}", v.id)),
            _ => None,
        };
        let shown: Vec<String> = detail
            .injected
            .iter()
            .filter(|v| v.scored)
            .filter_map(key)
            .collect();
        let used: Vec<String> = detail
            .injected
            .iter()
            .filter(|v| v.scored && v.used)
            .filter_map(key)
            .collect();
        fb.record(&shown, &used, now);
    }
    let _ = ax_utils::update_locked(&feedback_path(root), |_| {
        serde_json::to_vec(&fb)
            .map(Some)
            .map_err(|e| std::io::Error::other(e.to_string()))
    });
    let _ = std::fs::write(learned_path(root), newest.to_string());
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_rule_body_keeps_its_core_and_the_sections_the_prompt_is_about() {
        let gate = super::Gate::new(
            "fix the release workflow for windows",
            &[],
            super::Feedback::default(),
            true,
        );
        let body = "# Release rules\n\nAlways sign.\n\n## Windows release\nUse the windows runner for release builds.\n\n## Screenshots\nDark mode pictures only.\n";
        let out = gate.trim_body("release", body);
        assert!(out.contains("Always sign."), "{out}");
        assert!(out.contains("windows runner"), "{out}");
        assert!(!out.contains("Dark mode pictures"), "{out}");
        assert!(out.contains("Also in this rule: Screenshots"), "{out}");
    }

    #[test]
    fn only_a_plain_question_is_no_change() {
        use super::asks_for_change;
        assert!(!asks_for_change("Wat deed commit c80055961 in ax?"));
        assert!(!asks_for_change(
            "Welke regel heb ik ingesteld voor screenshots"
        ));
        assert!(asks_for_change("start"));
        assert!(asks_for_change("admin polish: budgets page layout"));
        assert!(asks_for_change("Kun je de usage-pagina aanpassen?"));
    }

    use super::*;

    fn rule_row(
        id: &str,
        level: &str,
        always: bool,
        tags: &[&str],
        triggers: &[&str],
    ) -> PolicyRuleRow {
        serde_json::from_value(json!({
            "id": id, "level": level, "alwaysApply": always, "globs": [],
            "triggers": triggers, "tags": tags, "priority": 50,
            "body": format!("# {id} title\n\nbody of {id}"), "sourcePath": ""
        }))
        .unwrap()
    }

    fn matched(row: &PolicyRuleRow) -> MatchedRule {
        MatchedRule {
            id: row.id.clone(),
            level: row.level.clone(),
            score: 100,
            reason: "alwaysApply".into(),
            always_apply: row.always_apply,
            body: row.body.clone(),
            properties: Default::default(),
        }
    }

    #[test]
    fn rule_pointers_are_overhead_not_noise() {
        let mut gate = Gate::default();
        gate.count("policy", 0, true);
        gate.count_overhead("policy_refs", 1_100);
        gate.count("memories", 300, false);
        let n = gate.noise(2_000);
        assert_eq!(n["noiseChars"], 300);
        assert_eq!(n["overheadChars"], 1_100);
        assert_eq!(n["ratio"], 0.15);
        assert_eq!(n["noiseBlocks"], json!(["memories"]));
        assert_eq!(n["overheadBlocks"], json!(["policy_refs"]));
        // A reply that is only pointers and protocol lines has no noise.
        let mut only = Gate::default();
        only.count_overhead("policy_refs", 1_100);
        assert_eq!(only.noise(2_168)["ratio"], 0.0);
    }

    #[test]
    fn unrelated_critical_rules_become_pointers_and_related_ones_keep_bodies() {
        let rows = vec![
            rule_row("utf8-no-bom", "CRITICAL", true, &["utf8", "encoding"], &[]),
            rule_row(
                "wcag-contrast",
                "CRITICAL",
                true,
                &["a11y", "wcag"],
                &["contrast"],
            ),
            rule_row(
                "first-row-open",
                "WARNING",
                false,
                &["ax-admin", "ui", "lists"],
                &["admin", "page"],
            ),
            rule_row("java-tests", "WARNING", false, &["java"], &["java"]),
        ];
        let result = MatchResult {
            rules: vec![matched(&rows[0]), matched(&rows[1])],
            skills: vec![],
            inject: String::new(),
        };
        let mut gate = Gate::new(
            "admin polish: budgets page and all AX Admin pages professional layout",
            &[],
            Feedback::default(),
            true,
        );
        let sel = gate.select_policy(&result, &rows, &[]);
        let required: Vec<&str> = sel.required.rules.iter().map(|r| r.id.as_str()).collect();
        assert!(required.contains(&"wcag-contrast"), "{required:?}");
        assert!(required.contains(&"first-row-open"), "{required:?}");
        assert!(!required.contains(&"java-tests"));
        assert_eq!(sel.pointers.len(), 1);
        assert_eq!(sel.pointers[0].id, "utf8-no-bom");
        let block = Gate::pointer_block(&sel.pointers);
        assert!(block.contains("utf8-no-bom: utf8-no-bom title"), "{block}");
    }

    #[test]
    fn the_emoji_rule_keeps_its_body_for_any_prompt() {
        let rows = vec![rule_row(
            ax_policy::emoji::RULE_ID,
            "WARNING",
            true,
            &["emoji"],
            &[],
        )];
        let result = MatchResult {
            rules: vec![matched(&rows[0])],
            skills: vec![],
            inject: String::new(),
        };
        let mut gate = Gate::new("fix the ledger rounding", &[], Feedback::default(), true);
        let sel = gate.select_policy(&result, &rows, &[]);
        assert_eq!(sel.required.rules.len(), 1);
        assert!(sel.pointers.is_empty());
    }

    #[test]
    fn a_disabled_gate_keeps_the_old_split() {
        let rows = vec![rule_row("utf8-no-bom", "CRITICAL", true, &["utf8"], &[])];
        let result = MatchResult {
            rules: vec![matched(&rows[0])],
            skills: vec![],
            inject: String::new(),
        };
        let mut gate = Gate::new("admin page", &[], Feedback::default(), false);
        let sel = gate.select_policy(&result, &rows, &[]);
        assert_eq!(sel.required.rules.len(), 1);
        assert!(sel.pointers.is_empty());
    }

    #[test]
    fn sections_left_out_are_named_with_how_to_fetch_them_and_noise_is_counted() {
        let mut gate = Gate::new("admin page layout", &[], Feedback::default(), true);
        assert!(!gate.keep(
            "spec",
            &["release", "chocolatey"],
            "spec: release-2026",
            "ax spec show"
        ));
        assert!(gate.keep(
            "project_memory",
            &["admin ui conventions"],
            "- admin-ui: AX Admin UI",
            "ax_project_memory"
        ));
        gate.count("refs", 100, false);
        let line = gate.left_out_line();
        assert!(line.contains("spec (ax spec show)"), "{line}");
        let noise = gate.noise(1000);
        assert_eq!(noise["noiseChars"], 100);
        assert_eq!(noise["ratio"], 0.1);
    }

    #[test]
    fn feedback_moves_a_borderline_block_over_or_under_the_threshold() {
        let mut fb = Feedback::default();
        for i in 0..6 {
            fb.record(&["rule:x".into()], &[], i);
        }
        let gate = Gate::new("admin", &[], fb, true);
        let item = Item {
            name: "x",
            categories: vec!["admin"],
            ..Item::default()
        };
        // 0.35 + a shared ui topic 0.3 = 0.65, times ~0.7 = ~0.46: still related.
        let s = gate.score("rule:x", &item);
        assert!(s.score < 0.5, "{}", s.score);
    }

    #[test]
    fn no_used_report_records_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let shown = vec!["rule:wcag-contrast".to_string()];
        for _ in 0..10 {
            record_feedback(dir.path(), &shown, &[]);
        }
        assert_eq!(load_feedback(dir.path()).weight("rule:wcag-contrast"), 1.0);
        record_feedback(dir.path(), &shown, &shown);
        assert!(load_feedback(dir.path()).weight("rule:wcag-contrast") > 1.0);
    }

    #[test]
    fn old_turns_need_a_strong_match() {
        let now: i64 = 1_800_000_000_000;
        assert!(turn_is_current(now - 3_600_000, 0.3, now));
        assert!(!turn_is_current(now - 30 * 24 * 3_600_000, 0.4, now));
        assert!(turn_is_current(now - 30 * 24 * 3_600_000, 0.7, now));
    }
}
