//! Rules and skills as `global.db` stores them: one JSON payload per row.
//! Older rows hold a whole document (`frontmatter`, `body`, `raw`), newer ones
//! the flat shape of a list row; both read back into frontmatter and body.

use serde_json::Value;

use crate::parse::{serialize_rule, serialize_skill};
use crate::types::{
    PolicyProperties, PolicyRuleDoc, PolicySkillDoc, RuleFrontmatter, SkillFrontmatter,
};

fn json_string_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|i| i.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn json_properties(v: &Value) -> PolicyProperties {
    v.get("properties")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

fn json_opt_string(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

pub fn payload_to_rule(v: &Value) -> Result<(RuleFrontmatter, String), String> {
    let body = v
        .get("body")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    if let Some(fm_val) = v.get("frontmatter") {
        if let Ok(doc) = serde_json::from_value::<PolicyRuleDoc>(v.clone()) {
            return Ok((doc.frontmatter, doc.body));
        }
        if let Ok(fm) = serde_json::from_value::<RuleFrontmatter>(fm_val.clone()) {
            return Ok((fm, body));
        }
    }
    let id = v
        .get("id")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "payload missing id".to_string())?
        .to_string();
    Ok((
        RuleFrontmatter {
            id,
            level: v
                .get("level")
                .and_then(|x| x.as_str())
                .unwrap_or("INFO")
                .to_string(),
            always_apply: v
                .get("alwaysApply")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
            globs: json_string_list(v, "globs"),
            triggers: json_string_list(v, "triggers"),
            tags: json_string_list(v, "tags"),
            priority: v.get("priority").and_then(|x| x.as_i64()).unwrap_or(50) as i32,
            enabled: v.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true),
            status: v
                .get("status")
                .and_then(|x| x.as_str())
                .unwrap_or("approved")
                .to_string(),
            share: false,
            scope: v
                .get("scope")
                .and_then(|x| x.as_str())
                .unwrap_or("project")
                .to_string(),
            storage: json_opt_string(v, "storage"),
            source: json_opt_string(v, "source"),
            root_id: json_opt_string(v, "rootId"),
            group: json_opt_string(v, "group"),
            properties: json_properties(v),
        },
        body,
    ))
}

pub fn payload_to_skill(
    v: &Value,
) -> Result<(SkillFrontmatter, String), String> {
    let body = v
        .get("body")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    if let Some(fm_val) = v.get("frontmatter") {
        if let Ok(doc) = serde_json::from_value::<PolicySkillDoc>(v.clone()) {
            return Ok((doc.frontmatter, doc.body));
        }
        if let Ok(fm) = serde_json::from_value::<SkillFrontmatter>(fm_val.clone()) {
            return Ok((fm, body));
        }
    }
    let name = v
        .get("name")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "payload missing name".to_string())?
        .to_string();
    Ok((
        SkillFrontmatter {
            name,
            description: v
                .get("description")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            always_apply: v
                .get("alwaysApply")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
            triggers: json_string_list(v, "triggers"),
            tags: json_string_list(v, "tags"),
            priority: v.get("priority").and_then(|x| x.as_i64()).unwrap_or(50) as i32,
            context_task: json_opt_string(v, "contextTask"),
            enabled: v.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true),
            status: v
                .get("status")
                .and_then(|x| x.as_str())
                .unwrap_or("approved")
                .to_string(),
            share: false,
            scope: v
                .get("scope")
                .and_then(|x| x.as_str())
                .unwrap_or("project")
                .to_string(),
            storage: json_opt_string(v, "storage"),
            source: json_opt_string(v, "source"),
            root_id: json_opt_string(v, "rootId"),
            group: json_opt_string(v, "group"),
            properties: json_properties(v),
        },
        body,
    ))
}

pub fn skill_doc_from_parts(
    fm: SkillFrontmatter,
    body: String,
    source_path: String,
) -> PolicySkillDoc {
    let raw = serialize_skill(&fm, &body);
    PolicySkillDoc {
        frontmatter: fm,
        body,
        raw,
        source_path,
        stub_path: None,
    }
}

pub fn rule_doc_from_parts(
    fm: RuleFrontmatter,
    body: String,
    source_path: String,
) -> PolicyRuleDoc {
    let raw = serialize_rule(&fm, &body);
    PolicyRuleDoc {
        frontmatter: fm,
        body,
        raw,
        source_path,
        stub_path: None,
    }
}
