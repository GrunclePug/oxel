//! Two plates, a bolt with a real thread, a nut that is turned on, and
//! something between the plates. It is built, pushed, pulled, shaken and taken
//! apart, and each reading names the part that it is about.
use crate::{
    pace::cut,
    scene::{Body, Form, Graph, Meadow, Scene, Stand, View},
    skin, tick, ticks,
};
use glam::{DQuat as Q, DVec3 as V};
use oxel_bolts::{
    Assembly, Flange, Joint, Stuff,
    bed::Sheet,
    flex::Ring,
    law::Law,
    m,
    mesh::{self, Shape},
    part::six,
};
use oxel_ground::{Column, Domain, Location};
use oxel_matter::{Curve, Grip, Room, Soft};
use rayon::prelude::*;
use std::f64::consts::{PI, TAU};

/// What lies between the plates, and how tight the nut gets, N m.
#[derive(Clone, Copy)]
pub struct Case {
    pub name: &'static str,
    pub metal: Stuff,
    pub sheet: Sheet,
    pub torque: f64,
}
/// Radii of the ring between them.
pub const RING: [f64; 2] = [0.009, 0.035];
/// Radii of the plates and the thickness of each.
pub const PLATE: [f64; 3] = [7e-3, 0.05, 0.01];
/// How wide the hole is, and how much farther a slot lets them slide.
pub const HOLE: f64 = 0.0135;
pub const SLOT: f64 = 0.02;
/// What the solver of a joint takes at once, s. It would split more than 1/480.
pub fn h() -> f64 {
    tick() / (480. * tick()).ceil()
}
/// What a hand presses the plate up with beyond its weight, N.
pub const HAND: f64 = 20.;
/// Plates of 5083 that were blasted with grit. Two such faces slip on each other at
/// 0.75 of the load (den Otter and Maljaars 2020, Thin-Walled Struct. 157, 106984).
/// Half a millimetre of the metal stands for the faces.
pub const BLASTED: Soft = Soft {
    density: 2660.,
    curve: Curve::Cells {
        young: 7e10,
        folds: 125e6,
        rises: 1.,
        packs: 0.,
        stays: 1.,
        back: 1.,
    },
    eases: 0.,
    grip: Grip::even(0.75),
};
pub const METAL: Case = Case {
    name: "bare aluminium",
    metal: Stuff::ALUMINIUM,
    sheet: Sheet {
        thick: 0.5e-3,
        soft: BLASTED,
    },
    torque: 40.,
};
pub const RUBBER: Case = Case {
    name: "rubber",
    metal: Stuff::STEEL,
    sheet: Sheet {
        thick: 5e-3,
        soft: Soft::RUBBER,
    },
    torque: 40.,
};
impl Case {
    pub fn area(&self) -> f64 {
        PI * (RING[1] * RING[1] - RING[0] * RING[0])
    }
    pub fn plate_mass(&self) -> f64 {
        self.metal.density * PI * (PLATE[1] * PLATE[1] - PLATE[0] * PLATE[0]) * PLATE[2]
    }
    /// The plates hang from the base, and a hand holds the lower one up. They bear on
    /// the ring right beside the nut and do not dish, so a hub keeps them flat. In a
    /// slot the bolt never touches its walls.
    pub fn build(&self, slot: bool) -> Assembly {
        let [inner, outer, thick] = PLATE;
        let mut all = Assembly::flange(&Flange {
            ring: Ring {
                inner,
                outer,
                thick,
                metal: self.metal,
                hub: 1e10,
                pair: true,
            },
            joint: Joint {
                hole: HOLE,
                free: 0.012,
                parts: self.metal,
                ..Joint::new(m(12., 1.75), 2. * thick + self.sheet.thick)
            },
            bolts: 1,
            circle: 0.,
            gasket: RING,
            sheet: self.sheet,
            stands: 0.02,
        });
        for link in all.all.links.iter_mut().filter(|_| slot) {
            if let Law::Face(peg) = &mut link.law {
                peg.radius -= if peg.cone.1 < 0. { SLOT } else { 0. };
            }
        }
        all.all.gravity = V::Y * 9.81;
        all.load(six(V::Y * -(9.81 * self.plate_mass() + HAND), V::ZERO));
        all
    }
    /// What the ring bears when it was pressed this far at once, N, and N/m.
    pub fn alone(&self, squeezed: f64) -> [f64; 2] {
        let soft = &self.sheet.soft;
        let e = squeezed / self.sheet.thick;
        let fresh = soft.press(e, e, Room::ring(RING[0], RING[1], self.sheet.thick));
        fresh.map(|x| x * self.area())
    }
}
/// The joint and its clock.
pub struct Bolted {
    pub all: Assembly,
}
impl Bolted {
    pub fn run(&mut self, seconds: f64) {
        (0..ticks(seconds)).for_each(|_| self.all.step(tick()));
    }
    /// Turns the nut at so many turns a second and no more than a torque, until it
    /// stands or until `enough`.
    pub fn turn(&mut self, speed: f64, most: f64, mut enough: impl FnMut(&Assembly) -> bool) {
        self.all.turn(0, Some((speed * TAU, most)));
        let (mut still, mut left) = (0., 30.);
        while still < 0.05 && left > 0. && !enough(&self.all) {
            self.all.step(h());
            left -= h();
            still = if self.all.spin(0).abs() < 1e-3 {
                still + h()
            } else {
                0.
            };
        }
    }
    /// How far the ring is pressed together, m, and what it bears, N.
    pub fn ring(&self) -> [f64; 2] {
        let bed = self.all.gasket().expect("a ring");
        let mean = bed.pieces.iter().map(|p| p.pressed).sum::<f64>() / bed.pieces.len() as f64;
        [mean * bed.sheet.thick, bed.load]
    }
    pub fn place(&self) -> V {
        self.all.all.parts[self.all.plate].at
    }
    /// A nut that lies on the plate gets its torque, and then all are left alone.
    pub fn tight(case: &Case, slot: bool) -> (Self, Made) {
        let mut it = Self {
            all: case.build(slot),
        };
        it.turn(-1., case.torque, |all| all.tension(0) > 60.);
        let made = it.tighten(case);
        (it, made)
    }
    pub fn tighten(&mut self, case: &Case) -> Made {
        let (turned, squeezed) = (self.all.nuts[0].turned, self.ring()[0]);
        let mut path = vec![];
        let thick = case.sheet.thick;
        self.turn(-0.25, case.torque, |all| {
            let bed = all.gasket().expect("a ring");
            path.push([
                bed.pieces[0].pressed.max(bed.pieces[12].pressed) * thick,
                h(),
            ]);
            false
        });
        let made = Made {
            path,
            clamp: self.all.tension(0),
            winds: (turned - self.all.nuts[0].turned) / TAU,
            squeezed: self.ring()[0] - squeezed,
        };
        self.all.turn(0, None);
        self.all.load([0.; 6]);
        made
    }
    /// A push from the side that grows by so many N/s, until the plate has gone
    /// so far or the force is as large. Place, force, and what ring and bolt bear.
    pub fn push(&mut self, rate: f64, far: f64, most: f64) -> Vec<[f64; 4]> {
        let from = self.place().x;
        let mut path = vec![[0f64; 4]];
        loop {
            let [way, force, ..] = path[path.len() - 1];
            if way.abs() >= far || force.abs() >= most {
                return path;
            }
            let force = path.len() as f64 * h() * rate;
            self.all.load(six(V::X * force, V::ZERO));
            self.all.step(h());
            path.push([
                self.place().x - from,
                force,
                self.ring()[1],
                self.all.tension(0),
            ]);
        }
    }
    /// Pushes to and fro with this force. The part of the pull that is left.
    pub fn shake(&mut self, force: f64, cycles: usize) -> f64 {
        const HERTZ: f64 = 10.;
        let start = self.all.tension(0);
        for k in 0..(cycles as f64 / HERTZ / h()) as usize {
            let push = force * (TAU * HERTZ * k as f64 * h()).sin();
            self.all.load(six(V::X * push, V::ZERO));
            self.all.step(h());
        }
        self.all.load([0.; 6]);
        self.all.tension(0) / start
    }
}
/// What tightening did.
pub struct Made {
    pub clamp: f64,
    /// Turns from where it touched, and how much closer that brought the plates.
    pub winds: f64,
    pub squeezed: f64,
    /// How far the ring was pressed and for how long, step by step.
    pub path: Vec<[f64; 2]>,
}
/// Ten times as large as they are.
pub const LARGER: f64 = 10.;
/// Height of the lower face of the base over the floor.
pub const HANGS: f64 = 1.9;
/// Seconds at which the nut is tightened, pushed, left alone and taken off.
pub const TIMES: [f64; 5] = [2.5, 8., 9., 21., 23.];
pub const LASTS: f64 = 30.;
/// The ring as it is now: pressed, bulged and pushed aside.
pub fn ring(case: &Case, high: f64, aside: V) -> Form {
    const ROWS: usize = 8;
    const ROUND: usize = 64;
    let look = match case.name {
        "rubber" => mesh::look([0.02, 0.02, 0.022], 0.75, 0.),
        _ => mesh::look([0.45, 0.45, 0.44], 0.7, 1.),
    };
    let e = 1. - high / case.sheet.thick;
    let bulge = case.sheet.soft.bulge(
        e,
        case.sheet.thick,
        Room::ring(RING[0], RING[1], case.sheet.thick),
    );
    let mut shape = Shape::default();
    for (radius, way) in [(RING[1], 1.), (RING[0], -1.)] {
        let at = |i: usize, j: usize| {
            let (share, angle) = (j as f64 / ROWS as f64, TAU * i as f64 / ROUND as f64);
            let r = radius + way * bulge * 4. * share * (1. - share);
            V::new(r * angle.sin(), high * share, r * angle.cos()) + aside * share
        };
        for i in 0..ROUND {
            for j in 0..ROWS {
                let mut four = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                if way < 0. {
                    four.reverse();
                }
                shape.face(&four, look);
            }
        }
    }
    skin(&shape, LARGER)
}
/// One joint of the scene: what does not change its form, and the ring.
pub struct Shown {
    pub case: Case,
    pub it: Bolted,
    pub at: Location,
    pub plate: Form,
    pub bolt: Form,
    pub nut: Form,
    pub ring: ([f64; 4], Form),
    /// Where the plate is once it has come off, and how fast it falls.
    pub fell: Option<(V, Q, f64)>,
}
impl Shown {
    pub fn new(case: Case, x: f64) -> Self {
        let it = Bolted {
            all: case.build(false),
        };
        let joint = it.all.nuts[0].joint;
        let look = if case.metal == Stuff::ALUMINIUM {
            mesh::look([0.72, 0.73, 0.74], 0.4, 1.)
        } else {
            mesh::STEEL
        };
        let mut plate = Shape::default();
        let ([_, r, thick], soft, bore) = (PLATE, 0.4e-3, 0.5 * HOLE);
        let half = 0.5 * thick;
        plate.lathe(
            &[
                (bore, -half),
                (r - soft, -half),
                (r, soft - half),
                (r, half - soft),
                (r - soft, half),
                (bore, half),
                (bore, -half),
            ],
            72,
            look,
        );
        let mut bolt = Shape::default();
        // Its height zero is the face below the nut, as for the nut's thread.
        bolt.thread(joint.size, [-joint.grip, -PLATE[2], 0.02], mesh::ZINC);
        let mut nut = Shape::default();
        nut.nut(&joint, 0., mesh::ZINC);
        let ring = ([f64::NAN; 4], Form::Ball { radius: 0. });
        Self {
            case,
            it,
            at: Location::new(x, HANGS, 0.),
            plate: skin(&plate, LARGER),
            bolt: skin(&bolt, LARGER),
            nut: skin(&nut, LARGER),
            ring,
            fell: None,
        }
    }
    /// Goes on by `dt` seconds that end at `time`. A push to and fro takes a fifth of a
    /// second, and a slow game loop would hold it still for a third of that.
    pub fn step(&mut self, time: f64, dt: f64) {
        let (parts, part) = cut(dt, 1. / 240.);
        for k in 0..parts {
            self.part(time - dt + (k as f64 + 0.5) * part, part);
        }
    }
    /// One of these parts, with `time` in the middle of it.
    fn part(&mut self, time: f64, dt: f64) {
        let all = &mut self.it.all;
        let mut push = V::ZERO;
        let speed = |v: f64| Some((v * TAU, 50.));
        let [tight, rests, shakes, calm, off] = TIMES;
        match time {
            t if t < tight => all.turn(0, Some((-TAU, 5.))),
            t if t < rests => all.turn(0, Some((-0.25 * TAU, self.case.torque))),
            t if t < shakes => {
                all.turn(0, None);
                all.load([0.; 6]);
            }
            t if t < calm => push = V::X * 6e3 * (TAU * 5. * (t - shakes)).sin(),
            t if t < off => (),
            _ if !all.nuts[0].gone => all.turn(0, speed(3.)),
            _ => (),
        }
        if time > shakes && !all.is_bare() {
            all.load(six(push, V::ZERO));
        }
        all.step(dt);
        if all.is_bare() {
            let plate = all.all.parts[all.plate];
            let (at, turn, speed) = self.fell.get_or_insert((plate.at, plate.turn, 0.));
            // It falls as something of the size that one sees.
            *speed += 9.81 * dt;
            let floor = HANGS / LARGER - 0.5 * PLATE[2];
            at.y += *speed / LARGER * dt;
            if at.y > floor {
                (at.y, *turn) = (floor, Q::IDENTITY);
            }
        }
    }
    pub fn bodies(&mut self) -> Vec<Body> {
        let all = &self.it.all;
        // Down is the way out of the base.
        let over = Q::from_rotation_x(PI);
        let put = |form: &Form, at: V, turn: Q| Body {
            form: form.clone(),
            at: self.at.translated((over * (at * LARGER)).to_array()),
            turn: (over * turn).to_array(),
        };
        let (plate, grip) = (all.all.parts[all.plate], all.nuts[0].joint.grip);
        let (at, turn) = self.fell.map_or((plate.at, plate.turn), |f| (f.0, f.1));
        let high = (at.y - 0.5 * PLATE[2]).min(self.case.sheet.thick);
        let now = [high, at.x, at.z, 0.];
        if self
            .ring
            .0
            .iter()
            .zip(now)
            .any(|(a, b)| (a - b).is_nan() || (a - b).abs() > 2e-5)
        {
            let aside = if self.fell.is_some() || high >= self.case.sheet.thick {
                V::ZERO
            } else {
                V::new(at.x, 0., at.z)
            };
            self.ring = (now, ring(&self.case, high, aside));
        }
        let mut out = vec![
            put(&self.plate, V::Y * -0.5 * PLATE[2], Q::IDENTITY),
            put(&self.plate, at, turn),
            put(&self.ring.1, V::ZERO, Q::IDENTITY),
            put(&self.bolt, V::Y * (grip - PLATE[2]), Q::IDENTITY),
        ];
        if !all.nuts[0].gone {
            let (at, turn) = all.nut(0);
            out.push(put(&self.nut, at, turn));
        }
        out
    }
}
/// A line around a joint that hangs `x` metres from the middle.
fn collar(x: f64) -> Vec<Location> {
    const ROUND: u32 = 48;
    let out = 1.12 * LARGER * PLATE[1];
    let at = |i: u32| {
        let (sin, cos) = (TAU * f64::from(i) / f64::from(ROUND)).sin_cos();
        Location::new(x + out * sin, HANGS - LARGER * PLATE[2], out * cos)
    };
    (0..=ROUND).map(at).collect()
}
/// The same nut, torque and push on bare metal and on a rubber seal.
pub fn two_joints() -> Scene {
    let floor = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        asphalt: 1.,
        ..Column::default()
    };
    let corners = [[-1.4, -0.98], [1.4, 0.98]];
    let world = Domain::new_box(Stand::new(floor, corners, -0.1), corners);
    // The camera has -X on its right. Rubber hangs there, clear of the board.
    const ASIDE: f64 = 0.75;
    let mut shown = [Shown::new(METAL, ASIDE), Shown::new(RUBBER, -ASIDE)];
    // The one that the graph is about.
    const WATCHED: usize = 1;
    // The beam from which both hang.
    let beam = [
        ([1.45, 0.09, 0.2], [0., HANGS + 0.19, 0.]),
        ([0.07, 1., 0.12], [-1.35, 1., 0.]),
        ([0.07, 1., 0.12], [1.35, 1., 0.]),
    ];
    let beam = beam.map(|(half, at)| {
        let mut shape = Shape::default();
        let dark = mesh::look([0.1, 0.105, 0.115], 0.45, 1.);
        shape.block(V::ZERO, V::from_array(half), 0.012, dark);
        Body {
            form: skin(&shape, 1.),
            at: Location::new(at[0], at[1], at[2]),
            turn: [0., 0., 0., 1.],
        }
    });
    let joint = shown[WATCHED].it.all.nuts[0].joint;
    let law = 1e-3 * shown[WATCHED].case.torque / joint.arms().iter().sum::<f64>();
    let [_, rests, shakes, ..] = TIMES;
    let graph = Graph {
        axes: ["seconds", "kN pull on rubber bolt"],
        measured: vec![vec![[rests, law], [shakes, law]]],
        ours: vec![],
    };
    let mut bodies: Vec<Body> = beam.to_vec();
    shown.iter_mut().for_each(|s| bodies.extend(s.bodies()));
    let view = View {
        middle: Location::new(-0.15, 1.1, 0.),
        range: 4.1,
        yaw: 0.22,
        pitch: 0.08,
    };
    let mut scene = Scene::new(
        world,
        "Two joints, ten times their size, get the same torque and are shaken from the side. Bare metal holds, on the rubber seal in the orange ring the nut works loose. Then both come off.",
        LASTS,
        view,
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            shown.par_iter_mut().for_each(|s| s.step(seen.time, dt));
            seen.bodies.truncate(beam.len());
            shown
                .iter_mut()
                .for_each(|s| seen.bodies.extend(s.bodies()));
            let pull = 1e-3 * shown[WATCHED].it.all.tension(0);
            let over = seen.time >= seen.lasts - 1e-6;
            seen.graph.record([seen.time, pull], 0.05, over);
        },
    )
    .cite("VDI 2230 / Junker 1969 (10× scale)")
    .legend("VDI 2230 target", "bolt pull")
    .x_bounds(Some(0.), Some(LASTS))
    .y_bounds(Some(0.), Some(24.))
    .meadow(Meadow::around(corners, -0.1));
    scene.play.seen.bodies = bodies;
    scene.play.seen.outlines = vec![collar(-ASIDE)];
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Somebody who watches sees the nut on rubber come loose and the other hold.
    #[test]
    fn the_scene_tells_what_the_rig_reads() {
        let Scene {
            mut world,
            mut play,
        } = two_joints();
        let mut at = |play: &mut crate::scene::Play, time: f64| {
            while play.seen.time < time && play.step(&mut world, 1. / 60.) {}
            play.seen.graph.ours.last().unwrap()[1]
        };
        let [_, _, shakes, calm, _] = TIMES;
        let (tight, loose) = (at(&mut play, shakes), at(&mut play, calm));
        assert!(
            tight > 19. && loose < 0.75 * tight,
            "{tight} kN became {loose}"
        );
        assert!(
            at(&mut play, LASTS - 0.1) == 0. && play.seen.bodies.len() == 3 + 8,
            "a nut is still on"
        );
    }
    /// A slow and a fast game loop tighten and loosen the nut alike.
    #[test]
    fn the_joints_do_not_count_ticks() {
        let [_, _, shakes, ..] = TIMES;
        let reads = |rate: f64| {
            let Scene {
                mut world,
                mut play,
            } = two_joints();
            // It reads at the very end, so let it end there.
            let [tight, loose] = [shakes, 12.].map(|end| {
                play.seen.lasts = end;
                while play.step(&mut world, 1. / rate) {}
                play.seen.graph.ours.last().unwrap()[1]
            });
            [tight, tight - loose]
        };
        let [tight, lost] = reads(60.);
        assert!(tight > 19. && lost > 0., "{tight} kN lost {lost}");
        for rate in [15., 240.] {
            let [other, gone] = reads(rate);
            assert!(
                (other - tight).abs() < 0.01 * tight && (gone - lost).abs() < 0.01 * tight,
                "at {rate} Hz {other} kN lost {gone}, at 60 Hz {tight} kN lost {lost}"
            );
        }
    }
}
