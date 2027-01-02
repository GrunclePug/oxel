use libtest_mimic::{Arguments, Failed, Trial};

fn main() {
    // What the hall shows has to reach its end with something to compare.
    let scenes = oxel_validation::scenes::SHOWS.iter().map(|show| {
        let name = show.rig;
        Trial::test(format!("scene/{name}"), move || {
            // As often as a slow and as a fast game loop steps.
            for rate in [30., 60., 144.] {
                let oxel_validation::scenes::Scene {
                    mut world,
                    mut play,
                } = (show.begin)();
                while play.step(&mut world, 1. / rate) {}
                let graph = &play.seen.graph;
                let points = graph.measured.iter().flatten().chain(&graph.ours).flatten();
                if graph.ours.len() < 2
                    || graph.measured.is_empty()
                    || !points.clone().all(|v| v.is_finite())
                {
                    return Err(Failed::from(format!(
                        "nothing to compare at {rate} Hz: {graph:?}"
                    )));
                }
                let (time, lasts) = (play.seen.time, play.seen.lasts);
                if (time - lasts).abs() > 1e-3 {
                    return Err(Failed::from(format!(
                        "ends at {time} s instead of {lasts} s at {rate} Hz"
                    )));
                }
                let last = graph.ours[graph.ours.len() - 1];
                println!("{name} at {rate:3} Hz ends at {last:.4?}");
            }
            Ok(())
        })
    });
    libtest_mimic::run(&Arguments::from_args(), scenes.collect()).exit();
}
