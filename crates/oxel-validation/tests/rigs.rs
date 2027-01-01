//! Each rig as a test of its own, so that they run side by side.
use libtest_mimic::{Arguments, Failed, Trial};

fn main() {
    let mut names: Vec<_> = oxel_validation::all().map(|r| r.name).collect();
    names.sort_unstable();
    assert!(
        names.windows(2).all(|w| w[0] != w[1]),
        "two rigs share a name"
    );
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
        .with_ignored_flag(rig.slow)
    });
    for show in oxel_validation::scenes::SHOWS {
        assert!(
            names.binary_search(&show.rig).is_ok(),
            "no rig measures {}",
            show.rig
        );
    }
    libtest_mimic::run(&Arguments::from_args(), trials.collect()).exit();
}
