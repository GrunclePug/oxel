//! Positions recorded before the WP-0080 asset-load optimization.
use oxel_core::{InputScript, SimRunner};
use oxel_demo::{Act, Demo};

#[test]
fn recorded_hostile_positions() {
    let script = InputScript::<Act>::parse(include_str!("scripts/hostiles.input.ron")).unwrap();
    let frames = script.compile().unwrap();
    let mut runner = SimRunner::<Demo>::new(script.seed).unwrap();
    for tick in 1..=600 {
        runner.step(&frames[tick - 1]).unwrap();
        if [100, 180, 400, 600].contains(&tick) {
            let positions: Vec<_> = runner
                .sim
                .keys()
                .filter_map(|key| {
                    let entity = runner.sim.entity(key)?;
                    runner
                        .sim
                        .world
                        .get::<&oxel_core::hostile::Hostile>(entity)
                        .ok()?;
                    runner
                        .curr()
                        .instances
                        .iter()
                        .find(|i| i.key == key)
                        .map(|i| (key.0, i.pos.to_array()))
                })
                .collect();
            let expected = match tick {
                100 => [
                    (
                        64,
                        [2072.2143039019156, 0.02000000000000005, 23.027604231665105],
                    ),
                    (
                        65,
                        [2080.0002092663926, 0.01999992994860921, 27.999662848589697],
                    ),
                ],
                180 => [
                    (
                        64,
                        [2073.591074758713, 0.020100112753242725, 27.373042013114137],
                    ),
                    (
                        65,
                        [2080.0002092663926, 0.01999992994860921, 27.999662848589697],
                    ),
                ],
                400 => [
                    (
                        64,
                        [2071.920166233493, 0.01999999999970022, 33.20228963846169],
                    ),
                    (
                        65,
                        [2080.0002092663926, 0.01999992994860921, 27.999662848589697],
                    ),
                ],
                600 => [
                    (
                        64,
                        [2062.4033488392106, 0.019999999999809764, 27.350293182859215],
                    ),
                    (
                        65,
                        [2084.4528692634417, 0.01999982367975324, 29.187330757490752],
                    ),
                ],
                _ => unreachable!(),
            };
            assert_eq!(positions, expected, "tick {tick}");
        }
    }
}
