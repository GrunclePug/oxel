//! One table for what the length of a tick does to the readings of a rig. Each
//! step runs in a process of its own, because rigs share what they computed.
use crate::{Report, Use, Verdict};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Write, ops::RangeInclusive};

/// Ticks in a second. The ladder of the game, and one that is on none.
pub const RATES: [f64; 6] = [240., 144., 120., 60., 30., 15.];
/// The one that everything was fitted and judged at.
const USUAL: usize = 3;

/// What a process tells the one that started it, a line for each rig.
pub fn line(report: &Report) -> String {
    let readings: Vec<_> = report
        .readings
        .iter()
        .map(|r| {
            // A bound may be infinite, which JSON has no word for.
            let [low, high] = [r.range.start(), r.range.end()].map(|v| v.is_finite().then_some(*v));
            json!([
                r.what,
                r.unit,
                r.got,
                low,
                high,
                matches!(r.use_, Use::Must | Use::Table),
                r.verdict() == Verdict::Miss
            ])
        })
        .collect();
    json!({"rig": report.rig.name, "seconds": report.seconds, "readings": readings}).to_string()
}

struct Row {
    unit: String,
    got: [f64; RATES.len()],
    range: RangeInclusive<f64>,
    must: bool,
    misses: bool,
}
impl Row {
    fn hits(&self, i: usize) -> bool {
        self.range.contains(&self.got[i])
    }
    /// How far a reading may move before somebody would call it another result:
    /// a tenth of itself, or a quarter of what the measurement leaves open.
    fn slack(&self) -> f64 {
        let open = self.range.end() - self.range.start();
        f64::max(
            0.1 * self.got[USUAL].abs(),
            if open.is_finite() { 0.25 * open } else { 0. },
        )
    }
    fn moved(&self, i: usize) -> f64 {
        self.got[i] - self.got[USUAL]
    }
    /// A law of bookkeeping has a bound and no value, so only the bound counts. What is
    /// no finite number never holds.
    fn holds(&self, i: usize) -> bool {
        self.got[i].is_finite()
            && self.got[USUAL].is_finite()
            && self.hits(i) == self.hits(USUAL)
            && (self.must || self.moved(i).abs() <= self.slack())
    }
}

type RigRows = ([f64; RATES.len()], Vec<(String, Row)>);

/// The table over all steps, from what each process has said.
#[derive(Default)]
pub struct Table {
    rigs: BTreeMap<String, RigRows>,
}
impl Table {
    /// Every reading holds at all rates, and none misses at the usual one.
    pub fn all_hold(&self) -> bool {
        self.rigs
            .values()
            .flat_map(|(_, rows)| rows)
            .all(|(_, row)| !row.misses && (0..RATES.len()).all(|i| row.holds(i)))
    }
    /// Takes down the lines of the process that ran `RATES[i]`.
    pub fn add(&mut self, i: usize, lines: &str) {
        for said in lines
            .lines()
            .filter(|l| l.starts_with('{'))
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        {
            let number = |v: &Value, or: f64| v.as_f64().unwrap_or(or);
            let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
            let (seconds, rows) = self
                .rigs
                .entry(text(&said["rig"]))
                .or_insert(([f64::NAN; _], vec![]));
            seconds[i] = number(&said["seconds"], f64::NAN);
            for r in said["readings"].as_array().into_iter().flatten() {
                let what = text(&r[0]);
                if !rows.iter().any(|(w, _)| *w == what) {
                    let range = number(&r[3], f64::NEG_INFINITY)..=number(&r[4], f64::INFINITY);
                    let must = r[5] == true;
                    rows.push((
                        what.clone(),
                        Row {
                            unit: text(&r[1]),
                            got: [f64::NAN; _],
                            range,
                            must,
                            misses: false,
                        },
                    ));
                }
                let row = &mut rows
                    .iter_mut()
                    .find(|(w, _)| *w == what)
                    .expect("just added")
                    .1;
                row.got[i] = number(&r[2], f64::NAN);
                row.misses |= i == USUAL && r[6] == true;
            }
        }
    }
}
/// The steps around the usual one at which this is true, as rates.
fn around(holds: impl Fn(usize) -> bool) -> [f64; 2] {
    let first = (0..USUAL)
        .rev()
        .take_while(|&i| holds(i))
        .last()
        .unwrap_or(USUAL);
    let last = (USUAL + 1..RATES.len())
        .take_while(|&i| holds(i))
        .last()
        .unwrap_or(USUAL);
    [RATES[first], RATES[last]]
}

impl std::fmt::Display for Table {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut sum = String::from(
            "\n| Rig | Holds from | to | What moves most | | |\n| --- | --- | --- | --- | --- | --- |\n",
        );
        for (name, (seconds, rows)) in &self.rigs {
            let head: String = RATES
                .iter()
                .map(|r| format!(" {:>10}", format!("1/{r}")))
                .collect();
            writeln!(f, "{name:<62}{head}")?;
            for (what, row) in rows {
                let numbers: String = (0..RATES.len())
                    .map(|i| {
                        format!(
                            " {:>10}",
                            crate::rigs::short(row.got[i]) + if row.holds(i) { "" } else { "!" }
                        )
                    })
                    .collect();
                let [low, high] = [*row.range.start(), *row.range.end()].map(crate::rigs::short);
                let mark = if row.misses { "MISS" } else { "" };
                writeln!(
                    f,
                    "  {what:<50} {:<8} {numbers}   {low} to {high} {mark}",
                    row.unit
                )?;
            }
            let times: String = seconds.iter().map(|s| format!(" {s:>10.1}")).collect();
            writeln!(f, "  {:<59} {times}\n", "seconds of work")?;
            let [from, to] = around(|i| rows.iter().all(|r| r.1.holds(i)));
            // The reading that has gone furthest for what it may, and where.
            let far = |row: &Row, i: usize| {
                let (moved, slack) = (row.moved(i).abs(), row.slack());
                if moved == 0. || (row.must && row.holds(i)) {
                    0.
                } else if row.must || slack <= 0. || !moved.is_finite() {
                    f64::INFINITY
                } else {
                    moved / slack
                }
            };
            let all = rows
                .iter()
                .flat_map(|r| (0..RATES.len()).map(move |i| (r, i)));
            // One that does not hold comes before all that do.
            let rank = |(r, i): &(&(String, Row), usize)| (!r.1.holds(*i), far(&r.1, *i));
            let worst = all.max_by(|a, b| {
                let (a, b) = (rank(a), rank(b));
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
            });
            if let Some(((what, row), i)) = worst {
                let [was, is] = [row.got[USUAL], row.got[i]].map(crate::rigs::short);
                writeln!(
                    sum,
                    "| {name} | 1/{from} | 1/{to} | {what} | {was} | {is} at 1/{} |",
                    RATES[i]
                )?;
            }
        }
        f.write_str(&sum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_holds_up_to_the_step_where_it_leaves() {
        let mut table = Table::default();
        for (i, got) in [1.02, 1.01, 1.01, 1., 1.3, 1.01].into_iter().enumerate() {
            let said = json!({"rig": "a/b", "seconds": 1., "readings": [["way", "m", got, 0.9, 1.1, false, false]]});
            table.add(i, &format!("noise\n{said}\n"));
        }
        let shown = table.to_string();
        assert!(
            shown.contains("| a/b | 1/240 | 1/60 | way | 1.0000 | 1.3000 at 1/30 |"),
            "{shown}"
        );
    }

    /// One rig over all rates, from the name, the range, whether it is a law, and what
    /// was read at each rate.
    type Said = (&'static str, [f64; 2], bool, [f64; RATES.len()]);
    fn table(rows: &[Said]) -> Table {
        let mut table = Table::default();
        for i in 0..RATES.len() {
            let readings: Vec<_> = rows
                .iter()
                .map(|(what, [low, high], must, got)| {
                    let misses = !(*low..=*high).contains(&got[i]);
                    json!([what, "m", got[i], low, high, must, misses])
                })
                .collect();
            let said = json!({"rig": "a/b", "seconds": 1., "readings": readings});
            table.add(i, &said.to_string());
        }
        table
    }
    fn same_but(usual: f64, at: usize, got: f64) -> [f64; RATES.len()] {
        let mut all = [usual; RATES.len()];
        all[at] = got;
        all
    }

    #[test]
    fn what_is_no_number_never_holds() {
        // The law fails at the usual step too, so both are outside.
        let bad = table(&[("lost", [0., 1.], true, same_but(2., 4, f64::NAN))]);
        let row = &bad.rigs["a/b"].1[0].1;
        assert!(!row.holds(4));
        assert!(row.holds(5));
        let bad = table(&[("lost", [0., 1.], true, same_but(2., USUAL, f64::NAN))]);
        let row = &bad.rigs["a/b"].1[0].1;
        assert!((0..RATES.len()).all(|i| !row.holds(i)));
    }

    #[test]
    fn a_reading_that_stays_at_nothing_is_not_what_moves_most() {
        let still = ("still", [0., 0.], false, [0.; RATES.len()]);
        let way = ("way", [0.9, 1.1], false, same_but(1., 4, 1.05));
        for rows in [[still, way], [way, still]] {
            let table = table(&rows);
            let shown = table.to_string();
            assert!(
                shown.contains("| a/b | 1/240 | 1/15 | way | 1.0000 | 1.0500 at 1/30 |"),
                "{shown}"
            );
            assert!(table.all_hold());
        }
    }

    #[test]
    fn a_reading_that_leaves_its_range_is_blamed_before_one_that_moves_more() {
        // It moves by a fifth of what it may, and the other by nine tenths.
        let leaves = ("leaves", [0.9, 1.1], false, same_but(1.09, 4, 1.11));
        let moves = ("moves", [0., 2.], false, same_but(1., 5, 1.45));
        for rows in [[leaves, moves], [moves, leaves]] {
            let table = table(&rows);
            let shown = table.to_string();
            assert!(
                shown.contains("| a/b | 1/240 | 1/60 | leaves | 1.0900 | 1.1100 at 1/30 |"),
                "{shown}"
            );
            assert!(!table.all_hold());
        }
    }

    #[test]
    fn a_miss_that_never_moves_does_not_hold() {
        assert!(!table(&[("way", [0., 1.], false, [2.; RATES.len()])]).all_hold());
        assert!(table(&[("way", [0., 1.], false, [0.5; RATES.len()])]).all_hold());
    }
}
