//! Code and Architecture Intelligence. The facts come from the code graph the
//! caller already has (cycles, unreferenced symbols, coupling, changed code
//! with no test that reaches it). This module turns them into findings with
//! everything a reader needs to act, and is honest about how sure each one is:
//! a graph fact is `confirmed`, a reading of it is `suspected`.

use std::collections::BTreeMap;

use crate::contract::{Finding, FindingStatus, IntelligenceEvidence, Severity};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Symbol {
    pub name: String,
    pub file: String,
}

/// What the caller read from the graph.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GraphFacts {
    /// Each cycle as the symbols on it, in call order.
    pub cycles: Vec<Vec<Symbol>>,
    /// Symbols nothing in the graph refers to.
    pub unreferenced: Vec<Symbol>,
    /// Symbols with the number of edges touching them.
    pub degrees: Vec<(Symbol, u32)>,
    /// Changed symbols that no test reaches.
    pub changed_without_test: Vec<Symbol>,
    /// Pairs of symbols whose bodies are alike, with the share of equal lines.
    pub alike: Vec<(Symbol, Symbol, f64)>,
    /// File path to the ids of approved specs that name the file.
    pub specs_by_file: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CodeFinding {
    pub finding: Finding,
    pub files: Vec<String>,
    pub symbols: Vec<String>,
    pub specifications: Vec<String>,
    /// What this finding cannot know.
    pub limitations: String,
}

pub const HIGH_COUPLING: u32 = 40;

/// The fixed part of a kind of finding.
struct Kind {
    kind: &'static str,
    status: FindingStatus,
    severity: Severity,
    action: &'static str,
    limitations: &'static str,
}

fn build(kind: &Kind, description: String, symbols: &[&Symbol], facts: &GraphFacts) -> CodeFinding {
    let mut files: Vec<String> = symbols.iter().map(|symbol| symbol.file.clone()).collect();
    files.sort();
    files.dedup();
    let mut specifications: Vec<String> = files
        .iter()
        .filter_map(|file| facts.specs_by_file.get(file))
        .flatten()
        .cloned()
        .collect();
    specifications.sort();
    specifications.dedup();
    CodeFinding {
        finding: Finding {
            severity: kind.severity,
            kind: kind.kind.into(),
            status: kind.status,
            description,
            source_ids: symbols.iter().map(|symbol| symbol.name.clone()).collect(),
            evidence: symbols
                .iter()
                .map(|symbol| IntelligenceEvidence {
                    source_id: symbol.name.clone(),
                    locator: Some(symbol.file.clone()),
                    quote: None,
                })
                .collect(),
            recommended_action: kind.action.into(),
        },
        symbols: symbols.iter().map(|symbol| symbol.name.clone()).collect(),
        files,
        specifications,
        limitations: kind.limitations.into(),
    }
}

/// Findings in a fixed order: by severity, then kind, then first symbol.
pub fn findings(facts: &GraphFacts) -> Vec<CodeFinding> {
    let mut out = Vec::new();
    for cycle in facts.cycles.iter().filter(|cycle| cycle.len() >= 2) {
        let symbols: Vec<&Symbol> = cycle.iter().collect();
        let path = cycle
            .iter()
            .map(|symbol| symbol.name.as_str())
            .collect::<Vec<_>>()
            .join(" -> ");
        out.push(build(
            &Kind { kind: "circular_dependency", status: FindingStatus::Confirmed, severity: Severity::Warning, action: "break_the_cycle", limitations: "The graph holds the calls the index resolved. A call through a trait object, a macro or reflection may be missing or extra." },
            format!("These symbols call each other in a cycle: {path} -> {}.", cycle[0].name),
            &symbols,
            facts,
        ));
    }
    for symbol in &facts.changed_without_test {
        out.push(build(
            &Kind { kind: "changed_code_without_test", status: FindingStatus::Confirmed, severity: Severity::Warning, action: "add_a_test_or_show_which_one_covers_it", limitations: "Reachability is static. A test that reaches the symbol only at run time, through configuration or a generated call, is not seen." },
            format!("`{}` changed and no test in the graph reaches it.", symbol.name),
            &[symbol],
            facts,
        ));
    }
    for symbol in &facts.unreferenced {
        out.push(build(
            &Kind { kind: "dead_code_candidate", status: FindingStatus::Suspected, severity: Severity::Info, action: "check_for_external_use_then_remove", limitations: "A public item used by another repository, an entry point, a test helper or a symbol reached by name at run time looks the same as dead code." },
            format!("Nothing in the graph refers to `{}`.", symbol.name),
            &[symbol],
            facts,
        ));
    }
    for (symbol, degree) in facts
        .degrees
        .iter()
        .filter(|(_, degree)| *degree >= HIGH_COUPLING)
    {
        out.push(build(
            &Kind { kind: "high_coupling", status: FindingStatus::Suspected, severity: Severity::Info, action: "consider_splitting", limitations: "A high count is a fact; whether it is a problem depends on what the symbol is. A central type is expected to be widely used." },
            format!("`{}` has {degree} connections in the graph.", symbol.name),
            &[symbol],
            facts,
        ));
    }
    for (first, second, share) in facts.alike.iter().filter(|(_, _, share)| *share >= 0.8) {
        out.push(build(
            &Kind {
                kind: "possible_duplication",
                status: FindingStatus::Suspected,
                severity: Severity::Info,
                action: "consider_one_shared_function",
                limitations:
                    "Alike text is not alike meaning. Two functions may be kept apart on purpose.",
            },
            format!(
                "`{}` and `{}` share {:.0} percent of their lines.",
                first.name,
                second.name,
                share * 100.0
            ),
            &[first, second],
            facts,
        ));
    }
    let rank = |severity: Severity| match severity {
        Severity::Critical => 0,
        Severity::Warning => 1,
        Severity::Info => 2,
    };
    out.sort_by(|a, b| {
        (rank(a.finding.severity), &a.finding.kind, &a.symbols).cmp(&(
            rank(b.finding.severity),
            &b.finding.kind,
            &b.symbols,
        ))
    });
    out
}
