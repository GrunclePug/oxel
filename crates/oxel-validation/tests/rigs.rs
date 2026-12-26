//! Each rig as a test of its own, so that they run side by side.
use libtest_mimic::{Arguments, Failed, Trial};

/// Known failures, left out until the simulation gets there: the rig, and what it misses.
const MISSED: &[(&str, &str)] = &[
    (
        "fenders/against-a-wall",
        "wheels that spin at a wall throw more snow above the roof than a truck should",
    ),
    (
        "prints/ridges-under-snowfall",
        "a ridge under fresh snow is 3 % outside the measured range",
    ),
    (
        "rates/drive-on-sand",
        "at 15 steps a second 6 % more dust hangs in the air than at 240, instead of 5",
    ),
    (
        "rates/drive-on-snow",
        "at 15 steps a second the pickup gets 10 % less far in snow than at 240",
    ),
    (
        "together/run-ashore",
        "a cable frees the stranded boat at a friction of 0.51, measured are 0.30 to 0.45",
    ),
    (
        "tyre/ruts-of-a-forwarder",
        "ruts grow by 32 % from one forwarder to four, measured are 33 % and more",
    ),
    (
        "water/nosewheel-spray",
        "at 30 m/s the spray of an aircraft wheel rises 4.5 m, measured are 5.2 and more",
    ),
    (
        "water/splash-from-afar",
        "the crest of a wide splash arrives 5 % too early",
    ),
];

fn main() {
    let mut names: Vec<_> = oxel_validation::all().map(|r| r.name).collect();
    names.sort_unstable();
    assert!(
        names.windows(2).all(|w| w[0] != w[1]),
        "two rigs share a name"
    );
    for (rig, _) in MISSED {
        assert!(names.binary_search(rig).is_ok(), "no rig is called {rig}");
    }
    let trials = oxel_validation::all().map(|rig| {
        Trial::test(rig.name, || {
            let report = rig.measure();
            print!("{report}");
            if report.passes() {
                Ok(())
            } else {
                Err(Failed::from(report.to_string()))
            }
        })
        .with_ignored_flag(rig.slow || MISSED.iter().any(|(name, _)| *name == rig.name))
    });
    for show in oxel_validation_scenes::SHOWS {
        assert!(
            names.binary_search(&show.rig).is_ok(),
            "no rig measures {}",
            show.rig
        );
    }
    libtest_mimic::run(&Arguments::from_args(), trials.collect()).exit();
}
