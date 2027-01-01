//! Published experiments, rebuilt small and judged against their own numbers.
//!
//! A [`Rig`] is one experiment: a plate pressed into snow, one wheel in a soil
//! bin, a gate that lets water go. It runs alone, without a map, a renderer or
//! the truck, and hands its readings to a [`Bench`]. Each subject has a file and
//! a list of its own, so adding a rig touches nothing else.
//!
//! `cargo run --release -p oxel-validation -- snow` runs what has `snow` in its
//! name and prints the scoreboard. `cargo nextest run` runs each rig as a test.
//! With `--steps` it runs them at several lengths of a tick and prints how far each
//! reading moves, and with `--step 1/144` at that one.
pub mod scenes;
use std::{ops::RangeInclusive, time::Instant};

pub mod flume;
pub mod steps;
pub mod subjects;
pub mod targets;
pub use crate::scenes::{hand, pace, plate, scaled, scene, soil_bin, tick, ticks, wheel};
pub use targets::Targets;

/// One experiment.
#[derive(Clone, Copy)]
pub struct Rig {
    /// Subject and experiment, `snow/plate-in-new-snow`.
    pub name: &'static str,
    /// Who measured it: authors, year, figure or table, link.
    pub source: &'static str,
    /// Takes more than ten seconds on one thread. Left out of the usual tests.
    pub slow: bool,
    pub run: fn(&mut Bench),
}

impl Rig {
    pub const fn new(name: &'static str, source: &'static str, run: fn(&mut Bench)) -> Self {
        Self {
            name,
            source,
            slow: false,
            run,
        }
    }
    pub const fn slow(self) -> Self {
        Self { slow: true, ..self }
    }
    pub fn measure(&self) -> Report {
        let begin = Instant::now();
        let mut bench = Bench::default();
        (self.run)(&mut bench);
        assert!(
            bench.absent || !bench.readings.is_empty(),
            "{} read nothing",
            self.name
        );
        Report {
            rig: *self,
            readings: bench.readings,
            curves: bench.curves,
            absent: bench.absent,
            seconds: begin.elapsed().as_secs_f64(),
        }
    }
}

/// All rigs, in the order of their subjects.
pub fn all() -> impl Iterator<Item = &'static Rig> {
    subjects::ALL.iter().copied().flatten()
}

/// Takes down what a rig reads.
#[derive(Default)]
pub struct Bench {
    readings: Vec<Reading>,
    curves: Vec<Curve>,
    absent: bool,
}

impl Bench {
    /// What it compares with is not in this copy, so it has nothing to say.
    pub fn absent(&mut self) {
        self.absent = true;
    }
    /// A reading that was measured, with the spread of the measurement.
    pub fn near(
        &mut self,
        what: &str,
        unit: &'static str,
        got: f64,
        measured: f64,
        spread: f64,
    ) -> &mut Reading {
        assert!(spread >= 0.);
        self.within(what, unit, got, measured - spread..=measured + spread)
    }
    /// A reading with a lowest and a highest value. Either may be infinite.
    pub fn within(
        &mut self,
        what: &str,
        unit: &'static str,
        got: f64,
        range: RangeInclusive<f64>,
    ) -> &mut Reading {
        self.readings.push(Reading {
            what: what.into(),
            unit,
            got,
            range,
            use_: Use::HeldOut,
            gap: None,
        });
        self.readings.last_mut().expect("just pushed")
    }
    /// A reading against a pre-set target loaded from [`Targets`].
    pub fn target(&mut self, targets: &Targets, id: &str, got: f64) -> &mut Reading {
        let t = targets.get(id);
        self.readings.push(Reading {
            what: t.what.clone(),
            unit: t.unit,
            got,
            range: t.range.clone(),
            use_: t.use_,
            gap: None,
        });
        self.readings.last_mut().expect("just pushed")
    }
    /// A curve for whoever looks into a miss. It goes to a table, not to the scoreboard.
    pub fn curve(
        &mut self,
        name: &str,
        axes: [&'static str; 2],
        points: impl IntoIterator<Item = [f64; 2]>,
    ) {
        self.curves.push(Curve {
            name: name.into(),
            axes,
            points: points.into_iter().collect(),
        });
    }
}

/// What a number was used for. Only a held-out one says something about the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// It set a coefficient.
    Fit,
    /// It was kept aside.
    HeldOut,
    /// It was measured, and looked at while the model was built.
    Seen,
    /// It comes from a published table or formula, and not from a measurement.
    Table,
    /// It follows from a law, a design or bookkeeping.
    Must,
    /// Nobody measured it. It says what we take for right.
    Assumed,
}

#[derive(Clone, Debug)]
pub struct Reading {
    pub what: String,
    pub unit: &'static str,
    pub got: f64,
    pub range: RangeInclusive<f64>,
    pub use_: Use,
    /// Why it misses.
    pub gap: Option<&'static str>,
}

impl Reading {
    /// This value set a coefficient.
    pub fn fitted(&mut self) -> &mut Self {
        self.use_ = Use::Fit;
        self
    }
    /// This value follows from a law or from bookkeeping.
    pub fn must(&mut self) -> &mut Self {
        self.use_ = Use::Must;
        self
    }
    /// Nobody measured the range.
    pub fn assumed(&mut self) -> &mut Self {
        self.use_ = Use::Assumed;
        self
    }
    /// The engine misses this today. The rig fails when it stops missing, so that
    /// the note does not outlive the gap.
    pub fn gap(&mut self, issue: &'static str) -> &mut Self {
        self.gap = Some(issue);
        self
    }
    pub fn hits(&self) -> bool {
        self.range.contains(&self.got)
    }
    /// A number that blew up is never a known gap.
    pub fn verdict(&self) -> Verdict {
        if !self.got.is_finite() {
            return Verdict::Miss;
        }
        match (self.hits(), self.gap) {
            (true, None) => Verdict::Hit,
            (false, None) => Verdict::Miss,
            (false, Some(_)) => Verdict::Gap,
            (true, Some(_)) => Verdict::Closed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Hit,
    /// Outside and nobody has said so, or no finite number at all. Fails.
    Miss,
    /// Outside, and noted as a gap.
    Gap,
    /// Inside, but still noted as a gap. Fails until the note is gone.
    Closed,
}

pub struct Curve {
    pub name: String,
    pub axes: [&'static str; 2],
    pub points: Vec<[f64; 2]>,
}

pub struct Report {
    pub rig: Rig,
    pub readings: Vec<Reading>,
    pub curves: Vec<Curve>,
    /// What it compares with is not in this copy.
    pub absent: bool,
    pub seconds: f64,
}

impl Report {
    pub fn passes(&self) -> bool {
        self.readings
            .iter()
            .all(|r| matches!(r.verdict(), Verdict::Hit | Verdict::Gap))
    }
}

/// Four decimals, or four digits of what would not show them.
fn short(x: f64) -> String {
    if x == 0. || !x.is_finite() || (1e-3..1e5).contains(&x.abs()) {
        format!("{x:.4}")
    } else {
        format!("{x:.3e}")
    }
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "{}  ({:.1} s)  {}",
            self.rig.name, self.seconds, self.rig.source
        )?;
        for r in &self.readings {
            let mark = match r.verdict() {
                Verdict::Hit => "hit ",
                Verdict::Miss => "MISS",
                Verdict::Gap => "gap ",
                Verdict::Closed => "gap closed, remove its note",
            };
            let used = match r.use_ {
                Use::Fit => ", fitted",
                Use::HeldOut => "",
                Use::Seen => ", seen before",
                Use::Table => ", table",
                Use::Must => ", law",
                Use::Assumed => ", assumed",
            };
            let issue = r.gap.map(|g| format!(", {g}")).unwrap_or_default();
            let (low, high) = (r.range.start(), r.range.end());
            let [got, low, high] = [r.got, *low, *high].map(short);
            writeln!(
                f,
                "  {mark} {:<52} {got:>10} {:<8} {low} to {high}{used}{issue}",
                r.what, r.unit
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reading that should lie between 1 and 2 and is noted as a gap.
    fn noted(got: f64) -> Report {
        let mut bench = Bench::default();
        bench.within("way", "m", got, 1. ..=2.).gap("too long");
        Report {
            rig: Rig::new("a/b", "nobody", |_| ()),
            readings: bench.readings,
            curves: bench.curves,
            absent: bench.absent,
            seconds: 0.,
        }
    }

    #[test]
    fn a_number_that_blew_up_is_no_gap() {
        for got in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let report = noted(got);
            assert_eq!(report.readings[0].verdict(), Verdict::Miss, "{got}");
            assert!(!report.passes(), "{got}");
        }
    }

    #[test]
    fn a_noted_gap_passes_while_it_misses() {
        let report = noted(3.);
        assert_eq!(report.readings[0].verdict(), Verdict::Gap);
        assert!(report.passes());
    }

    #[test]
    fn a_gap_that_closed_fails_until_its_note_is_gone() {
        let report = noted(1.5);
        assert_eq!(report.readings[0].verdict(), Verdict::Closed);
        assert!(!report.passes());
    }
}
