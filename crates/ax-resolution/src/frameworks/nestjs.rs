//! NestJS HTTP route extraction (@Controller + @Get/@Post/...).

use regex::Regex;

use ax_types::{Node, NodeKind, ReferenceKind, UnresolvedReference};

use crate::strip_comments::strip_comments_for_regex;

use super::extract::{
    language_for_path, now_ms, stable_node_id, static_regex, FrameworkExtractResult, LineIndex,
};

/// The HTTP method decorators, each with its pattern compiled once.
fn http_methods() -> [(&'static str, &'static Regex); 8] {
    [
        ("Get", static_regex!(r"@(Get)\s*\(")),
        ("Post", static_regex!(r"@(Post)\s*\(")),
        ("Put", static_regex!(r"@(Put)\s*\(")),
        ("Patch", static_regex!(r"@(Patch)\s*\(")),
        ("Delete", static_regex!(r"@(Delete)\s*\(")),
        ("Head", static_regex!(r"@(Head)\s*\(")),
        ("Options", static_regex!(r"@(Options)\s*\(")),
        ("All", static_regex!(r"@(All)\s*\(")),
    ]
}

pub fn detect(project_root: &std::path::Path) -> bool {
    let pkg_path = project_root.join("package.json");
    if let Ok(content) = std::fs::read_to_string(&pkg_path) {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
            let mut keys = Vec::new();
            if let Some(d) = json.get("dependencies").and_then(|v| v.as_object()) {
                keys.extend(d.keys());
            }
            if let Some(d) = json.get("devDependencies").and_then(|v| v.as_object()) {
                keys.extend(d.keys());
            }
            if keys.iter().any(|k| k.starts_with("@nestjs/")) {
                return true;
            }
        }
    }
    false
}

pub fn extract_file(file_path: &str, content: &str) -> FrameworkExtractResult {
    if !file_path.ends_with(".ts")
        && !file_path.ends_with(".js")
        && !file_path.ends_with(".mts")
        && !file_path.ends_with(".cjs")
    {
        return FrameworkExtractResult::default();
    }

    let lang = language_for_path(file_path);
    let safe = strip_comments_for_regex(content, lang);
    let safe_lines = LineIndex::new(&safe);
    let mut out = FrameworkExtractResult::default();
    let now = now_ms();

    let controllers = controller_prefixes(&safe);
    for (method, re) in http_methods() {
        for m in re.find_iter(&safe) {
            let open = m.end() - 1;
            let args_end = read_balanced_paren_end(&safe, open);
            if args_end == usize::MAX {
                continue;
            }
            let args = safe[open + 1..args_end].trim();
            let method_path = parse_string_arg(args);
            let prefix = controller_prefix_before(&controllers, m.start());
            let path = join_http_path(&prefix, &method_path);
            let line = safe_lines.line_of(m.start());
            let handler = method_name_after(&safe, args_end + 1);
            let qualified = format!("{}::{}:{}", file_path, method.to_uppercase(), path);
            let route_id = stable_node_id(file_path, &qualified);

            out.nodes.push(Node {
                id: route_id.clone(),
                kind: NodeKind::Route,
                name: format!("{} {}", method.to_uppercase(), path),
                qualified_name: qualified,
                file_path: file_path.to_string(),
                language: lang,
                start_line: line,
                end_line: line,
                start_column: 0,
                end_column: (args_end - m.start()) as i32,
                docstring: None,
                signature: None,
                visibility: None,
                is_exported: None,
                is_async: None,
                is_static: None,
                is_abstract: None,
                decorators: None,
                type_parameters: None,
                return_type: None,
                updated_at: now,
            });

            if let Some(handler_name) = handler {
                out.references.push(UnresolvedReference {
                    from_node_id: route_id,
                    reference_name: handler_name,
                    reference_kind: ReferenceKind::References,
                    line,
                    column: 0,
                    file_path: Some(file_path.to_string()),
                    language: Some(lang),
                    candidates: None,
                });
            }
        }
    }

    out
}

/// Every `@Controller('prefix')` as (end offset, prefix), in file order,
/// found in one pass.
fn controller_prefixes(safe: &str) -> Vec<(usize, String)> {
    static_regex!(r#"@Controller\s*\(\s*["']([^"']*)["']\s*\)"#)
        .captures_iter(safe)
        .filter_map(|c| Some((c.get(0)?.end(), c.get(1)?.as_str().to_string())))
        .collect()
}

/// The prefix of the last controller that ends before `index`.
fn controller_prefix_before(controllers: &[(usize, String)], index: usize) -> String {
    let n = controllers.partition_point(|(end, _)| *end <= index);
    n.checked_sub(1)
        .map(|i| controllers[i].1.clone())
        .unwrap_or_default()
}

fn parse_string_arg(args: &str) -> String {
    let re = static_regex!(r#"['"]([^'"]*)['"]"#);
    re.captures(args)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or_default()
}

fn join_http_path(prefix: &str, path: &str) -> String {
    let p = prefix.trim().trim_matches('/');
    let m = path.trim();
    if p.is_empty() {
        if m.is_empty() {
            "/".to_string()
        } else if m.starts_with('/') {
            m.to_string()
        } else {
            format!("/{}", m)
        }
    } else if m.is_empty() {
        format!("/{}", p)
    } else {
        format!("/{}/{}", p, m.trim_start_matches('/'))
    }
}

fn method_name_after(safe: &str, from: usize) -> Option<String> {
    let tail = safe.get(from..).unwrap_or("");
    let re = static_regex!(r"\b(?:async\s+)?(\w+)\s*\(");
    re.captures(tail)
        .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
}

fn read_balanced_paren_end(s: &str, open: usize) -> usize {
    let bytes = s.as_bytes();
    if open >= bytes.len() || bytes[open] != b'(' {
        return usize::MAX;
    }
    let mut depth = 0;
    let mut i = open;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            i += 1;
            while i < bytes.len() && bytes[i] != b {
                if bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    usize::MAX
}

#[cfg(test)]
mod perf_shape_tests {
    use super::*;

    #[test]
    fn each_route_takes_the_prefix_of_its_own_controller() {
        let src = "@Controller('users')\nclass A {\n  @Get(':id')\n  one() {}\n}\n\
                   @Controller('posts')\nclass B {\n  @Post()\n  create() {}\n}\n";
        let out = extract_file("src/app.controller.ts", src);
        let mut routes: Vec<(String, i32)> = out
            .nodes
            .iter()
            .map(|n| (n.name.clone(), n.start_line))
            .collect();
        routes.sort();
        assert_eq!(
            routes,
            vec![
                ("GET /users/:id".to_string(), 3),
                ("POST /posts".to_string(), 8)
            ]
        );
    }

    #[test]
    fn line_index_numbers_lines_from_one() {
        let idx = super::super::extract::LineIndex::new("a\nb\n\nc");
        assert_eq!(idx.line_of(0), 1);
        assert_eq!(idx.line_of(1), 1);
        assert_eq!(idx.line_of(2), 2);
        assert_eq!(idx.line_of(4), 3);
        assert_eq!(idx.line_of(5), 4);
    }
}
