//! The landing craft of `terrain-boat`: hull, engines and waves are all there.
//! Here it only gets a helm, a place on the water and gauges.
use super::{
    Camera, Card, Craft, Helm, Shape, Shown,
    bumps::{Hull, Mover, Moves},
};
use egui::Key;
use glam::{DQuat, DVec3};
use std::sync::{Arc, LazyLock};
use terrain::{
    Domain, Ground, Guest, Location,
    systems::{Body, Push},
};
use terrain_boat::{Boat, Controls, look, race::Racing};
use terrain_bodies::{Part as Block, Shape as Form, Solid};
use terrain_plants::around::Shape as Bark;
use terrain_render::{Part, SolidVertex};

pub const CARD: Card = Card {
    key: "boat",
    label: "Boat",
    stick: ["Ahead, astern", "Steer", "Stop with the engines"],
    keys: &[Key::Q, Key::Z],
    help: &[
        ("Engines up, down", "Q    Z"),
        ("Start stalled engines", "Let go"),
        ("Tow a tree, let go", "G"),
    ],
    camera: Camera {
        range: 17.,
        lift: 1.6,
        behind: true,
    },
    reach: 9.,
    only: None,
    build: || {
        Box::new(Launch {
            with: Racing::new(Boat::landing_craft(Location::ZERO, 0.)),
            placed: 0,
        })
    },
    shapes,
    hooks: &[[0., 0.65, -3.6]],
};

struct Launch {
    with: Racing,
    placed: u64,
}
impl Craft for Launch {
    fn place(&mut self, world: &mut Domain, mut at: Location, heading: f64) {
        let bed = world.sample(at);
        // On land it stands on its keel.
        at.local[1] = bed.height + bed.water.max(0.35);
        self.with.place(at, heading);
        self.placed += 1;
    }
    fn steer(&mut self, helm: Option<&Helm>, dt: f64) {
        let way = self.with.boat.gauges().speed;
        let c = &mut self.with.boat.controls;
        let Some(helm) = helm else {
            *c = Controls {
                tilt: c.tilt,
                ..Controls::default()
            };
            return;
        };
        (c.throttle, c.wheel) = (helm.controls.throttle, helm.controls.steer);
        if helm.controls.brake {
            c.throttle = if way.abs() > 0.4 {
                (-0.6 * way).clamp(-1., 1.)
            } else {
                0.
            };
        }
        // Three seconds from all the way down to all the way up.
        let lift = f64::from(helm.held.has(Key::Q)) - f64::from(helm.held.has(Key::Z));
        c.tilt = (c.tilt + lift * dt / 3.).clamp(0., 1.);
    }
    fn moves(&mut self) -> Moves<'_> {
        Moves::Itself(self)
    }
    fn show(&self, _: &Domain) -> Shown {
        let (pose, g) = (self.with.boat.pose(), self.with.boat.gauges());
        let below = if g.aground {
            "aground".into()
        } else {
            format!("{:.1} m", g.clearance.max(0.))
        };
        Shown {
            turn: pose.turn.to_array(),
            velocity: pose.velocity.to_array(),
            placed: self.placed,
            parts: look::parts(&pose)
                .iter()
                .map(|p| Part {
                    key: 0,
                    shape: p.shape,
                    at: p.at,
                    turn: p.turn.to_array(),
                })
                .collect(),
            gauges: vec![
                (
                    "Rpm",
                    if g.stalled {
                        "stalled".into()
                    } else {
                        format!("{:.0}", 0.5 * (g.rpm[0] + g.rpm[1]))
                    },
                ),
                ("Trim", format!("{:.1}\u{b0}", g.trim)),
                ("Under keel", below),
            ],
            churn: self.with.water.shown().cloned(),
            wake: self.with.boat.wake().cloned(),
            ..Shown::new(Card::find(CARD.key).expect("in the fleet"), pose.at)
        }
    }
}

impl Guest for Launch {
    fn at(&self) -> Location {
        self.with.at()
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        self.with.meet(ground, origin, dt);
    }
}
impl Mover for Launch {
    fn pieces(&mut self) -> Vec<(Body, Arc<Hull>)> {
        let (pose, own) = (self.with.boat.pose(), self.with.boat.body());
        let body = Body {
            at: pose.at,
            turn: pose.turn.to_array(),
            twist: own.twist(),
            mobility: own.mobility(),
            free: [0.; 6],
        };
        vec![(body, HULL.clone())]
    }
    fn shove(&mut self, _: usize, push: Push) {
        self.with.boat.shove(&push.six);
    }
}

/// What `look` shows of it, between two corners each, from the keel at the transom: the
/// open deck between its sides, the wheelhouse, and the bow with the ramp folded up.
static HULL: LazyLock<Arc<Hull>> = LazyLock::new(|| {
    let centre = Boat::landing_craft(Location::ZERO, 0.).pose().centre;
    let block = |[low, high]: [[f64; 3]; 2]| {
        let (low, high) = (DVec3::from_array(low), DVec3::from_array(high));
        Block::new(Form::cuboid((0.5 * (high - low)).to_array()), 1.)
            .at((0.5 * (low + high) - centre).to_array())
    };
    let mut open = vec![
        [[-1.4, 0.1, 0.], [1.4, 0.46, 7.8]],
        [[-1.4, 0.46, 0.], [1.4, 1.15, 0.09]],
        [[-0.78, 0.46, 0.55], [0.78, 2.29, 1.95]],
        [[-1.1, 0.5, 8.98], [1.1, 1.5, 9.5]],
    ];
    for [near, far] in [[1.41_f64, 1.52], [-1.52, -1.41]] {
        open.push([[near, 0.3, 0.], [far, 1.15, 7.8]]);
        // They come closer towards the bow.
        let way = 0.13 * near.signum();
        open.push([[near - way, 0.5, 7.8], [far - way, 1.15, 9.2]]);
    }
    // There the deck climbs with the bottom, from 0.46 to 0.88 m over two metres.
    let climbs = Block::new(Form::cuboid([1.2, 0.15, 1.]), 1.)
        .at((DVec3::new(0., 0.523, 8.057) - centre).to_array())
        .turned(DQuat::from_rotation_x(-0.212).to_array());
    // A trunk stays outside of it all.
    let closed = [
        [[-1.4, 0.1, 0.], [1.4, 1.15, 7.8]],
        [[-1., 0.5, 7.8], [1., 1.35, 9.5]],
        [[-0.78, 1.15, 0.55], [0.78, 2.29, 1.95]],
    ];
    let solid = Solid::of(open.into_iter().map(block).chain([climbs]));
    Arc::new(Hull {
        solid,
        ..Hull::new(Solid::of(closed.map(block)), Bark::hard)
    })
});
fn shapes() -> Vec<Shape> {
    let vertex = |c: &look::Corner| SolidVertex {
        position: c.position,
        normal: c.normal,
        colour: c.colour,
        rough: c.rough,
        metal: c.metal,
        glow: c.glow,
    };
    let shape = |s: look::Shape| Shape {
        corners: s.corners.iter().map(vertex).collect(),
        indices: s.triangles,
        lid: s.lid,
    };
    look::shapes().into_iter().map(shape).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_come_up_in_three_seconds_at_any_step() {
        let helm = Helm {
            held: [Key::Q].into_iter().collect(),
            ..Helm::default()
        };
        for ticks in [30, 60, 144] {
            let mut craft = Launch {
                with: Racing::new(Boat::landing_craft(Location::ZERO, 0.)),
                placed: 0,
            };
            craft.with.boat.controls.tilt = 0.;
            (0..3 * ticks / 2).for_each(|_| craft.steer(Some(&helm), 1. / f64::from(ticks)));
            let tilt = craft.with.boat.controls.tilt;
            assert!(
                (tilt - 0.5).abs() < 1e-9,
                "{tilt} after half of the time at {ticks} ticks a second"
            );
        }
    }
}
