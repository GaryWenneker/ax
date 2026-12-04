//! Shared extraction helpers.

use ax_types::{Edge, EdgeKind, ExtractionResult, Language, Node, NodeKind, Provenance};
use tree_sitter::{Node as TsNode, Tree};

#[derive(Debug, Clone)]
pub struct SymbolSpan {
    pub id: String,
    pub start_line: i32,
    pub end_line: i32,
}

/// The persisted id of a node; see [`ax_utils::stable_node_id`].
pub fn make_node_id(file_path: &str, qualified_name: &str) -> String {
    ax_utils::stable_node_id(file_path, qualified_name)
}

pub fn file_node_id(file_path: &str) -> String {
    make_node_id(file_path, file_path)
}

pub fn symbol_spans_from_result(result: &ExtractionResult) -> Vec<SymbolSpan> {
    result
        .nodes
        .iter()
        .filter(|n| {
            matches!(
                n.kind,
                NodeKind::Function | NodeKind::Method | NodeKind::Class
            )
        })
        .map(|n| SymbolSpan {
            id: n.id.clone(),
            start_line: n.start_line,
            end_line: n.end_line,
        })
        .collect()
}

pub fn extract_symbols(
    tree: &Tree,
    source: &[u8],
    file_path: &str,
    language: Language,
    kinds: &[(NodeKind, &str)],
) -> ExtractionResult {
    extract_symbols_with(tree, source, file_path, language, kinds, |_, kind| kind)
}

/// Like [`extract_symbols`], with `classify` choosing the final kind of each
/// match from its syntax node (a function inside an `impl` is a method).
///
/// A syntax node yields at most one symbol: when two entries in `kinds` name
/// the same node type, the first one wins.
pub fn extract_symbols_with(
    tree: &Tree,
    source: &[u8],
    file_path: &str,
    language: Language,
    kinds: &[(NodeKind, &str)],
    classify: impl Fn(TsNode, NodeKind) -> NodeKind,
) -> ExtractionResult {
    let mut seen_nodes: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut result = ExtractionResult::default();
    let root = tree.root_node();
    let file_id = file_node_id(file_path);
    let now = now_ms();

    let file_node = Node {
        id: file_id.clone(),
        kind: NodeKind::File,
        name: file_path
            .rsplit('/')
            .next()
            .unwrap_or(file_path)
            .to_string(),
        qualified_name: file_path.to_string(),
        file_path: file_path.to_string(),
        language,
        start_line: 1,
        end_line: root.end_position().row as i32 + 1,
        start_column: 0,
        end_column: 0,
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
    };
    result.nodes.push(file_node);

    // One iterative pass collects the matches of every kind; they are then
    // emitted kind by kind, in tree order within each kind.
    let mut matches: Vec<Vec<TsNode>> = vec![Vec::new(); kinds.len()];
    for_each_node(root, |n| {
        for (i, (_, node_type)) in kinds.iter().enumerate() {
            if n.kind() == *node_type {
                matches[i].push(n);
            }
        }
    });
    for ((kind, node_type), found) in kinds.iter().zip(matches) {
        for n in found {
            if !seen_nodes.insert(n.id()) {
                continue;
            }
            let kind = &classify(n, *kind);
            let name = declaration_name(n, source, node_type);
            if name.is_empty() {
                continue;
            }
            let qualified = format!("{}::{}", file_path, name);
            let id = make_node_id(file_path, &qualified);
            let end_line = n.end_position().row as i32 + 1;
            result.nodes.push(Node {
                id: id.clone(),
                kind: *kind,
                name,
                qualified_name: qualified,
                file_path: file_path.to_string(),
                language,
                start_line: n.start_position().row as i32 + 1,
                end_line,
                start_column: n.start_position().column as i32,
                end_column: n.end_position().column as i32,
                docstring: leading_doc_comment(n, source),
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
            result.edges.push(Edge {
                source: file_id.clone(),
                target: id,
                kind: EdgeKind::Contains,
                metadata: None,
                line: None,
                column: None,
                provenance: Some(Provenance::TreeSitter),
                confidence: Some(ax_types::EdgeConfidence::Extracted),
            });
        }
    }

    result
}

/// Longest symbol name kept from source text; longer text is not a name.
pub(crate) const MAX_NAME_CHARS: usize = 200;

fn declaration_name(node: TsNode, source: &[u8], node_type: &str) -> String {
    if let Some(name_node) = node.child_by_field_name("name") {
        let t = name_node.utf8_text(source).unwrap_or("").trim();
        if !t.is_empty() {
            return ax_utils::truncate_chars(t, MAX_NAME_CHARS, "");
        }
    }
    // method_definition: name field on child identifier
    if node_type == "method_definition" {
        for i in 0..node.named_child_count() as u32 {
            let child = node.named_child(i).unwrap();
            if child.kind() == "property_identifier" || child.kind() == "identifier" {
                let t = child.utf8_text(source).unwrap_or("").trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            }
        }
    }
    // Mapping pairs (YAML block_mapping_pair): the key names the pair.
    if let Some(key) = node.child_by_field_name("key") {
        if let Some(t) = short_text(key, source) {
            return t.trim_matches(|c| c == '"' || c == '\'').to_string();
        }
    }
    // C/C++ definitions: the innermost declarator is the identifier.
    if let Some(mut declarator) = node.child_by_field_name("declarator") {
        while let Some(inner) = declarator.child_by_field_name("declarator") {
            declarator = inner;
        }
        if let Some(t) = short_text(declarator, source) {
            return t;
        }
    }
    // XML element: the Name inside its start tag or empty-element tag.
    if node_type == "element" {
        for i in 0..node.named_child_count() as u32 {
            let Some(tag) = node.named_child(i) else {
                continue;
            };
            if !matches!(tag.kind(), "STag" | "EmptyElemTag") {
                continue;
            }
            for j in 0..tag.named_child_count() as u32 {
                if let Some(name) = tag.named_child(j).filter(|c| c.kind() == "Name") {
                    if let Some(t) = short_text(name, source) {
                        return t;
                    }
                }
            }
        }
    }
    // Last resort for small leaf-like nodes (a properties key, a template tag).
    // A node whose text spans lines or is long has no usable name and is skipped.
    short_text(node, source).unwrap_or_default()
}

/// The trimmed text of `node` when it is one line of at most [`MAX_NAME_CHARS`].
fn short_text(node: TsNode, source: &[u8]) -> Option<String> {
    let t = node.utf8_text(source).ok()?.trim();
    (!t.is_empty() && !t.contains('\n') && t.chars().count() <= MAX_NAME_CHARS)
        .then(|| t.to_string())
}
/// Calls `f` on `root` and every node below it, in tree (pre-)order.
///
/// Iterative, so a deeply nested file cannot overflow the parse worker's
/// stack — an overflow aborts the whole process rather than panicking.
pub(crate) fn for_each_node<'t>(root: TsNode<'t>, mut f: impl FnMut(TsNode<'t>)) {
    let mut cursor = root.walk();
    loop {
        f(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
/// Comment block directly above a declaration, with comment markers removed.
/// Attributes and decorators between the comment and the item are skipped.
pub(crate) fn leading_doc_comment(node: TsNode, source: &[u8]) -> Option<String> {
    const MAX_CHARS: usize = 400;
    let mut lines: Vec<String> = Vec::new();
    let mut next_row = node.start_position().row;
    let mut cursor = node.prev_sibling();
    while let Some(prev) = cursor {
        if prev.end_position().row + 1 < next_row {
            break;
        }
        let kind = prev.kind();
        if kind.contains("comment") {
            let text = prev.utf8_text(source).unwrap_or("");
            let mut block: Vec<String> = text.lines().map(strip_comment_marker).collect();
            block.retain(|l| !l.is_empty());
            block.extend(lines);
            lines = block;
        } else if !(kind.contains("attribute") || kind == "decorator") {
            break;
        }
        next_row = prev.start_position().row;
        cursor = prev.prev_sibling();
    }
    if lines.is_empty() {
        return None;
    }
    let mut doc = lines.join("\n");
    if doc.len() > MAX_CHARS {
        let mut cut = MAX_CHARS;
        while !doc.is_char_boundary(cut) {
            cut -= 1;
        }
        doc.truncate(cut);
    }
    Some(doc)
}

fn strip_comment_marker(line: &str) -> String {
    let t = line.trim();
    let t = t.trim_start_matches("/**").trim_end_matches("*/");
    let t = t
        .trim_start_matches("///")
        .trim_start_matches("//!")
        .trim_start_matches("//");
    let t = t.trim_start_matches('#').trim_start_matches('*');
    t.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_types::NodeKind;

    fn rust_docs(src: &str) -> Vec<(String, Option<String>)> {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .unwrap();
        let tree = parser.parse(src, None).unwrap();
        let result = extract_symbols(
            &tree,
            src.as_bytes(),
            "a.rs",
            Language::Rust,
            &[(NodeKind::Method, "function_item")],
        );
        result
            .nodes
            .into_iter()
            .filter(|n| n.kind == NodeKind::Method)
            .map(|n| (n.name, n.docstring))
            .collect()
    }

    #[test]
    fn rust_doc_comment_becomes_docstring() {
        let docs = rust_docs("/// Log token savings.\n/// Second line.\nfn record() {}\n");
        assert_eq!(
            docs,
            vec![(
                "record".into(),
                Some("Log token savings.\nSecond line.".into())
            )]
        );
    }

    #[test]
    fn doc_comment_above_attribute_is_kept() {
        let docs = rust_docs("/// Runs async.\n#[inline]\nfn fast() {}\n");
        assert_eq!(docs[0].1.as_deref(), Some("Runs async."));
    }

    #[test]
    fn comment_separated_by_blank_line_is_not_a_docstring() {
        let docs = rust_docs("// header note\n\nfn lonely() {}\n");
        assert_eq!(docs[0].1, None);
    }

    fn names(
        lang: tree_sitter::Language,
        language: Language,
        src: &str,
        kind: (NodeKind, &str),
    ) -> Vec<String> {
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&lang).unwrap();
        let tree = parser.parse(src, None).unwrap();
        extract_symbols(&tree, src.as_bytes(), "f", language, &[kind])
            .nodes
            .into_iter()
            .filter(|n| n.kind == kind.0)
            .map(|n| n.name)
            .collect()
    }

    #[test]
    fn yaml_pairs_are_named_by_their_key() {
        let src = "services:\n  web:\n    image: nginx\n    ports:\n      - 80\n";
        let got = names(
            tree_sitter_yaml::LANGUAGE.into(),
            Language::Yaml,
            src,
            (NodeKind::Variable, "block_mapping_pair"),
        );
        assert_eq!(got, vec!["services", "web", "image", "ports"]);
    }

    #[test]
    fn xml_elements_are_named_by_their_tag() {
        let src = "<project>\n  <dependencies>\n    <dependency><artifactId>x</artifactId></dependency>\n  </dependencies>\n  <br/>\n</project>\n";
        let got = names(
            tree_sitter_xml::LANGUAGE_XML.into(),
            Language::Xml,
            src,
            (NodeKind::Component, "element"),
        );
        assert_eq!(
            got,
            vec!["project", "dependencies", "dependency", "artifactId", "br"]
        );
    }

    #[test]
    fn c_functions_are_named_by_their_declarator() {
        let src = "typedef int Count;\nstatic int *make(void) {\n  return 0;\n}\nint main(int argc) {\n  return 0;\n}\n";
        let lang: tree_sitter::Language = tree_sitter_c::LANGUAGE.into();
        let got = names(
            lang.clone(),
            Language::C,
            src,
            (NodeKind::Function, "function_definition"),
        );
        assert_eq!(got, vec!["make", "main"]);
        let got = names(
            lang,
            Language::C,
            src,
            (NodeKind::TypeAlias, "type_definition"),
        );
        assert_eq!(got, vec!["Count"]);
    }

    #[test]
    fn a_node_without_a_name_never_takes_its_whole_source_as_name() {
        // A multi-line flow mapping key has no short name; it is skipped.
        let src = "? |\n  long\n  key\n: value\n";
        let got = names(
            tree_sitter_yaml::LANGUAGE.into(),
            Language::Yaml,
            src,
            (NodeKind::Variable, "block_mapping_pair"),
        );
        assert!(
            got.iter()
                .all(|n| !n.contains('\n') && n.chars().count() <= MAX_NAME_CHARS),
            "{got:?}"
        );
    }

    #[test]
    fn function_without_comment_has_no_docstring() {
        let docs = rust_docs("fn a() {}\n/// b docs\nfn b() {}\n");
        assert_eq!(
            docs,
            vec![("a".into(), None), ("b".into(), Some("b docs".into()))]
        );
    }
}

#[cfg(test)]
mod node_id_tests {
    /// Extraction and framework passes share one fixed id function.
    #[test]
    fn node_ids_come_from_the_pinned_hash() {
        assert_eq!(
            super::make_node_id("src/a.rs", "src/a.rs::f"),
            "884313ef7658bdc9"
        );
        assert_eq!(
            super::make_node_id("src/a.rs", "src/a.rs::f"),
            ax_utils::stable_node_id("src/a.rs", "src/a.rs::f")
        );
    }
}
