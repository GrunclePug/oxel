//! No law counts ticks. The game chooses how many it takes in a second and changes that
//! on a slow moment, so whatever happens in every eighth tick, or for one tick, happens
//! sixteen times as often at one rate as at another. This reads the sources and finds
//! such counters where somebody writes them.
//!
//! A law takes the seconds that it is given: `rest += dt`, a rate times `dt`, or a clock
//! that carries over what is left when something is due. `crates/terrain-rigs` measures what
//! comes of it in `rates/`.
use std::path::{Path, PathBuf};

/// What counts something else than time, or time that is the same at any rate: the end
/// of its path, a piece of the line, and why.
const FINE: &[(&str, &str, &str)] = &[
    (
        "terrain/src/dynamics/seepage.rs",
        "self.pass+=1",
        "a pass comes after a quarter of a second by its clock",
    ),
    (
        "terrain/src/dynamics/seepage.rs",
        "turn!=pass%TURNS",
        "and so every fourth one after a second",
    ),
    (
        "terrain/src/dynamics/seepage.rs",
        "turn!=pass%ASKS",
        "and every sixteenth one after four",
    ),
    (
        "terrain/src/dynamics/bank.rs",
        "*turn+=1",
        "marks which look it is, so that none asks a cell twice",
    ),
    (
        "terrain/src/atlas/weathering.rs",
        "phase([x, z]) as u64 % TURNS",
        "which part of a tile it is, not when",
    ),
    (
        "terrain/src/atlas/weathering.rs",
        "phase(block) as u64 % TURNS",
        "which block it is, not when",
    ),
    (
        "terrain/src/imprint/way.rs",
        "steps % 2 == 0",
        "an even number of steps has a place in the middle",
    ),
    (
        "terrain/src/tick.rs",
        "b.trace.tick+=1",
        "tells ticks apart for whoever measures",
    ),
    (
        "terrain/src/parked.rs",
        "rest.ticks += 1",
        "the push of water once the truck is held is what later ones are compared with",
    ),
    (
        "terrain/src/parked.rs",
        "rest.tick += 1",
        "whether the truck was there in the tick before",
    ),
    (
        "terrain/src/dynamics/soil_flow.rs",
        "d.soil_steps += 1",
        "a count for the instruments",
    ),
    (
        "terrain/src/dynamics/snow.rs",
        "d.snow_steps += 1",
        "a count for the instruments",
    ),
    (
        "vehicle/src/rigid/step.rs",
        "pass % 2 == 1",
        "sweeps of a solver go there and back",
    ),
    (
        "vehicle/src/rigid/carriage.rs",
        "pass % 2 == 1",
        "sweeps of a solver go there and back",
    ),
    ("terrain/src/solid.rs", "turn%2==1", "turns of a search"),
    (
        "bodies/src/water.rs",
        "self.step += 1",
        "marks what this step has already seen",
    ),
    (
        "walker/src/step.rs",
        "self.ticks = self.ticks.wrapping_add(1)",
        "the seed of a splash, and which jets are of one sheet",
    ),
    (
        "walker/src/step.rs",
        "self.books.steps += 1",
        "steps of the feet",
    ),
    (
        "race/src/block.rs",
        "self.steps += 1",
        "a count for the instruments",
    ),
    (
        "bolts/src/cluster.rs",
        "self.work.steps += 1",
        "a count for the instruments",
    ),
    (
        "hydro/src/flow.rs",
        "done.steps += u64::from(moves)",
        "a count for the instruments",
    ),
    (
        "space/src/sky.rs",
        "(steps % RECORD) as f64",
        "a place in a table",
    ),
    (
        "src/field.rs",
        "Command::Step => self.steps += 1",
        "single ticks that somebody asks for while it is paused",
    ),
    (
        "src/field.rs",
        "self.steps = self.steps.saturating_sub(1)",
        "single ticks that somebody asks for while it is paused",
    ),
    (
        "boat/src/craft.rs",
        "self.step += 1",
        "which jets are of one sheet",
    ),
    (
        "boat/src/craft.rs",
        "self.since += 1",
        "until the waves have their own clock",
    ),
    (
        "boat/src/vessel.rs",
        "self.since += 1",
        "until the waves have their own clock",
    ),
];

/// Crates that hold no law of the world: these compare, draw, or own the clock.
const NO_LAWS: &[&str] = &["rigs", "render", "systems"];
/// What of the lab stands between the player and the world.
const LAB: &[&str] = &["field.rs", "craft", "craft.rs"];

/// Words of a name that say it is about time.
const TIMES: &[&str] = &[
    "tick",
    "ticks",
    "step",
    "steps",
    "pass",
    "passes",
    "turn",
    "turns",
    "frame",
    "frames",
    "since",
    "age",
    "ages",
    "wait",
    "waits",
    "waited",
    "waiting",
    "calm",
    "idle",
    "delay",
    "timer",
    "countdown",
    "clock",
    "asks",
];
fn of_time(name: &str) -> bool {
    name.to_lowercase()
        .split('_')
        .any(|word| TIMES.contains(&word))
}

/// The code of a line in words and signs, without its comment.
fn words(line: &str) -> Vec<&str> {
    let line = line.split("//").next().unwrap();
    let mut all = vec![];
    let mut rest = line.trim_start();
    while let Some(first) = rest.chars().next() {
        let long = |fits: fn(char) -> bool| rest.find(|c| !fits(c)).unwrap_or(rest.len());
        let n = match first {
            c if c.is_ascii_digit() => long(|c| c.is_alphanumeric() || c == '_' || c == '.'),
            c if c.is_alphanumeric() || c == '_' => long(|c| c.is_alphanumeric() || c == '_'),
            _ if ["+=", "-=", "==", "!=", "%=", "::"]
                .iter()
                .any(|s| rest.starts_with(s)) =>
            {
                2
            }
            c => c.len_utf8(),
        };
        all.push(&rest[..n]);
        rest = rest[n..].trim_start();
    }
    all
}
/// The name that ends before word `i`, also of `name[k]`, and where it stands.
fn name_before<'a>(words: &[&'a str], mut i: usize) -> Option<(usize, &'a str)> {
    if i > 0 && words[i - 1] == "]" {
        i = words[..i].iter().rposition(|&w| w == "[")?;
    }
    let name = *words.get(i.checked_sub(1)?)?;
    name.starts_with(|c: char| c.is_alphabetic() || c == '_')
        .then_some((i - 1, name))
}
/// What of a line counts ticks, if anything does.
fn counts(line: &str) -> Option<&'static str> {
    let w = words(line);
    let at = |i: usize| w.get(i).copied().unwrap_or("");
    let whole = |s: &str| ["1", "1_u32", "1_u64", "1_usize"].contains(&s);
    for i in 0..w.len() {
        let Some((n, name)) = name_before(&w, i) else {
            continue;
        };
        // One that outlives the call is part of something.
        let stays = n > 0 && [".", "*"].contains(&w[n - 1]);
        let after = |method: &str| at(i) == "." && at(i + 1) == method && at(i + 2) == "(";
        match at(i) {
            "+=" | "-=" if stays && of_time(name) => {
                if whole(at(i + 1)) || at(i + 2) == "::" && at(i + 3) == "from" {
                    return Some("counts up or down by one, and not by the seconds");
                }
            }
            "%" | "%=" if of_time(name) || of_time(at(i + 1)) => {
                return Some("happens in every so many ticks");
            }
            "==" if ["age", "birth", "since"].contains(&name) && at(i + 1) == "0." => {
                return Some("holds for one tick, however long that is");
            }
            "." if of_time(name) => {
                let one = whole(at(i + 3));
                let steps = [
                    "wrapping_add",
                    "saturating_add",
                    "wrapping_sub",
                    "saturating_sub",
                ];
                if stays && one && steps.iter().any(|m| after(m)) {
                    return Some("counts up or down by one, and not by the seconds");
                }
                if after("is_multiple_of") || after("rem_euclid") {
                    return Some("happens in every so many ticks");
                }
            }
            _ => {}
        }
        // `x as u64 % TURNS`
        if ["%", "%="].contains(&at(i)) && of_time(at(i + 1)) {
            return Some("happens in every so many ticks");
        }
    }
    None
}

fn sources(at: &Path, all: &mut Vec<PathBuf>) {
    let Ok(here) = std::fs::read_dir(at) else {
        all.extend(at.exists().then(|| at.to_owned()));
        return;
    };
    for entry in here {
        sources(&entry.unwrap().path(), all);
    }
}

#[test]
fn no_law_counts_ticks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let mut all = vec![];
    for entry in std::fs::read_dir(root.join("crates")).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        let Some(name) = name.strip_prefix("terrain") else {
            continue;
        };
        if !NO_LAWS.contains(&name.trim_start_matches('-')) {
            sources(&entry.path().join("src"), &mut all);
        }
    }
    LAB.iter()
        .for_each(|part| sources(&root.join("games/terrain-lab/src").join(part), &mut all));
    all.sort();
    assert!(
        all.len() > 100,
        "only {} sources in {}",
        all.len(),
        root.display()
    );
    let mut found = vec![];
    for file in &all {
        let name = file
            .strip_prefix(&root)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        // These run ticks themselves.
        let runs = ["test", "census.rs", "profile.rs", "bench", "mesh/anew.rs"];
        if !name.ends_with(".rs") || runs.iter().any(|r| name.contains(r)) {
            continue;
        }
        let text = std::fs::read_to_string(file).unwrap();
        let lines: Vec<_> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            // The tests of a file are at its end.
            if line.starts_with("#[cfg(test)]")
                && lines[i..]
                    .iter()
                    .take(2)
                    .any(|l| l.contains("mod ") && l.contains('{'))
            {
                break;
            }
            // However the line is spaced.
            let bare = |s: &str| s.replace(' ', "");
            let fine = || {
                FINE.iter()
                    .any(|(end, part, _)| name.ends_with(end) && bare(line).contains(&bare(part)))
            };
            if let Some(what) = counts(line).filter(|_| !fine()) {
                found.push(format!("{name}:{} {what}:\n    {}", i + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "A game takes 15 to 240 ticks a second, so none of these is as often at any rate. Add up the seconds of \
         `dt`, or say in `FINE` of {} what else it counts.\n{}",
        file!(),
        found.join("\n")
    );
}

/// Examples of tick-counting patterns that this check catches.
#[test]
fn it_finds_what_was_there() {
    for old in [
        "tile.pace.waits+=u64::from(tile.conducting);",
        "self.tick += 1;",
        "            self.since += 1;",
        "if p.age == 0. && close {",
        "if !t.seeping||turn!=pass%TURNS{return}",
        "if self.frames.is_multiple_of(8) {",
        "let odd = trace.tick % 2 == 1;",
        "self.calm[i] = self.calm[i].saturating_sub(1);",
    ] {
        assert!(counts(old).is_some(), "{old}");
    }
    for fine in [
        "tile.pace.waits += dt;",
        "let (x, z) = (i % SIDE, i / SIDE);",
        "steps += 1;",
        "// self.tick += 1;",
        "self.pushes += 1;",
        "self.age += 1.5 * dt;",
    ] {
        assert!(counts(fine).is_none(), "{fine}: {:?}", counts(fine));
    }
}
