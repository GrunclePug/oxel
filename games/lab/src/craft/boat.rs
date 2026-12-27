//! The landing craft and skiff of `oxel-boat`: hull, engines and waves are all there.
//! Here it only gets a helm, a place on the water and gauges.
mod bail;
mod crew;
mod poses;

use super::{
    Camera, Card, Craft, Engine, Eye, Helm, Shape, Shown,
    bumps::{Mover, Moves},
    coats::Coated,
};
use egui::Key;
use glam::{DQuat, DVec3};
use oxel_boat::{
    Boat, Controls,
    designs::FIRST,
    look,
    race::Racing,
    skiff::{Design, Orders},
    vessel::Vessel,
};
use oxel_ground::{
    Domain, Ground, Guest, Location,
    systems::{
        Body, Push,
        params::Params,
        pieces::{Meets, Piece, Pieces, Shape as Form},
    },
};
use oxel_ground_render::{Part, SolidVertex};
use std::{f64::consts::TAU, sync::Arc};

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
    // Seen from the centre of mass as the boat is made.
    eyes: &[
        Eye {
            name: "Bow",
            at: [0., 1.35, 4.5],
            down: 0.,
        },
        Eye {
            name: "Helm",
            // Right before the front pane, since nobody can look through that.
            at: [0., 1.35, -1.1],
            down: 0.1,
        },
    ],
    reach: 9.,
    only: None,
    build: || Box::new(Launch::new()),
    shapes,
    // On the transom, seen from the centre of mass as the boat is made.
    hooks: &[[0., 0.65, -3.1]],
    switches: &[],
    bench: false,
};

pub const SKIFF: Card = Card {
    key: "skiff",
    label: "Skiff",
    stick: ["Ahead, astern", "Tiller", "Stop with the engine"],
    keys: &[
        Key::J,
        Key::K,
        Key::U,
        Key::I,
        Key::O,
        Key::B,
        Key::N,
        Key::Y,
        Key::Q,
        Key::Z,
    ],
    help: &[
        ("Row port, starboard", "J    K"),
        ("Move to port, starboard", "U    O"),
        ("Stand", "I"),
        ("Swim back, right, climb in, bail", "B"),
        ("Passengers aft, forward", "N    Y"),
        ("Engine up, down", "Q    Z"),
    ],
    camera: Camera {
        range: 8.,
        lift: 0.5,
        behind: true,
    },
    // At rest in the middle seat. In motion the view follows the head.
    eyes: &[Eye {
        name: "Rower",
        at: [0., 0.602, -0.046],
        down: 0.,
    }],
    // A step from the jetty, leaving room for the full sweep of the oars.
    reach: 6.6,
    only: None,
    build: || Box::new(Launch::with(skiff())),
    shapes: || bail::shapes(&skiff()).into_iter().map(shown).collect(),
    hooks: &[],
    switches: &[],
    bench: false,
};

fn skiff() -> Boat {
    Design::example().launch(Location::ZERO, 0.)
}

fn fitted(boat: &Boat) -> Arc<Vec<Shape>> {
    let shapes = if boat.skiff().is_some() {
        bail::shapes(boat)
    } else {
        look::shapes_of(&boat.vessel)
    };
    Arc::new(shapes.into_iter().map(shown).collect())
}

struct Launch {
    with: Racing,
    crew: Option<Box<crew::Crew>>,
    placed: u64,
    /// What it looks like with the engines and propellers it has now.
    fitted: (u64, Arc<Vec<Shape>>),
    /// What others run into.
    solid: [Pieces; 2],
    centre: DVec3,
}
impl Launch {
    fn new() -> Self {
        Self::with(Boat::landing_craft(Location::ZERO, 0.))
    }
    fn with(mut boat: Boat) -> Self {
        let crew = boat.skiff().map(|_| Box::<crew::Crew>::default());
        if let Some(c) = &crew {
            c.weigh(&mut boat);
        }
        Self {
            crew,
            fitted: (boat.fit(), fitted(&boat)),
            solid: contacts(&boat),
            centre: boat.vessel.centre,
            with: Racing::new(boat),
            placed: 0,
        }
    }
    /// After a tick in which somebody may have put other parts on it.
    fn refit(&mut self) {
        let boat = &self.with.boat;
        if self.fitted.0 != boat.fit() {
            self.fitted = (boat.fit(), fitted(boat));
            self.solid = contacts(boat);
            self.centre = boat.vessel.centre;
        } else if self.centre != boat.vessel.centre {
            // The rower has moved. Contacts, like meshes, follow the hull.
            self.solid = contacts(boat);
            self.centre = boat.vessel.centre;
        }
    }
}
impl Craft for Launch {
    fn follow(&mut self, pose: &oxel_server::Pose, age: f64, amount: f64) -> f64 {
        let velocity = glam::DVec3::from(pose.velocity);
        let turn = glam::DQuat::from_array(pose.turn);
        let shift = |from| (glam::DVec3::from(pose.at.relative_to(from)) + velocity * age) * amount;
        let delta = shift(self.with.boat.pose().at);
        let b = &mut self.with.boat.vessel.body;
        b.at += delta;
        b.velocity = b.velocity.lerp(velocity, amount);
        b.turn = b.turn.slerp(turn, amount);
        delta.length()
    }
    fn place(&mut self, world: &mut Domain, mut at: Location, heading: f64) {
        let bed = world.sample(at);
        // On land it stands on its keel.
        at.local[1] = bed.height + bed.water.max(0.35);
        self.with.place(at, heading);
        if let Some(c) = &mut self.crew {
            **c = crew::Crew::default();
            c.weigh(&mut self.with.boat);
        }
        self.refit();
        self.placed += 1;
    }
    /// Upright, and afloat if there is water near by.
    fn recover(&mut self, world: &mut Domain, at: Location, heading: f64) {
        /// The propellers hang three quarters of a metre deep.
        const DEEP: f64 = 1.;
        let afloat = |p: Location| {
            // Under the bow, the middle and the stern.
            [-5., 0., 5.].iter().all(|z| {
                let along = [z * heading.sin(), 0., z * heading.cos()];
                world.sample(p.translated(along)).water > DEEP
            })
        };
        let rings = (0..40).flat_map(|r| {
            (0..12).map(move |k| {
                let (s, c) = (f64::from(k) * TAU / 12.).sin_cos();
                at.translated([f64::from(r) * s, 0., f64::from(r) * c])
            })
        });
        let found = rings.into_iter().find(|p| afloat(*p)).unwrap_or(at);
        self.place(world, found, heading);
    }
    fn steer(&mut self, helm: Option<&Helm>, dt: f64) {
        let helm = if let Some(c) = &mut self.crew {
            let seated = c.steer(&mut self.with.boat, helm, dt);
            self.refit();
            helm.filter(|_| seated)
        } else {
            helm
        };
        let way = self.with.boat.gauges().speed;
        let c = &mut self.with.boat.controls;
        let Some(helm) = helm else {
            *c = Controls {
                tilt: c.tilt,
                ..Controls::default()
            };
            return;
        };
        c.throttle = helm.controls.throttle;
        c.wheel = if helm.lean == 0. {
            helm.controls.steer
        } else {
            0.
        };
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
    fn exchange(&mut self, who: &mut oxel_walker::Person, entering: bool) {
        if let Some(c) = &mut self.crew {
            c.exchange(who, entering);
        }
    }
    fn here(&self, _: &Domain) -> Option<Location> {
        self.crew.as_ref()?.swimmer().map(oxel_walker::Person::hips)
    }
    fn observe(&mut self, players: &[Location], tied: bool) {
        self.with.boat.observe(players, tied);
    }
    fn moves(&mut self) -> Moves<'_> {
        Moves::Itself(self)
    }
    fn params(&mut self) -> Option<&mut dyn Params> {
        Some(&mut self.with.boat)
    }
    fn source<'a>(&'a self, _: &'a Domain) -> Option<crate::sound::Source<'a>> {
        Some(crate::sound::Source::Water(&self.with.boat))
    }
    fn wears(&mut self, _: &mut Domain, coats: &[Option<Arc<Coated>>]) {
        let pose = self.with.boat.pose();
        let hull_origin = pose.place(DVec3::ZERO);
        let inv_turn = pose.turn.inverse();
        let mut total = oxel_coat::Load::default();
        let parts = if self.crew.is_some() {
            look::skiff::parts(&self.with.boat)
        } else {
            look::parts(&pose)
        };
        for (part, coat) in parts.iter().zip(coats) {
            let Some(coat) = coat else { continue };
            let (load, _) = coat.weigh();
            if load.kg <= 0. {
                continue;
            }
            let at = inv_turn * DVec3::from(part.at.relative_to(hull_origin));
            let turn = inv_turn * part.turn;
            total.add(&load.in_frame(at.to_array(), turn.to_array()));
        }
        self.with.boat.wear(total.kg, total.first, total.second);
    }
    fn show(&self, _: &Domain) -> Shown {
        let (pose, g) = (self.with.boat.pose(), self.with.boat.gauges());
        let below = if g.aground {
            "aground".into()
        } else {
            format!("{:.1} m", g.clearance.max(0.))
        };
        // What the helm wants to know most just now.
        let lies = if g.aboard > 0.05 {
            ("On deck", format!("{:.1} t water", g.aboard))
        } else if g.tilt > 1. {
            ("Engines up", format!("{:.0}\u{b0}", g.tilt))
        } else {
            ("Trim", format!("{:.1}\u{b0}", g.trim))
        };
        let (card, parts, gauges) = if let Some(crew) = &self.crew {
            let heel = g.heel;
            let mut parts = look::skiff::parts(&self.with.boat);
            parts.push(bail::pail(
                &self.with.boat,
                self.fitted.1.len() - 1,
                crew.bailing,
            ));
            (
                SKIFF.key,
                parts,
                vec![
                    ("Heel", format!("{heel:.0}°")),
                    ("Aboard", format!("{:.0} L", g.aboard * 1000.)),
                    ("Water below", below),
                ],
            )
        } else {
            (
                CARD.key,
                look::parts(&pose),
                vec![lies, ("Water below", below)],
            )
        };
        Shown {
            turn: pose.turn.to_array(),
            velocity: pose.velocity.to_array(),
            placed: self.placed,
            seated: self
                .crew
                .as_ref()
                .map_or_else(Vec::new, |c| c.poses(&self.with.boat)),
            parts: parts
                .iter()
                .map(|p| Part {
                    key: 0,
                    shape: p.shape,
                    at: p.at,
                    turn: p.turn.to_array(),
                })
                .collect(),
            fitted: Some(self.fitted.clone()),
            gauges,
            engine: Some(Engine {
                turns: g.rpm * TAU / 60.,
                limit: g.limit * TAU / 60.,
                gear: Some(g.gear as i32),
                stalled: g.stalled,
            }),
            churn: self.with.water.shown().cloned(),
            wake: self.with.boat.wake().cloned(),
            ..Shown::new(Card::find(card).expect("in the fleet"), pose.at)
        }
    }
}

impl Guest for Launch {
    fn at(&self) -> Location {
        self.with.at()
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        self.with.supports(hold);
        if let Some(c) = &self.crew {
            c.supports(hold);
        }
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        self.with.meet(ground, origin, dt);
        if let Some(c) = &mut self.crew {
            c.meet(&mut self.with.boat, ground, origin, dt);
        }
        self.refit();
    }
}
impl crate::craft::bumps::OnDeck for Launch {}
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
        let coarse = self.with.boat.can_cruise();
        vec![(body, self.solid[usize::from(coarse)].clone())]
    }
    fn shove(&mut self, _: usize, push: Push) {
        self.with.boat.shove(&push.six);
    }
}

/// Both versions carry people, bump other bodies and meet trunks. The
/// second lets distant spray fall straight back into the lake.
fn contacts(boat: &Boat) -> [Pieces; 2] {
    let Some(s) = boat.skiff() else {
        return launch_contacts(&boat.vessel);
    };
    let centre = boat.vessel.centre;
    let lines = s.lines();
    let well = &boat.vessel.wells[0];
    let mut pieces = vec![];
    let mut block = |a: DVec3, b: DVec3| {
        pieces.push(Piece::block([a, b].map(|p| (p - centre).to_array())));
    };
    // Short blocks follow the taper and leave the open well clear.
    let dz = lines.length / 12.;
    for i in 0..12 {
        let z = f64::from(i) * dz;
        let section = lines.section(z + 0.5 * dz);
        let [x, y] = section.side[2];
        let floor = well.floor.max(section.side[1][1] + 0.015);
        block(
            DVec3::new(-x, section.side[0][1], z),
            DVec3::new(x, floor, z + dz),
        );
        for side in [-1., 1.] {
            let mid = side * (x - 0.025);
            block(
                DVec3::new(mid - 0.025, floor, z),
                DVec3::new(mid + 0.025, y, z + dz),
            );
        }
    }
    let stern = lines.section(0.).side[2][0];
    block(
        DVec3::new(-stern, well.floor, 0.),
        DVec3::new(stern, lines.depth, 0.05),
    );
    for &[z, y] in s.seats() {
        let half = lines.section(z).side[1][0];
        block(
            DVec3::new(-half, y - 0.04, z - 0.12),
            DVec3::new(half, y, z + 0.12),
        );
    }
    let all = Pieces::new(pieces);
    [all.clone(), all]
}

fn launch_contacts(boat: &Vessel) -> [Pieces; 2] {
    let all = solid(boat);
    let distant = Pieces::new(all.iter().cloned().map(|mut p| {
        p.meets.grains = false;
        p
    }));
    [all, distant]
}

/// What `look` shows of it, between two corners each, from the keel at the transom: the
/// open deck between its sides, the wheelhouse, and the bow with the ramp folded up.
fn solid(boat: &Vessel) -> Pieces {
    let centre = boat.centre;
    let place = |cm: [i32; 3]| 0.01 * DVec3::from(cm.map(f64::from)) - centre;
    let block = |ends: [DVec3; 2]| Piece::block(ends.map(|end| end.to_array()));
    // In whole centimetres.
    let mut open: Vec<_> = [
        [[-140, 10, 0], [140, 46, 780]],
        [[-140, 46, 0], [140, 115, 9]],
        [[-78, 46, 55], [78, 229, 195]],
        [[-110, 50, 898], [110, 150, 950]],
        // The bottom under the bow, so that nothing gets stuck there.
        [[-110, 30, 780], [110, 50, 898]],
        // The sides, which come closer towards the bow.
        [[141, 30, 0], [152, 115, 780]],
        [[-152, 30, 0], [-141, 115, 780]],
        [[128, 50, 780], [139, 115, 920]],
        [[-139, 50, 780], [-128, 115, 920]],
    ]
    .map(|ends| ends.map(place))
    .into();
    // The engines, with the bracket that carries them.
    for d in &boat.drives {
        let pin = d.pivot - centre;
        let (low, high) = (place([-24, 5, -55]), place([24, 80, 0]));
        open.push([low, high].map(|end| pin + (end + centre) * d.size));
        let mut arm = [place([-30, 16, 0]), place([30, 66, 0])];
        arm.iter_mut().for_each(|end| end.x += d.pivot.x);
        arm[0].z = pin.z;
        open.push(arm);
    }
    // There the deck climbs with the bottom, from 46 to 88 cm over two metres.
    let climbs = Piece::new(Form::cuboid([1.2, 0.15, 1.]))
        .at((DVec3::new(0., 0.523, 8.057) - centre).to_array())
        .turned(DQuat::from_rotation_x(-0.212).to_array());
    // A trunk stays outside of it all.
    let closed = [
        [[-140, 10, 0], [140, 115, 780]],
        [[-100, 50, 780], [100, 135, 950]],
        [[-78, 115, 55], [78, 229, 195]],
    ];
    // The painted side steps in towards the bow. A square corner there can
    // catch a timber on the quay. The rubber outside it is one smooth rail.
    let rails = [-1., 1.].into_iter().flat_map(|side| {
        let at = move |z| {
            let p = look::fender(&FIRST, z);
            DVec3::new(side * p.x, p.y, p.z) - centre
        };
        let bow = FIRST.length;
        let ends = [
            0.,
            FIRST.shoulder * bow,
            0.82 * bow,
            0.94 * bow,
            0.98 * bow,
            bow,
        ];
        (1..ends.len()).map(move |i| {
            let (a, b) = (at(ends[i - 1]), at(ends[i]));
            Piece::new(Form::Capsule {
                radius: look::FENDER_RADIUS,
                half: 0.5 * a.distance(b),
            })
            .turned(DQuat::from_rotation_arc(DVec3::Y, (b - a).normalize()).to_array())
            .at(((a + b) * 0.5).to_array())
            .meets(Meets::BODIES)
        })
    });
    let open = open
        .into_iter()
        .map(block)
        .chain([climbs])
        .map(|p| p.meets(Meets::BODIES.and(Meets::GRAINS)));
    let closed = closed.map(|ends| block(ends.map(place)).meets(Meets::TRUNKS));
    Pieces::new(open.chain(closed).chain(rails))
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
        ..Default::default()
    };
    Shape {
        corners: shape.corners.iter().map(vertex).collect(),
        indices: shape.triangles,
        lid: shape.lid,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Column;

    #[test]
    fn the_skiff_keeps_its_own_parts_and_helm_after_placement() {
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            height: -5.,
            water_level: Some(0.),
            ..Column::default()
        });
        let mut craft = Launch::with(skiff());
        craft.place(&mut world, Location::ZERO, 0.);
        let before = craft.solid().remove(0).1;
        let helm = Helm {
            held: [Key::I, Key::O].into_iter().collect(),
            ..Helm::default()
        };
        craft.steer(Some(&helm), 1. / 60.);
        world.step_among(
            1. / 60.,
            oxel_ground::Controls::default(),
            Some(craft.at()),
            &mut [&mut craft],
        );
        let view = craft.show(&world);
        assert_eq!(view.card.key, SKIFF.key);
        assert_ne!(before, craft.solid().remove(0).1);
        let skiff = craft.with.boat.skiff().expect("still a skiff");
        assert!(skiff.hip().x < 0.);
        let meshes = view.fitted.expect("fitted").1;
        assert!(view.parts.iter().all(|p| p.shape < meshes.len()));
    }

    #[test]
    fn its_own_spray_cannot_keep_the_distant_launch_in_full_detail() {
        let mut craft = Launch::new();
        let close = craft.solid().remove(0).1;
        assert!(close.iter().any(|p| p.meets.grains));
        craft.observe(&[], false);
        let distant = craft.solid().remove(0).1;
        assert_eq!(close.iter().len(), distant.iter().len());
        for (a, b) in close.iter().zip(distant.iter()) {
            assert!(!b.meets.grains);
            assert_eq!(a.meets.bodies, b.meets.bodies);
            assert_eq!(a.meets.trunks, b.meets.trunks);
        }
        craft.observe(&[], true);
        assert_eq!(craft.solid()[0].1, close);
    }

    /// The timber projects 15 cm from the 2 m concrete blocks centred at
    /// x = 0.35 m. The ladder reaches equally far (tools/places/furniture.py).
    #[test]
    fn the_outboards_clear_the_fenders_on_the_way_past_the_quay() {
        use oxel_ground::systems::params::{Order, Value};
        let slip = crate::maps::find("lake")
            .unwrap()
            .site(Some("slip"))
            .unwrap();
        let berth = slip.berths.iter().find(|b| b.craft == CARD.key).unwrap();
        let face = 0.35 + 1. + 0.15;
        for power in [220e3, 2.2e6, 4.4e6, 10e6] {
            let mut boat = Boat::landing_craft(Location::ZERO, 0.);
            let set = Order::Set("engine/total power".into(), Value::Number(power));
            assert!(set.obey(&mut boat).is_empty());
            boat.place(Location::ZERO, 0.);
            let shape = solid(&boat.vessel);
            let gap = shape
                .iter()
                .filter(|p| p.meets.bodies)
                .map(|p| {
                    let left = match p.shape {
                        Form::Capsule { radius, half } => {
                            let axis = DQuat::from_array(p.turn) * DVec3::Y;
                            -radius - half * axis.x.abs()
                        }
                        _ => p.shape.bounds()[0][0],
                    };
                    berth.at[0] + p.at[0] + left - face
                })
                .fold(f64::INFINITY, f64::min);
            assert!(gap > 0.05, "{power} W leaves {gap:.3} m");
        }
    }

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

    /// Whoever asks for rescue on the beach gets the boat back on water that carries it.
    #[test]
    fn rescue_puts_it_afloat() {
        let mut world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
            height: (0.12 * z).clamp(-4., 2.),
            soil: [0., 0.6, 0., 0.],
            water_level: Some(0.),
            moisture: 0.3,
            ..Column::default()
        });
        let mut craft = Launch::new();
        craft.recover(&mut world, Location::ZERO.translated([0., 0., 6.]), 0.);
        let at = craft.at();
        for z in [-4.8, 0., 4.8] {
            let deep = world.sample(at.translated([0., 0., z])).water;
            assert!(deep > 1., "{deep} m of water {z} m from its middle");
        }
    }
}

#[cfg(test)]
mod fleet;
#[cfg(test)]
mod trials;
