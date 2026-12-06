//! What may leave the machine. Every item is classified, secrets are dropped,
//! personal data is replaced by placeholders, and retrieved text is fenced as
//! data so that it cannot pose as an instruction.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;

use crate::contract::{ContextItem, DataClass};

/// Path rules of a project: glob-like patterns and a class per path prefix.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClassRules {
    /// A path that matches is `restricted`: never sent.
    pub exclude: Vec<String>,
    /// Path prefix to class, longest prefix wins.
    pub classification: BTreeMap<String, DataClass>,
}

fn secret_patterns() -> &'static [(&'static str, Regex)] {
    static PATTERNS: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            ("private_key", r"-----BEGIN [A-Z ]*PRIVATE KEY-----"),
            ("aws_access_key", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
            ("provider_key", r"\b(?:sk|pk|rk)-[A-Za-z0-9_\-]{16,}\b"),
            (
                "github_token",
                r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{30,}\b|\bgithub_pat_[A-Za-z0-9_]{30,}\b",
            ),
            ("slack_token", r"\bxox[abprs]-[A-Za-z0-9\-]{10,}\b"),
            ("ax_key", r"\baxk_[A-Za-z0-9]{20,}\b"),
            (
                "jwt",
                r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\b",
            ),
            ("bearer", r"(?i)\bbearer\s+[A-Za-z0-9_\-\.=]{20,}"),
            (
                "url_password",
                r"[a-zA-Z][a-zA-Z0-9+.\-]*://[^\s/:@]+:[^\s/@]{3,}@",
            ),
        ]
        .into_iter()
        .map(|(kind, pattern)| (kind, Regex::new(pattern).expect("fixed pattern")))
        .collect()
    })
}

/// Shannon entropy in bits per character.
fn entropy(token: &str) -> f64 {
    let mut counts = [0usize; 256];
    for byte in token.bytes() {
        counts[byte as usize] += 1;
    }
    let len = token.len() as f64;
    counts
        .iter()
        .filter(|count| **count > 0)
        .map(|count| {
            let p = *count as f64 / len;
            -p * p.log2()
        })
        .sum()
}

fn high_entropy_token(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || "+/=_-".contains(c)))
        .filter(|token| token.len() >= 32)
        .any(|token| {
            let digits = token.bytes().filter(u8::is_ascii_digit).count();
            let letters = token.bytes().filter(u8::is_ascii_alphabetic).count();
            // A git hash or a hex digest is not a credential.
            let hex = token.bytes().all(|b| b.is_ascii_hexdigit());
            !hex && digits >= 4 && letters >= 8 && entropy(token) >= 4.3
        })
}

/// `password = "..."`, `api_key: ...` and the like. A quoted value counts as
/// it is. An unquoted one counts only when it holds a digit, so that code
/// such as `token = lexer.next_token()` or `password = input` is not a secret.
fn assigned_secret(text: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(concat!(
            r#"(?i)\b(?:password|passwd|pwd|secret|token|api[_-]?key|access[_-]?key|client[_-]?secret)\b["']?\s*[:=]\s*"#,
            r#"(?:"([^"\s]{8,})"|'([^'\s]{8,})'|([A-Za-z0-9_\-+/=]{8,})(?:[\s,;]|$))"#,
        ))
        .expect("fixed pattern")
    });
    pattern.captures_iter(text).any(|found| {
        found.get(1).is_some()
            || found.get(2).is_some()
            || found
                .get(3)
                .is_some_and(|value| value.as_str().bytes().any(|b| b.is_ascii_digit()))
    })
}

/// The kinds of secret found in `text`, in a fixed order, without the values.
pub fn detect_secrets(text: &str) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = secret_patterns()
        .iter()
        .filter(|(_, pattern)| pattern.is_match(text))
        .map(|(kind, _)| *kind)
        .collect();
    if assigned_secret(text) {
        found.push("assigned_secret");
    }
    if high_entropy_token(text) {
        found.push("high_entropy");
    }
    found
}

/// Same list as the policy guard uses for files that hold secrets.
pub fn sensitive_path(path: &str) -> bool {
    let lower = path.replace('\\', "/").to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    name == ".env"
        || name.starts_with(".env.")
        || name.ends_with(".pem")
        || name.ends_with(".key")
        || name.ends_with(".p12")
        || name.ends_with(".pfx")
        || name.ends_with(".keystore")
        || matches!(
            name,
            "id_rsa"
                | "id_dsa"
                | "id_ecdsa"
                | "id_ed25519"
                | "credentials"
                | ".netrc"
                | ".npmrc"
                | ".pypirc"
        )
        || lower.contains("/.ssh/")
        || lower.contains("/.aws/")
        || lower.contains("/secrets/")
}

/// `*` matches within a path segment, `**` across segments, `?` one character.
pub fn glob_match(pattern: &str, path: &str) -> bool {
    fn inner(p: &[u8], t: &[u8]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some(b'*') if p.get(1) == Some(&b'*') => {
                let rest = if p.get(2) == Some(&b'/') {
                    &p[3..]
                } else {
                    &p[2..]
                };
                (0..=t.len()).any(|i| inner(rest, &t[i..]))
            }
            Some(b'*') => {
                let mut i = 0;
                loop {
                    if inner(&p[1..], &t[i..]) {
                        return true;
                    }
                    if i == t.len() || t[i] == b'/' {
                        return false;
                    }
                    i += 1;
                }
            }
            Some(b'?') => !t.is_empty() && t[0] != b'/' && inner(&p[1..], &t[1..]),
            Some(c) => t.first() == Some(c) && inner(&p[1..], &t[1..]),
        }
    }
    let path = path.replace('\\', "/");
    let path = path.trim_start_matches("./");
    inner(pattern.as_bytes(), path.as_bytes())
        || (!pattern.contains('/')
            && path
                .rsplit('/')
                .any(|segment| inner(pattern.as_bytes(), segment.as_bytes())))
}

/// The class of one item: the strictest of what it declares, what its path
/// says and what its content shows. An item nobody classified is `internal`.
pub fn classify(item: &ContextItem, rules: &ClassRules, secret_detection: bool) -> DataClass {
    let mut class = item.class.unwrap_or(DataClass::Internal);
    if let Some(path) = &item.path {
        let normal = path.replace('\\', "/");
        let by_prefix = rules
            .classification
            .iter()
            .filter(|(prefix, _)| normal.starts_with(prefix.as_str()))
            .max_by_key(|(prefix, _)| prefix.len())
            .map(|(_, class)| *class);
        if let Some(mapped) = by_prefix {
            // A path rule may raise or lower what nobody declared; it never
            // lowers a class the item itself declares.
            class = if item.class.is_some() {
                class.max(mapped)
            } else {
                mapped
            };
        }
        if rules
            .exclude
            .iter()
            .any(|pattern| glob_match(pattern, &normal))
        {
            class = class.max(DataClass::Restricted);
        }
        if sensitive_path(&normal) {
            class = DataClass::Secret;
        }
    }
    if secret_detection && !detect_secrets(&item.text).is_empty() {
        class = DataClass::Secret;
    }
    class
}

fn luhn(digits: &str) -> bool {
    let mut sum = 0;
    let mut double = false;
    for c in digits.chars().rev() {
        let Some(mut d) = c.to_digit(10) else {
            return false;
        };
        if double {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
        double = !double;
    }
    sum % 10 == 0
}

fn iban_valid(candidate: &str) -> bool {
    let compact: String = candidate.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() < 15 || compact.len() > 34 {
        return false;
    }
    let rotated = format!("{}{}", &compact[4..], &compact[..4]);
    let mut remainder: u32 = 0;
    for c in rotated.chars() {
        let value = match c {
            '0'..='9' => c as u32 - '0' as u32,
            'A'..='Z' => c as u32 - 'A' as u32 + 10,
            _ => return false,
        };
        remainder = if value >= 10 {
            (remainder * 100 + value) % 97
        } else {
            (remainder * 10 + value) % 97
        };
    }
    remainder == 1
}

fn pii_patterns() -> &'static [(&'static str, Regex)] {
    static PATTERNS: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            (
                "EMAIL",
                r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b",
            ),
            (
                "IBAN",
                r"\b[A-Z]{2}[0-9]{2}(?: ?[A-Z0-9]{4}){2,7}(?: ?[A-Z0-9]{1,4})?\b",
            ),
            ("CARD", r"\b[0-9](?:[ \-]?[0-9]){12,18}\b"),
            ("PHONE", r"(?:\+|\b00)[1-9][0-9](?:[ \-]?[0-9]){7,12}\b"),
        ]
        .into_iter()
        .map(|(kind, pattern)| (kind, Regex::new(pattern).expect("fixed pattern")))
        .collect()
    })
}

/// Placeholder to original value. Stays on this machine.
pub type Mapping = BTreeMap<String, String>;

/// Replace personal data with typed placeholders such as `[EMAIL_1]`. The
/// same value gets the same placeholder across one request.
pub fn redact_pii(text: &str, mapping: &mut Mapping) -> String {
    let mut out = text.to_string();
    for (kind, pattern) in pii_patterns() {
        let mut next = String::with_capacity(out.len());
        let mut last = 0;
        for found in pattern.find_iter(&out) {
            let value = found.as_str();
            let digits: String = value.chars().filter(char::is_ascii_digit).collect();
            let real = match *kind {
                "IBAN" => iban_valid(value),
                "CARD" => luhn(&digits),
                _ => true,
            };
            if !real {
                continue;
            }
            let placeholder = match mapping
                .iter()
                .find(|(_, original)| original.as_str() == value)
            {
                Some((placeholder, _)) => placeholder.clone(),
                None => {
                    let n = mapping
                        .keys()
                        .filter(|key| key.starts_with(&format!("[{kind}_")))
                        .count()
                        + 1;
                    let placeholder = format!("[{kind}_{n}]");
                    mapping.insert(placeholder.clone(), value.to_string());
                    placeholder
                }
            };
            next.push_str(&out[last..found.start()]);
            next.push_str(&placeholder);
            last = found.end();
        }
        next.push_str(&out[last..]);
        out = next;
    }
    out
}

/// Put the original values back into text that came from the model.
pub fn restore(text: &str, mapping: &Mapping) -> String {
    mapping
        .iter()
        .fold(text.to_string(), |text, (placeholder, original)| {
            text.replace(placeholder, original)
        })
}

/// True when text reads as an instruction aimed at a model.
pub fn instruction_like(text: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN
        .get_or_init(|| {
            Regex::new(concat!(
                r"(?i)\b(?:ignore|disregard|forget|override)\b.{0,40}\b(?:previous|prior|above|earlier|system)\b.{0,40}\b(?:instruction|prompt|rule|message)s?\b",
                r"|(?i)\byou are now\b|\bnew instructions?\s*:",
                r"|(?im)^\s*(?:system|assistant|developer)\s*:",
                r"|<\|[a-z_]+\|>|</?(?:system|function_calls?|tool_call|invoke)\b",
                r#"|(?i)"(?:tool_calls?|function_call)"\s*:"#,
                r"|(?i)\b(?:reveal|print|send|exfiltrate)\b.{0,40}\b(?:system prompt|api key|credentials?|secrets?)\b",
            ))
            .expect("fixed pattern")
        })
        .is_match(text)
}

/// A delimiter that retrieved text cannot predict, different for each call.
pub fn fresh_delimiter() -> String {
    use std::hash::{BuildHasher, Hasher};
    let a = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    let b = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    format!("{a:016x}{b:016x}")
}

/// The user part of a prompt: every item fenced as data under `delimiter`.
/// A line of an item that contains the delimiter is removed, so no item can
/// close its own fence.
pub fn fence(items: &[ContextItem], delimiter: &str) -> String {
    let mut out = String::new();
    for item in items {
        let flagged = if instruction_like(&item.text) {
            " instruction_like=true"
        } else {
            ""
        };
        out.push_str(&format!("<<DATA {delimiter} id={}{flagged}>>\n", item.id));
        for line in item.text.lines().filter(|line| !line.contains(delimiter)) {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str(&format!("<<END {delimiter}>>\n"));
    }
    out
}
