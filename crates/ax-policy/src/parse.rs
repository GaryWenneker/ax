use std::collections::HashMap;
use std::path::Path;

use serde_yaml::Value;

use crate::types::{
    PolicyRuleDoc, PolicySkillDoc, RuleFrontmatter, SkillFrontmatter, ValidationError,
};

pub fn split_frontmatter(raw: &str) -> Result<(String, String), ValidationError> {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let trimmed = raw.trim_start();
    // The frontmatter opens and closes on a line that is exactly `---` (a trailing
    // `\r` or spaces aside); `----` or `--- text` are content, not delimiters.
    let mut lines = trimmed.split_inclusive('\n');
    if lines.next().map(str::trim_end) != Some("---") {
        return Err(field_err(
            "body",
            "document must start with YAML frontmatter (---)",
        ));
    }
    let yaml_start = trimmed.find('\n').map_or(trimmed.len(), |i| i + 1);
    let mut offset = yaml_start;
    for line in lines {
        if line.trim_end() == "---" {
            let yaml = trimmed[yaml_start..offset].trim();
            let body = trimmed[offset + line.len()..].trim().to_string();
            return Ok((yaml.to_string(), body));
        }
        offset += line.len();
    }
    Err(field_err("body", "missing closing ---"))
}

/// A known status or scope value in its canonical spelling; an absent value
/// takes the default, and an unknown one is a validation error.
fn known_value<T>(
    map: &HashMap<String, Value>,
    key: &str,
    parse: impl Fn(&str) -> Option<T>,
    canonical: impl Fn(T) -> &'static str,
    allowed: &str,
) -> Result<String, ValidationError> {
    match get_str(map, key) {
        None => Ok(canonical(parse("").expect("empty value has a default"))),
        Some(value) => parse(&value)
            .map(canonical)
            .ok_or_else(|| field_err(key, &format!("must be {allowed}"))),
    }
    .map(str::to_string)
}

fn parse_status(map: &HashMap<String, Value>) -> Result<String, ValidationError> {
    known_value(
        map,
        "status",
        crate::types::PolicyItemStatus::parse,
        |s| s.as_str(),
        "approved, pending, or rejected",
    )
}

fn parse_scope(map: &HashMap<String, Value>) -> Result<String, ValidationError> {
    known_value(
        map,
        "scope",
        crate::types::PolicyScope::parse,
        |s| s.as_str(),
        "company, workspace, project, private_user, or private_project",
    )
}

pub fn parse_rule_file(path: &Path, raw: &str) -> Result<PolicyRuleDoc, ValidationError> {
    let (yaml, body) = split_frontmatter(raw)?;
    let fm: RuleFrontmatter = parse_rule_frontmatter(&yaml)?;
    validate_rule(&fm)?;
    Ok(PolicyRuleDoc {
        frontmatter: fm,
        body,
        raw: raw.to_string(),
        source_path: path.to_string_lossy().to_string(),
        stub_path: None,
    })
}

pub fn parse_skill_file(path: &Path, raw: &str) -> Result<PolicySkillDoc, ValidationError> {
    let (yaml, body) = split_frontmatter(raw)?;
    let fm: SkillFrontmatter = parse_skill_frontmatter(&yaml)?;
    validate_skill(&fm)?;
    Ok(PolicySkillDoc {
        frontmatter: fm,
        body,
        raw: raw.to_string(),
        source_path: path.to_string_lossy().to_string(),
        stub_path: None,
    })
}

fn parse_rule_frontmatter(yaml: &str) -> Result<RuleFrontmatter, ValidationError> {
    let v: Value =
        serde_yaml::from_str(yaml).map_err(|e| field_err("frontmatter", &e.to_string()))?;
    let mut map = HashMap::new();
    if let Value::Mapping(m) = v {
        for (k, val) in m {
            if let Some(key) = k.as_str() {
                map.insert(key.to_string(), val);
            }
        }
    }
    let id = get_str(&map, "id").ok_or_else(|| field_err("id", "required"))?;
    let level = get_str(&map, "level").ok_or_else(|| field_err("level", "required"))?;
    let share = get_bool(&map, "share");
    let mut tags = get_str_list(&map, "tags");
    ensure_shared_tag(&mut tags, share);
    let status = parse_status(&map)?;
    let scope = parse_scope(&map)?;
    let storage = get_str(&map, "storage")
        .and_then(|s| crate::config::PolicyStorage::parse(&s).map(|p| p.as_str().to_string()));
    Ok(RuleFrontmatter {
        id,
        level,
        always_apply: get_bool(&map, "alwaysApply"),
        globs: get_str_list(&map, "globs"),
        triggers: get_str_list(&map, "triggers"),
        tags,
        priority: get_i32(&map, "priority").unwrap_or(50),
        enabled: get_bool_default_true(&map, "enabled"),
        status,
        share,
        scope,
        storage,
        source: get_str(&map, "source").filter(|s| !s.is_empty()),
        root_id: get_str(&map, "rootId")
            .or_else(|| get_str(&map, "root_id"))
            .filter(|s| !s.is_empty()),
        group: get_str(&map, "group").filter(|s| !s.is_empty()),
        properties: extra_properties(&map, RULE_KNOWN_KEYS),
    })
}

fn parse_skill_frontmatter(yaml: &str) -> Result<SkillFrontmatter, ValidationError> {
    let v: Value =
        serde_yaml::from_str(yaml).map_err(|e| field_err("frontmatter", &e.to_string()))?;
    let mut map = HashMap::new();
    if let Value::Mapping(m) = v {
        for (k, val) in m {
            if let Some(key) = k.as_str() {
                map.insert(key.to_string(), val);
            }
        }
    }
    let name = get_str(&map, "name").ok_or_else(|| field_err("name", "required"))?;
    let description =
        get_str(&map, "description").ok_or_else(|| field_err("description", "required"))?;
    let share = get_bool(&map, "share");
    let mut tags = get_str_list(&map, "tags");
    ensure_shared_tag(&mut tags, share);
    let status = parse_status(&map)?;
    let scope = parse_scope(&map)?;
    let storage = get_str(&map, "storage")
        .and_then(|s| crate::config::PolicyStorage::parse(&s).map(|p| p.as_str().to_string()));
    Ok(SkillFrontmatter {
        name,
        description,
        always_apply: get_bool(&map, "alwaysApply"),
        triggers: get_str_list(&map, "triggers"),
        tags,
        priority: get_i32(&map, "priority").unwrap_or(50),
        context_task: get_str(&map, "contextTask"),
        enabled: get_bool_default_true(&map, "enabled"),
        status,
        share,
        scope,
        storage,
        source: get_str(&map, "source").filter(|s| !s.is_empty()),
        root_id: get_str(&map, "rootId")
            .or_else(|| get_str(&map, "root_id"))
            .filter(|s| !s.is_empty()),
        group: get_str(&map, "group").filter(|s| !s.is_empty()),
        properties: extra_properties(&map, SKILL_KNOWN_KEYS),
    })
}

const RULE_KNOWN_KEYS: &[&str] = &[
    "id",
    "level",
    "alwaysApply",
    "globs",
    "triggers",
    "tags",
    "priority",
    "enabled",
    "status",
    "share",
    "scope",
    "storage",
    "source",
    "rootId",
    "root_id",
    "group",
];

const SKILL_KNOWN_KEYS: &[&str] = &[
    "name",
    "description",
    "alwaysApply",
    "triggers",
    "tags",
    "priority",
    "contextTask",
    "enabled",
    "status",
    "share",
    "scope",
    "storage",
    "source",
    "rootId",
    "root_id",
    "group",
];

fn extra_properties(
    map: &HashMap<String, Value>,
    known: &[&str],
) -> crate::types::PolicyProperties {
    let mut props = crate::types::PolicyProperties::new();
    // Authors write `properties:` as a section. Those keys are the same
    // properties as a top-level `contextTerms:`; do not nest them one level down.
    let mut nested = None;
    for (key, val) in map {
        if key == "properties" {
            nested = Some(val);
            continue;
        }
        insert_property(&mut props, known, key, val);
    }
    if let Some(val) = nested {
        let Ok(json) = serde_json::to_value(val) else {
            return props;
        };
        let Some(object) = json.as_object() else {
            insert_property(&mut props, known, "properties", val);
            return props;
        };
        for (inner, inner_val) in object {
            if known.contains(&inner.as_str())
                || props.contains_key(inner)
                || property_is_blank(inner_val)
            {
                continue;
            }
            props.insert(inner.clone(), inner_val.clone());
        }
    }
    props
}

fn insert_property(
    props: &mut crate::types::PolicyProperties,
    known: &[&str],
    key: &str,
    val: &Value,
) {
    if known.contains(&key) {
        return;
    }
    let Ok(json) = serde_json::to_value(val) else {
        return;
    };
    if property_is_blank(&json) {
        return;
    }
    props.insert(key.to_string(), json);
}

fn property_is_blank(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => true,
        serde_json::Value::String(s) => s.trim().is_empty(),
        serde_json::Value::Array(items) => items.is_empty() || items.iter().all(property_is_blank),
        serde_json::Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

pub fn render_properties(properties: &crate::types::PolicyProperties) -> String {
    if properties.is_empty() {
        return String::new();
    }
    let Ok(yaml) = serde_yaml::to_string(properties) else {
        return String::new();
    };
    let body = yaml
        .lines()
        .filter(|line| !line.is_empty() && *line != "---")
        .collect::<Vec<_>>()
        .join("\n");
    if body.is_empty() {
        String::new()
    } else {
        format!("Properties:\n{body}\n")
    }
}

fn push_properties(lines: &mut Vec<String>, properties: &crate::types::PolicyProperties) {
    if properties.is_empty() {
        return;
    }
    let Ok(yaml) = serde_yaml::to_string(properties) else {
        return;
    };
    for line in yaml.lines() {
        if line.is_empty() || line == "---" {
            continue;
        }
        lines.push(line.to_string());
    }
}

fn ensure_shared_tag(tags: &mut Vec<String>, share: bool) {
    if !share {
        return;
    }
    if !tags.iter().any(|t| t.eq_ignore_ascii_case("shared")) {
        tags.push("shared".into());
    }
}

fn get_bool_default_true(map: &HashMap<String, Value>, key: &str) -> bool {
    map.get(key).and_then(|v| v.as_bool()).unwrap_or(true)
}

fn validate_rule(fm: &RuleFrontmatter) -> Result<(), ValidationError> {
    let mut fields = HashMap::new();
    if fm.id.is_empty() {
        fields.insert("id".into(), "required".into());
    } else if !is_kebab_case(&fm.id) {
        fields.insert("id".into(), "must be kebab-case".into());
    }
    if crate::types::PolicyLevel::parse(&fm.level).is_none() {
        fields.insert("level".into(), "must be CRITICAL, WARNING, or INFO".into());
    }
    if crate::types::PolicyScope::parse(&fm.scope).is_none() {
        fields.insert(
            "scope".into(),
            "must be company, workspace, project, private_user, or private_project".into(),
        );
    }
    if let Some(ref s) = fm.storage {
        if crate::config::PolicyStorage::parse(s).is_none() {
            fields.insert("storage".into(), "must be files or database".into());
        }
    }
    if !fm.always_apply && fm.globs.is_empty() && fm.triggers.is_empty() {
        fields.insert(
            "triggers".into(),
            "turn on Always apply, or set at least one glob or trigger".into(),
        );
    }
    if !fields.is_empty() {
        return Err(ValidationError {
            error: "validation_failed".into(),
            fields,
        });
    }
    Ok(())
}

/// Lowercase ASCII letters, digits and `-`. Rule ids and skill names are also file and folder
/// names, so this keeps them to one safe path component.
pub fn is_kebab_case(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn validate_skill(fm: &SkillFrontmatter) -> Result<(), ValidationError> {
    let mut fields = HashMap::new();
    if fm.name.is_empty() {
        fields.insert("name".into(), "required".into());
    } else if !is_kebab_case(&fm.name) {
        fields.insert("name".into(), "must be kebab-case".into());
    }
    if fm.description.is_empty() {
        fields.insert("description".into(), "required".into());
    }
    if !fields.is_empty() {
        return Err(ValidationError {
            error: "validation_failed".into(),
            fields,
        });
    }
    Ok(())
}

pub fn serialize_rule(fm: &RuleFrontmatter, body: &str) -> String {
    let mut lines = vec![
        "---".into(),
        format!("id: {}", yaml_scalar(&fm.id)),
        format!("level: {}", yaml_scalar(&fm.level)),
        format!("alwaysApply: {}", fm.always_apply),
        format!(
            "globs: {}",
            serde_json::to_string(&fm.globs).unwrap_or_else(|_| "[]".into())
        ),
        format!(
            "triggers: {}",
            serde_json::to_string(&fm.triggers).unwrap_or_else(|_| "[]".into())
        ),
        format!(
            "tags: {}",
            serde_json::to_string(&fm.tags).unwrap_or_else(|_| "[]".into())
        ),
        format!("priority: {}", fm.priority),
        format!("enabled: {}", fm.enabled),
        format!("status: {}", yaml_scalar(&fm.status)),
        format!("scope: {}", yaml_scalar(&fm.scope)),
    ];
    if fm.share {
        lines.push("share: true".into());
    }
    if let Some(ref s) = fm.storage {
        lines.push(format!("storage: {}", yaml_scalar(s)));
    }
    if let Some(ref s) = fm.source {
        lines.push(format!("source: {}", yaml_string(s)));
    }
    if let Some(ref r) = fm.root_id {
        lines.push(format!("rootId: {}", yaml_scalar(r)));
    }
    if let Some(ref g) = fm.group {
        lines.push(format!("group: {}", yaml_scalar(g)));
    }
    push_properties(&mut lines, &fm.properties);
    lines.push("---".into());
    lines.push(String::new());
    lines.push(body.trim().to_string());
    lines.join("\n")
}

/// Serialize a stub rule file (frontmatter + stub marker body).
pub fn serialize_rule_stub(fm: &RuleFrontmatter) -> String {
    serialize_rule(fm, crate::paths::STUB_BODY_MARKER)
}

/// Serialize a stub skill file (frontmatter + stub marker body).
pub fn serialize_skill_stub(fm: &SkillFrontmatter) -> String {
    serialize_skill(fm, crate::paths::STUB_BODY_MARKER)
}

pub fn serialize_skill(fm: &SkillFrontmatter, body: &str) -> String {
    let mut lines = vec![
        "---".into(),
        format!("name: {}", yaml_scalar(&fm.name)),
        format!("description: {}", yaml_string(&fm.description)),
        format!("alwaysApply: {}", fm.always_apply),
    ];
    if !fm.triggers.is_empty() {
        lines.push(format!(
            "triggers: {}",
            serde_json::to_string(&fm.triggers).unwrap_or_else(|_| "[]".into())
        ));
    }
    if !fm.tags.is_empty() {
        lines.push(format!(
            "tags: {}",
            serde_json::to_string(&fm.tags).unwrap_or_else(|_| "[]".into())
        ));
    }
    lines.push(format!("priority: {}", fm.priority));
    lines.push(format!("enabled: {}", fm.enabled));
    lines.push(format!("status: {}", yaml_scalar(&fm.status)));
    lines.push(format!("scope: {}", yaml_scalar(&fm.scope)));
    if fm.share {
        lines.push("share: true".into());
    }
    if let Some(ref s) = fm.storage {
        lines.push(format!("storage: {}", yaml_scalar(s)));
    }
    if let Some(ref s) = fm.source {
        lines.push(format!("source: {}", yaml_string(s)));
    }
    if let Some(ref r) = fm.root_id {
        lines.push(format!("rootId: {}", yaml_scalar(r)));
    }
    if let Some(ref t) = fm.context_task {
        lines.push(format!("contextTask: {}", yaml_string(t)));
    }
    if let Some(ref g) = fm.group {
        lines.push(format!("group: {}", yaml_scalar(g)));
    }
    push_properties(&mut lines, &fm.properties);
    lines.push("---".into());
    lines.push(String::new());
    lines.push(body.trim().to_string());
    lines.join("\n")
}

/// A YAML double-quoted scalar for free text. JSON string syntax is valid YAML
/// and escapes backslashes, quotes and control characters, so the value reads
/// back exactly, newlines and leading spaces included.
pub(crate) fn yaml_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// `s` as a plain YAML scalar when it reads back as the same string, and
/// quoted otherwise (`#perf`, `review: api`, `true`, `123`, …).
pub(crate) fn yaml_scalar(s: &str) -> String {
    let plain_ok = !s.is_empty()
        && !s.contains(['\n', '\r', '\t'])
        && matches!(
            serde_yaml::from_str::<Value>(&format!("k: {s}")),
            Ok(Value::Mapping(m))
                if m.len() == 1 && m.get("k") == Some(&Value::String(s.to_string()))
        );
    if plain_ok {
        s.to_string()
    } else {
        yaml_string(s)
    }
}

fn get_str(map: &HashMap<String, Value>, key: &str) -> Option<String> {
    map.get(key).and_then(|v| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    })
}

fn get_bool(map: &HashMap<String, Value>, key: &str) -> bool {
    map.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn get_i32(map: &HashMap<String, Value>, key: &str) -> Option<i32> {
    map.get(key).and_then(|v| v.as_i64()).map(|n| n as i32)
}

fn get_str_list(map: &HashMap<String, Value>, key: &str) -> Vec<String> {
    map.get(key)
        .and_then(|v| match v {
            Value::Sequence(seq) => Some(
                seq.iter()
                    .filter_map(|i| i.as_str().map(String::from))
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default()
}

pub fn format_validation(err: &ValidationError) -> String {
    if err.fields.is_empty() {
        return err.error.clone();
    }
    let mut keys: Vec<&String> = err.fields.keys().collect();
    keys.sort();
    let detail = keys
        .into_iter()
        .map(|key| format!("{key}: {}", err.fields[key]))
        .collect::<Vec<_>>()
        .join("; ");
    format!("{} ({detail})", err.error)
}

/// An error that names the file and every failing field, for places that turn
/// a [`ValidationError`] into an [`ax_utils::errors::AxError`].
pub fn validation_error_at(path: &Path, err: &ValidationError) -> ax_utils::errors::AxError {
    ax_utils::errors::AxError::Other(format!("{}: {}", path.display(), format_validation(err)))
}

fn field_err(field: &str, msg: &str) -> ValidationError {
    let mut fields = HashMap::new();
    fields.insert(field.into(), msg.into());
    ValidationError {
        error: "validation_failed".into(),
        fields,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_closes_only_on_a_line_that_is_exactly_three_dashes() {
        let (yaml, body) =
            split_frontmatter("---\nid: x\ndescription: |\n  a\n---- not a closer\n---\nBody.")
                .unwrap();
        assert_eq!(yaml, "id: x\ndescription: |\n  a\n---- not a closer");
        assert_eq!(body, "Body.");

        let (yaml, body) = split_frontmatter("---\nid: x\n--- trailing\n---\n\nBody.").unwrap();
        assert_eq!(yaml, "id: x\n--- trailing");
        assert_eq!(body, "Body.");
    }

    #[test]
    fn empty_frontmatter_and_crlf_split() {
        let (yaml, body) = split_frontmatter("---\n---\nBody.").unwrap();
        assert_eq!(yaml, "");
        assert_eq!(body, "Body.");

        let (yaml, body) = split_frontmatter("---\r\nid: x\r\n---\r\n\r\nBody.\r\n").unwrap();
        assert_eq!(yaml, "id: x");
        assert_eq!(body, "Body.");

        let (yaml, body) = split_frontmatter("---\nid: x\n---").unwrap();
        assert_eq!(yaml, "id: x");
        assert_eq!(body, "");

        assert!(split_frontmatter("---\nid: x\nno closer").is_err());
        assert!(split_frontmatter("id: x\n---\n").is_err());
    }

    #[test]
    fn an_unknown_status_or_scope_is_a_validation_error() {
        let rule = |extra: &str| {
            format!("---\nid: r\nlevel: INFO\nalwaysApply: true\n{extra}\n---\n\nBody.")
        };
        let err = parse_rule_file(Path::new("r.mdc"), &rule("status: pendng")).unwrap_err();
        assert!(err.fields.contains_key("status"), "{err:?}");
        let err = parse_rule_file(Path::new("r.mdc"), &rule("scope: teams")).unwrap_err();
        assert!(err.fields.contains_key("scope"), "{err:?}");
        let ok =
            parse_rule_file(Path::new("r.mdc"), &rule("status: pending\nscope: company")).unwrap();
        assert_eq!(ok.frontmatter.status, "pending");
        assert_eq!(ok.frontmatter.scope, "company");

        let skill = |extra: &str| format!("---\nname: s\ndescription: d\n{extra}\n---\n\nSteps.");
        let err = parse_skill_file(Path::new("SKILL.md"), &skill("status: aproved")).unwrap_err();
        assert!(err.fields.contains_key("status"), "{err:?}");
        let err = parse_skill_file(Path::new("SKILL.md"), &skill("scope: teams")).unwrap_err();
        assert!(err.fields.contains_key("scope"), "{err:?}");
    }

    #[test]
    fn a_windows_bom_still_parses() {
        let raw = "\u{feff}---\nid: utf8\nlevel: INFO\nalwaysApply: true\n---\n\nBody.";
        let doc = parse_rule_file(Path::new("utf8.mdc"), raw).unwrap();
        assert_eq!(doc.frontmatter.id, "utf8");
    }

    #[test]
    fn a_skill_name_must_be_kebab_case() {
        for bad in [
            "../../../.claude/skills/evil",
            "a/b",
            "a\\b",
            "..",
            "Has Space",
        ] {
            let raw = format!("---\nname: \"{bad}\"\ndescription: d\n---\n\nBody.\n");
            let err = parse_skill_file(Path::new("SKILL.md"), &raw)
                .expect_err(&format!("{bad} must be rejected"));
            assert_eq!(
                err.fields.get("name").map(String::as_str),
                Some("must be kebab-case")
            );
        }
        let ok = "---\nname: review-loop2\ndescription: d\n---\n\nBody.\n";
        assert!(parse_skill_file(Path::new("SKILL.md"), ok).is_ok());
    }

    #[test]
    fn validation_failure_names_the_field() {
        let raw = "---\ndescription: Cursor only\nalwaysApply: true\n---\n\nBody.";
        let err = parse_rule_file(Path::new("cursor.mdc"), raw).unwrap_err();
        let detail = format_validation(&err);
        assert!(detail.contains("id: required"), "{detail}");
    }

    #[test]
    fn parse_minimal_rule() {
        let raw = "---\nid: utf8\nlevel: CRITICAL\nalwaysApply: true\n---\n\nNever UTF-16.";
        let doc = parse_rule_file(Path::new("utf8.mdc"), raw).unwrap();
        assert_eq!(doc.frontmatter.id, "utf8");
        assert!(doc.frontmatter.always_apply);
    }

    #[test]
    fn api_json_accepts_camel_case_frontmatter() {
        use crate::types::RuleFrontmatter;
        #[derive(serde::Deserialize)]
        struct Payload {
            frontmatter: RuleFrontmatter,
            #[allow(dead_code)]
            body: String,
        }
        let json = r#"{"frontmatter":{"id":"hello-world","level":"CRITICAL","alwaysApply":true,"globs":[],"triggers":[],"tags":[],"priority":50},"body":"Hello"}"#;
        let p: Payload = serde_json::from_str(json).unwrap();
        assert!(p.frontmatter.always_apply);
        assert_eq!(p.frontmatter.id, "hello-world");
    }

    #[test]
    fn serialize_roundtrip_with_globs() {
        use crate::types::RuleFrontmatter;
        let fm = RuleFrontmatter {
            id: "hello-world".into(),
            level: "CRITICAL".into(),
            always_apply: true,
            globs: vec!["**/*.tsx".into(), "**/*.css".into()],
            triggers: vec!["mobile".into()],
            tags: vec!["hello".into()],
            priority: 50,
            enabled: true,
            status: "approved".into(),
            share: false,
            scope: "project".into(),
            storage: None,
            source: None,
            root_id: None,
            group: None,
            properties: crate::types::PolicyProperties::new(),
        };
        let raw = serialize_rule(&fm, "Always say Hello World");
        let doc = parse_rule_file(Path::new("hello-world.mdc"), &raw).unwrap();
        assert_eq!(doc.frontmatter.globs.len(), 2);
        assert!(doc.frontmatter.always_apply);
    }

    const AWKWARD: &[&str] = &[
        "Use C:\\Users paths",
        "Escape \\d in regex",
        "D:/shared/rules/a.mdc",
        "  leading spaces",
        "multi\nline: text\n  indented",
        "#perf",
        "review: api",
        "say \"hi\" & 'bye'",
        "tab\there",
        "true",
        "123",
        "- dash",
        "{curly}",
    ];

    #[test]
    fn skill_free_text_survives_a_save_unchanged() {
        for value in AWKWARD {
            let raw = "---\nname: round-trip\ndescription: d\n---\n\nBody.\n";
            let mut fm = parse_skill_file(Path::new("SKILL.md"), raw)
                .unwrap()
                .frontmatter;
            fm.description = (*value).into();
            fm.source = Some((*value).into());
            fm.context_task = Some((*value).into());
            fm.group = Some((*value).into());
            fm.root_id = Some((*value).into());
            let saved = serialize_skill(&fm, "Body.");
            let again = parse_skill_file(Path::new("SKILL.md"), &saved)
                .unwrap_or_else(|e| panic!("{value:?} broke the file: {e:?}\n{saved}"));
            let got = &again.frontmatter;
            assert_eq!(got.description, *value, "description\n{saved}");
            assert_eq!(got.source.as_deref(), Some(*value), "source\n{saved}");
            assert_eq!(
                got.context_task.as_deref(),
                Some(*value),
                "contextTask\n{saved}"
            );
            assert_eq!(got.group.as_deref(), Some(*value), "group\n{saved}");
            assert_eq!(got.root_id.as_deref(), Some(*value), "rootId\n{saved}");
        }
    }

    #[test]
    fn rule_free_text_survives_a_save_unchanged() {
        for value in AWKWARD {
            let raw = "---\nid: round-trip\nlevel: INFO\nalwaysApply: true\n---\n\nBody.\n";
            let mut fm = parse_rule_file(Path::new("r.mdc"), raw)
                .unwrap()
                .frontmatter;
            fm.source = Some((*value).into());
            fm.group = Some((*value).into());
            fm.root_id = Some((*value).into());
            let saved = serialize_rule(&fm, "Body.");
            let again = parse_rule_file(Path::new("r.mdc"), &saved)
                .unwrap_or_else(|e| panic!("{value:?} broke the file: {e:?}\n{saved}"));
            let got = &again.frontmatter;
            assert_eq!(got.source.as_deref(), Some(*value), "source\n{saved}");
            assert_eq!(got.group.as_deref(), Some(*value), "group\n{saved}");
            assert_eq!(got.root_id.as_deref(), Some(*value), "rootId\n{saved}");
        }
    }

    #[test]
    fn parse_skill_always_apply_roundtrip() {
        let raw = "---\nname: old-coder\ndescription: evidence first\nalwaysApply: true\n---\n\nFollow the gauntlet.\n";
        let doc = parse_skill_file(Path::new("SKILL.md"), raw).unwrap();
        assert!(doc.frontmatter.always_apply);
        let round = serialize_skill(&doc.frontmatter, &doc.body);
        let again = parse_skill_file(Path::new("SKILL.md"), &round).unwrap();
        assert!(again.frontmatter.always_apply);
        assert!(round.contains("alwaysApply: true"));
    }

    #[test]
    fn parse_skill_group_roundtrip() {
        let raw =
            "---\nname: perf-skill\ndescription: latency\ngroup: performance\n---\n\nTune it.\n";
        let doc = parse_skill_file(Path::new("SKILL.md"), raw).unwrap();
        assert_eq!(doc.frontmatter.group.as_deref(), Some("performance"));
        let round = serialize_skill(&doc.frontmatter, &doc.body);
        let again = parse_skill_file(Path::new("SKILL.md"), &round).unwrap();
        assert_eq!(again.frontmatter.group.as_deref(), Some("performance"));
        assert!(round.contains("group: performance"));
    }

    #[test]
    fn parse_rule_group_roundtrip() {
        let raw = "---\nid: explore-before-grep\nlevel: CRITICAL\nalwaysApply: true\ngroup: exploration\n---\n\nExplore first.\n";
        let doc = parse_rule_file(Path::new("explore-before-grep.mdc"), raw).unwrap();
        assert_eq!(doc.frontmatter.group.as_deref(), Some("exploration"));
        let round = serialize_rule(&doc.frontmatter, &doc.body);
        let again = parse_rule_file(Path::new("explore-before-grep.mdc"), &round).unwrap();
        assert_eq!(again.frontmatter.group.as_deref(), Some("exploration"));
        assert!(round.contains("group: exploration"));
    }

    #[test]
    fn extra_properties_roundtrip_for_rules_and_skills() {
        let raw = "---\nid: demo\nlevel: INFO\nalwaysApply: true\nowner: platform\nfiles:\n  - src/a.rs\nkind: review\naliases: []\nexperimental: false\n---\n\nBody.\n";
        let doc = parse_rule_file(Path::new("demo.mdc"), raw).unwrap();
        assert!(!doc.frontmatter.properties.contains_key("id"));
        assert!(!doc.frontmatter.properties.contains_key("level"));
        assert!(!doc.frontmatter.properties.contains_key("aliases"));
        assert_eq!(doc.frontmatter.properties["owner"], "platform");
        assert_eq!(doc.frontmatter.properties["kind"], "review");
        assert_eq!(
            doc.frontmatter.properties["files"],
            serde_json::json!(["src/a.rs"])
        );
        assert_eq!(doc.frontmatter.properties["experimental"], false);
        let again = serialize_rule(&doc.frontmatter, &doc.body);
        let doc2 = parse_rule_file(Path::new("demo.mdc"), &again).unwrap();
        assert_eq!(doc2.frontmatter.properties, doc.frontmatter.properties);
        assert_eq!(doc2.body, "Body.");

        let skill = "---\nname: astro-review\ndescription: review\nkind: review\nglobs:\n  - \"**/*.astro\"\n---\n\nSteps.\n";
        let sdoc = parse_skill_file(Path::new("SKILL.md"), skill).unwrap();
        assert!(!sdoc.frontmatter.properties.contains_key("name"));
        assert_eq!(sdoc.frontmatter.properties["kind"], "review");
        assert_eq!(
            sdoc.frontmatter.properties["globs"],
            serde_json::json!(["**/*.astro"])
        );
        let written = serialize_skill(&sdoc.frontmatter, &sdoc.body);
        let sdoc2 = parse_skill_file(Path::new("SKILL.md"), &written).unwrap();
        assert_eq!(sdoc2.frontmatter.properties, sdoc.frontmatter.properties);
    }
}
