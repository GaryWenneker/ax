//! Emoji moments: the `chat.emoji` setting, the `emoji-moments` rule text it
//! injects, and the detector the turn hook uses to count emoji outside the
//! allowed moments.
//!
//! `chat.emoji` is `moments` (default), `off` or `free`. `chat.emojiMoments`
//! maps a moment (`done`, `passed`, `failed`, `warning`, `waiting`,
//! `restart`) to its emoji. The project's `ax.json` decides, then
//! `~/.ax/config.json`, then the defaults.

use std::path::Path;

use serde_json::Value;

use crate::types::{MatchResult, MatchedRule};

pub const RULE_ID: &str = "emoji-moments";
pub const TEMPLATE: &str = include_str!("../templates/rules/emoji-moments.mdc");

/// Each moment: key, emoji by default, the words the rule uses.
pub const MOMENTS: &[(&str, &str, &str)] = &[
    ("done", "\u{2705}", "task done"),
    ("passed", "\u{1F7E2}", "build/tests passed"),
    ("failed", "\u{1F534}", "build/tests failed"),
    (
        "warning",
        "\u{26A0}\u{FE0F}",
        "warning, risk or irreversible step",
    ),
    (
        "waiting",
        "\u{270B}",
        "waiting for the user's decision or password",
    ),
    ("restart", "\u{1F504}", "restart or install"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmojiMode {
    Off,
    Moments,
    Free,
}

impl EmojiMode {
    pub const OPTIONS: &'static [(&'static str, &'static str)] =
        &[("moments", "Moments"), ("off", "Off"), ("free", "Free")];

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "moments" => Some(Self::Moments),
            "free" => Some(Self::Free),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Moments => "moments",
            Self::Free => "free",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmojiStyle {
    pub mode: EmojiMode,
    /// One emoji per moment, in [`MOMENTS`] order.
    pub moments: Vec<(String, String)>,
}

impl Default for EmojiStyle {
    fn default() -> Self {
        Self {
            mode: EmojiMode::Moments,
            moments: MOMENTS
                .iter()
                .map(|(k, e, _)| ((*k).to_string(), (*e).to_string()))
                .collect(),
        }
    }
}

impl EmojiStyle {
    /// The style from config layers, first one that sets a value wins.
    pub fn from_layers(layers: &[Option<&Value>]) -> Self {
        let mut style = Self::default();
        let chat = |layer: &&Value| layer.get("chat").cloned();
        let chats: Vec<Value> = layers.iter().flatten().filter_map(chat).collect();
        if let Some(mode) = chats.iter().find_map(|c| {
            c.get("emoji")
                .and_then(Value::as_str)
                .and_then(EmojiMode::parse)
        }) {
            style.mode = mode;
        }
        for (key, emoji) in style.moments.iter_mut() {
            if let Some(value) = chats.iter().find_map(|c| {
                c.pointer(&format!("/emojiMoments/{key}"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|v| is_single_emoji(v))
            }) {
                *emoji = value.to_string();
            }
        }
        style
    }

    /// The style of the project at `root`: its `ax.json`, then the machine config.
    pub fn load(root: &Path) -> Self {
        let read = |path: &Path| {
            std::fs::read_to_string(path)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        };
        let project = read(&root.join("ax.json"));
        let machine = crate::paths::home_dir().and_then(|h| read(&h.join(".ax/config.json")));
        Self::from_layers(&[project.as_ref(), machine.as_ref()])
    }

    pub fn moments_json(&self) -> Value {
        Value::Object(
            self.moments
                .iter()
                .map(|(k, e)| (k.clone(), Value::String(e.clone())))
                .collect(),
        )
    }

    /// The rule body this style injects; `None` for `free`.
    pub fn rule_body(&self) -> Option<String> {
        match self.mode {
            EmojiMode::Free => None,
            EmojiMode::Off => Some(
                "# No emoji\n\nNever use emoji in answers, status lines, code, commits, PRs or docs.\n"
                    .into(),
            ),
            EmojiMode::Moments => {
                let list: Vec<String> = MOMENTS
                    .iter()
                    .zip(&self.moments)
                    .map(|((_, _, words), (_, emoji))| format!("{emoji} {words}"))
                    .collect();
                Some(format!(
                    "# Emoji only at fixed moments\n\nAt most one emoji per answer, at the start of one status line, and only for:\n{}.\n\nNever in explanations, code, commits, PRs, docs, or mid-sentence.\n",
                    list.join(" · ")
                ))
            }
        }
    }

    /// Emoji allowed at the start of a status line (variation selectors dropped).
    fn allowed(&self) -> Vec<String> {
        self.moments.iter().map(|(_, e)| normalize(e)).collect()
    }
}

/// The body of the bundled template, without its frontmatter.
pub fn template_body() -> &'static str {
    TEMPLATE
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map_or(TEMPLATE, |(_, body)| body)
}

/// Make a match follow `chat.emoji`: `free` drops the rule, `off` and
/// `moments` inject the rendered text. A user-edited rule file is kept as it
/// is under `moments`. A project that switched the bundled rule off gets none.
/// Bodies are stable, so an unchanged rule is compacted after its first
/// injection in a session like every other rule.
pub fn apply_to_match(root: &Path, result: &mut MatchResult) {
    let style = EmojiStyle::load(root);
    let switched_off = crate::seeding::read_selection(&crate::seeding::Target::project(root))
        .is_some_and(|s| s.get(&format!("rule:{RULE_ID}")) == Some(false));
    if apply_style(&style, switched_off, &mut result.rules) {
        result.inject = crate::format::format_inject_block(
            &result.rules,
            &result.skills,
            crate::matcher::max_inject_chars(),
        );
    }
}

/// Returns whether `rules` changed.
pub fn apply_style(style: &EmojiStyle, switched_off: bool, rules: &mut Vec<MatchedRule>) -> bool {
    let at = rules.iter().position(|r| r.id == RULE_ID);
    let Some(body) = style.rule_body().filter(|_| !switched_off) else {
        return at.map(|i| rules.remove(i)).is_some();
    };
    match at {
        Some(i) => {
            let edited = rules[i].body.trim() != template_body().trim();
            if style.mode == EmojiMode::Moments && edited {
                return false;
            }
            if rules[i].body == body {
                return false;
            }
            rules[i].body = body;
        }
        None => rules.push(MatchedRule {
            id: RULE_ID.into(),
            level: "WARNING".into(),
            score: 100,
            reason: "alwaysApply".into(),
            always_apply: true,
            body,
            properties: Default::default(),
        }),
    }
    true
}

// ---------------------------------------------------------------------------
// Detector

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmojiScan {
    /// Emoji outside code.
    pub emoji: u32,
    /// Emoji the style does not allow.
    pub violations: u32,
    /// The first offending line, clipped.
    pub sample: String,
}

/// Count the emoji of an answer outside code, and those the style forbids:
/// under `moments` one allowed emoji at the start of a line is fine, every
/// other one is a violation; under `off` every emoji is one; `free` none.
pub fn scan(text: &str, style: &EmojiStyle) -> EmojiScan {
    let mut out = EmojiScan::default();
    if style.mode == EmojiMode::Free {
        return out;
    }
    let allowed = style.allowed();
    let mut used_moment = false;
    let mut fence: Option<(char, usize)> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(marker) = fence_marker(trimmed) {
            match fence {
                None => fence = Some(marker),
                Some((c, n)) if marker.0 == c && marker.1 >= n && is_closing(trimmed) => {
                    fence = None
                }
                Some(_) => {}
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        // A quote (`> …`) is someone else's text, and a line that lists two or more of the
        // allowed moment emoji is the rule's own legend being quoted or explained: neither is
        // the agent decorating its answer.
        if trimmed.starts_with('>') {
            continue;
        }
        let prose = strip_inline_code(line);
        if is_legend(&prose, &allowed) {
            continue;
        }
        let lead = prose
            .trim_start()
            .trim_start_matches(['-', '*', '>', ' '])
            .trim_start();
        let lead_offset = prose.len() - lead.len();
        let mut bad_here = false;
        for (start, cluster) in emoji_clusters(&prose) {
            out.emoji += 1;
            let ok = style.mode == EmojiMode::Moments
                && !used_moment
                && start == lead_offset
                && allowed.contains(&normalize(cluster));
            if ok {
                used_moment = true;
            } else {
                out.violations += 1;
                bad_here = true;
            }
        }
        if bad_here && out.sample.is_empty() {
            out.sample = line.trim().chars().take(160).collect();
        }
    }
    out
}

/// Whether `line` names two or more different allowed moment emoji: the rule's legend
/// ("✅ task done · 🟢 build passed"), quoted or explained, not decoration.
fn is_legend(line: &str, allowed: &[String]) -> bool {
    let mut seen: Vec<String> = Vec::new();
    for (_, cluster) in emoji_clusters(line) {
        let e = normalize(cluster);
        if allowed.contains(&e) && !seen.contains(&e) {
            seen.push(e);
        }
    }
    seen.len() >= 2
}

fn fence_marker(line: &str) -> Option<(char, usize)> {
    let c = line.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = line.chars().take_while(|x| *x == c).count();
    (n >= 3).then_some((c, n))
}

fn is_closing(line: &str) -> bool {
    line.trim_start_matches(['`', '~']).trim().is_empty()
}

/// The line with every inline code span blanked out (byte offsets kept).
fn strip_inline_code(line: &str) -> String {
    if !line.contains('`') {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('`') {
        out.push_str(&rest[..open]);
        let ticks = rest[open..].chars().take_while(|c| *c == '`').count();
        let after = &rest[open + ticks..];
        let closer = "`".repeat(ticks);
        match after.find(&closer) {
            Some(close) => {
                let span = ticks * 2 + close;
                out.extend(std::iter::repeat_n(' ', span));
                rest = &after[close + ticks..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn normalize(emoji: &str) -> String {
    emoji
        .chars()
        .filter(|c| *c != '\u{FE0F}' && *c != '\u{FE0E}')
        .collect()
}

/// Whether `text` is exactly one emoji (a ZWJ sequence counts as one).
pub fn is_single_emoji(text: &str) -> bool {
    let clusters = emoji_clusters(text);
    clusters.len() == 1 && clusters[0].0 == 0 && clusters[0].1.len() == text.len()
}

/// Emoji with default emoji presentation.
fn presentation(c: u32) -> bool {
    matches!(c,
        0x231A..=0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE
        | 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1
        | 0x26AA..=0x26AB | 0x26BD..=0x26BE | 0x26C4..=0x26C5 | 0x26CE | 0x26D4
        | 0x26EA | 0x26F2..=0x26F3 | 0x26F5 | 0x26FA | 0x26FD | 0x2705
        | 0x270A..=0x270B | 0x2728 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757
        | 0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55
        | 0x1F004 | 0x1F0CF | 0x1F18E | 0x1F191..=0x1F19A | 0x1F1E6..=0x1F1FF
        | 0x1F201 | 0x1F21A | 0x1F22F | 0x1F232..=0x1F236 | 0x1F238..=0x1F23A
        | 0x1F250..=0x1F251 | 0x1F300..=0x1F64F | 0x1F680..=0x1F6FF
        | 0x1F7E0..=0x1F7FF | 0x1F900..=0x1F9FF | 0x1FA70..=0x1FAFF)
}

/// Pictographs that are text by default and become emoji with U+FE0F.
fn text_pictograph(c: u32) -> bool {
    matches!(c,
        0xA9 | 0xAE | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x21AA
        | 0x2300..=0x23FF | 0x24C2 | 0x25AA..=0x25FE | 0x2600..=0x27BF
        | 0x2934..=0x2935 | 0x2B05..=0x2B55 | 0x3030 | 0x303D | 0x3297 | 0x3299
        | 0x1F000..=0x1FAFF)
}

fn keycap_base(c: char) -> bool {
    c.is_ascii_digit() || c == '#' || c == '*'
}

/// `(byte offset, cluster)` of each emoji in `text`.
fn emoji_clusters(text: &str) -> Vec<(usize, &str)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let next_is = |i: usize, want: char| chars.get(i).is_some_and(|(_, c)| *c == want);
    while i < chars.len() {
        let (start, c) = chars[i];
        let cp = c as u32;
        let mut j;
        if keycap_base(c) && next_is(i + 1, '\u{FE0F}') && next_is(i + 2, '\u{20E3}') {
            j = i + 3;
        } else if presentation(cp) || (text_pictograph(cp) && next_is(i + 1, '\u{FE0F}')) {
            j = i + 1;
            // A flag is two regional indicators.
            if (0x1F1E6..=0x1F1FF).contains(&cp)
                && chars
                    .get(j)
                    .is_some_and(|(_, n)| (0x1F1E6..=0x1F1FF).contains(&(*n as u32)))
            {
                j += 1;
            }
            loop {
                while chars.get(j).is_some_and(|(_, m)| modifier(*m as u32)) {
                    j += 1;
                }
                let joins = next_is(j, '\u{200D}')
                    && chars.get(j + 1).is_some_and(|(_, n)| {
                        text_pictograph(*n as u32) || presentation(*n as u32)
                    });
                if !joins {
                    break;
                }
                j += 2;
            }
        } else {
            i += 1;
            continue;
        }
        let end = chars.get(j).map_or(text.len(), |(o, _)| *o);
        out.push((start, &text[start..end]));
        i = j;
    }
    out
}

/// Variation selectors, skin tones, the keycap mark and tag characters.
fn modifier(c: u32) -> bool {
    matches!(c, 0xFE0E | 0xFE0F | 0x1F3FB..=0x1F3FF | 0x20E3 | 0xE0020..=0xE007F)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn moments() -> EmojiStyle {
        EmojiStyle::default()
    }

    #[test]
    fn default_body_is_the_template() {
        assert_eq!(
            moments().rule_body().unwrap().trim(),
            template_body().trim()
        );
    }

    #[test]
    fn settings_change_the_injected_text() {
        let off = EmojiStyle::from_layers(&[Some(&json!({"chat": {"emoji": "off"}}))]);
        assert!(off.rule_body().unwrap().contains("Never use emoji"));
        let free = EmojiStyle::from_layers(&[Some(&json!({"chat": {"emoji": "free"}}))]);
        assert_eq!(free.rule_body(), None);
        let custom = EmojiStyle::from_layers(&[
            Some(&json!({"chat": {"emojiMoments": {"done": "\u{1F389}", "failed": "not one"}}})),
            Some(&json!({"chat": {"emoji": "off"}})),
        ]);
        assert_eq!(
            custom.mode,
            EmojiMode::Off,
            "machine layer applies when the project is silent"
        );
        let custom = EmojiStyle {
            mode: EmojiMode::Moments,
            ..custom
        };
        let body = custom.rule_body().unwrap();
        assert!(body.contains("\u{1F389} task done"));
        assert!(
            body.contains("\u{1F534} build/tests failed"),
            "an invalid emoji keeps the default"
        );
    }

    fn rule(body: &str) -> MatchedRule {
        MatchedRule {
            id: RULE_ID.into(),
            level: "WARNING".into(),
            score: 100,
            reason: "alwaysApply".into(),
            always_apply: true,
            body: body.into(),
            properties: Default::default(),
        }
    }

    #[test]
    fn apply_style_follows_the_mode() {
        let mut rules = vec![];
        assert!(apply_style(&moments(), false, &mut rules));
        assert_eq!(rules.len(), 1, "injected even without a seeded file");
        let free = EmojiStyle {
            mode: EmojiMode::Free,
            ..moments()
        };
        assert!(apply_style(&free, false, &mut rules));
        assert!(rules.is_empty());
        let mut rules = vec![rule(template_body())];
        let off = EmojiStyle {
            mode: EmojiMode::Off,
            ..moments()
        };
        apply_style(&off, false, &mut rules);
        assert!(rules[0].body.contains("Never use emoji"));
        // A user's own text is kept under moments.
        let mut rules = vec![rule("my own emoji rule")];
        assert!(!apply_style(&moments(), false, &mut rules));
        assert_eq!(rules[0].body, "my own emoji rule");
        // Switched off in the selection: nothing.
        let mut rules = vec![rule(template_body())];
        apply_style(&moments(), true, &mut rules);
        assert!(rules.is_empty());
    }

    #[test]
    fn one_status_emoji_is_allowed() {
        let s = scan("Fixed the bug.\n\n\u{2705} Done: tests pass.", &moments());
        assert_eq!((s.emoji, s.violations), (1, 0));
    }

    #[test]
    fn warning_with_variation_selector_counts_once() {
        let s = scan("\u{26A0}\u{FE0F} This deletes the branch.", &moments());
        assert_eq!((s.emoji, s.violations), (1, 0));
        // Without the selector it is the plain sign, no emoji.
        assert_eq!(scan("\u{26A0} text sign", &moments()).emoji, 0);
    }

    #[test]
    fn zwj_sequences_are_one_emoji() {
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let s = scan(&format!("Nice {family} work"), &moments());
        assert_eq!((s.emoji, s.violations), (1, 1));
        assert!(is_single_emoji(family));
        assert!(is_single_emoji("\u{1F44D}\u{1F3FD}"));
        assert!(is_single_emoji("\u{1F1F3}\u{1F1F1}"));
        assert!(!is_single_emoji("\u{2705}\u{2705}"));
        assert!(!is_single_emoji("ok"));
    }

    #[test]
    fn mid_sentence_extra_and_unknown_emoji_are_violations() {
        let s = scan("All good \u{2705} here", &moments());
        assert_eq!(s.violations, 1, "mid-sentence");
        let s = scan("\u{2705} Done\n\u{1F7E2} Tests passed", &moments());
        assert_eq!(s.violations, 1, "a second one");
        let s = scan("\u{1F680} Shipped", &moments());
        assert_eq!(s.violations, 1, "not a moment");
        assert_eq!(s.sample, "\u{1F680} Shipped");
        let s = scan("- \u{2705} Done", &moments());
        assert_eq!(s.violations, 0, "a list marker before the status is fine");
    }

    #[test]
    fn code_does_not_count() {
        let text = "Here:\n```rust\nlet s = \"\u{1F680}\u{2705}\";\n```\nand `\u{1F525}` inline.\n~~~\n\u{1F389}\n~~~\n\u{2705} Done";
        let s = scan(text, &moments());
        assert_eq!((s.emoji, s.violations), (1, 0));
    }

    #[test]
    fn off_counts_every_emoji_and_free_none() {
        let off = EmojiStyle {
            mode: EmojiMode::Off,
            ..moments()
        };
        assert_eq!(scan("\u{2705} Done", &off).violations, 1);
        let free = EmojiStyle {
            mode: EmojiMode::Free,
            ..moments()
        };
        assert_eq!(scan("\u{1F680}\u{1F680}", &free), EmojiScan::default());
    }

    #[test]
    fn quoting_the_rule_is_not_a_violation() {
        // An answer about the rule quotes its legend and its text: that is not decoration.
        let text = "De regel zegt:\n- Alleen voor vaste momenten: \u{2705} taak klaar \u{00B7} \u{1F7E2} build/tests geslaagd \u{00B7} \u{1F534} build/tests gefaald\n> Maximaal \u{00E9}\u{00E9}n emoji per antwoord: \u{2705} of \u{1F534}\n\u{2705} Klaar";
        let s = scan(text, &moments());
        assert_eq!(s.violations, 0, "{s:?}");
        // Decoration in the agent's own words still counts.
        let s = scan("Klaar \u{1F680} en getest \u{2705}", &moments());
        assert_eq!(s.violations, 2);
        assert_eq!(scan("Gelukt \u{1F389}\u{1F389}", &moments()).violations, 2);
    }

    #[test]
    fn plain_symbols_are_not_emoji() {
        let s = scan(
            "a -> b \u{2192} c \u{2713} \u{00A9} \u{2122} \u{2022} \u{2605}",
            &moments(),
        );
        assert_eq!(s.emoji, 0);
    }

    #[test]
    fn scanning_a_long_answer_is_fast() {
        let mut text = String::new();
        for i in 0..2_000 {
            text.push_str(&format!(
                "Line {i} with `code` and words \u{2192} more text\n"
            ));
        }
        text.push_str("\u{2705} Done\n");
        let started = std::time::Instant::now();
        let s = scan(&text, &moments());
        assert_eq!(s.violations, 0);
        assert!(
            // A linear scan takes about 1 ms; a quadratic one takes seconds. The
            // margin leaves room for a loaded CI runner in a debug build.
            started.elapsed() < std::time::Duration::from_millis(250),
            "{:?}",
            started.elapsed()
        );
    }
}
