//! `oxel-validation [part of a name]... [--slow] [--list] [--step 1/144] [--steps]`
//!
//! Runs the rigs side by side and prints the scoreboard. Curves go to
//! `target/captures/rigs/<rig>-<curve>.csv`. Ends with 1 when a rig fails, and with
//! `--steps` also when a reading does not hold at one of the ticks.
//!
//! `--step` gives all worlds and laws another tick than 1/60 s. `--steps` runs
//! everything at each of several ticks and prints how far each reading moves. A
//! `!` stands where it is another result than at 1/60 s.
use oxel_validation::{Report, Rig, Verdict, steps};
use std::{fmt::Write, process::Command, sync::Mutex, thread};

fn main() -> std::process::ExitCode {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    match take_step(&mut args) {
        Ok(Some(step)) => oxel_validation::pace::set_tick(step),
        Ok(None) => (),
        Err(why) => {
            eprintln!("{why}");
            return 2.into();
        }
    }
    let (flags, words): (Vec<_>, Vec<_>) = args.into_iter().partition(|a| a.starts_with("--"));
    let has = |flag: &str| flags.iter().any(|f| f == flag);
    if let Some(odd) = flags
        .iter()
        .find(|f| !["--slow", "--list", "--steps", "--lines"].contains(&f.as_str()))
    {
        eprintln!("unknown option {odd}");
        return 2.into();
    }
    let picked: Vec<_> = oxel_validation::all()
        .filter(|r| words.is_empty() || words.iter().any(|w| r.name.contains(w.as_str())))
        .filter(|r| has("--slow") || has("--list") || !r.slow || words.iter().any(|w| w == r.name))
        .collect();
    if has("--list") {
        for r in &picked {
            println!(
                "{:<44} {}{}",
                r.name,
                if r.slow { "slow, " } else { "" },
                r.source
            );
        }
        return 0.into();
    }
    if picked.is_empty() {
        eprintln!("no rig has that in its name, --list shows them");
        return 2.into();
    }
    if has("--steps") {
        return at_all_steps(&words, has("--slow"));
    }
    if has("--lines") {
        // Whoever reads this has the ones that are done, even if the time is up.
        let reports = side_by_side(&picked, |report| println!("{}", steps::line(report)));
        return u8::from(!reports.iter().all(Report::passes)).into();
    }
    let reports = side_by_side(&picked, |_| ());
    let folder = std::path::Path::new("target/captures/rigs");
    let (mut good, mut hits, mut gaps, mut total) = (0, 0, 0, 0);
    for report in &reports {
        print!("{report}");
        good += usize::from(report.passes() && !report.absent);
        total += report.readings.len();
        let count = |v: Verdict| report.readings.iter().filter(|r| r.verdict() == v).count();
        hits += count(Verdict::Hit);
        gaps += count(Verdict::Gap);
        for c in &report.curves {
            let mut table = format!("{},{}\n", c.axes[0], c.axes[1]);
            for [x, y] in &c.points {
                writeln!(table, "{x},{y}").expect("a string takes any text");
            }
            let file = folder.join(format!(
                "{}-{}.csv",
                report.rig.name.replace('/', "-"),
                c.name.replace([' ', '/'], "-")
            ));
            std::fs::create_dir_all(folder)
                .and_then(|()| std::fs::write(&file, table))
                .expect("the curves can be written");
        }
    }
    let absent = reports.iter().filter(|r| r.absent).count();
    let measured = reports.len() - absent;
    let missing = if absent > 0 {
        format!(", {absent} absent")
    } else {
        String::new()
    };
    println!(
        "\n{good} of {measured} rigs pass{missing}, {hits} of {total} readings hit, {gaps} known gaps"
    );
    u8::from(!reports.iter().all(Report::passes)).into()
}

/// Shortest and longest tick that a rig can be asked for, in seconds.
const STEPS: std::ops::RangeInclusive<f64> = 1e-4..=1.;

/// Takes `--step 1/144` or `--step=1/144` out of the arguments, and says what is wrong
/// with it.
fn take_step(args: &mut Vec<String>) -> Result<Option<f64>, String> {
    let mut step = None;
    while let Some(at) = args
        .iter()
        .position(|a| a == "--step" || a.starts_with("--step="))
    {
        if step.is_some() {
            return Err("--step is there twice".into());
        }
        let flag = args.remove(at);
        let text = match flag.split_once('=') {
            Some((_, text)) => text.to_owned(),
            None if at < args.len() => args.remove(at),
            None => String::new(),
        };
        let time = seconds(&text).ok_or_else(|| {
            format!("--step takes a time in seconds, such as 1/144, not {text:?}")
        })?;
        if !STEPS.contains(&time) {
            return Err(format!(
                "--step takes {} to {} s, not {text}",
                STEPS.start(),
                STEPS.end()
            ));
        }
        step = Some(time);
    }
    Ok(step)
}

/// `1/144` or `0.01`.
fn seconds(text: &str) -> Option<f64> {
    let (over, under) = text.split_once('/').unwrap_or((text, "1"));
    Some(over.parse::<f64>().ok()? / under.parse::<f64>().ok()?)
}

fn at_all_steps(words: &[String], slow: bool) -> std::process::ExitCode {
    let (mut table, mut failed) = (steps::Table::default(), false);
    for (i, rate) in steps::RATES.iter().enumerate() {
        let me = std::env::current_exe().expect("this program has a path");
        let step = format!("1/{rate}");
        let more = slow.then_some("--slow");
        let said = Command::new(me)
            .args(words)
            .args(["--lines", "--step", &step])
            .args(more)
            .output();
        let said = said.expect("this program starts again");
        eprint!("{}", String::from_utf8_lossy(&said.stderr));
        eprintln!("{step} s is done, {}", said.status);
        failed |= !said.status.success();
        table.add(i, &String::from_utf8_lossy(&said.stdout));
    }
    print!("{table}");
    u8::from(failed || !table.all_hold()).into()
}

/// Measures rigs on threads of their own, as many as there are workers, in the order
/// in which they stand. Rigs share out work themselves. A worker that waits for a part
/// of one would otherwise begin another whole rig on the same stack, and so on until
/// the stack is full.
fn side_by_side(rigs: &[&Rig], done: impl Fn(&Report) + Sync) -> Vec<Report> {
    let queue = Mutex::new(rigs.iter().enumerate());
    let next = || {
        queue
            .lock()
            .expect("no holder of the queue panicked")
            .next()
    };
    let work = || {
        std::iter::from_fn(next)
            .map(|(i, rig)| {
                let report = rig.measure();
                done(&report);
                (i, report)
            })
            .collect::<Vec<_>>()
    };
    let mut reports: Vec<_> = thread::scope(|s| {
        let threads: Vec<_> = (0..rayon::current_num_threads())
            .map(|_| s.spawn(work))
            .collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().expect("a rig that ends"))
            .collect()
    });
    reports.sort_by_key(|&(i, _)| i);
    reports.into_iter().map(|(_, report)| report).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(args: &[&str]) -> (Result<Option<f64>, String>, Vec<String>) {
        let mut args = args.iter().map(|a| (*a).to_owned()).collect();
        (take_step(&mut args), args)
    }

    #[test]
    fn a_step_is_taken_out_in_both_forms() {
        for args in [
            &["snow", "--step", "1/144", "--slow"][..],
            &["snow", "--step=1/144", "--slow"],
        ] {
            let (step, rest) = take(args);
            assert_eq!(step, Ok(Some(1. / 144.)));
            assert_eq!(rest, ["snow", "--slow"]);
        }
        assert_eq!(take(&["--steps"]), (Ok(None), vec!["--steps".to_owned()]));
    }

    #[test]
    fn a_step_that_no_rig_can_run_is_refused() {
        for text in [
            "1e-300", "1e300", "0", "-1", "NaN", "1/0", "0/0", "soon", "",
        ] {
            assert!(take(&["--step", text]).0.is_err(), "{text}");
        }
        assert!(take(&["--step"]).0.is_err());
        assert!(take(&["--step", "0.01", "--step=0.01"]).0.is_err());
    }
}
