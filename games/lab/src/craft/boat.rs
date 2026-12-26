//! The landing craft of `oxel-boat`: hull, engines and waves are all there.
//! Here it only gets a helm, a place on the water and gauges.
use super::{
    Camera, Card, Craft, Helm, Shape, Shown,
    bumps::{Mover, Moves},
};
use egui::Key;
use glam::{DQuat, DVec3};
use oxel_boat::{Boat, Controls, look, race::Racing};
use oxel_ground::{
    Domain, Ground, Guest, Location,
    systems::{
        Body, Push,
        params::Params,
        pieces::{Meets, Piece, Pieces, Shape as Form},
    },
};
use oxel_ground_render::{Part, SolidVertex};
use std::sync::Arc;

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
    build: || Box::new(Launch::new()),
    shapes,
    hooks: &[[0., 0.65, -3.6]],
};

struct Launch {
    with: Racing,
    placed: u64,
    /// What it looks like with the engines and propellers it has now.
    fitted: (u64, Arc<Vec<Shape>>),
    /// What others run into, with the centre of mass that it was made for.
    solid: (DVec3, Pieces),
}
impl Launch {
    fn new() -> Self {
        let boat = Boat::landing_craft(Location::ZERO, 0.);
        Self {
            fitted: (boat.fit(), Arc::new(shapes())),
            solid: solid(boat.vessel.centre),
            with: Racing::new(boat),
            placed: 0,
        }
    }
    /// After a tick in which somebody may have put other parts on it.
    fn refit(&mut self) {
        let boat = &self.with.boat;
        if self.fitted.0 != boat.fit() {
            let shapes = look::shapes_of(&boat.vessel);
            self.fitted = (
                boat.fit(),
                Arc::new(shapes.into_iter().map(shown).collect()),
            );
        }
        if self.solid.0 != boat.vessel.centre {
            self.solid = solid(boat.vessel.centre);
        }
    }
}
impl Craft for Launch {
    fn place(&mut self, world: &mut Domain, mut at: Location, heading: f64) {
        let bed = world.sample(at);
        // On land it stands on its keel.
        at.local[1] = bed.height + bed.water.max(0.35);
        self.with.place(at, heading);
        self.refit();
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
    fn params(&mut self) -> Option<&mut dyn Params> {
        Some(&mut self.with.boat)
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
            fitted: Some(self.fitted.clone()),
            gauges: vec![
                (
                    "Rpm",
                    if g.stalled {
                        "stalled".into()
                    } else {
                        let gear = ["R", "N", "F"][(g.gear + 1.) as usize];
                        format!("{gear} {:.0}", g.rpm)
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
        self.refit();
    }
}
impl Mover for Launch {
    fn solid(&mut self) -> Vec<(Body, Pieces)> {
        let (pose, own) = (self.with.boat.pose(), self.with.boat.body());
        let body = Body {
            at: pose.at,
            turn: pose.turn.to_array(),
            twist: own.twist(),
            mobility: own.mobility(),
            free: [0.; 6],
        };
        vec![(body, self.solid.1.clone())]
    }
    fn shove(&mut self, _: usize, push: Push) {
        self.with.boat.shove(&push.six);
    }
}

/// What `look` shows of it, between two corners each, from the keel at the transom: the
/// open deck between its sides, the wheelhouse, and the bow with the ramp folded up.
fn solid(centre: DVec3) -> (DVec3, Pieces) {
    let block = |ends: [[f64; 3]; 2]| {
        Piece::block(ends.map(|end| (DVec3::from_array(end) - centre).to_array()))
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
    let climbs = Piece::new(Form::cuboid([1.2, 0.15, 1.]))
        .at((DVec3::new(0., 0.523, 8.057) - centre).to_array())
        .turned(DQuat::from_rotation_x(-0.212).to_array());
    // A trunk stays outside of it all.
    let closed = [
        [[-1.4, 0.1, 0.], [1.4, 1.15, 7.8]],
        [[-1., 0.5, 7.8], [1., 1.35, 9.5]],
        [[-0.78, 1.15, 0.55], [0.78, 2.29, 1.95]],
    ];
    let open = open
        .into_iter()
        .map(block)
        .chain([climbs])
        .map(|p| p.meets(Meets::BODIES.and(Meets::GRAINS)));
    let all = open.chain(closed.map(|ends| block(ends).meets(Meets::TRUNKS)));
    (centre, Pieces::new(all))
}
fn shapes() -> Vec<Shape> {
    look::shapes().into_iter().map(shown).collect()
}
fn shown(shape: look::Shape) -> Shape {
    let vertex = |c: &look::Corner| SolidVertex {
        position: c.position,
        normal: c.normal,
        colour: c.colour,
        rough: c.rough,
        metal: c.metal,
        glow: c.glow,
    };
    Shape {
        corners: shape.corners.iter().map(vertex).collect(),
        indices: shape.triangles,
        lid: shape.lid,
    }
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
            let mut craft = Launch::new();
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
