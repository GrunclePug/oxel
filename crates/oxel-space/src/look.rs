//! What there is to draw of a ship, in its own axes: +Y through the nose, +Z
//! ahead of the pilot, +X to the left. No triangle and no colour is chosen here.
use crate::{Form, Kind, Set, Ship};
use glam::{DQuat, DVec3};
use oxel_vehicle::burn::plume::Plume;

/// A body of one simple form. A part may have several: a leg has a strut and a
/// pad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// Its number in [`crate::Design::parts`], which has its name and its kind.
    pub part: usize,
    pub form: Form,
    pub at: DVec3,
    pub turn: DQuat,
    /// K of its hottest skin. It glows from 800 on.
    pub heat: f64,
}

/// The gas that leaves an engine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jet {
    pub part: usize,
    pub set: Set,
    /// Middle of the exit, which way the gas goes, and the radius of the exit, m.
    pub at: DVec3,
    pub way: DVec3,
    pub radius: f64,
    /// Share of the full thrust that it gives now.
    pub share: f64,
    /// How it spreads and shines in the air outside and what it does to the
    /// ground: [`Plume::stream`], [`Plume::flame`], [`Plume::below`].
    pub plume: Plume,
}

impl Ship {
    /// All that is still joined to it, as it stands now: legs folded or crushed,
    /// the ramp, engines that swing.
    pub fn shown(&self) -> Vec<Shown> {
        let mut heat = vec![0_f64; self.design.parts.len()];
        for (piece, t) in self.design.skin.iter().zip(&self.hot) {
            heat[piece.part] = heat[piece.part].max(*t);
        }
        let mut all = vec![];
        for (part, p) in self
            .design
            .parts
            .iter()
            .enumerate()
            .filter(|(i, _)| self.has[*i])
        {
            let one = Shown {
                part,
                form: p.form,
                at: p.at,
                turn: p.turn,
                heat: heat[part],
            };
            match p.kind {
                Kind::Leg(s) => {
                    let leg = self
                        .legs
                        .iter()
                        .find(|l| l.part == part)
                        .expect("a leg is among the legs");
                    // From the hip, over the foot that it has when it is new, to
                    // where the foot is now.
                    let (sole, hip) = (self.foot(leg), p.at + (p.at - s.foot));
                    let (foot, thick) = (sole + DVec3::Y * 0.12, 0.06);
                    let long = (hip - foot).length();
                    let strut = Form::tube(0.12, long / 2.);
                    all.push(Shown {
                        form: strut,
                        at: (hip + foot) / 2.,
                        turn: DQuat::from_rotation_arc(DVec3::Y, (hip - foot) / long),
                        ..one
                    });
                    all.push(Shown {
                        form: Form::tube(s.radius, thick),
                        at: sole + DVec3::Y * thick,
                        turn: DQuat::IDENTITY,
                        ..one
                    });
                }
                Kind::Ramp { hinge, axis, open } => {
                    let turn = DQuat::from_axis_angle(axis, open * self.ramp[0]);
                    all.push(Shown {
                        at: hinge + turn * (p.at - hinge),
                        turn: turn * p.turn,
                        ..one
                    });
                }
                Kind::Motor(m) => {
                    let run = self
                        .motors
                        .iter()
                        .find(|m| m.part == part)
                        .expect("a motor is among the motors");
                    let swung =
                        DQuat::from_rotation_x(run.swung[0]) * DQuat::from_rotation_z(run.swung[1]);
                    all.push(Shown {
                        turn: swung * DQuat::from_rotation_arc(DVec3::Y, m.way),
                        ..one
                    });
                }
                _ => all.push(one),
            }
        }
        all
    }
    /// Engines that burn now.
    pub fn jets(&self) -> impl Iterator<Item = Jet> + '_ {
        self.motors
            .iter()
            .filter(|m| self.has[m.part] && m.engine.jet.thrust > 0.)
            .map(|m| {
                let p = &self.design.parts[m.part];
                let Kind::Motor(k) = p.kind else {
                    unreachable!("a motor is a motor")
                };
                let push =
                    DQuat::from_rotation_x(m.swung[0]) * DQuat::from_rotation_z(m.swung[1]) * k.way;
                let half = match p.form {
                    Form::Round { half, .. } => half,
                    _ => 0.,
                };
                let nozzle = m.plan().nozzle;
                Jet {
                    part: m.part,
                    set: m.set,
                    at: p.at - push * half,
                    way: -push,
                    radius: nozzle.exit_d() / 2.,
                    share: m.engine.jet.thrust / k.thrust,
                    plume: Plume::of(&m.engine.jet, nozzle.throat_d(), m.engine.pc, &m.engine.gas),
                }
            })
    }
    /// Where the eyes of the pilot are and which way they look, while there is a
    /// cabin.
    pub fn eyes(&self) -> Option<(DVec3, DVec3)> {
        self.design
            .parts
            .iter()
            .zip(&self.has)
            .find_map(|(p, has)| match p.kind {
                Kind::Cabin { eye, look } if *has => Some((eye, look)),
                _ => None,
            })
    }
}
