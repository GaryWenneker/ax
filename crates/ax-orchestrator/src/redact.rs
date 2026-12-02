//! Mask what looks like a credential before text is stored in a snapshot or a log.

const PREFIXES: [&str; 11] = [
    "sk-",
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "xoxb-",
    "xoxp-",
    "AKIA",
    "AIza",
    "glpat-",
    "nfp_",
];
const NAMES: [&str; 7] = [
    "api_key", "apikey", "api-key", "token", "secret", "password", "passwd",
];
const MASK: &str = "[redacted]";

fn word(text: &str) -> String {
    let bare = text.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | '(' | ')'));
    if bare.len() >= 20 && PREFIXES.iter().any(|prefix| bare.starts_with(prefix)) {
        return text.replace(bare, MASK);
    }
    // name=value and name: value written as one word.
    for separator in ['=', ':'] {
        if let Some((name, value)) = text.split_once(separator) {
            let name = name.to_ascii_lowercase();
            let value = value.trim_matches(|c: char| matches!(c, '"' | '\'' | ','));
            if value.len() >= 8 && NAMES.iter().any(|known| name.contains(known)) {
                return text.replace(value, MASK);
            }
        }
    }
    text.to_string()
}

/// Mask credentials in `text`. Line structure is kept.
pub fn redact(text: &str) -> String {
    let mut inside_key = false;
    text.split('\n')
        .map(|line| {
            if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
                inside_key = true;
            }
            if inside_key {
                if line.contains("-----END") {
                    inside_key = false;
                }
                return MASK.to_string();
            }
            let mut after_name = false;
            line.split(' ')
                .map(|part| {
                    let masked = if after_name && part.trim_matches(['"', '\'']).len() >= 8 {
                        MASK.to_string()
                    } else {
                        word(part)
                    };
                    let lower = part.to_ascii_lowercase();
                    after_name = (lower.ends_with(':') || lower.ends_with('='))
                        && NAMES.iter().any(|known| lower.contains(known));
                    masked
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn credentials_are_masked_and_other_text_is_kept() {
        let text = "deploy with ghp_abcdefghijklmnopqrstuvwxyz0123 now\nAPI_KEY=supersecretvalue1\npassword: hunter2hunter2\ntoken short\n-----BEGIN RSA PRIVATE KEY-----\nMIIabc\n-----END RSA PRIVATE KEY-----\nplain line";
        let masked = redact(text);
        assert_eq!(
            masked,
            "deploy with [redacted] now\nAPI_KEY=[redacted]\npassword: [redacted]\ntoken short\n[redacted]\n[redacted]\n[redacted]\nplain line"
        );
        assert_eq!(
            redact("nothing here: just words"),
            "nothing here: just words"
        );
    }
}
