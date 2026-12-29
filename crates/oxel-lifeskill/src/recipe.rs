//! Crafting recipe text assets and build-time validation.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Recipe index in lexicographic file-name order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeId(pub u32);

/// A quantity of an item, by its name in the game's catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quantity {
    /// Game item name.
    pub item: String,
    /// Positive number of items.
    pub count: u64,
}

/// A recipe whose names are resolved by the game, independent of engine item IDs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipe {
    /// Items consumed, in transaction order.
    pub inputs: Vec<Quantity>,
    /// Items produced, in transaction order.
    pub outputs: Vec<Quantity>,
    /// Required game-defined station, or unrestricted.
    #[serde(default)]
    pub station: Option<String>,
    /// Simulation ticks; zero is instant.
    pub duration: u64,
}

/// Parse and validate a recipe with structural source locations.
///
/// # Errors
/// Returns file, line, column and field for syntax and semantic errors.
pub fn parse(path: &str, text: &str, items: &[&str], stations: &[&str]) -> Result<Recipe, String> {
    let recipe: Recipe = ron::from_str(text).map_err(|e| format!("{path}:{e}: /recipe"))?;
    let spans = locations(text);
    let error = |field: &str, message: &str| {
        let offset = spans.get(field).copied().unwrap_or(0);
        let before = &text[..offset];
        let line = before.bytes().filter(|b| *b == b'\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        format!("{path}:{line}:{column}: {field}: {message}")
    };
    let mut totals = Vec::new();
    for (kind, entries) in [("inputs", &recipe.inputs), ("outputs", &recipe.outputs)] {
        if entries.is_empty() {
            return Err(error(&format!("/{kind}"), "empty quantities"));
        }
        let mut seen = BTreeSet::new();
        let mut total = BTreeMap::<&str, u64>::new();
        for (i, q) in entries.iter().enumerate() {
            if !items.contains(&q.item.as_str()) {
                return Err(error(&format!("/{kind}/{i}/item"), "unknown item"));
            }
            if q.count == 0 {
                return Err(error(&format!("/{kind}/{i}/count"), "zero count"));
            }
            if !seen.insert(&q.item) && kind == "inputs" {
                return Err(error(&format!("/{kind}/{i}/item"), "duplicate input"));
            }
            let sum = total.entry(&q.item).or_default();
            *sum = sum.saturating_add(q.count);
        }
        totals.push(total);
    }
    if totals[0] == totals[1] {
        return Err(error("/outputs", "outputs equal inputs"));
    }
    if let Some(station) = &recipe.station
        && !stations.contains(&station.as_str())
    {
        return Err(error("/station", "unknown station"));
    }
    Ok(recipe)
}

/// Read recipes in stable file-name order. Missing recipe directory means no recipes.
///
/// # Errors
/// Returns source locations for invalid recipes, or file IO errors.
pub fn load(
    root: &Path,
    items: &[&str],
    stations: &[&str],
) -> Result<Vec<(String, Recipe)>, String> {
    let dir = root.join("recipe");
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut paths = std::fs::read_dir(&dir)
        .map_err(|e| format!("recipe: {e}"))?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    paths.sort();
    let results: Vec<_> = paths
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "ron"))
        .filter(|p| {
            !p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        })
        .map(|path| {
            let diagnostic = path.strip_prefix(root).unwrap_or(&path);
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("{}: {e}", diagnostic.display()))?;
            let name = path
                .file_stem()
                .and_then(|n| n.to_str())
                .ok_or("invalid recipe name")?
                .to_owned();
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                || name.as_bytes()[0].is_ascii_digit()
            {
                return Err(format!(
                    "{}:1:1: /name: expected lowercase identifier",
                    diagnostic.display()
                ));
            }
            let recipe = parse(&diagnostic.display().to_string(), &text, items, stations)?;
            Ok((name, recipe))
        })
        .collect();
    let errors: Vec<_> = results
        .iter()
        .filter_map(|r| r.as_ref().err().cloned())
        .collect();
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(results.into_iter().filter_map(Result::ok).collect())
}

// Structural source paths are kept out of the serialized recipe.
pub(crate) fn locations(text: &str) -> BTreeMap<String, usize> {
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

#[cfg(test)]
mod tests {
    use super::*;
    const GOOD: &str = "(\n inputs: [(item: \"a\", count: 2)],\n outputs: [(item: \"b\", count: 1)],\n station: Some(\"hearth\"), duration: 4,\n)";
    #[test]
    fn invalid_recipes_locate_each_field() {
        for (old, new, location, message) in [
            (
                "\"a\"",
                "\"absent\"",
                "2:18: /inputs/0/item",
                "unknown item",
            ),
            (
                "\"b\"",
                "\"absent\"",
                "3:19: /outputs/0/item",
                "unknown item",
            ),
            (
                "count: 2",
                "count: 0",
                "2:30: /inputs/0/count",
                "zero count",
            ),
            (
                "count: 1",
                "count: 0",
                "3:31: /outputs/0/count",
                "zero count",
            ),
            (
                "\"hearth\"",
                "\"forge\"",
                "4:11: /station",
                "unknown station",
            ),
            (
                "outputs: [(item: \"b\", count: 1)]",
                "outputs: [(item: \"a\", count: 2)]",
                "3:11: /outputs",
                "outputs equal inputs",
            ),
            (
                "inputs: [(item: \"a\", count: 2)]",
                "inputs: [(item: \"a\", count: 2), (item: \"a\", count: 1)]",
                "2:41: /inputs/1/item",
                "duplicate input",
            ),
        ] {
            assert_eq!(
                parse(
                    "recipe/test.ron",
                    &GOOD.replace(old, new),
                    &["a", "b"],
                    &["hearth"]
                )
                .unwrap_err(),
                format!("recipe/test.ron:{location}: {message}")
            );
        }
    }
}
