//! Comment stripping for framework regex passes.
//!
//! Each comment byte becomes a space and every newline stays, so byte offsets
//! and line numbers in the result equal those of the source. String, char
//! and template literals are skipped, so `"/static/**"` or `"http://x"` stay
//! code.

pub fn strip_comments(source: &str, language: ax_types::Language) -> String {
    strip_comments_for_regex(source, language)
}

pub fn strip_comments_for_regex(source: &str, language: ax_types::Language) -> String {
    use ax_types::Language as L;
    let syntax = match language {
        L::Rust => Syntax {
            slash_comments: true,
            hash_comments: false,
            nested_blocks: true,
            quote: Quote::Rust,
            backtick_strings: false,
            triple_quotes: false,
            raw_strings: true,
        },
        L::Go => Syntax {
            slash_comments: true,
            hash_comments: false,
            nested_blocks: false,
            quote: Quote::Rust,
            backtick_strings: true,
            triple_quotes: false,
            raw_strings: false,
        },
        L::Typescript | L::Javascript => Syntax {
            slash_comments: true,
            hash_comments: false,
            nested_blocks: false,
            quote: Quote::String,
            backtick_strings: true,
            triple_quotes: false,
            raw_strings: false,
        },
        L::Java | L::Kotlin => Syntax {
            slash_comments: true,
            hash_comments: false,
            nested_blocks: false,
            quote: Quote::String,
            backtick_strings: false,
            triple_quotes: true,
            raw_strings: false,
        },
        L::Php => Syntax {
            slash_comments: true,
            hash_comments: true,
            nested_blocks: false,
            quote: Quote::String,
            backtick_strings: false,
            triple_quotes: false,
            raw_strings: false,
        },
        L::Python => Syntax {
            slash_comments: false,
            hash_comments: true,
            nested_blocks: false,
            quote: Quote::String,
            backtick_strings: false,
            triple_quotes: true,
            raw_strings: false,
        },
        _ => return source.to_string(),
    };
    scan(source, &syntax)
}

/// What a single quote starts.
#[derive(Clone, Copy, PartialEq)]
enum Quote {
    /// A string literal, like a double quote.
    String,
    /// A char literal when it closes one char later, else a lifetime.
    Rust,
}

struct Syntax {
    slash_comments: bool,
    hash_comments: bool,
    nested_blocks: bool,
    quote: Quote,
    backtick_strings: bool,
    triple_quotes: bool,
    raw_strings: bool,
}

fn scan(source: &str, syn: &Syntax) -> String {
    let b = source.as_bytes();
    let mut out = b.to_vec();
    let blank = |out: &mut Vec<u8>, from: usize, to: usize| {
        for c in &mut out[from..to] {
            if *c != b'\n' {
                *c = b' ';
            }
        }
    };
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let next = b.get(i + 1).copied();
        let line_comment = (syn.slash_comments && c == b'/' && next == Some(b'/'))
            || (syn.hash_comments && c == b'#');
        if line_comment {
            let end = line_end(b, i);
            blank(&mut out, i, end);
            i = end;
        } else if syn.slash_comments && c == b'/' && next == Some(b'*') {
            let end = block_end(b, i, syn.nested_blocks);
            blank(&mut out, i, end);
            i = end;
        } else if syn.raw_strings
            && c == b'r'
            && (!prev_is_ident(b, i) || (b[i - 1] == b'b' && !prev_is_ident(b, i - 1)))
        {
            i = raw_string_end(b, i).unwrap_or(i + 1);
        } else if syn.triple_quotes && (c == b'"' || c == b'\'') && b[i..].starts_with(&[c, c, c]) {
            i = triple_end(b, i, c);
        } else if c == b'"' || (c == b'`' && syn.backtick_strings) {
            i = string_end(b, i, c);
        } else if c == b'\'' {
            i = match syn.quote {
                Quote::String => string_end(b, i, c),
                Quote::Rust => rust_char_end(b, i).unwrap_or(i + 1),
            };
        } else {
            i += 1;
        }
    }
    // Only ASCII bytes outside strings were replaced by ASCII spaces, and
    // a comment is blanked whole, so the result is still valid UTF-8.
    String::from_utf8(out).unwrap_or_else(|_| source.to_string())
}

fn line_end(b: &[u8], from: usize) -> usize {
    b[from..]
        .iter()
        .position(|&c| c == b'\n')
        .map_or(b.len(), |p| from + p)
}

fn block_end(b: &[u8], from: usize, nested: bool) -> usize {
    let mut depth = 0usize;
    let mut i = from;
    while i + 1 < b.len() {
        if b[i] == b'/' && b[i + 1] == b'*' && (nested || depth == 0) {
            depth += 1;
            i += 2;
        } else if b[i] == b'*' && b[i + 1] == b'/' {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    b.len()
}

/// End of a quoted literal opened at `from`; backslash escapes the next byte.
fn string_end(b: &[u8], from: usize, quote: u8) -> usize {
    let mut i = from + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            c if c == quote => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

fn triple_end(b: &[u8], from: usize, quote: u8) -> usize {
    let mut i = from + 3;
    while i < b.len() {
        if b[i] == b'\\' {
            i += 2;
        } else if b[i..].starts_with(&[quote, quote, quote]) {
            return i + 3;
        } else {
            i += 1;
        }
    }
    b.len()
}

/// `'x'`, `'\n'` or `'\u{1F600}'` is a char literal; `'a` alone is a lifetime.
fn rust_char_end(b: &[u8], from: usize) -> Option<usize> {
    let first = *b.get(from + 1)?;
    if first == b'\\' {
        let close = b[from + 2..].iter().take(12).position(|&c| c == b'\'')?;
        return Some(from + 2 + close + 1);
    }
    let width = utf8_width(first);
    (b.get(from + 1 + width) == Some(&b'\'')).then_some(from + 2 + width)
}

/// `r"..."` or `r#"..."#` (also `br"..."`).
fn raw_string_end(b: &[u8], from: usize) -> Option<usize> {
    let mut i = from + 1;
    let mut hashes = 0;
    while b.get(i) == Some(&b'#') {
        hashes += 1;
        i += 1;
    }
    if b.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    while i < b.len() {
        if b[i] == b'"'
            && b[i + 1..]
                .iter()
                .take(hashes)
                .filter(|&&c| c == b'#')
                .count()
                == hashes
        {
            return Some(i + 1 + hashes);
        }
        i += 1;
    }
    Some(b.len())
}

fn prev_is_ident(b: &[u8], i: usize) -> bool {
    i > 0 && {
        let p = b[i - 1];
        p.is_ascii_alphanumeric() || p == b'_' || p >= 0x80
    }
}

fn utf8_width(first: u8) -> usize {
    match first {
        0xF0..=0xFF => 4,
        0xE0..=0xEF => 3,
        0xC0..=0xDF => 2,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_types::Language;

    fn assert_same_shape(src: &str, out: &str) {
        assert_eq!(src.len(), out.len(), "byte length changed:\n{out}");
        assert_eq!(
            src.matches('\n').count(),
            out.matches('\n').count(),
            "line count changed:\n{out}"
        );
    }

    #[test]
    fn line_comments_go_on_every_line() {
        let src = "// router.GET(\"/old\", Old)\nrouter.GET(\"/new\", New)\n// tail\n";
        let out = strip_comments_for_regex(src, Language::Go);
        assert!(!out.contains("/old"), "{out}");
        assert!(out.contains("router.GET(\"/new\", New)"), "{out}");
        assert_same_shape(src, &out);
    }

    #[test]
    fn block_comments_keep_their_newlines() {
        let src =
            "/**\n * Javadoc\n * more\n */\n@GetMapping(\"/users\")\npublic void users() {}\n";
        let out = strip_comments_for_regex(src, Language::Java);
        assert!(!out.contains("Javadoc"), "{out}");
        assert_same_shape(src, &out);
        let at = out.find("@GetMapping").unwrap();
        assert_eq!(out[..at].matches('\n').count(), 4);
    }

    #[test]
    fn comment_markers_inside_strings_are_code() {
        let src = "@GetMapping(\"/static/**\")\npublic void a() {}\n@GetMapping(\"/b\")\npublic void b() {} // c */\n";
        let out = strip_comments_for_regex(src, Language::Java);
        assert!(out.contains("@GetMapping(\"/b\")"), "{out}");
        assert!(out.contains("public void a()"), "{out}");
        assert_same_shape(src, &out);

        let js = "const u = \"http://x\"; // gone\nconst t = `a // b`;\n";
        let out = strip_comments_for_regex(js, Language::Typescript);
        assert!(out.contains("\"http://x\""), "{out}");
        assert!(out.contains("`a // b`"), "{out}");
        assert!(!out.contains("gone"), "{out}");
    }

    #[test]
    fn python_hash_comments_go_but_strings_stay() {
        let src = "# @app.route('/old')\nx = \"a#b\"\n@app.route('/new')  # trailing\n";
        let out = strip_comments_for_regex(src, Language::Python);
        assert!(!out.contains("/old"), "{out}");
        assert!(!out.contains("trailing"), "{out}");
        assert!(out.contains("\"a#b\""), "{out}");
        assert!(out.contains("@app.route('/new')"), "{out}");
        assert_same_shape(src, &out);
    }

    #[test]
    fn rust_lifetimes_chars_and_raw_strings_are_not_strings() {
        let src = "fn f<'a>(x: &'a str) -> char { '\"' } // one\nlet r = r#\"// not a comment\"#;\n/* a /* nested */ b */ fn g() {}\n";
        let out = strip_comments_for_regex(src, Language::Rust);
        assert!(!out.contains("one"), "{out}");
        assert!(out.contains("r#\"// not a comment\"#"), "{out}");
        assert!(!out.contains("nested"), "{out}");
        assert!(!out.contains(" b "), "{out}");
        assert!(out.contains("fn g() {}"), "{out}");
        assert_same_shape(src, &out);
    }

    #[test]
    fn php_supports_all_three_comment_styles() {
        let src = "<?php\n# Route::get('/a');\n// Route::get('/b');\n/* Route::get('/c'); */\nRoute::get('/d');\n";
        let out = strip_comments_for_regex(src, Language::Php);
        for gone in ["/a", "/b", "/c"] {
            assert!(!out.contains(gone), "{gone} survived: {out}");
        }
        assert!(out.contains("Route::get('/d');"), "{out}");
        assert_same_shape(src, &out);
    }

    #[test]
    fn multibyte_text_in_comments_keeps_byte_offsets() {
        let src = "// Prüfung ✓\nfn x() {}\n";
        let out = strip_comments_for_regex(src, Language::Rust);
        assert_same_shape(src, &out);
        assert_eq!(out.find("fn x"), src.find("fn x"));
    }
}
