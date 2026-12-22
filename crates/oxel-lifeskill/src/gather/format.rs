//! Harvestable resource kind assets.
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Index in sorted resource filenames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct KindId(pub u32);

/// One weighted alternative. Each completed harvest selects one entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Yield {
    /// Game item name.
    pub item: String,
    /// Positive selection weight.
    pub weight: u32,
    /// Inclusive minimum count, positive.
    pub min: u32,
    /// Inclusive maximum count.
    pub max: u32,
}

/// Validated tuning for a node kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kind {
    /// Weighted yield alternatives.
    pub yields: Vec<Yield>,
    /// Maximum interaction distance, metres.
    pub range: f64,
    /// Fixed simulation ticks per harvest.
    pub duration: u64,
    /// Harvests per regrowth cycle.
    pub harvests: u32,
    /// Cumulative game hours until regrowth.
    pub respawn_hours: f64,
}

/// Parse and check all tuning, identifying the source field.
///
/// # Errors
/// Returns file, line, column and field for invalid data.
pub fn parse(path: &str, text: &str, items: &[&str]) -> Result<Kind, String> {
    let kind: Kind = ron::from_str(text).map_err(|e| format!("{path}:{e}: /gather"))?;
    let spans = crate::recipe::locations(text);
    let error = |field: &str, message: &str| {
        let offset = spans.get(field).copied().unwrap_or(0);
        let before = &text[..offset];
        format!(
            "{path}:{}:{}: {field}: {message}",
            before.bytes().filter(|b| *b == b'\n').count() + 1,
            before.rsplit('\n').next().unwrap_or("").chars().count() + 1
        )
    };
    for (field, value) in [
        ("/range", kind.range),
        ("/respawn_hours", kind.respawn_hours),
    ] {
        if !value.is_finite() || value <= 0.0 {
            return Err(error(field, "expected finite positive value"));
        }
    }
    if kind.harvests == 0 {
        return Err(error("/harvests", "zero harvests"));
    }
    if kind.yields.is_empty() {
        return Err(error("/yields", "empty yield table"));
    }
    let mut total = 0_u32;
    for (i, entry) in kind.yields.iter().enumerate() {
        if !items.contains(&entry.item.as_str()) {
            return Err(error(&format!("/yields/{i}/item"), "unknown item"));
        }
        if entry.weight == 0 {
            return Err(error(&format!("/yields/{i}/weight"), "zero weight"));
        }
        total = total
            .checked_add(entry.weight)
            .ok_or_else(|| error(&format!("/yields/{i}/weight"), "overflowing weights"))?;
        if entry.min == 0 || entry.min > entry.max {
            return Err(error(&format!("/yields/{i}/min"), "invalid count range"));
        }
    }
    Ok(kind)
}

/// Load every visible RON file in stable name order, reporting all bad files.
///
/// # Errors
/// Returns IO or source diagnostics joined by newlines.
pub fn load(root: &Path, items: &[&str]) -> Result<Vec<(String, Kind)>, String> {
    let dir = root.join("gather");
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut paths = std::fs::read_dir(&dir)
        .map_err(|e| format!("gather: {e}"))?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    paths.sort();
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        let diagnostic = path.strip_prefix(root).unwrap_or(&path);
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if name.starts_with('.') || !path.extension().is_some_and(|e| e == "ron") {
            continue;
        }
        let result = (|| {
            if name.is_empty()
                || name.as_bytes()[0].is_ascii_digit()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            {
                return Err(format!(
                    "{}:1:1: /name: expected lowercase identifier",
                    diagnostic.display()
                ));
            }
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("{}: {e}", diagnostic.display()))?;
            parse(&diagnostic.display().to_string(), &text, items)
        })();
        match result {
            Ok(kind) => out.push((name.into_owned(), kind)),
            Err(e) => errors.push(e),
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors.join("\n"))
    }
}
