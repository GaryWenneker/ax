//! Vault paths and page text ↔ policy/memory rows. No IO.

use std::collections::HashMap;
use std::path::Path;

use ax_memory::{MemoryRow, RememberInput};
use ax_policy::{
    parse_rule_file, parse_skill_file, serialize_rule, serialize_skill, PolicyRuleDoc,
    PolicySkillDoc, RuleFrontmatter, SkillFrontmatter, ValidationError,
};
use serde::{Deserialize, Serialize};

pub const DRAFTS_PAGE: &str = "DRAFTS.md";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Rules,
    Skills,
    Memories,
}

impl Area {
    pub const ALL: [Area; 3] = [Area::Rules, Area::Skills, Area::Memories];

    pub fn dir(self) -> &'static str {
        match self {
            Area::Rules => "rules",
            Area::Skills => "skills",
            Area::Memories => "memories",
        }
    }

    fn from_dir(s: &str) -> Option<Area> {
        Area::ALL.into_iter().find(|a| a.dir() == s)
    }
}

/// What a vault path refers to. `path` is relative, without leading or trailing `/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Root,
    AreaDir(Area),
    Page(Area, String),
    Drafts,
    /// macOS metadata (`._*`, `.DS_Store`): accepted and discarded.
    Junk,
    /// Anything else (`.obsidian/**`, attachments): bytes stored in `dav_files`.
    Stored(String),
}

pub fn classify(path: &str) -> Target {
    let path = path.trim_matches('/');
    if path.is_empty() {
        return Target::Root;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    if name.starts_with("._") || name == ".DS_Store" {
        return Target::Junk;
    }
    if path == DRAFTS_PAGE {
        return Target::Drafts;
    }
    let mut parts = path.splitn(2, '/');
    let head = parts.next().unwrap_or("");
    let Some(area) = Area::from_dir(head) else {
        return Target::Stored(path.to_string());
    };
    match parts.next() {
        None => Target::AreaDir(area),
        Some(rest) if !rest.contains('/') && rest.len() > 3 && rest.ends_with(".md") => {
            Target::Page(area, rest[..rest.len() - 3].to_string())
        }
        Some(_) => Target::Stored(path.to_string()),
    }
}

pub fn page_path(area: Area, stem: &str) -> String {
    format!("{}/{stem}.md", area.dir())
}

fn has_frontmatter(text: &str) -> bool {
    text.trim_start().starts_with("---")
}

fn describe(v: &ValidationError) -> String {
    if v.fields.is_empty() {
        return v.error.clone();
    }
    let mut fields: Vec<_> = v.fields.iter().map(|(k, m)| format!("{k}: {m}")).collect();
    fields.sort();
    format!("{} ({})", v.error, fields.join("; "))
}

pub fn rule_page(doc: &PolicyRuleDoc) -> String {
    serialize_rule(&doc.frontmatter, &doc.body)
}

pub fn skill_page(doc: &PolicySkillDoc) -> String {
    serialize_skill(&doc.frontmatter, &doc.body)
}

/// Turn a written rule page into a save. `Err` is the draft reason.
pub fn rule_from_page(
    stem: &str,
    text: &str,
    existing: Option<&PolicyRuleDoc>,
) -> Result<(RuleFrontmatter, String), String> {
    if text.trim().is_empty() {
        return Err("empty page".into());
    }
    let path = Path::new("page.md");
    if has_frontmatter(text) {
        let doc = parse_rule_file(path, text).map_err(|v| describe(&v))?;
        if doc.frontmatter.id != stem {
            return Err(format!(
                "id does not match file name (id: {}, file: {stem}.md)",
                doc.frontmatter.id
            ));
        }
        return Ok((doc.frontmatter, doc.body));
    }
    if let Some(doc) = existing {
        return Ok((doc.frontmatter.clone(), text.trim().to_string()));
    }
    let raw = format!("---\nid: {stem}\nlevel: INFO\ntriggers: [\"{stem}\"]\n---\n\n{text}");
    let doc = parse_rule_file(path, &raw).map_err(|v| describe(&v))?;
    Ok((doc.frontmatter, doc.body))
}

/// Turn a written skill page into a save. `Err` is the draft reason.
pub fn skill_from_page(
    stem: &str,
    text: &str,
    existing: Option<&PolicySkillDoc>,
) -> Result<(SkillFrontmatter, String), String> {
    if text.trim().is_empty() {
        return Err("empty page".into());
    }
    let path = Path::new("SKILL.md");
    if has_frontmatter(text) {
        let doc = parse_skill_file(path, text).map_err(|v| describe(&v))?;
        if doc.frontmatter.name != stem {
            return Err(format!(
                "name does not match file name (name: {}, file: {stem}.md)",
                doc.frontmatter.name
            ));
        }
        return Ok((doc.frontmatter, doc.body));
    }
    if let Some(doc) = existing {
        return Ok((doc.frontmatter.clone(), text.trim().to_string()));
    }
    let raw = format!("---\nname: {stem}\ndescription: {stem}\n---\n\n{text}");
    let doc = parse_skill_file(path, &raw).map_err(|v| describe(&v))?;
    Ok((doc.frontmatter, doc.body))
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct MemoryFrontmatter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files: Option<Vec<String>>,
}

pub fn memory_page(row: &MemoryRow) -> String {
    let fm = MemoryFrontmatter {
        id: Some(row.id.clone()),
        kind: Some(row.kind.clone()),
        tags: Some(row.tags.clone()),
        files: Some(row.files.clone()),
    };
    let yaml = serde_yaml::to_string(&fm).unwrap_or_default();
    format!("---\n{}---\n\n{}", yaml, row.body.trim())
}

/// A parsed memory page. `None` fields were absent and keep the stored value.
#[derive(Debug)]
pub struct MemoryDraft {
    pub id: Option<String>,
    pub title: String,
    pub body: String,
    pub kind: Option<String>,
    pub tags: Option<Vec<String>>,
    pub files: Option<Vec<String>>,
}

impl MemoryDraft {
    pub fn into_input(self, existing: Option<&MemoryRow>) -> RememberInput {
        RememberInput {
            title: self.title,
            body: self.body,
            kind: self.kind.or_else(|| existing.map(|m| m.kind.clone())),
            tags: self
                .tags
                .or_else(|| existing.map(|m| m.tags.clone()))
                .unwrap_or_default(),
            files: self
                .files
                .or_else(|| existing.map(|m| m.files.clone()))
                .unwrap_or_default(),
            source: Some("obsidian".into()),
        }
    }
}

pub fn memory_from_page(stem: &str, text: &str) -> Result<MemoryDraft, String> {
    let (fm, body) = if has_frontmatter(text) {
        let (yaml, body) = ax_policy::split_frontmatter(text).map_err(|v| describe(&v))?;
        let fm: MemoryFrontmatter = if yaml.trim().is_empty() {
            MemoryFrontmatter::default()
        } else {
            serde_yaml::from_str(&yaml).map_err(|e| format!("frontmatter: {e}"))?
        };
        (fm, body)
    } else {
        (MemoryFrontmatter::default(), text.trim().to_string())
    };
    if body.trim().is_empty() {
        return Err("empty page".into());
    }
    Ok(MemoryDraft {
        id: fm.id.filter(|s| !s.trim().is_empty()),
        title: stem.to_string(),
        body,
        kind: fm.kind,
        tags: fm.tags,
        files: fm.files,
    })
}

/// A title as a file stem Obsidian accepts.
pub fn safe_stem(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.').trim();
    if trimmed.is_empty() {
        "untitled".into()
    } else {
        trimmed.chars().take(120).collect()
    }
}

/// File stem per memory id. Clashing titles get ` (2)`, ` (3)` in creation order.
pub fn memory_stems(rows: &[MemoryRow]) -> Vec<(String, String)> {
    let mut sorted: Vec<&MemoryRow> = rows.iter().collect();
    sorted.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
    let mut used: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::with_capacity(sorted.len());
    for row in sorted {
        let base = safe_stem(&row.title);
        let mut stem = base.clone();
        let mut n = 1;
        while used.contains_key(&stem.to_lowercase()) {
            n += 1;
            stem = format!("{base} ({n})");
        }
        used.insert(stem.to_lowercase(), 1);
        out.push((row.id.clone(), stem));
    }
    out
}

pub fn drafts_page(drafts: &[(String, String)]) -> String {
    let mut out = String::from(
        "# Drafts\n\nPages that were not saved to ax. Fix the page and save it again.\n\n",
    );
    if drafts.is_empty() {
        out.push_str("No drafts.\n");
    }
    for (path, reason) in drafts {
        let link = path.trim_end_matches(".md");
        out.push_str(&format!("- [[{link}]]: {reason}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(id: &str, body: &str) -> PolicyRuleDoc {
        let raw = format!("---\nid: {id}\nlevel: WARNING\nalwaysApply: true\n---\n\n{body}");
        parse_rule_file(Path::new("x.mdc"), &raw).unwrap()
    }

    #[test]
    fn classify_paths() {
        assert_eq!(classify(""), Target::Root);
        assert_eq!(classify("rules"), Target::AreaDir(Area::Rules));
        assert_eq!(
            classify("rules/a-b.md"),
            Target::Page(Area::Rules, "a-b".into())
        );
        assert_eq!(
            classify("memories/Some idea.md"),
            Target::Page(Area::Memories, "Some idea".into())
        );
        assert_eq!(classify("DRAFTS.md"), Target::Drafts);
        assert_eq!(classify("rules/._a.md"), Target::Junk);
        assert_eq!(classify(".DS_Store"), Target::Junk);
        assert_eq!(
            classify(".obsidian/app.json"),
            Target::Stored(".obsidian/app.json".into())
        );
        assert_eq!(
            classify("rules/img.png"),
            Target::Stored("rules/img.png".into())
        );
        assert_eq!(
            classify("rules/sub/a.md"),
            Target::Stored("rules/sub/a.md".into())
        );
        assert_eq!(classify("rules/.md"), Target::Stored("rules/.md".into()));
    }

    #[test]
    fn rule_page_round_trips() {
        let doc = rule("english-only", "Write English.");
        let (fm, body) = rule_from_page("english-only", &rule_page(&doc), None).unwrap();
        assert_eq!(fm.id, "english-only");
        assert_eq!(fm.level, "WARNING");
        assert_eq!(body, "Write English.");
    }

    #[test]
    fn rule_body_only_keeps_existing_frontmatter() {
        let doc = rule("english-only", "old");
        let (fm, body) = rule_from_page("english-only", "new body\n", Some(&doc)).unwrap();
        assert_eq!(fm.level, "WARNING");
        assert!(fm.always_apply);
        assert_eq!(body, "new body");
    }

    #[test]
    fn rule_id_mismatch_is_rejected() {
        let other = rule_page(&rule("other-rule", "x"));
        let err = rule_from_page("english-only", &other, None).unwrap_err();
        assert!(err.contains("id does not match file name"), "{err}");
    }

    #[test]
    fn rule_invalid_frontmatter_is_rejected() {
        let err = rule_from_page(
            "a",
            "---\nid: a\nlevel: LOUD\nalwaysApply: true\n---\nx",
            None,
        )
        .unwrap_err();
        assert!(err.contains("level"), "{err}");
    }

    #[test]
    fn new_rule_from_body_only() {
        let (fm, body) = rule_from_page("new-rule", "Do the thing.", None).unwrap();
        assert_eq!(fm.id, "new-rule");
        assert_eq!(fm.level, "INFO");
        assert_eq!(fm.triggers, vec!["new-rule".to_string()]);
        assert_eq!(body, "Do the thing.");
    }

    #[test]
    fn empty_or_bad_name_is_rejected() {
        assert_eq!(rule_from_page("x", "  \n", None).unwrap_err(), "empty page");
        assert!(rule_from_page("Untitled", "text", None)
            .unwrap_err()
            .contains("kebab-case"));
    }

    #[test]
    fn skill_rules_match_rule_rules() {
        let (fm, body) = skill_from_page("deploy", "Steps.", None).unwrap();
        assert_eq!(
            (fm.name.as_str(), fm.description.as_str(), body.as_str()),
            ("deploy", "deploy", "Steps.")
        );
        let page = skill_page(
            &parse_skill_file(
                Path::new("SKILL.md"),
                "---\nname: other\ndescription: d\n---\n\nb",
            )
            .unwrap(),
        );
        assert!(skill_from_page("deploy", &page, None)
            .unwrap_err()
            .contains("name does not match"));
    }

    fn memory(id: &str, title: &str, created_at: i64) -> MemoryRow {
        MemoryRow {
            id: id.into(),
            kind: "decision".into(),
            title: title.into(),
            body: "Body text".into(),
            tags: vec!["a".into()],
            files: vec!["src/x.rs".into()],
            confidence: 1.0,
            source: "manual".into(),
            enabled: true,
            created_at,
            updated_at: created_at,
        }
    }

    #[test]
    fn memory_page_round_trips() {
        let row = memory("m1", "Title", 1);
        let draft = memory_from_page("Title", &memory_page(&row)).unwrap();
        assert_eq!(draft.id.as_deref(), Some("m1"));
        let input = draft.into_input(None);
        assert_eq!(input.kind.as_deref(), Some("decision"));
        assert_eq!(input.tags, vec!["a".to_string()]);
        assert_eq!(input.files, vec!["src/x.rs".to_string()]);
        assert_eq!(input.body, "Body text");
        assert_eq!(input.title, "Title");
    }

    #[test]
    fn memory_without_frontmatter_keeps_stored_fields() {
        let draft = memory_from_page("Some idea", "just text").unwrap();
        assert!(draft.id.is_none());
        let input = draft.into_input(Some(&memory("m1", "Some idea", 1)));
        assert_eq!(input.body, "just text");
        assert_eq!(input.kind.as_deref(), Some("decision"));
        assert_eq!(input.tags, vec!["a".to_string()]);
        assert_eq!(input.files, vec!["src/x.rs".to_string()]);
        assert!(memory_from_page("x", "---\nid: m1\n---\n")
            .unwrap_err()
            .contains("empty"));
    }

    #[test]
    fn memory_stems_are_safe_and_unique() {
        let rows = vec![
            memory("b", "a/b: c?", 2),
            memory("a", "a/b: c?", 1),
            memory("c", "", 3),
        ];
        let stems: HashMap<_, _> = memory_stems(&rows).into_iter().collect();
        assert_eq!(stems["a"], "a-b- c-");
        assert_eq!(stems["b"], "a-b- c- (2)");
        assert_eq!(stems["c"], "untitled");
    }
}
