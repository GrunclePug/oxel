//! A 4-inch lap-joint pipe flange with eight M16 bolts. An impact driver backs off
//! every nut in order; the lower ring stays hung on the remaining bolts until the
//! last nut clears, then drops down the pipe onto the four stand braces.
use crate::scenes::{
    pace::cut,
    scene::{Body, Form, Graph, Meadow, Scene, Stand, View},
    skin,
};
use oxel_bodies::Bodies;
use oxel_bodies::bolts::{Exhibit, Hands, Works, scene::Thing};
use oxel_ground::{Column, Domain, Location};
use std::f64::consts::TAU;

/// Total runtime of the exhibit, s: 8 nuts spun off by impact driver + drop + settle.
const LASTS: f64 = 16.;
/// Fixed sub-tick ceiling so 30, 60 and 144 Hz back off every nut identically, s.
const SUBSTEP: f64 = 1. / 120.;

/// Horizontal amber ring around the pipe marking where the lower flange stops on the braces.
fn stop_ring(y: f64, radius: f64) -> Vec<Location> {
    const SIDES: usize = 36;
    (0..=SIDES)
        .map(|i| {
            let (s, c) = (TAU * i as f64 / SIDES as f64).sin_cos();
            Location::new(radius * s, y, radius * c)
        })
        .collect()
}

/// Convert `Works::pieces` into scene bodies using the cached `Form::Skin` shapes.
fn bodies_of(works: &Works, world: &Domain, forms: &[Form], first: usize) -> Vec<Body> {
    works
        .pieces(world)
        .into_iter()
        .map(|p| Body {
            form: forms[p.shape - first].clone(),
            at: p.at,
            turn: p.turn,
        })
        .collect()
}

pub fn pipe_flange() -> Scene {
    let asphalt = |_: [f64; 2]| Column {
        asphalt: 1.,
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let corners = [[-1.6, -1.6], [1.6, 1.6]];
    let mut world = Domain::new_box(Stand::new(asphalt, corners, 0.), corners);
    let bodies = Bodies::join(&mut world);
    let mut works = Works::new(&mut world, &bodies, Exhibit::Flange, Location::ZERO, 0.35);

    let first = Thing::Stand.shape(Exhibit::Flange);
    let forms: Vec<Form> = oxel_bodies::bolts::shapes()
        .into_iter()
        .skip(first)
        .take(first)
        .map(|s| skin(&s, 1.))
        .collect();

    let lap = Exhibit::lap();
    let flange = Exhibit::flange();
    let (_, stop) = lap.stop;
    // Exact vertical travel from hung under the stub-end lip to resting on the four braces, m.
    let falls = -stop - lap.lip - flange.ring.thick;
    let ring_mid_hung = Exhibit::Flange.seat().0.y - lap.lip - 0.5 * flange.ring.thick;
    let guide = stop_ring(ring_mid_hung - falls, flange.ring.outer + 0.014);

    let initial_bodies = bodies_of(&works, &world, &forms, first);
    let mut started = false;
    // Time the ring between two marks below its seat. It can already
    // be falling at the first mark or still rubbing against a bolt.
    let mut entrance = None;
    let mut previous = 0.;
    let mut crossed = false;

    let mut scene = Scene::new(
        world,
        "Undo eight M16 nuts. Time the ring from 5 to 30 cm below its seat. Compare a free fall at its entry speed. The amber ring marks the braces.",
        LASTS,
        View {
            middle: Location::new(0., 0.54, 0.),
            range: 1.48,
            yaw: 0.55,
            pitch: 0.25,
        },
        Graph {
            axes: ["time, s", "flange drop, m"],
            measured: vec![vec![[0., falls], [LASTS, falls]]],
            ours: vec![[0., 0.]],
        },
        move |world, seen, dt| {
            let (steps, part) = cut(dt, SUBSTEP);
            for k in 0..steps {
                let (remaining, cur_gone) = {
                    let bench = works.bench(world);
                    let all = &bench.on.all;
                    let rem = all.nuts.iter().filter(|n| !n.gone).count();
                    (rem, all.nuts[bench.nut].gone)
                };
                let hands = if !started {
                    started = true;
                    // Default tool is 1 (open spanner); +2 selects 3 (impact driver).
                    Hands {
                        there: true,
                        tool: 2,
                        turn: -1.,
                        ..Hands::default()
                    }
                } else if remaining > 0 {
                    Hands {
                        there: true,
                        next: i32::from(cur_gone),
                        turn: -1.,
                        ..Hands::default()
                    }
                } else {
                    Hands { there: true, ..Hands::default() }
                };
                works.hands(world, hands);
                world.step_empty(part, Location::ZERO);
                let drop = works.bench(world).on.all.sunk();
                let crossing = |mark: f64| {
                    seen.time - dt + (k as f64 + (mark - previous) / (drop - previous)) * part
                };
                if previous < 0.05 && drop >= 0.05 {
                    let speed = (drop - previous) / part;
                    let g = oxel_vehicle::rigid::GRAVITY;
                    let ideal = ((speed * speed + 2. * g * 0.25).sqrt() - speed) / g;
                    entrance = Some((crossing(0.05), ideal));
                }
                if let Some((start, ideal)) = entrance
                    && !crossed && previous < 0.30 && drop >= 0.30
                {
                    seen.gauges = Some([
                        ((crossing(0.30) - start) * 1000., "ms fall"),
                        (ideal * 1000., "ms ideal"),
                    ]);
                    crossed = true;
                }
                previous = drop;
            }
            let sunk = works.bench(world).on.all.sunk().max(0.);
            seen.graph
                .record([seen.time, sunk], 0.05, seen.time >= LASTS - 1e-6);
            seen.bodies = bodies_of(&works, world, &forms, first);
        },
    )
    .cite("ASME B16.5 4-inch Class 150 / M16 substitute")
    .legend("brace stop", "lower flange")
    .x_bounds(Some(0.), Some(LASTS))
    .y_bounds(Some(0.), Some(0.46))
    .meadow(Meadow::around(corners, 0.));

    scene.play.seen.bodies = initial_bodies;
    scene.play.seen.outlines = vec![guide];
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_flange_drops_onto_braces_after_last_nut() {
        let Scene {
            mut world,
            mut play,
        } = pipe_flange();
        while play.step(&mut world, 1. / 60.) {}
        let target = play.seen.graph.measured[0][0][1];
        let end = play.seen.graph.ours.last().expect("samples")[1];
        assert!(
            (end - target).abs() < 0.02,
            "lower flange should drop onto braces ({target:.3} m), ended at {end:.3} m"
        );
    }
}
