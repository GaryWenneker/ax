//! C# extraction via tree-sitter-c-sharp.
//!
//! The grammar parses the first branch of an `#if` block. Everything from the next `#elif` or
//! `#else` up to the `#endif` is one piece of text to it (`preproc_else`). Code that is only
//! there, such as the fallback for an older framework, is read by parsing the file again with
//! those branches in view: see `add_later_branches`.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::ops::{Range, RangeInclusive};

use ax_types::{ExtractionResult, Language, NodeKind};
use tree_sitter::{Node, Parser, Tree};

use crate::languages::common::{
    extract_symbols_with, file_node_id, for_each_node, symbol_spans_from_result,
};
use crate::languages::refs::{append_lang_call_refs, RefCtx};
use crate::LanguageExtractor;

pub struct CsharpExtractor;

impl LanguageExtractor for CsharpExtractor {
    fn language(&self) -> Language {
        Language::Csharp
    }

    fn extensions(&self) -> &[&str] {
        &[".cs"]
    }

    fn extract(&self, source: &[u8], tree: &Tree, path: &str) -> ExtractionResult {
        let mut result = read_tree(source, tree, path);
        add_later_branches(&mut result, source, tree, path);
        result
    }
}

/// The declarations that ax lists.
///
/// The database keeps one symbol per name and file: the last one here. A namespace gives way to
/// all others, and a constructor or property gives way to the type that has its name.
const DECLARATIONS: &[(NodeKind, &str)] = &[
    (NodeKind::Module, "namespace_declaration"),
    (NodeKind::Module, "file_scoped_namespace_declaration"),
    (NodeKind::Method, "method_declaration"),
    (NodeKind::Method, "constructor_declaration"),
    (NodeKind::Method, "property_declaration"),
    (NodeKind::TypeAlias, "delegate_declaration"),
    (NodeKind::Class, "class_declaration"),
    (NodeKind::Class, "record_declaration"),
    (NodeKind::Struct, "struct_declaration"),
    (NodeKind::Interface, "interface_declaration"),
    (NodeKind::Enum, "enum_declaration"),
];

/// The grammar has one kind of node for `record`, `record class` and `record struct`.
fn declared_kind(node: Node, kind: NodeKind) -> NodeKind {
    let mut cursor = node.walk();
    let is_record_struct = node.kind() == "record_declaration"
        && node.children(&mut cursor).any(|c| c.kind() == "struct");
    if is_record_struct {
        NodeKind::Struct
    } else {
        kind
    }
}

/// The symbols and calls of the code that `tree` holds.
fn read_tree(source: &[u8], tree: &Tree, path: &str) -> ExtractionResult {
    let mut result = extract_symbols_with(
        tree,
        source,
        path,
        Language::Csharp,
        DECLARATIONS,
        declared_kind,
    );
    let spans = symbol_spans_from_result(&result);
    let file_id = file_node_id(path);
    append_lang_call_refs(
        &mut result,
        tree,
        &RefCtx {
            source,
            file_path: path,
            language: Language::Csharp,
            file_id: &file_id,
            spans: &spans,
        },
        &["invocation_expression"],
    );
    result
}

/// How often one file is parsed again for its later branches. Source code needs one to three;
/// the limit keeps a file made of thousands of them from holding up an index.
const MAX_VIEWS: usize = 32;

/// Adds what is only in the `#elif` and `#else` branches of a file.
///
/// Each `View` is the file with other branches in view, on the lines and columns they have
/// in the file. What it shows outside those branches was read before.
fn add_later_branches(result: &mut ExtractionResult, source: &[u8], tree: &Tree, path: &str) {
    let mut todo = VecDeque::from(next_views(source, tree));
    if todo.is_empty() {
        return;
    }
    let mut parser = Parser::new();
    if parser.set_language(&tree.language()).is_err() {
        return;
    }
    let mut known: HashSet<String> = result.nodes.iter().map(|n| n.id.clone()).collect();
    for _ in 0..MAX_VIEWS {
        let Some(view) = todo.pop_front() else {
            return;
        };
        let text = view.text(source);
        let Some(tree) = parser.parse(&text, None) else {
            continue;
        };
        // A branch can be followed by another one, or hold a block with branches of its own.
        for mut next in next_views(&text, &tree) {
            next.lines
                .retain(|lines| view.shows(*lines.start(), *lines.end()));
            if !next.lines.is_empty() {
                next.swaps.splice(..0, view.swaps.iter().cloned());
                todo.push_back(next);
            }
        }
        view.add_new(result, read_tree(&text, &tree, path), &mut known);
    }
    if !todo.is_empty() {
        tracing::debug!("{path}: more #elif and #else branches than ax reads; some are left out");
    }
}

/// A file with later branches in view in place of the ones before them.
struct View {
    /// What to change in the file to get here, in this order.
    swaps: Vec<Swap>,
    /// The lines (from 1) of the branches this view adds, in file order.
    lines: Vec<RangeInclusive<i32>>,
}

/// Brings the next branch of one `#if` block into view.
#[derive(Clone)]
struct Swap {
    /// From the block's `#if` through the line of the next `#elif` or `#else`.
    hide: Range<usize>,
    /// Where that `#elif` or `#else` starts. A bare `#if` goes there, so the block still has
    /// one for its `#endif`.
    reopen: usize,
}

impl View {
    /// The file's text in this view. No line or column moves.
    fn text(&self, source: &[u8]) -> Vec<u8> {
        let mut text = source.to_vec();
        for swap in &self.swaps {
            for byte in &mut text[swap.hide.clone()] {
                if !matches!(byte, b'\n' | b'\r') {
                    *byte = b' ';
                }
            }
            text[swap.reopen..][..3].copy_from_slice(b"#if");
        }
        text
    }

    /// Whether a line from `start` to `end` is in a branch this view adds.
    fn shows(&self, start: i32, end: i32) -> bool {
        let next = self.lines.partition_point(|lines| *lines.end() < start);
        self.lines.get(next).is_some_and(|l| *l.start() <= end)
    }

    /// Adds the symbols and calls that `seen` has in this view's branches.
    ///
    /// A symbol that several branches declare is the one that was found first. Its calls in
    /// the other branches count too.
    fn add_new(
        &self,
        result: &mut ExtractionResult,
        seen: ExtractionResult,
        known: &mut HashSet<String>,
    ) {
        let mut nodes = seen.nodes;
        nodes.retain(|n| self.shows(n.start_line, n.end_line) && !known.contains(&n.id));
        let new: HashSet<String> = nodes.iter().map(|n| n.id.clone()).collect();
        known.extend(new.iter().cloned());
        result.nodes.extend(nodes);
        // The database takes only edges between symbols it has. After a syntax error in an
        // earlier branch, this view can show one outside its own branches that was not found.
        result.edges.extend(seen.edges.into_iter().filter(|e| {
            let is_new = match e.line {
                Some(line) => self.shows(line, line),
                None => new.contains(&e.target),
            };
            is_new && known.contains(&e.source) && known.contains(&e.target)
        }));
        result.unresolved_references.extend(
            seen.unresolved_references
                .into_iter()
                .filter(|r| self.shows(r.line, r.line) && known.contains(&r.from_node_id)),
        );
    }
}

/// The views that show, one branch further, every `#if` block in `tree` that has one: a view
/// per nesting depth, because blocks of one depth never overlap.
fn next_views(text: &[u8], tree: &Tree) -> Vec<View> {
    let mut by_depth: BTreeMap<usize, View> = BTreeMap::new();
    let mut open: Vec<usize> = Vec::new();
    for_each_node(tree.root_node(), |node| match node.kind() {
        // The node starts at `if`, after the `#`.
        "preproc_if" => {
            let at = node.start_byte();
            open.push(text[..at].iter().rposition(|b| *b == b'#').unwrap_or(at));
        }
        "preproc_endif" => {
            open.pop();
        }
        "preproc_else" => {
            let Some(&start) = open.last() else {
                return;
            };
            let branch = node.byte_range();
            if !has_code(&text[branch.clone()]) {
                return;
            }
            let directive = text[branch.clone()].iter().position(|b| *b == b'\n');
            let view = by_depth.entry(open.len()).or_insert_with(|| View {
                swaps: Vec::new(),
                lines: Vec::new(),
            });
            view.swaps.push(Swap {
                hide: start..directive.map_or(branch.end, |at| branch.start + at),
                reopen: branch.start,
            });
            // The rows count from 0, and the first one is the directive's.
            let rows = node.start_position().row as i32..node.end_position().row as i32;
            view.lines.push(rows.start + 2..=rows.end + 1);
        }
        _ => {}
    });
    by_depth.into_values().collect()
}

/// Whether a branch can hold a symbol or a call. The usual one that cannot is a list of `using`
/// lines at the top of a file, and those files are not worth a second parse.
fn has_code(branch: &[u8]) -> bool {
    branch.split(|b| *b == b'\n').any(|line| {
        let line = line.trim_ascii();
        // `using (Open())` and `using var file = Open();` have a call.
        let is_import = line.starts_with(b"using ") && !line.contains(&b'(');
        !(is_import || line.is_empty() || line.starts_with(b"#") || line.starts_with(b"//"))
    })
}

#[cfg(test)]
mod tests {

    use crate::parse_pool::{ParsePool, ParseTask};
    use ax_types::Language;

    #[test]
    #[cfg(not(feature = "minimal-grammars"))]
    fn extracts_csharp_symbols() {
        let source = r#"
namespace VFPortal.Business {
    public class BusinessWebsite {
        public void Save() { }
    }
}
"#;
        let pool = ParsePool::new();
        let results = pool.parse_batch(vec![ParseTask {
            file_path: "BusinessWebsite.cs".into(),
            content: source.into(),
            language: Language::Csharp,
        }]);
        let (_, result) = &results[0];
        let extraction = result.as_ref().expect("parse ok");
        assert!(
            extraction.nodes.iter().any(|n| n.name == "BusinessWebsite"),
            "expected class symbol"
        );
        assert!(
            extraction.nodes.iter().any(|n| n.name == "Save"),
            "expected method symbol"
        );
    }

    #[test]
    fn skips_external_di_call_refs() {
        let source = r#"
namespace App {
    public class Module {
        public void Configure(IServiceCollection services) {
            services.AddSingleton<IMapper, Mapper>();
        }
    }
}
"#;
        let pool = ParsePool::new();
        let results = pool.parse_batch(vec![ParseTask {
            file_path: "ApplicationModule.cs".into(),
            content: source.into(),
            language: Language::Csharp,
        }]);
        let extraction = results[0].1.as_ref().expect("parse ok");
        assert!(
            extraction.unresolved_references.is_empty(),
            "AddSingleton should not be stored as unresolved: {:?}",
            extraction.unresolved_references
        );
    }

    /// What is listed, and under which name and kind.
    #[cfg(not(feature = "minimal-grammars"))]
    mod declarations {
        use super::super::DECLARATIONS;
        use super::later_branches::{calls, extract, parse};
        use ax_types::{ExtractionResult, NodeKind};
        use std::collections::BTreeMap;

        /// `line kind name` of what the database keeps, in line order: of the symbols with one
        /// name, the last.
        fn kept(result: &ExtractionResult) -> Vec<String> {
            let mut last = BTreeMap::new();
            for node in result.nodes.iter().filter(|n| n.kind != NodeKind::File) {
                last.insert(&node.id, node);
            }
            let mut found: Vec<_> = last.into_values().collect();
            found.sort_by_key(|n| (n.start_line, n.start_column));
            let text =
                |n: &ax_types::Node| format!("{} {} {}", n.start_line, n.kind.as_str(), n.name);
            found.into_iter().map(text).collect()
        }

        /// A grammar update that renames one of them would leave its symbols out without a word.
        #[test]
        fn the_grammar_has_every_declaration_that_ax_lists() {
            let grammar = parse("").language().to_owned();
            for (_, node) in DECLARATIONS {
                assert_ne!(grammar.id_for_node_kind(node, true), 0, "{node}");
            }
        }

        #[test]
        fn records_delegates_and_a_one_line_namespace_are_listed() {
            let result = extract(
                "namespace Shop.Orders;

/// <summary>Raised when an order changes.</summary>
public delegate void OrderChanged(Order order);

public record Order(int Id, decimal Total);

public sealed record class Invoice(int Id) : Document(Next(Id))
{
    public decimal Vat { get; init; }
    public decimal Sum() => Add(Vat);
}

public readonly record struct Money(decimal Amount, string Currency);
",
            );
            assert_eq!(
                kept(&result),
                [
                    "1 module Shop.Orders",
                    "4 type_alias OrderChanged",
                    "6 class Order",
                    "8 class Invoice",
                    "10 method Vat",
                    "11 method Sum",
                    "14 struct Money",
                ]
            );
            assert_eq!(calls(&result), ["8 Invoice > Next", "11 Sum > Add"]);
            let delegate = result.nodes.iter().find(|n| n.name == "OrderChanged");
            assert_eq!(
                delegate.and_then(|n| n.docstring.as_deref()),
                Some("<summary>Raised when an order changes.</summary>")
            );
        }

        #[test]
        fn a_one_line_namespace_reaches_to_the_end_of_the_file_like_one_with_braces() {
            for source in [
                "using System;\n\nnamespace Shop;\n\nclass Order\n{\n}\n",
                "using System;\n\nnamespace Shop {\n\nclass Order\n{\n}}\n",
            ] {
                let result = extract(source);
                let shop = result.nodes.iter().find(|n| n.name == "Shop").unwrap();
                assert_eq!(
                    (shop.kind, shop.start_line, shop.end_line),
                    (NodeKind::Module, 3, 7),
                    "{source}"
                );
            }
        }

        #[test]
        fn generic_and_nested_delegates_and_records_have_their_plain_name() {
            let result = extract(
                "class Mapper
{
    public delegate TResult Map<in T, out TResult>(T value) where T : class;
    [Serializable]
    private protected abstract record Entry<TKey>(TKey Key) where TKey : notnull;
    internal record struct Slot<T> { public T Value; }
}
",
            );
            assert_eq!(
                kept(&result),
                [
                    "1 class Mapper",
                    "3 type_alias Map",
                    "4 class Entry",
                    "6 struct Slot"
                ]
            );
        }

        /// A class has the name of its constructor, and a property often that of its type.
        #[test]
        fn a_type_is_listed_and_not_the_constructor_or_property_with_its_name() {
            let result = extract(
                "class Reader
{
    public Reader(Options options) { Open(); }
    public Options Options { get; }
    public Mode Mode { get; }
}

struct Options
{
    public Options(int size) { Check(); }
}

record Point(int X)
{
    public Point() : this(Zero()) { }
}

enum Mode { Fast }
",
            );
            assert_eq!(
                kept(&result),
                [
                    "1 class Reader",
                    "8 struct Options",
                    "13 class Point",
                    "18 enum Mode"
                ]
            );
            // The calls in a constructor stay with the name that both have.
            assert_eq!(
                calls(&result),
                ["3 Reader > Open", "10 Options > Check", "15 Point > Zero"]
            );
        }

        #[test]
        fn a_namespace_gives_way_to_a_type_with_its_name() {
            for source in [
                "namespace Chaos;\nstatic class Chaos { }\n",
                "namespace Chaos {\nstatic class Chaos { } }\n",
            ] {
                assert_eq!(kept(&extract(source)), ["2 class Chaos"], "{source}");
            }
        }

        #[test]
        fn an_else_branch_lists_them_by_the_same_rules() {
            let result = extract(
                "#if NET8_0
public record Order(int Id);
#else
public class Order { public Order(int id) { Old(); } }
public class Legacy { public Legacy() { Older(); } }
public delegate void Changed();
#endif
",
            );
            assert_eq!(
                kept(&result),
                ["2 class Order", "5 class Legacy", "6 type_alias Changed"]
            );
            assert_eq!(calls(&result), ["4 Order > Old", "5 Legacy > Older"]);
        }
    }

    /// The later branches of `#if` blocks. Every test here parses, so it needs the grammar.
    #[cfg(not(feature = "minimal-grammars"))]
    mod later_branches {
        use super::super::{next_views, MAX_VIEWS};
        use super::*;
        use ax_types::{EdgeKind, ExtractionResult, NodeKind};
        use std::collections::HashMap;
        use tree_sitter::{Parser, Tree};

        pub(super) fn parse(source: &str) -> Tree {
            let grammar = crate::ts_language_for(Language::Csharp).expect("grammar");
            let mut parser = Parser::new();
            parser.set_language(&grammar).expect("grammar loads");
            parser.parse(source, None).expect("parses")
        }

        /// What ax stores for `source`. The database takes only rows whose symbols exist, so
        /// that is checked for every sample.
        pub(super) fn extract(source: &str) -> ExtractionResult {
            let task = ParseTask {
                file_path: "A.cs".into(),
                content: source.into(),
                language: Language::Csharp,
            };
            let (_, result) = ParsePool::new().parse_batch(vec![task]).remove(0);
            let result = result.expect("parses");
            let names = names(&result);
            for edge in &result.edges {
                assert!(names.contains_key(edge.source.as_str()), "{edge:?}");
                assert!(names.contains_key(edge.target.as_str()), "{edge:?}");
            }
            for call in &result.unresolved_references {
                assert!(names.contains_key(call.from_node_id.as_str()), "{call:?}");
            }
            result
        }

        fn names(result: &ExtractionResult) -> HashMap<&str, &str> {
            let nodes = result.nodes.iter();
            nodes.map(|n| (n.id.as_str(), n.name.as_str())).collect()
        }

        /// `line name` of every symbol, in line order.
        fn symbols(result: &ExtractionResult) -> Vec<String> {
            let mut found: Vec<(i32, &str)> = result
                .nodes
                .iter()
                .filter(|n| n.kind != NodeKind::File)
                .map(|n| (n.start_line, n.name.as_str()))
                .collect();
            found.sort();
            found
                .iter()
                .map(|(l, name)| format!("{l} {name}"))
                .collect()
        }

        /// `line caller > callee` of every call, in line order.
        pub(super) fn calls(result: &ExtractionResult) -> Vec<String> {
            let names = names(result);
            let mut found: Vec<(i32, i32, String)> = result
                .unresolved_references
                .iter()
                .map(|r| {
                    let caller = names[r.from_node_id.as_str()];
                    let call = format!("{} {caller} > {}", r.line, r.reference_name);
                    (r.line, r.column, call)
                })
                .collect();
            found.sort();
            found.into_iter().map(|(_, _, call)| call).collect()
        }

        #[test]
        fn a_symbol_that_is_only_in_an_else_branch_is_found_with_its_comment_and_calls() {
            let result = extract(
                "class Reader {
#if NET8_0
    void Read() { Fast(); }
#else
    /// <summary>For the old framework.</summary>
    void ReadOld() { Slow(); }
#endif
    void Close() { Done(); }
}
",
            );
            assert_eq!(
                symbols(&result),
                ["1 Reader", "3 Read", "6 ReadOld", "8 Close"]
            );
            assert_eq!(
                calls(&result),
                ["3 Read > Fast", "6 ReadOld > Slow", "8 Close > Done"]
            );
            let old = result.nodes.iter().find(|n| n.name == "ReadOld").unwrap();
            let comment = old.docstring.as_deref().unwrap_or_default();
            assert!(comment.contains("For the old framework."), "{comment:?}");
            assert!(
                result
                    .edges
                    .iter()
                    .any(|e| e.kind == EdgeKind::Contains && e.target == old.id),
                "the file contains the symbol"
            );
        }

        #[test]
        fn every_branch_of_an_elif_chain_is_read_once() {
            let result = extract(
                "class Clock {
#if A
    void First() { One(); }
#elif B && !C
    void Second() { Two(); }
#elif C // the old one
    void Third() { Three(); }
#else // none of them
    void Fourth() { Four(); }
#endif
}
",
            );
            assert_eq!(
                symbols(&result),
                ["1 Clock", "3 First", "5 Second", "7 Third", "9 Fourth"]
            );
            assert_eq!(
                calls(&result),
                [
                    "3 First > One",
                    "5 Second > Two",
                    "7 Third > Three",
                    "9 Fourth > Four"
                ]
            );
        }

        #[test]
        fn blocks_inside_a_branch_are_read_in_all_their_branches() {
            let result = extract(
                "class Store {
#if A
    void A1() { }
  #if B
    void A2() { }
  #else
    void A3() { }
  #endif
#else
    void E1() { }
  #if B
    void E2() { }
  #elif C
    void E3() { }
  #else
    void E4() { }
  #endif
    void E5() { }
#endif
#if D
    void D1() { }
#else
    void D2() { }
#endif
}
",
            );
            assert_eq!(
                symbols(&result),
                [
                    "1 Store", "3 A1", "5 A2", "7 A3", "10 E1", "12 E2", "14 E3", "16 E4", "18 E5",
                    "21 D1", "23 D2"
                ]
            );
        }

        #[test]
        fn a_call_in_an_else_branch_belongs_to_the_method_around_it() {
            let result = extract(
                "class Writer {
    void Write() {
#if A
        New();
#else
        Flush();
#endif
        Done();
    }
    void Flush() { }
}
",
            );
            assert_eq!(symbols(&result), ["1 Writer", "2 Write", "10 Flush"]);
            assert_eq!(
                calls(&result),
                ["4 Write > New", "6 Write > Flush", "8 Write > Done"]
            );
            let names = names(&result);
            let linked: Vec<_> = result
                .edges
                .iter()
                .filter(|e| e.kind == EdgeKind::Calls)
                .map(|e| (names[e.source.as_str()], names[e.target.as_str()], e.line))
                .collect();
            assert_eq!(linked, [("Write", "Flush", Some(6))]);
        }

        #[test]
        fn a_method_that_both_branches_declare_is_one_symbol_with_the_calls_of_both() {
            let result = extract(
                "class Parser {
#if A
    void Parse() { New(); }
#else
    void Parse() { Old(); }
#endif
}
",
            );
            assert_eq!(symbols(&result), ["1 Parser", "3 Parse"]);
            assert_eq!(calls(&result), ["3 Parse > New", "5 Parse > Old"]);
        }

        #[test]
        fn a_declaration_that_only_gets_its_name_from_an_else_branch_is_found() {
            let result = extract(
                "class Names {
    public void
#if A
        Current
#else
        Legacy
#endif
        () { Run(); }
}
",
            );
            assert_eq!(symbols(&result), ["1 Names", "2 Current", "2 Legacy"]);
        }

        #[test]
        fn an_else_branch_without_an_endif_is_read_to_the_end_of_the_file() {
            let result = extract(
                "class Open {
#if A
    void First() { }
#else
    void Second() { }
}",
            );
            assert!(
                symbols(&result).contains(&"5 Second".to_string()),
                "{:?}",
                symbols(&result)
            );
        }

        #[test]
        fn windows_line_ends_and_wide_characters_keep_every_line_and_column() {
            let source = "class Größe {\r\n  # if A\r\n  void Één() { /* 日本 */ Eins(); }\r\n  \
                          # else\r\n  void Twee() { /* 日本 */ Zwei(); }\r\n  # endif\r\n}\r\n";
            let result = extract(source);
            assert_eq!(symbols(&result), ["1 Größe", "3 Één", "5 Twee"]);
            assert_eq!(calls(&result), ["3 Één > Eins", "5 Twee > Zwei"]);
            for call in &result.unresolved_references {
                let line = source.split('\n').nth(call.line as usize - 1).unwrap();
                let rest = &line.as_bytes()[call.column as usize..];
                assert!(
                    rest.starts_with(call.reference_name.as_bytes()),
                    "{} is not at column {} of {line:?}",
                    call.reference_name,
                    call.column
                );
            }
        }

        #[test]
        fn a_view_moves_nothing_and_has_no_syntax_errors() {
            let source = "class V {
  #if A && (B || !C)
    void M() { }
  #elif D // why
    void N() { }
  #else
    void O() { }
  #endif
}
";
            let mut text = source.as_bytes().to_vec();
            let mut seen = 0;
            loop {
                let tree = parse(std::str::from_utf8(&text).expect("still text"));
                assert!(!tree.root_node().has_error(), "{}", tree.root_node());
                let mut views = next_views(&text, &tree);
                let Some(view) = views.pop() else { break };
                assert!(views.is_empty(), "one depth, one view");
                let next = view.text(&text);
                let breaks = |text: &[u8]| -> Vec<usize> {
                    let bytes = text.iter().enumerate();
                    bytes
                        .filter(|(_, b)| **b == b'\n')
                        .map(|(at, _)| at)
                        .collect()
                };
                assert_eq!(breaks(&next), breaks(&text));
                assert_eq!(next.len(), text.len());
                text = next;
                seen += 1;
            }
            assert_eq!(seen, 2, "one view for `#elif` and one for `#else`");
        }

        #[test]
        fn a_file_without_later_branches_is_not_parsed_again() {
            let source = "#nullable enable
#region Usings
using System;
#endregion
class Plain {
#if DEBUG
    void Trace() { }
#endif
    string Text = @\"
#else
\";
}
";
            assert!(next_views(source.as_bytes(), &parse(source)).is_empty());
        }

        #[test]
        fn a_syntax_error_in_the_first_branch_leaves_no_edge_to_a_missing_symbol() {
            // `extract` checks the edges. The open parenthesis hides `Later` from the first
            // reading, and only the `#else` branch has a call to it.
            let result = extract(
                "class A {
#if X
    void Broken(int a,
#else
    void Good() { Later(); }
#endif
    void Later() { }
}
",
            );
            assert_eq!(calls(&result), ["5 Good > Later"]);
            assert_eq!(
                symbols(&result),
                ["1 A", "3 Broken", "5 Good"],
                "`Later` must be hidden for this test to check anything"
            );
        }

        #[test]
        fn a_branch_of_only_using_lines_is_not_parsed_again() {
            let source = "using System;
#if DNXCORE50
using Xunit;
using Test = Xunit.FactAttribute;
#elif NUNIT2 // the old one
using NUnit.Framework;
#else
// NUnit 3 and later
using NUnit.Framework;
  #if LEGACY
using NUnit.Framework.Legacy;
  #endif

using Test = NUnit.Framework.TestAttribute;
#endif
class Tests { }
";
            assert!(next_views(source.as_bytes(), &parse(source)).is_empty());
        }

        #[test]
        fn a_using_statement_in_an_else_branch_is_read() {
            let result = extract(
                "class Files {
    void Read() {
#if A
        New();
#else
        using var file = Open();
#endif
    }
}
",
            );
            assert_eq!(calls(&result), ["4 Read > New", "6 Read > Open"]);
        }

        #[test]
        fn a_file_of_very_many_branches_is_read_up_to_the_limit() {
            let mut source = String::from("class Many {\n#if B0\n    void M0() { }\n");
            for i in 1..200 {
                source.push_str(&format!("#elif B{i}\n    void M{i}() {{ }}\n"));
            }
            source.push_str("#endif\n    void Last() { }\n}\n");
            // The class, the first branch, one more per view, and the method after the block.
            assert_eq!(symbols(&extract(&source)).len(), 3 + MAX_VIEWS);
        }
    }
}
