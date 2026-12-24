//! A turn knows what it belongs to, and the handoff belongs to the feature.
//!
//! - **Binding.** A kept turn names the spec it worked on and the step of it,
//!   and says how that was told: the request names the spec, the turn changed
//!   the spec's files, or the turns before it on the same branch were bound
//!   to it. A spec is a folder under `specs/` or `docs/specs/`, or a file
//!   under `docs/plans/`.
//! - **Handoff.** One record per feature (a branch other than the default
//!   one), in `.ax/intel/features/`, updated when a turn is kept: where the
//!   feature stands, the request it stopped at, what the person asked last,
//!   its commits, files and sessions.
//! - **A new chat.** The feature a chat starts on is told by its branch or by
//!   its prompt (a branch, a pull request or a spec it names).
//! - **Counting.** What a feature took, and what features like a new plan took.

use super::*;

const FEATURES_DIR: &str = "features";
/// Written once the records were built from the turns file.
const BUILT_FILE: &str = ".built";
/// The form of a record; a record of another form is built again.
const RECORD_FORM: u32 = 2;
/// Sessions, commits, files and turn keys a record keeps at most.
const MAX_SESSIONS: usize = 40;
const MAX_COMMITS: usize = 200;
const MAX_FILES: usize = 400;
const MAX_COUNTED: usize = 400;
/// What the person asked last, at most.
const MAX_ASKS: usize = 6;
/// Turns before the last one, at most.
const MAX_BEFORE: usize = 3;
/// Characters of the outcome of a turn before the last one.
const BEFORE_OUTCOME_CHARS: usize = 600;
/// A feature without a turn for this long is not listed as open.
const OPEN_MAX_AGE_MS: i64 = 14 * 24 * 3600 * 1000;
/// Other open features a new chat is told about, at most.
const MAX_OPEN_LINES: usize = 4;

// ------------------------------------------------------------------ branches

/// The branch pull requests are merged into: what `origin/HEAD` points at,
/// else `main` or `master` when the checkout has one.
pub fn default_branch(root: &Path) -> Option<String> {
    // The checkout's own files say it without a git process ([`checkout`]).
    if let Some(checkout) = checkout::Checkout::of(root) {
        return checkout.origin_head().or_else(|| {
            ["main", "master"]
                .into_iter()
                .find(|b| checkout.has_ref(&format!("refs/heads/{b}")))
                .map(str::to_string)
        });
    }
    if let Some(name) = git_lines(
        root,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    )
    .and_then(|lines| lines.into_iter().next())
    .and_then(|line| line.trim().strip_prefix("origin/").map(str::to_string))
    {
        if !name.is_empty() {
            return Some(name);
        }
    }
    ["main", "master"]
        .into_iter()
        .find(|b| {
            git_lines(
                root,
                &["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")],
            )
            .is_some_and(|l| !l.is_empty())
        })
        .map(str::to_string)
}

/// Whether `branch` is a line of work of its own: not the default branch.
/// Outside a checkout `main` and `master` are taken for the default.
pub fn is_feature_branch(default: Option<&str>, branch: &str) -> bool {
    let branch = branch.trim();
    if branch.is_empty() || branch == "HEAD" {
        return false;
    }
    match default {
        Some(default) => branch != default,
        None => !matches!(branch, "main" | "master"),
    }
}

// ------------------------------------------------------------------- binding

/// What a turn is bound to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnBinding {
    /// The spec: `specs/<folder>`, `docs/specs/<folder>` or `docs/plans/<file>`.
    pub spec: String,
    pub plan: String,
    /// The step of it: `phase 2`, `step B.1`.
    pub step: String,
    /// How it was told: `named` (the agent said so), `request`, `files` or
    /// `feature` (the turns before it on the same branch).
    pub by: String,
}

fn path_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && seg
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The specs `text` names by their path, each once, in the order they occur.
pub fn specs_named(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut add = |id: String| {
        if !found.contains(&id) {
            found.push(id);
        }
    };
    for raw in text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '`' | '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '*' | '=' | '|'
            )
    }) {
        let token = raw.replace('\\', "/");
        let token = token.trim_end_matches(['.', ':', '!', '?', '/']);
        let mut from = 0;
        while let Some(at) = token[from..].find("specs/") {
            let at = from + at;
            from = at + "specs/".len();
            let before = &token[..at];
            if !(before.is_empty() || before.ends_with('/')) {
                continue;
            }
            let prefix = if before.ends_with("docs/") {
                "docs/"
            } else {
                ""
            };
            let seg = token[from..].split('/').next().unwrap_or("");
            if path_segment(seg) {
                add(format!("{prefix}specs/{seg}"));
            }
        }
        if let Some(at) = token.find("docs/plans/") {
            let before = &token[..at];
            let seg = token[at + "docs/plans/".len()..]
                .split('/')
                .next()
                .unwrap_or("");
            if (before.is_empty() || before.ends_with('/'))
                && seg.ends_with(".md")
                && path_segment(seg)
            {
                add(format!("docs/plans/{seg}"));
            }
        }
    }
    found
}

/// The step `text` names, when it names exactly one: `phase 2` (also for
/// `fase 2`), `step B.1` (also for `stap`).
pub fn step_named(text: &str) -> Option<String> {
    let tokens: Vec<String> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '.'))
        .filter(|w| !w.is_empty())
        .map(|w| w.trim_matches('.').to_lowercase())
        .collect();
    let mut found: Vec<String> = Vec::new();
    for pair in tokens.windows(2) {
        let kind = match pair[0].as_str() {
            "phase" | "fase" => "phase",
            "step" | "stap" => "step",
            _ => continue,
        };
        let id = pair[1].as_str();
        let mut chars = id.chars();
        let first = chars.next().unwrap_or(' ');
        let number = first.is_ascii_digit()
            && id.chars().count() <= 4
            && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.');
        let lettered = first.is_ascii_alphabetic()
            && chars.next() == Some('.')
            && id.chars().count() <= 5
            && id.chars().skip(2).all(|c| c.is_ascii_digit())
            && id.chars().count() > 2;
        if number || lettered {
            let step = format!("{kind} {}", id.to_uppercase());
            if !found.contains(&step) {
                found.push(step);
            }
        }
    }
    (found.len() == 1).then(|| found.remove(0))
}

/// The text of a spec: the file itself, or the folder's `SPEC.md`.
fn spec_text(root: &Path, spec: &str) -> Option<String> {
    let path = root.join(spec);
    if path.is_file() {
        return std::fs::read_to_string(path).ok();
    }
    ["SPEC.md", "PLAN.md", "README.md"]
        .iter()
        .find_map(|name| std::fs::read_to_string(path.join(name)).ok())
}

/// Whether `needle` stands in `body` as a whole: not followed by a letter or
/// a digit (`phase 1` is not in `phase 12`).
fn has_whole(body: &str, needle: &str) -> bool {
    let mut from = 0;
    while let Some(at) = body[from..].find(needle) {
        let end = from + at + needle.len();
        if !body[end..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric())
        {
            return true;
        }
        from = end;
    }
    false
}

/// Whether the spec itself has this step: a turn is not bound to a step its
/// spec does not name.
fn spec_has_step(root: &Path, spec: &str, step: &str) -> bool {
    let Some(body) = spec_text(root, spec) else {
        return false;
    };
    let body = body.to_lowercase();
    let Some((kind, id)) = step.split_once(' ') else {
        return false;
    };
    let id = id.to_lowercase();
    let words: &[&str] = if kind == "phase" {
        &["phase", "fase"]
    } else {
        &["step", "stap"]
    };
    words.iter().any(|w| has_whole(&body, &format!("{w} {id}")))
        || has_whole(&body, &format!("| {id}."))
        || has_whole(&body, &format!("\n{id}."))
}

/// What a turn is bound to, from its own request and files, else from the
/// turns before it on its branch (`carried`). `None` when nothing names a
/// spec: a turn is not bound to the spec its session happens to hang on.
pub fn bind_turn(
    root: &Path,
    request: &str,
    files: &[String],
    carried: Option<&TurnBinding>,
) -> Option<TurnBinding> {
    let in_request: Vec<String> = specs_named(request)
        .into_iter()
        .filter(|spec| root.join(spec).exists())
        .collect();
    let (in_files, _) = distinct(files.iter().flat_map(|f| specs_named(f)), usize::MAX);
    let (spec, by) = if in_request.len() == 1 {
        (in_request[0].clone(), "request")
    } else if in_files.len() == 1 {
        (in_files[0].clone(), "files")
    } else {
        (carried?.spec.clone(), "feature")
    };
    let same = carried.filter(|c| c.spec == spec);
    let step = step_named(request)
        .filter(|step| spec_has_step(root, &spec, step))
        .or_else(|| same.map(|c| c.step.clone()).filter(|s| !s.is_empty()))
        .unwrap_or_default();
    Some(TurnBinding {
        spec,
        plan: same.map(|c| c.plan.clone()).unwrap_or_default(),
        step,
        by: by.to_string(),
    })
}

/// What the newest turn on `branch` that names a spec was bound to. Only for
/// a feature branch: work on the default branch is not one line of work.
pub fn carried_binding(
    default: Option<&str>,
    branch: &str,
    newest_first: &[TurnDigest],
) -> Option<TurnBinding> {
    if !is_feature_branch(default, branch) {
        return None;
    }
    newest_first
        .iter()
        .find(|d| d.branch == branch && !d.spec.is_empty())
        .map(|d| TurnBinding {
            spec: d.spec.clone(),
            plan: d.plan.clone(),
            step: d.step.clone(),
            by: d.bound_by.clone(),
        })
}

/// The spec an id means: an offline event refers to a spec by an id, which
/// has no slash. `2026-01-02-ledger` is `specs/2026-01-02-ledger` when the
/// project has that folder (or `docs/specs/…`); any other id stays as it is.
pub fn spec_of_id(root: &Path, id: &str) -> String {
    let id = id.trim();
    if id.is_empty() || id.contains('/') {
        return id.to_string();
    }
    ["specs", "docs/specs"]
        .iter()
        .map(|dir| format!("{dir}/{id}"))
        .find(|path| root.join(path).is_dir())
        .unwrap_or_else(|| id.to_string())
}

/// The step an id means: `phase-2` is `phase 2`; any other id stays as it is.
pub fn step_of_id(id: &str) -> String {
    step_named(&id.replace(['-', '_'], " ")).unwrap_or_else(|| id.trim().to_string())
}

/// The binding of a turn, told from what it asks, the files it has and its
/// branch: for a turn that is about to be kept, and for preflight, which says
/// it to the agent before the turn starts.
pub fn binding_for(
    root: &Path,
    request: &str,
    files: &[String],
    branch: &str,
) -> Option<TurnBinding> {
    // Git and the turns file are only read for a turn that names a branch.
    let carried = if branch.trim().is_empty() {
        None
    } else {
        let default = default_branch(root);
        if is_feature_branch(default.as_deref(), branch) {
            carried_binding(default.as_deref(), branch, &recent_turns(root))
        } else {
            None
        }
    };
    bind_turn(root, request, files, carried.as_ref())
}

/// What preflight says of a turn's binding, in one or two lines.
pub fn format_binding(binding: &TurnBinding, branch: &str) -> String {
    let how = match binding.by.as_str() {
        "request" => "your prompt names it".to_string(),
        "files" => "the files you have open or changed are its files".to_string(),
        "feature" => format!("the turns before this one on branch {branch} were bound to it"),
        _ => "the agent named it".to_string(),
    };
    let step = if binding.step.is_empty() {
        String::new()
    } else {
        format!(", {}", binding.step)
    };
    format!(
        "This turn is bound to {}{step}: {how}. Read it before you change code for it; a turn that works on another spec names that one.",
        binding.spec
    )
}

// --------------------------------------------------------------- corrections

/// Words a prompt that rejects the answer before it opens with.
const REJECTS: &[&str] = &[
    "nee",
    "no",
    "nope",
    "niet",
    "fout",
    "wrong",
    "incorrect",
    "onjuist",
];
/// What a prompt says when the answer before it did not do the job.
const REDOES: &[&str] = &[
    "klopt niet",
    "werkt niet",
    "werkt nog niet",
    "nog steeds",
    "niet goed",
    "dat is niet",
    "dit is niet",
    "doesn't work",
    "does not work",
    "not working",
    "still not",
    "still broken",
    "that is not",
    "that's not",
    "this is not",
    "not what i",
    "je had moeten",
    "you should have",
    "eigenlijk zou je",
    "opnieuw",
    "try again",
    "do it again",
    "draai terug",
    "revert that",
];

/// Whether the person's request rejects or redoes the answer before it: it
/// opens with "no" or "wrong", or says that something does not work, is not
/// right or has to be done again. A count of these is a lower bound: a
/// correction in other words is not seen.
pub fn is_correction(d: &TurnDigest) -> bool {
    if !said_by_person(d) {
        return false;
    }
    let lower = d.request.trim().to_lowercase();
    let first: String = lower
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '\'')
        .collect();
    REJECTS.contains(&first.as_str()) || REDOES.iter().any(|p| lower.contains(p))
}

// ------------------------------------------------------------------- records

/// One turn of a feature, as its record keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HandoffTurn {
    pub session_id: String,
    pub session_name: String,
    pub turn_id: String,
    /// Who sent the request when that was not the person.
    pub speaker: String,
    pub request: String,
    pub outcome: String,
    pub at_ms: i64,
    /// The request rejects or redoes the answer before it.
    pub correction: bool,
}

/// A session that worked on a feature.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HandoffSession {
    pub session_id: String,
    pub session_name: String,
    pub turns: usize,
    pub last_ms: i64,
}

/// Where a feature stands: what a chat that goes on with it needs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FeatureHandoff {
    pub form: u32,
    /// The branch.
    pub feature: String,
    /// The pull request that merged it, when a merge commit was found the
    /// last time the features were listed.
    pub pull: Option<u64>,
    pub turns: usize,
    /// Turns the person asked for in their own words.
    pub asked: usize,
    /// Of those, the ones that reject or redo the answer before them.
    pub corrections: usize,
    /// Turns that named no branch and were placed by their commits.
    pub derived: usize,
    pub first_ms: i64,
    pub last_ms: i64,
    /// Newest first.
    pub sessions: Vec<HandoffSession>,
    pub spec: String,
    pub plan: String,
    pub step: String,
    /// How the newest turn that names a spec was bound to it.
    pub bound_by: String,
    /// The newest turn that left an outcome.
    pub last: Option<HandoffTurn>,
    /// A request newer than that turn that got no outcome: the feature
    /// stopped there.
    pub open: Option<HandoffTurn>,
    /// The turns with an outcome before the last one, newest first.
    pub before: Vec<HandoffTurn>,
    /// What the person asked last, newest first.
    pub asks: Vec<HandoffTurn>,
    /// When the turn that set `spec` was kept: an older turn that arrives
    /// later (an import) does not take the feature back to its spec.
    pub spec_at_ms: i64,
    /// Newest first, by the turn that made each.
    pub commits: Vec<HandoffCommit>,
    pub commit_count: usize,
    /// Newest first, by the newest turn that changed each.
    pub files: Vec<HandoffFile>,
    pub file_count: usize,
    /// The turns counted, newest first.
    pub counted: Vec<CountedTurn>,
}

/// A commit of a feature and when the turn that made it was kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HandoffCommit {
    pub hash: String,
    pub subject: String,
    pub at_ms: i64,
}

/// A file a feature changed and when its newest turn that changed it was kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HandoffFile {
    pub path: String,
    pub at_ms: i64,
}

/// A turn a record counted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CountedTurn {
    pub session_id: String,
    pub turn_id: String,
    pub at_ms: i64,
}

fn has_outcome(d: &TurnDigest) -> bool {
    !d.outcome.trim().is_empty() && !d.outcome.starts_with("Closed by ax")
}

fn handoff_turn(d: &TurnDigest, outcome: String) -> HandoffTurn {
    HandoffTurn {
        session_id: d.session_id.clone(),
        session_name: d.session_name.clone(),
        turn_id: d.turn_id.clone(),
        speaker: d.speaker.clone(),
        request: one_line(&d.request, RESUME_REQUEST_CHARS),
        outcome,
        at_ms: d.at_ms,
        correction: is_correction(d),
    }
}

impl FeatureHandoff {
    fn new(feature: &str) -> Self {
        Self {
            form: RECORD_FORM,
            feature: feature.to_string(),
            ..Self::default()
        }
    }

    /// Takes a kept turn into the record. A turn that is kept twice (a hook
    /// and `ax turn finish` both, a retried finish) is counted once; its
    /// second line fills in the outcome the first lacked. `derived`: the turn
    /// named no branch and was placed by its commits.
    ///
    /// The record does not depend on the order turns arrive in: everything
    /// in it is ordered by when a turn was kept, so a turn that arrives late
    /// (an offline event, an imported chat) lands where it belongs and a
    /// record built from the turns file equals the one kept turn by turn.
    pub fn fold(&mut self, d: &TurnDigest, derived: bool) {
        let is = |t: &HandoffTurn| t.session_id == d.session_id && t.turn_id == d.turn_id;
        let again = self
            .counted
            .iter()
            .any(|c| c.session_id == d.session_id && c.turn_id == d.turn_id);
        if !again {
            self.counted.push(CountedTurn {
                session_id: d.session_id.clone(),
                turn_id: d.turn_id.clone(),
                at_ms: d.at_ms,
            });
            self.counted.sort_by(|a, b| {
                (b.at_ms, &b.session_id, &b.turn_id).cmp(&(a.at_ms, &a.session_id, &a.turn_id))
            });
            self.counted.truncate(MAX_COUNTED);
            self.turns += 1;
            self.asked += usize::from(said_by_person(d));
            self.corrections += usize::from(is_correction(d));
            self.derived += usize::from(derived);
            self.first_ms = if self.first_ms == 0 {
                d.at_ms
            } else {
                self.first_ms.min(d.at_ms)
            };
            let known = self
                .sessions
                .iter()
                .position(|s| s.session_id == d.session_id);
            let mut session = match known {
                Some(at) => self.sessions.remove(at),
                None => HandoffSession {
                    session_id: d.session_id.clone(),
                    ..HandoffSession::default()
                },
            };
            session.turns += 1;
            // The name of a session is the one its newest turn has.
            if !d.session_name.is_empty()
                && (d.at_ms >= session.last_ms || session.session_name.is_empty())
            {
                session.session_name = d.session_name.clone();
            }
            session.last_ms = session.last_ms.max(d.at_ms);
            self.sessions.push(session);
            self.sessions
                .sort_by(|a, b| (b.last_ms, &b.session_id).cmp(&(a.last_ms, &a.session_id)));
            self.sessions.truncate(MAX_SESSIONS);
        }
        self.last_ms = self.last_ms.max(d.at_ms);
        for c in &d.commits {
            match self.commits.iter_mut().find(|k| k.hash == c.hash) {
                Some(known) => {
                    if known.subject.is_empty() {
                        known.subject = c.subject.clone();
                    }
                    // The turn that made a commit is the first one that names it.
                    known.at_ms = known.at_ms.min(d.at_ms);
                }
                None => {
                    self.commits.push(HandoffCommit {
                        hash: c.hash.clone(),
                        subject: c.subject.clone(),
                        at_ms: d.at_ms,
                    });
                    self.commit_count += 1;
                }
            }
        }
        self.commits
            .sort_by(|a, b| (b.at_ms, &b.hash).cmp(&(a.at_ms, &a.hash)));
        self.commits.truncate(MAX_COMMITS);
        for f in &d.files {
            match self.files.iter_mut().find(|k| &k.path == f) {
                Some(known) => known.at_ms = known.at_ms.max(d.at_ms),
                None => {
                    self.files.push(HandoffFile {
                        path: f.clone(),
                        at_ms: d.at_ms,
                    });
                    self.file_count += 1;
                }
            }
        }
        self.files
            .sort_by(|a, b| (b.at_ms, &a.path).cmp(&(a.at_ms, &b.path)));
        self.files.truncate(MAX_FILES);
        if !d.spec.is_empty() && d.at_ms >= self.spec_at_ms {
            self.spec = d.spec.clone();
            self.plan = d.plan.clone();
            self.step = d.step.clone();
            self.bound_by = d.bound_by.clone();
            self.spec_at_ms = d.at_ms;
        }
        if has_outcome(d) {
            // The newest turns that left an outcome: the last one whole, the
            // ones before it shortened.
            let mut ended: Vec<HandoffTurn> = self
                .last
                .take()
                .into_iter()
                .chain(std::mem::take(&mut self.before))
                .filter(|t| !is(t))
                .collect();
            ended.push(handoff_turn(d, d.outcome.clone()));
            ended.sort_by(|a, b| {
                (b.at_ms, &b.session_id, &b.turn_id).cmp(&(a.at_ms, &a.session_id, &a.turn_id))
            });
            ended.truncate(1 + MAX_BEFORE);
            let mut ended = ended.into_iter();
            self.last = ended.next();
            self.before = ended
                .map(|mut t| {
                    t.outcome = one_line(&t.outcome, BEFORE_OUTCOME_CHARS);
                    t
                })
                .collect();
        } else if !again && !d.request.trim().is_empty() {
            // The newest request without an outcome.
            if self.open.as_ref().is_none_or(|o| d.at_ms >= o.at_ms) {
                self.open = Some(handoff_turn(d, String::new()));
            }
        }
        // A request is only where the feature stopped while no turn after it
        // left an outcome, and not once it got one itself.
        let newest_end = self.last.as_ref().map_or(i64::MIN, |l| l.at_ms);
        if self.open.as_ref().is_some_and(|o| {
            o.at_ms < newest_end
                || (has_outcome(d) && is(o))
                || self
                    .last
                    .as_ref()
                    .is_some_and(|l| l.session_id == o.session_id && l.turn_id == o.turn_id)
        }) {
            self.open = None;
        }
        if !again && said_by_person(d) && !d.request.trim().is_empty() {
            let ask = handoff_turn(d, String::new());
            let key = |t: &HandoffTurn| (t.at_ms, t.session_id.clone(), t.turn_id.clone());
            // The same request asked twice is said once: the newest time.
            match self.asks.iter().position(|a| a.request == ask.request) {
                Some(at) if key(&self.asks[at]) < key(&ask) => self.asks[at] = ask,
                Some(_) => {}
                None => self.asks.push(ask),
            }
            self.asks.sort_by_key(|a| std::cmp::Reverse(key(a)));
            self.asks.truncate(MAX_ASKS);
        }
    }

    /// Whether no merge commit of it was found and it had a turn lately.
    pub fn is_open(&self, now_ms: i64) -> bool {
        self.pull.is_none() && now_ms - self.last_ms <= OPEN_MAX_AGE_MS
    }

    /// Its newest commits, at most `max`.
    pub fn shown_commits(&self, max: usize) -> Vec<DigestCommit> {
        self.commits
            .iter()
            .take(max)
            .map(|c| DigestCommit {
                hash: c.hash.clone(),
                subject: c.subject.clone(),
            })
            .collect()
    }

    /// The files it changed last, at most `max`.
    pub fn shown_files(&self, max: usize) -> Vec<String> {
        self.files
            .iter()
            .take(max)
            .map(|f| f.path.clone())
            .collect()
    }

    /// The record as a chat of `session` gets it: without what that session
    /// asked and did itself, which it knows. The counts stay the feature's.
    pub fn without(mut self, session: &str) -> Self {
        let own = |t: &HandoffTurn| t.session_id == session;
        self.sessions.retain(|s| s.session_id != session);
        self.asks.retain(|a| !own(a));
        if self.open.as_ref().is_some_and(own) {
            self.open = None;
        }
        self.before.retain(|t| !own(t));
        if self.last.as_ref().is_some_and(own) {
            self.last = if self.before.is_empty() {
                None
            } else {
                Some(self.before.remove(0))
            };
        }
        self
    }
}

fn features_dir(root: &Path) -> PathBuf {
    intel_dir(root).join(FEATURES_DIR)
}

fn record_name(feature: &str) -> String {
    let safe: String = feature
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .take(80)
        .collect();
    format!(
        "{safe}-{}.json",
        &blake3::hash(feature.as_bytes()).to_hex()[..8]
    )
}

fn write_record(root: &Path, record: &FeatureHandoff) -> Result<(), String> {
    ensure_dir(root)?;
    let dir = features_dir(root);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(record_name(&record.feature));
    let part = dir.join(format!(
        "{}.{}.part",
        record_name(&record.feature),
        std::process::id()
    ));
    let text = serde_json::to_string(record).map_err(|e| e.to_string())?;
    std::fs::write(&part, text).map_err(|e| e.to_string())?;
    std::fs::rename(&part, &path).map_err(|e| e.to_string())
}

fn read_record(path: &Path) -> Option<FeatureHandoff> {
    let record: FeatureHandoff = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    (record.form == RECORD_FORM && !record.feature.is_empty()).then_some(record)
}

fn built(root: &Path) -> bool {
    std::fs::read_to_string(features_dir(root).join(BUILT_FILE))
        .is_ok_and(|form| form.trim() == RECORD_FORM.to_string())
}

/// Builds every record again from the turns file: every kept turn that names
/// a feature branch, and the ones a merged pull request places. Returns how
/// many features there are.
pub fn rebuild_handoffs(root: &Path) -> usize {
    let turns = all_turns(root);
    let index = PullIndex::new(merged_pulls(root));
    rebuild_from(root, &turns, &index, default_branch(root).as_deref())
}

/// [`rebuild_handoffs`] from turns (newest first) and merge commits that were
/// read already. A turn that named no branch is placed here by a commit of
/// its own that a pull request merged since it was kept.
pub(super) fn rebuild_from(
    root: &Path,
    newest_first: &[TurnDigest],
    index: &PullIndex,
    default: Option<&str>,
) -> usize {
    let mut records: HashMap<String, FeatureHandoff> = HashMap::new();
    for d in newest_first.iter().rev() {
        let Some(placed) = feature_of(d, index) else {
            continue;
        };
        if !is_feature_branch(default, &placed.feature) {
            continue;
        }
        records
            .entry(placed.feature.clone())
            .or_insert_with(|| FeatureHandoff::new(&placed.feature))
            .fold(d, placed.derived);
    }
    let dir = features_dir(root);
    if newest_first.is_empty() && !dir.exists() {
        return 0;
    }
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            if entry.path().extension().is_some_and(|e| e == "json") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    for record in records.values_mut() {
        record.pull = index.pull_of_branch(&record.feature).map(|p| p.number);
        if let Err(error) = write_record(root, record) {
            tracing::debug!("feature record not written: {error}");
        }
    }
    if ensure_dir(root).is_ok() && std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join(BUILT_FILE), RECORD_FORM.to_string());
    }
    records.len()
}

/// Takes a turn that was just kept into the record of its feature. The first
/// time, every record is built from the turns file (which holds this turn).
pub(super) fn keep_in_record(root: &Path, d: &TurnDigest) {
    if !built(root) {
        rebuild_handoffs(root);
        return;
    }
    if !is_feature_branch(default_branch(root).as_deref(), &d.branch) {
        return;
    }
    let path = features_dir(root).join(record_name(&d.branch));
    let mut record = read_record(&path).unwrap_or_else(|| FeatureHandoff::new(&d.branch));
    record.fold(d, false);
    if let Err(error) = write_record(root, &record) {
        tracing::debug!("feature record not written: {error}");
    }
}

/// Every feature's record, the newest first. Built from the turns file when
/// there are none yet.
pub fn handoffs(root: &Path) -> Vec<FeatureHandoff> {
    if !built(root) && intel_dir(root).join(TURNS_FILE).exists() {
        rebuild_handoffs(root);
    }
    let mut out: Vec<FeatureHandoff> = std::fs::read_dir(features_dir(root))
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .filter_map(|e| read_record(&e.path()))
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.last_ms.cmp(&a.last_ms).then(a.feature.cmp(&b.feature)));
    out
}

/// The record `name` means: a branch, a pull request number (`781`, `#781`)
/// or a part of a branch name that only one feature has.
pub fn find_handoff(root: &Path, name: &str) -> Result<FeatureHandoff, String> {
    let all = handoffs(root);
    let name = name.trim();
    if let Some(hit) = all.iter().find(|h| h.feature == name) {
        return Ok(hit.clone());
    }
    if let Ok(number) = name.trim_start_matches('#').parse::<u64>() {
        if let Some(hit) = all.iter().find(|h| h.pull == Some(number)) {
            return Ok(hit.clone());
        }
    }
    let lower = name.to_lowercase();
    let part: Vec<&FeatureHandoff> = all
        .iter()
        .filter(|h| !lower.is_empty() && h.feature.to_lowercase().contains(&lower))
        .collect();
    match part.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!(
            "no feature \"{name}\": ax intel features lists them"
        )),
        many => Err(format!(
            "\"{name}\" is part of {} features: {}",
            many.len(),
            many.iter()
                .take(6)
                .map(|h| h.feature.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

// ------------------------------------------------------------- a new chat

/// The feature a new chat starts on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatFeature {
    pub handoff: FeatureHandoff,
    /// How it was told: `branch` (the chat's folder has it checked out),
    /// `prompt` (the prompt names the branch, its pull request or its spec).
    pub by: String,
}

/// Pull request numbers a prompt names: `pull request 781`, `PR 781`, `#781`.
fn pulls_named(prompt: &str) -> Vec<u64> {
    let lower = prompt.to_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '#'))
        .filter(|w| !w.is_empty())
        .collect();
    let mut found: Vec<u64> = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let number = if let Some(rest) = token.strip_prefix('#') {
            rest.parse::<u64>().ok()
        } else if matches!(*token, "pr" | "request" | "pull")
            && (*token != "pull" || tokens.get(i + 1) != Some(&"request"))
        {
            tokens
                .get(i + 1)
                .and_then(|next| next.trim_start_matches('#').parse::<u64>().ok())
        } else {
            None
        };
        if let Some(n) = number {
            if !found.contains(&n) {
                found.push(n);
            }
        }
    }
    found
}

/// The feature a new chat starts on: the one its prompt names (a branch, a
/// pull request, a spec that one feature is bound to), else the one its
/// branch is. `None` on the default branch with a prompt that names none.
pub fn chat_feature(
    default: Option<&str>,
    branch: &str,
    prompt: &str,
    records: &[FeatureHandoff],
) -> Option<ChatFeature> {
    let told = |h: &FeatureHandoff, by: &str| ChatFeature {
        handoff: h.clone(),
        by: by.to_string(),
    };
    let tokens: Vec<&str> = prompt
        .split(|c: char| c.is_whitespace() || matches!(c, '`' | '"' | '\'' | '(' | ')' | ',' | ';'))
        .map(|t| t.trim_end_matches(['.', ':', '!', '?']))
        .filter(|t| !t.is_empty())
        .collect();
    let by_name: Vec<&FeatureHandoff> = records
        .iter()
        .filter(|h| tokens.contains(&h.feature.as_str()))
        .collect();
    if let [one] = by_name.as_slice() {
        return Some(told(one, "prompt"));
    }
    let numbers = pulls_named(prompt);
    let by_pull: Vec<&FeatureHandoff> = records
        .iter()
        .filter(|h| h.pull.is_some_and(|n| numbers.contains(&n)))
        .collect();
    if let [one] = by_pull.as_slice() {
        return Some(told(one, "prompt"));
    }
    let specs = specs_named(prompt);
    let by_spec: Vec<&FeatureHandoff> = records
        .iter()
        .filter(|h| !h.spec.is_empty() && specs.contains(&h.spec))
        .collect();
    if let [one] = by_spec.as_slice() {
        return Some(told(one, "prompt"));
    }
    if is_feature_branch(default, branch) {
        if let Some(own) = records.iter().find(|h| h.feature == branch) {
            return Some(told(own, "branch"));
        }
    }
    None
}

fn session_label(name: &str, id: &str) -> String {
    if name.is_empty() {
        format!("session {id}")
    } else {
        format!("\"{}\" ({id})", clip(name, 60))
    }
}

fn days(first_ms: i64, last_ms: i64) -> String {
    if day_of(first_ms) == day_of(last_ms) {
        day_of(last_ms)
    } else {
        format!("{} to {}", day_of(first_ms), day_of(last_ms))
    }
}

fn pull_words(pull: Option<u64>) -> String {
    pull.map_or_else(
        || "no merge commit found".to_string(),
        |n| format!("merged as pull request {n}"),
    )
}

fn bound_words(by: &str) -> &'static str {
    match by {
        "named" => "named by the agent",
        "request" => "named by a request",
        "files" => "its files were changed",
        "feature" => "carried by the branch",
        _ => "",
    }
}

fn spec_line(h: &FeatureHandoff) -> Option<String> {
    (!h.spec.is_empty()).then(|| {
        let step = if h.step.is_empty() {
            String::new()
        } else {
            format!(", {}", h.step)
        };
        let how = bound_words(&h.bound_by);
        let how = if how.is_empty() {
            String::new()
        } else {
            format!(" ({how})")
        };
        format!("Spec: {}{step}{how}", h.spec)
    })
}

fn counts_line(h: &FeatureHandoff) -> String {
    let corrections = if h.corrections > 0 {
        format!(", {} of them a correction", h.corrections)
    } else {
        String::new()
    };
    format!(
        "{} turn(s) in {} session(s), {}; {} asked by the person{corrections}",
        h.turns,
        h.sessions.len(),
        days(h.first_ms, h.last_ms),
        h.asked
    )
}

/// The feature a new chat starts on in one line, for a feature whose one
/// session stands first in the list below it.
pub fn format_chat_feature_line(chat: &ChatFeature) -> String {
    let h = &chat.handoff;
    let how = if chat.by == "branch" {
        "you are on its branch"
    } else {
        "your prompt names it"
    };
    let mut out = format!(
        "This feature: {} ({}; {how}). {}. Its session is the first below.\n",
        h.feature,
        pull_words(h.pull),
        counts_line(h)
    );
    if let Some(spec) = spec_line(h) {
        out.push_str(&spec);
        out.push('\n');
    }
    out
}

/// The feature a new chat starts on, within `room` characters: where it
/// stopped and how its last turn ended first, then what the person asked,
/// then (with `depth`) the turns before, then commits, files and sessions.
/// How the last turn ended is shortened in the middle before a line of what
/// the person asked is left out.
pub fn format_chat_feature(chat: &ChatFeature, room: usize, depth: usize) -> String {
    let h = &chat.handoff;
    let how = if chat.by == "branch" {
        "you are on its branch"
    } else {
        "your prompt names it"
    };
    let mut head = format!(
        "This feature: {} ({}; {how}). {}.\n",
        h.feature,
        pull_words(h.pull),
        counts_line(h)
    );
    if let Some(spec) = spec_line(h) {
        head.push_str(&spec);
        head.push('\n');
    }
    let stopped = h.open.as_ref().map(|o| {
        format!(
            "  Stopped at a request that got no outcome ({}, {}{}): \"{}\"",
            minute_of(o.at_ms),
            session_label(&o.session_name, &o.session_id),
            from_speaker(&o.speaker),
            o.request
        )
    });
    let ended = h.last.as_ref().map(|l| {
        (
            format!(
                "  Ended ({}, {}, turn {}): ",
                minute_of(l.at_ms),
                session_label(&l.session_name, &l.session_id),
                l.turn_id
            ),
            one_line(&l.outcome, usize::MAX),
        )
    });
    let asked: Vec<String> = h
        .asks
        .iter()
        .take(3)
        .enumerate()
        .map(|(i, a)| {
            let label = if i == 0 {
                "  The person asked last"
            } else {
                "  and before that"
            };
            format!(
                "{label}{}: \"{}\"",
                if a.correction { " (a correction)" } else { "" },
                a.request
            )
        })
        .collect();
    let mut more: Vec<String> = Vec::new();
    if h.commit_count > 0 {
        more.push(format!(
            "  {}",
            commits_line(&h.shown_commits(4), h.commit_count)
        ));
    }
    if h.file_count > 0 {
        more.push(format!("  {}", files_line(&h.shown_files(6), h.file_count)));
    }
    if h.sessions.len() > 1 {
        let shown: Vec<String> = h
            .sessions
            .iter()
            .take(4)
            .map(|s| {
                format!(
                    "{}, {} turn(s)",
                    session_label(&s.session_name, &s.session_id),
                    s.turns
                )
            })
            .collect();
        more.push(format!("  Sessions on it: {}", shown.join("; ")));
    }
    let mut out = head;
    let mut left = room.saturating_sub(out.chars().count());
    let take = |line: &str, left: &mut usize, out: &mut String| {
        let len = line.chars().count() + 1;
        if len <= *left {
            out.push_str(line);
            out.push('\n');
            *left -= len;
            true
        } else {
            false
        }
    };
    // What the person asked keeps its room: the outcome is shortened first.
    let asked_len: usize = asked.iter().map(|l| l.chars().count() + 1).sum();
    if let Some(stopped) = &stopped {
        if !take(stopped, &mut left, &mut out) && left > 200 {
            let line = clip_line(stopped, left / 2);
            take(&line, &mut left, &mut out);
        }
    }
    if let Some((label, outcome)) = &ended {
        let label_len = label.chars().count();
        let own = left.saturating_sub(asked_len.min(left / 3));
        if own > label_len + 40 {
            let line = format!("{label}{}", clip_middle_line(outcome, own - label_len - 1));
            take(&line, &mut left, &mut out);
        }
    }
    for line in &asked {
        if !take(line, &mut left, &mut out) {
            break;
        }
    }
    if depth > 0 {
        let mut room = depth;
        for t in &h.before {
            let line = format!(
                "    Turn {} ({}{}): asked \"{}\"; ended: {}",
                t.turn_id,
                minute_of(t.at_ms),
                from_speaker(&t.speaker),
                clip(&t.request, 160),
                t.outcome
            );
            let line = clip_line(&line, room.min(700));
            let len = line.chars().count() + 1;
            if len > room || line.chars().count() < 60 {
                break;
            }
            room -= len;
            out.push_str(&line);
            out.push('\n');
        }
    }
    for line in &more {
        take(line, &mut left, &mut out);
    }
    out
}

/// The other features that are open, one line each: a new chat sees what
/// else is under way. Within `room` characters.
pub fn format_open_features(open: &[FeatureHandoff], room: usize) -> String {
    if open.is_empty() {
        return String::new();
    }
    let head =
        "Other features under way (ax_intel action=feature name=<branch> gives one in full):\n";
    let mut out = head.to_string();
    for h in open.iter().take(MAX_OPEN_LINES) {
        let ended = h
            .open
            .as_ref()
            .map(|o| format!("stopped at \"{}\"", clip(&o.request, 100)))
            .or_else(|| {
                h.last
                    .as_ref()
                    .map(|l| format!("ended: {}", first_sentence(&l.outcome, 140)))
            })
            .unwrap_or_default();
        let line = format!(
            "- {}: {} turn(s), last {}; {ended}\n",
            h.feature,
            h.turns,
            day_of(h.last_ms)
        );
        if out.chars().count() + line.chars().count() > room {
            break;
        }
        out.push_str(&line);
    }
    if out == head {
        String::new()
    } else {
        out
    }
}

/// The features other than `own` that are open at `now_ms`, newest first.
pub fn open_features(
    records: &[FeatureHandoff],
    own: Option<&str>,
    now_ms: i64,
) -> Vec<FeatureHandoff> {
    records
        .iter()
        .filter(|h| Some(h.feature.as_str()) != own && h.is_open(now_ms))
        .take(MAX_OPEN_LINES)
        .cloned()
        .collect()
}

/// One feature in full, within `budget` characters: for `ax intel feature`.
pub fn format_handoff(h: &FeatureHandoff, budget: usize) -> String {
    let mut out = format!(
        "{} ({}). {}.\n",
        h.feature,
        pull_words(h.pull),
        counts_line(h)
    );
    if h.derived > 0 {
        out.push_str(&format!(
            "{} of its turn(s) named no branch and were placed by their commits: the turns that only talked are not counted.\n",
            h.derived
        ));
    }
    if let Some(spec) = spec_line(h) {
        out.push_str(&spec);
        out.push('\n');
    }
    if let Some(o) = &h.open {
        out.push_str(&format!(
            "Stopped at a request that got no outcome ({}, {}{}): \"{}\"\n",
            minute_of(o.at_ms),
            session_label(&o.session_name, &o.session_id),
            from_speaker(&o.speaker),
            o.request
        ));
    }
    let mut tail = String::new();
    if !h.asks.is_empty() {
        tail.push_str("What the person asked, newest first:\n");
        for a in &h.asks {
            tail.push_str(&format!(
                "- {}{}: \"{}\"\n",
                minute_of(a.at_ms),
                if a.correction { " (a correction)" } else { "" },
                a.request
            ));
        }
    }
    if !h.before.is_empty() {
        tail.push_str("The turns before the last one, newest first:\n");
        for t in &h.before {
            tail.push_str(&format!(
                "- Turn {} ({}{}): asked \"{}\"; ended: {}\n",
                t.turn_id,
                minute_of(t.at_ms),
                from_speaker(&t.speaker),
                clip(&t.request, 200),
                t.outcome
            ));
        }
    }
    if h.commit_count > 0 {
        tail.push_str(&commits_line(&h.shown_commits(12), h.commit_count));
        tail.push('\n');
    }
    if h.file_count > 0 {
        tail.push_str(&files_line(&h.shown_files(20), h.file_count));
        tail.push('\n');
    }
    if !h.sessions.is_empty() {
        tail.push_str("Sessions, newest first:\n");
        for s in h.sessions.iter().take(12) {
            tail.push_str(&format!(
                "- {}, {} turn(s), last {}\n",
                session_label(&s.session_name, &s.session_id),
                s.turns,
                minute_of(s.last_ms)
            ));
        }
    }
    if let Some(l) = &h.last {
        let label = format!(
            "Ended ({}, {}, turn {}): ",
            minute_of(l.at_ms),
            session_label(&l.session_name, &l.session_id),
            l.turn_id
        );
        let used = out.chars().count() + tail.chars().count() + label.chars().count() + 1;
        let room = budget.saturating_sub(used).max(400);
        out.push_str(&label);
        out.push_str(&clip_middle_line(&one_line(&l.outcome, usize::MAX), room));
        out.push('\n');
    }
    out.push_str(&tail);
    clip(out.trim_end(), budget.max(400))
}

// ------------------------------------------------------------- comparable

fn feature_words(h: &FeatureHandoff) -> HashSet<String> {
    let mut text = h.feature.replace(['/', '-', '_'], " ");
    text.push(' ');
    text.push_str(&h.spec.replace(['/', '-', '_'], " "));
    for a in &h.asks {
        text.push(' ');
        text.push_str(&a.request);
    }
    for c in &h.commits {
        text.push(' ');
        text.push_str(&c.subject);
    }
    for f in h.files.iter().take(60) {
        text.push(' ');
        text.push_str(&f.path.replace(['/', '-', '_', '.'], " "));
    }
    words(&text).into_iter().collect()
}

/// A feature that was built before and how much of a plan's words it shares.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparable {
    pub feature: String,
    pub pull: Option<u64>,
    /// The share of the plan's words, weighted by how rare each is among the
    /// features, that this feature has too: 0 to 1.
    pub share: f64,
    pub turns: usize,
    pub asked: usize,
    pub corrections: usize,
    pub sessions: usize,
    pub days: usize,
    /// Turns placed by their commits: the count is then of the turns that
    /// committed only.
    pub derived: usize,
}

/// What comparable work took.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    /// Features looked at.
    pub features: usize,
    pub comparable: Vec<Comparable>,
    /// The middle, the least and the most turns of the comparable features.
    pub turns: Option<(usize, usize, usize)>,
    /// The same for the turns the person asked for.
    pub asked: Option<(usize, usize, usize)>,
}

/// A feature shares this much of a plan's weighted words, or it is not
/// comparable.
const COMPARABLE_SHARE: f64 = 0.25;
/// And at least this many of its words.
const COMPARABLE_WORDS: usize = 3;

fn middle_least_most(mut values: Vec<usize>) -> Option<(usize, usize, usize)> {
    values.sort_unstable();
    let (least, most) = (*values.first()?, *values.last()?);
    Some((values[values.len() / 2], least, most))
}

/// The features built before that are most like `plan` (its text), at most
/// `max`, and what they took. Only counts: nothing here is a forecast.
pub fn estimate(records: &[FeatureHandoff], plan: &str, max: usize) -> Estimate {
    let wanted: HashSet<String> = words(plan).into_iter().collect();
    let sets: Vec<HashSet<String>> = records.iter().map(feature_words).collect();
    let n = records.len().max(1) as f64;
    let weight = |w: &String| {
        let df = sets.iter().filter(|s| s.contains(w)).count() as f64;
        (1.0 + n / (1.0 + df)).ln()
    };
    let all: f64 = wanted.iter().map(weight).sum();
    let mut comparable: Vec<Comparable> = records
        .iter()
        .zip(&sets)
        .filter_map(|(h, set)| {
            let shared: Vec<&String> = wanted.iter().filter(|w| set.contains(*w)).collect();
            let share = if all > 0.0 {
                shared.iter().map(|w| weight(w)).sum::<f64>() / all
            } else {
                0.0
            };
            (shared.len() >= COMPARABLE_WORDS && share >= COMPARABLE_SHARE).then(|| Comparable {
                feature: h.feature.clone(),
                pull: h.pull,
                share: (share * 100.0).round() / 100.0,
                turns: h.turns,
                asked: h.asked,
                corrections: h.corrections,
                sessions: h.sessions.len(),
                days: ((h.last_ms - h.first_ms) / (24 * 3600 * 1000)) as usize + 1,
                derived: h.derived,
            })
        })
        .collect();
    comparable.sort_by(|a, b| {
        b.share
            .partial_cmp(&a.share)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.feature.cmp(&b.feature))
    });
    comparable.truncate(max);
    Estimate {
        features: records.len(),
        turns: middle_least_most(comparable.iter().map(|c| c.turns).collect()),
        asked: middle_least_most(comparable.iter().map(|c| c.asked).collect()),
        comparable,
    }
}

/// The estimate as text.
pub fn format_estimate(e: &Estimate) -> String {
    if e.comparable.is_empty() {
        return format!(
            "None of the {} feature(s) ax kept turns of shares enough words with this plan to compare.",
            e.features
        );
    }
    let mut out = format!(
        "{} of {} feature(s) are like this plan by their words. What they took:\n",
        e.comparable.len(),
        e.features
    );
    for c in &e.comparable {
        out.push_str(&format!(
            "- {}{}: {} turn(s), {} asked by the person, {} correction(s), {} session(s), {} day(s); shares {}% of the plan's words{}\n",
            c.feature,
            c.pull.map(|n| format!(" (pull request {n})")).unwrap_or_default(),
            c.turns,
            c.asked,
            c.corrections,
            c.sessions,
            c.days,
            (c.share * 100.0).round() as i64,
            if c.derived > 0 {
                "; only its turns that committed are counted"
            } else {
                ""
            }
        ));
    }
    if let (Some((mid, least, most)), Some((asked, _, _))) = (e.turns, e.asked) {
        out.push_str(&format!(
            "In the middle: {mid} turn(s) ({least} to {most}), {asked} of them asked by the person. These are counts of earlier work, not a forecast.\n"
        ));
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 3600 * 1000;

    fn turn(
        session: &str,
        id: &str,
        request: &str,
        outcome: &str,
        branch: &str,
        at: i64,
    ) -> TurnEnd {
        TurnEnd {
            turn_id: id.into(),
            session_id: session.into(),
            session_name: format!("{session} work"),
            request: request.into(),
            outcome: outcome.into(),
            source: "hook".into(),
            at_ms: at,
            branch: branch.into(),
            ..Default::default()
        }
    }

    fn with_spec(root: &Path) {
        let dir = root.join("specs/2026-01-02-ledger");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SPEC.md"),
            "# Ledger\n\n| Phase | Delivers |\n|---|---|\n| 1. Totals | sums |\n| 2. Rounding | half-up |\n\n### Phase 2: rounding\n",
        )
        .unwrap();
    }

    #[test]
    fn a_text_names_specs_by_their_path_and_one_step() {
        assert_eq!(
            specs_named("Build `specs/2026-01-02-ledger/SPEC.md`, see /Users/me/p/docs/specs/api/SPEC.md and docs/plans/q3.md."),
            ["specs/2026-01-02-ledger", "docs/specs/api", "docs/plans/q3.md"]
        );
        assert!(specs_named("the specs are fine, respecs/x too").is_empty());
        assert_eq!(step_named("Bouw fase 2 nu").as_deref(), Some("phase 2"));
        assert_eq!(step_named("Do step B.1 first").as_deref(), Some("step B.1"));
        assert_eq!(
            step_named("Phases 2 to 7: phase 2 and phase 7"),
            None,
            "two steps name no single one"
        );
        assert_eq!(step_named("the next phase is hard"), None);
    }

    #[test]
    fn a_turn_is_bound_by_its_request_its_files_or_the_turns_before_it_on_its_branch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        with_spec(root);
        let first = record_turn(
            root,
            turn(
                "a",
                "1",
                "Build phase 2 of specs/2026-01-02-ledger/SPEC.md",
                "Rounded half-up.",
                "feat/ledger",
                DAY,
            ),
        )
        .unwrap();
        assert_eq!(
            (
                first.spec.as_str(),
                first.step.as_str(),
                first.bound_by.as_str()
            ),
            ("specs/2026-01-02-ledger", "phase 2", "request")
        );
        // The next turn on the branch says nothing of the spec: it is carried.
        let next = record_turn(
            root,
            turn(
                "b",
                "1",
                "Go on with phase 9",
                "Went on.",
                "feat/ledger",
                2 * DAY,
            ),
        )
        .unwrap();
        assert_eq!(
            (
                next.spec.as_str(),
                next.step.as_str(),
                next.bound_by.as_str()
            ),
            ("specs/2026-01-02-ledger", "phase 2", "feature"),
            "the spec has no phase 9: the step stays the one before"
        );
        // Another branch that changes the spec's files is bound by them.
        let files = record_turn(
            root,
            TurnEnd {
                files: vec!["specs/2026-01-02-ledger/EVIDENCE.md".into()],
                ..turn(
                    "c",
                    "1",
                    "Write down what was measured",
                    "Written.",
                    "docs/evidence",
                    3 * DAY,
                )
            },
        )
        .unwrap();
        assert_eq!(
            (
                files.spec.as_str(),
                files.step.as_str(),
                files.bound_by.as_str()
            ),
            ("specs/2026-01-02-ledger", "", "files")
        );
        // The default branch carries nothing, and a spec that is not there binds nothing.
        let main = record_turn(root, turn("a", "2", "Go on", "Done.", "main", 4 * DAY)).unwrap();
        assert_eq!(
            main.spec, "",
            "work on the default branch is not one line of work"
        );
        let gone = record_turn(
            root,
            turn(
                "d",
                "1",
                "Read specs/not-here/SPEC.md",
                "Not found.",
                "feat/x",
                5 * DAY,
            ),
        )
        .unwrap();
        assert_eq!(gone.spec, "");
        // What the agent named itself stands.
        let named = record_turn(
            root,
            TurnEnd {
                spec: "S-12".into(),
                plan: "P-3".into(),
                step: "B.1".into(),
                ..turn("e", "1", "Go on", "Done.", "feat/ledger", 6 * DAY)
            },
        )
        .unwrap();
        assert_eq!(
            (
                named.spec.as_str(),
                named.plan.as_str(),
                named.step.as_str(),
                named.bound_by.as_str()
            ),
            ("S-12", "P-3", "B.1", "named")
        );
    }

    #[test]
    fn a_session_that_moves_between_specs_is_counted_on_both() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        with_spec(root);
        std::fs::create_dir_all(root.join("specs/2026-02-03-refunds")).unwrap();
        record_turn(
            root,
            turn(
                "a",
                "1",
                "Start specs/2026-01-02-ledger",
                "Started.",
                "feat/ledger",
                DAY,
            ),
        )
        .unwrap();
        record_turn(
            root,
            turn(
                "a",
                "2",
                "Now specs/2026-02-03-refunds please",
                "Started.",
                "feat/refunds",
                2 * DAY,
            ),
        )
        .unwrap();
        record_turn(root, turn("b", "1", "Hello", "Hi.", "main", 3 * DAY)).unwrap();
        let (list, coverage) = features(root);
        assert_eq!(
            (
                coverage.bound,
                coverage.specs,
                coverage.sessions,
                coverage.sessions_bound,
                coverage.sessions_on_more_specs
            ),
            (2, 2, 2, 1, 1)
        );
        assert_eq!(coverage.bound_now, 0, "both were bound when they were kept");
        let refunds = list.iter().find(|f| f.feature == "feat/refunds").unwrap();
        assert_eq!(refunds.spec, "specs/2026-02-03-refunds");
    }

    #[test]
    fn the_record_of_a_feature_follows_its_turns() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        record_turn(
            root,
            TurnEnd {
                files: vec!["src/ledger.rs".into()],
                commits: vec!["abc1234 Round the total".into()],
                ..turn(
                    "a",
                    "1",
                    "The total is off by a cent",
                    "Rounded half-up.",
                    "feat/ledger",
                    DAY,
                )
            },
        )
        .unwrap();
        record_turn(
            root,
            turn(
                "a",
                "2",
                "Nee, dat klopt niet: refunds round down",
                "Refunds round down now.",
                "feat/ledger",
                DAY + 10,
            ),
        )
        .unwrap();
        // A background task's report is not the person's.
        record_turn(
            root,
            TurnEnd {
                speaker: "Task update".into(),
                ..turn(
                    "a",
                    "3",
                    "The tests finished",
                    "All green.",
                    "feat/ledger",
                    DAY + 20,
                )
            },
        )
        .unwrap();
        // Another session stops at a request: kept first without an outcome.
        record_turn(
            root,
            turn(
                "b",
                "1",
                "Add the yearly report",
                "",
                "feat/ledger",
                2 * DAY,
            ),
        )
        .unwrap();
        // The default branch is no feature.
        record_turn(
            root,
            turn("c", "1", "Unrelated", "Done.", "main", 2 * DAY + 5),
        )
        .unwrap();

        let all = handoffs(root);
        assert_eq!(all.len(), 1, "{all:?}");
        let h = &all[0];
        assert_eq!(
            (
                h.feature.as_str(),
                h.turns,
                h.asked,
                h.corrections,
                h.sessions.len()
            ),
            ("feat/ledger", 4, 3, 1, 2)
        );
        assert_eq!(
            h.open.as_ref().map(|o| o.request.as_str()),
            Some("Add the yearly report")
        );
        let last = h.last.as_ref().unwrap();
        assert_eq!(
            (last.turn_id.as_str(), last.outcome.as_str()),
            ("3", "All green.")
        );
        assert_eq!(
            h.before
                .iter()
                .map(|t| t.turn_id.as_str())
                .collect::<Vec<_>>(),
            ["2", "1"]
        );
        assert_eq!(
            h.asks
                .iter()
                .map(|a| (a.request.as_str(), a.correction))
                .collect::<Vec<_>>(),
            [
                ("Add the yearly report", false),
                ("Nee, dat klopt niet: refunds round down", true),
                ("The total is off by a cent", false)
            ]
        );
        assert_eq!((h.commit_count, h.file_count), (1, 1));
        assert_eq!(h.sessions[0].session_id, "b", "newest first");

        // The same turn kept again with its outcome is one turn, and no open request.
        record_turn(
            root,
            turn(
                "b",
                "1",
                "Add the yearly report",
                "The report is there.",
                "feat/ledger",
                2 * DAY,
            ),
        )
        .unwrap();
        let h = find_handoff(root, "ledger").unwrap();
        assert_eq!((h.turns, h.asked), (4, 3));
        assert!(h.open.is_none());
        assert_eq!(h.last.as_ref().unwrap().outcome, "The report is there.");

        // Built again from the turns file, the record is the same.
        std::fs::remove_dir_all(features_dir(root)).unwrap();
        let again = find_handoff(root, "feat/ledger").unwrap();
        assert_eq!(
            again, h,
            "a record built from the turns file equals the one kept turn by turn"
        );

        let text = format_handoff(&h, 4_000);
        assert!(
            text.starts_with(&format!(
                "feat/ledger (no merge commit found). 4 turn(s) in 2 session(s), {} to {}; 3 asked by the person, 1 of them a correction.\nEnded (",
                day_of(DAY),
                day_of(2 * DAY)
            )),
            "{text}"
        );
        assert!(text.contains("- Turn 3 ("), "{text}");
        assert!(find_handoff(root, "nothing").is_err());
    }

    #[test]
    fn a_record_does_not_depend_on_the_order_its_turns_arrive_in() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut kept: Vec<TurnDigest> = Vec::new();
        for (i, (session, outcome, speaker)) in [
            ("a", "Started.", ""),
            ("a", "Rounded.", ""),
            ("b", "All green.", "Task update"),
            ("b", "", ""),
            ("c", "Refunds too.", ""),
            ("a", "", ""),
        ]
        .iter()
        .enumerate()
        {
            kept.push(
                record_turn(
                    root,
                    TurnEnd {
                        files: vec![format!("src/f{}.rs", i % 3)],
                        // Two turns name the same commit: the first one made it.
                        commits: vec![format!("abc123{} Commit {}", i / 2, i / 2)],
                        speaker: (*speaker).into(),
                        ..turn(
                            session,
                            &format!("{i}"),
                            &format!("Request {}", i % 4),
                            outcome,
                            "feat/ledger",
                            DAY + i as i64 * 10,
                        )
                    },
                )
                .unwrap(),
            );
        }
        let folded = |order: &[usize]| {
            let mut record = FeatureHandoff::new("feat/ledger");
            for i in order {
                record.fold(&kept[*i], false);
            }
            record
        };
        let in_order = folded(&[0, 1, 2, 3, 4, 5]);
        assert_eq!(in_order.last.as_ref().unwrap().turn_id, "4");
        assert_eq!(
            in_order.open.as_ref().map(|o| o.turn_id.as_str()),
            Some("5"),
            "the request after the last outcome; turn 3 got an answer after it"
        );
        assert_eq!(
            in_order
                .before
                .iter()
                .map(|t| t.turn_id.as_str())
                .collect::<Vec<_>>(),
            ["2", "1", "0"]
        );
        assert_eq!(
            in_order.shown_files(1),
            ["src/f2.rs"],
            "the file of the newest turn"
        );
        for order in [[5, 4, 3, 2, 1, 0], [3, 0, 5, 2, 4, 1], [4, 5, 0, 1, 3, 2]] {
            assert_eq!(folded(&order), in_order, "{order:?}");
        }
        assert_eq!(
            find_handoff(root, "feat/ledger").unwrap(),
            in_order,
            "and the record ax kept as the turns came"
        );
    }

    #[test]
    fn the_feature_of_a_new_chat_is_told_by_its_prompt_or_its_branch() {
        let mut ledger = FeatureHandoff::new("feat/ledger");
        ledger.pull = Some(7);
        ledger.spec = "specs/2026-01-02-ledger".into();
        let refunds = FeatureHandoff::new("feat/refunds");
        let records = vec![ledger, refunds];
        let told = |branch: &str, prompt: &str| {
            chat_feature(Some("main"), branch, prompt, &records).map(|f| (f.handoff.feature, f.by))
        };
        assert_eq!(told("main", "Go on"), None);
        assert_eq!(
            told("feat/refunds", "Go on"),
            Some(("feat/refunds".into(), "branch".into()))
        );
        for prompt in [
            "Go on with feat/ledger.",
            "What is left of pull request 7?",
            "Look at PR #7",
            "Phase 2 of specs/2026-01-02-ledger/SPEC.md",
        ] {
            assert_eq!(
                told("feat/refunds", prompt),
                Some(("feat/ledger".into(), "prompt".into())),
                "{prompt}"
            );
        }
        assert_eq!(
            told("main", "step 7 of the plan"),
            None,
            "a bare number names no pull request"
        );
        assert_eq!(
            told("feat/unknown", "Go on"),
            None,
            "a branch without a kept turn"
        );
    }

    #[test]
    fn a_chat_does_not_get_its_own_turns_handed_over() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        record_turn(
            root,
            turn("a", "1", "Start the ledger", "Started.", "feat/ledger", DAY),
        )
        .unwrap();
        record_turn(root, turn("me", "1", "Go on", "", "feat/ledger", 2 * DAY)).unwrap();
        let h = find_handoff(root, "feat/ledger").unwrap().without("me");
        assert!(h.open.is_none());
        assert_eq!(h.asks.len(), 1);
        assert_eq!(h.last.as_ref().unwrap().session_id, "a");
        let only = find_handoff(root, "feat/ledger").unwrap().without("a");
        assert!(only.last.is_none() && only.open.is_some());
    }

    #[test]
    fn what_comparable_features_took_is_counted_not_forecast() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (i, (branch, ask)) in [
            (
                "feat/ledger-rounding",
                "Round the ledger totals half-up for invoices",
            ),
            (
                "feat/ledger-refunds",
                "Refunds in the ledger round down for invoices",
            ),
            ("feat/dark-mode", "Add a dark theme to the admin"),
        ]
        .iter()
        .enumerate()
        {
            for n in 0..=i {
                record_turn(
                    root,
                    turn(
                        "s",
                        &format!("{i}-{n}"),
                        ask,
                        "Done.",
                        branch,
                        DAY * (i as i64 + 1) + n as i64,
                    ),
                )
                .unwrap();
            }
        }
        let records = handoffs(root);
        let e = estimate(
            &records,
            "Plan: round the ledger invoices totals per customer",
            5,
        );
        assert_eq!(
            e.comparable
                .iter()
                .map(|c| c.feature.as_str())
                .collect::<Vec<_>>(),
            ["feat/ledger-rounding", "feat/ledger-refunds"],
            "{e:?}"
        );
        assert_eq!(e.turns, Some((2, 1, 2)));
        let text = format_estimate(&e);
        assert!(
            text.starts_with("2 of 3 feature(s) are like this plan by their words."),
            "{text}"
        );
        assert!(text.contains("not a forecast"), "{text}");
        let none = estimate(&records, "Translate the docs to French", 5);
        assert!(none.comparable.is_empty());
        assert!(format_estimate(&none).starts_with("None of the 3 feature(s)"));
    }

    #[test]
    fn a_correction_rejects_or_redoes_the_answer_before_it() {
        let d = |request: &str, speaker: &str| TurnDigest {
            speaker: speaker.into(),
            ..record_turn(
                tempfile::tempdir().unwrap().path(),
                turn("s", "1", request, "x", "", DAY),
            )
            .unwrap()
        };
        assert!(is_correction(&d("Nee je moet doorgaan", "")));
        assert!(is_correction(&d("No, the other file", "")));
        assert!(is_correction(&d("Het werkt niet op de Mac", "")));
        assert!(is_correction(&d("That's not what I asked", "")));
        assert!(!is_correction(&d("Ja", "")));
        assert!(
            !is_correction(&d("Notes on the release", "")),
            "a word that starts with no"
        );
        assert!(
            !is_correction(&d("No, wrong", "Task update")),
            "not the person"
        );
    }
}
