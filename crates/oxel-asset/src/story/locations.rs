//! Structural RON locations, kept outside serialized story data.
use std::collections::BTreeMap;

pub(super) fn locations(text: &str) -> BTreeMap<String, usize> {
    let mut tokens = Vec::new();
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        let start = i;
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if text[i..].starts_with("//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if text[i..].starts_with("/*") {
            i += 2;
            let mut depth = 1;
            while i < bytes.len() && depth > 0 {
                if text[i..].starts_with("/*") {
                    depth += 1;
                    i += 2;
                } else if text[i..].starts_with("*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += text[i..]
                        .chars()
                        .next()
                        .expect("remaining character")
                        .len_utf8();
                }
            }
            continue;
        }
        if bytes[i] == b'r' && matches!(bytes.get(i + 1), Some(b'"' | b'#')) {
            i += 1;
            while bytes.get(i) == Some(&b'#') {
                i += 1;
            }
            let hashes = i - start - 1;
            if bytes.get(i) == Some(&b'"') {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'"'
                        && bytes
                            .get(i + 1..i + 1 + hashes)
                            .is_some_and(|s| s.iter().all(|b| *b == b'#'))
                    {
                        i += 1 + hashes;
                        break;
                    }
                    i += 1;
                }
            }
        } else if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
        } else if bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
        } else {
            i += text[i..]
                .chars()
                .next()
                .expect("remaining character")
                .len_utf8();
        }
        tokens.push((start, &text[start..i]));
    }
    fn value(
        tokens: &[(usize, &str)],
        i: &mut usize,
        path: &str,
        out: &mut BTreeMap<String, usize>,
    ) {
        let Some(&(offset, token)) = tokens.get(*i) else {
            return;
        };
        out.insert(path.to_owned(), offset);
        *i += 1;
        let opener = if matches!(token, "[" | "(" | "{") {
            token
        } else if tokens.get(*i).is_some_and(|t| t.1 == "(") {
            *i += 1;
            "("
        } else {
            return;
        };
        let close = match opener {
            "[" => "]",
            "{" => "}",
            _ => ")",
        };
        let mut index = 0;
        while let Some(&(_, token)) = tokens.get(*i) {
            if token == close {
                *i += 1;
                break;
            }
            if token == "," {
                *i += 1;
                continue;
            }
            if tokens.get(*i + 1).is_some_and(|t| t.1 == ":") {
                *i += 2;
                value(tokens, i, &format!("{path}/{token}"), out);
            } else {
                value(tokens, i, &format!("{path}/{index}"), out);
                index += 1;
            }
        }
    }
    let mut out = BTreeMap::new();
    let mut start = 0;
    while tokens.get(start).is_some_and(|t| t.1 == "#") {
        while tokens.get(start).is_some_and(|t| t.1 != "]") {
            start += 1;
        }
        start += 1;
    }
    value(&tokens, &mut start, "", &mut out);
    out
}
