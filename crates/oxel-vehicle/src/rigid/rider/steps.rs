//! Boots that push the machine along. One that bears stays where it was set, and its leg
//! pushes the machine away from it. Meanwhile the other one goes to its next foothold, and
//! the machine rocks over to that. The first one follows once its leg is stretched. Out of a hole they push with both legs at once, and set
//! both boots anew.
use super::stance::{BALL_AHEAD, Landing, SIDES, ease};
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(in crate::rigid) struct Steps {
    /// Where each boot stands. None while it is on its way, or on its peg.
    plants: [Option<Vec3>; 2],
    /// Where each was lifted off, from the middle of the frame in the axes of the ground, or
    /// None if it came from its peg, and how far it has come from there, 0 to 1.
    left: [Option<Vec3>; 2],
    swings: [f64; 2],
    /// -1 while they walk it back, 1 while they heave it out of a hole.
    way: f64,
    /// The boot that was set last on the way back, 1 for the left.
    lead: f64,
    /// Where the frame was as this push began, and for how long it has lasted, s. 0 while they
    /// set their boots.
    from: Vec3,
    pushes: f64,
    /// How many times in a row that got them nowhere.
    vain: f64,
}

impl Steps {
    pub(in crate::rigid) fn translate(&mut self, offset: Vec3) {
        for at in self.plants.iter_mut().flatten() {
            *at = add(*at, offset);
        }
        self.from = add(self.from, offset);
    }
    pub(super) fn valid(&self) -> bool {
        let places = self.plants.iter().chain(&self.left).flatten();
        places.chain([&self.from]).flatten().all(|x| x.is_finite())
            && self.swings.into_iter().all(|t| (0. ..=1.).contains(&t))
            && [self.way, self.lead]
                .iter()
                .all(|x| [-1., 0., 1.].contains(x))
            && self.pushes >= 0.
            && self.vain >= 0.
    }
    /// They walk it, one way or the other.
    pub(super) fn walks(&self) -> bool {
        self.way != 0.
    }
    pub(super) fn heaves(&self) -> bool {
        self.way > 0.
    }
    /// Which of the boots stand on the ground.
    pub(super) fn stand(&self) -> [bool; 2] {
        self.plants.map(|at| at.is_some())
    }
    /// The side of the boot to which it comes over, and 0 for both.
    pub(super) fn leads(&self) -> f64 {
        if self.way < 0. { self.lead } else { 0. }
    }
    /// The boot slides along the ground.
    pub(super) fn drag(&mut self, foot: usize, way: Vec3) {
        if let Some(at) = &mut self.plants[foot] {
            *at = add(*at, way);
        }
    }
    /// One that stands there keeps its place, and comes along once the machine has gone on from
    /// it by `far`. One that no longer stands goes back to where it belongs, by `share` of the
    /// way in this step.
    pub(super) fn keep(
        &mut self,
        foot: usize,
        frame: Vec3,
        at: Vec3,
        far: Option<f64>,
        share: f64,
    ) -> Vec3 {
        if far.is_none()
            && let Some(stood) = self.plants[foot].take()
        {
            (self.left[foot], self.swings[foot]) = (Some(sub(stood, frame)), 0.);
        }
        self.swings[foot] = (self.swings[foot] + share).min(1.);
        let now = match self.left[foot] {
            Some(left) if self.swings[foot] < 1. => {
                let from = add(frame, left);
                add(from, scale(sub(at, from), ease(self.swings[foot])))
            }
            _ => at,
        };
        let Some(far) = far else {
            return now;
        };
        let off = sub(self.plants[foot].unwrap_or(now), at);
        let stood = add(at, scale(off, far / norm(off).max(far)));
        self.plants[foot] = Some(stood);
        stood
    }
    /// It is back on its peg.
    pub(super) fn raise(&mut self, foot: usize) {
        (self.plants[foot], self.left[foot]) = (None, None);
    }
    /// How far the push has built up, 0 to 1.
    pub(super) fn builds(&self, how: &crate::ways::Feet) -> f64 {
        ease(self.pushes / how.builds)
    }
    fn lift(&mut self, foot: usize, frame: Vec3) {
        if let Some(at) = self.plants[foot].take() {
            self.left[foot] = Some(sub(at, frame));
            self.swings[foot] = 0.;
        }
    }
}

impl Vehicle {
    /// How deep a wheel sits in a hole, m: the ground before and behind it over its lowest
    /// point.
    fn sits(&self, wheel: usize, span: f64, ground: &impl Road) -> f64 {
        let w = &self.wheels[wheel];
        let radius = w.mount.tyre.radius;
        let [x, _, z] = self.forward();
        let level = unit_or([x, 0., z], Z);
        let rim = |way: f64| {
            let [x, _, z] = add(w.position, scale(level, way * span * radius));
            ground.height(x, z)
        };
        0.5 * (rim(1.) + rim(-1.)) - (w.position[1] - radius)
    }

    /// Whether they have to walk it, and how much of their weight is on their boots by now.
    pub(super) fn walks(&mut self, rider: &Rider, input: Controls, ground: &impl Road, dt: f64) {
        let how = &rider.ways.feet;
        let speed = self.velocity[0].hypot(self.velocity[2]);
        // A powered skid can show no progress at all along the frame.
        // Only plant both feet for a heave if both ends have bogged down.
        let moving = self.wheels.iter().fold(speed, |fast, w| {
            fast.max(w.velocity[0].hypot(w.velocity[2]))
        });
        let pulls = input.throttle > how.means && !input.brake;
        let tips = self.tips();
        let forward = dot(self.velocity, self.forward()).abs();
        let deep = moving < how.on_below
            && self
                .sits(0, how.rim, ground)
                .max(self.sits(1, how.rim, ground))
                > how.sunk;
        let Some(s) = self.stance.as_deref_mut() else {
            return;
        };
        // The tread that has gone by, less than a tenth of which got them on.
        let spins = if pulls {
            s.spun + (s.slips[1] - 10. * forward) * dt
        } else {
            0.
        };
        s.spun = spins.clamp(0., 2. * how.spun);
        let deep = pulls && (deep || (moving < how.on_below && s.spun > how.spun));
        // Whoever falls to one side has something else to do.
        let falls = (tips - s.level()).abs() > how.over * rider.tips;
        let steps = &mut s.steps;
        if !pulls {
            steps.vain = 0.;
        }
        let way = if s.stand.down || speed >= rider.stands {
            0.
        } else if input.throttle < 0. && !input.brake {
            -1.
        } else if steps.vain < how.gives_up && !falls && (deep || pulls && steps.heaves()) {
            1.
        } else {
            0.
        };
        if way != steps.way {
            // A boot that is on the ground stays there for the first push.
            let mut plants = [None; 2];
            let mut swings = [0.; 2];
            for foot in 0..2 {
                if stance::ready(s.feet[foot].out) > 0.
                    && let Some(sole) = self.feels.soles[foot]
                {
                    let mut at = add(self.position, rotate(self.orientation, sole));
                    at[1] = ground.height(at[0], at[2]);
                    plants[foot] = Some(at);
                    swings[foot] = 1.;
                }
            }
            *steps = Steps {
                way,
                lead: if s.side < 0. { -1. } else { 1. },
                plants,
                swings,
                vain: steps.vain,
                ..Steps::default()
            };
        }
        // A boot takes its load as its knee stretches, and gives it back sooner.
        let wants = f64::from(u8::from(way < 0. || steps.pushes > 0.));
        let walks = &mut self.feels.walks;
        *walks += (wants - *walks).clamp(-rider.sits_down * dt, rider.stands_up * dt);
    }

    /// Ask both legs how high they could rise and still press the
    /// ground. A tuck lowers the rider's mass relative to their hips.
    /// Treating the rise of the hips as a rise of the mass by as much
    /// again can leave both boots hanging clear of the ground.
    pub(super) fn gets_up(&self, r: &Rider, press: f64, ground: &impl Road) -> Option<(f64, f64)> {
        let s = self.stance.as_deref()?;
        if !s.steps.heaves() {
            return None;
        }
        let trunk = r.ways.trunk;
        let places = [0, 1].map(|i| {
            let side = SIDES[i];
            s.steps.plants[i]
                .or_else(|| self.foothold(r, side, ground))
                .map(|at| self.land(side, at, 0., ground))
        });
        let common = Stance::heave(
            r,
            self.mass() * self.gravity,
            self.carries(r) * self.gravity,
            1.,
        )
        .min(r.lift * self.build.body.mass * self.gravity)
        .max(press.abs());
        let ([_, up, along], _) = self.hips();
        // They bend over the bars with all of the trunk, even where their legs are too short to
        // lift the hips off the saddle. As far as those rise they also go ahead over the tank.
        let [hip, down, _] = r.fold(trunk.heaves);
        let bent = trunk.heaves - hip;
        let pose = |height: f64| {
            let ahead = if trunk.clears > 0. {
                height / trunk.clears
            } else {
                trunk.heaves
            };
            (height - down, (bent + ahead).min(trunk.heaves))
        };
        let fits = |height: f64| {
            let (rise, fore) = pose(height);
            let [hip, down, _] = r.pose(rise, fore, 1.);
            let shift = rotate(self.orientation, [0., rise + down - up, hip - along]);
            places.iter().enumerate().all(|(i, foot)| {
                let load = 0.5 * (common + SIDES[i] * press);
                foot.is_some_and(|land| land.reaches(shift, load, s, r, ground))
            })
        };
        let mut lo = 0.;
        let mut hi = r.ways.feet.off;
        // A millimetre is finer than the tread on either boot.
        while hi - lo > 0.001 {
            let mid = 0.5 * (lo + hi);
            if fits(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Some(pose(lo))
    }

    /// Set the boots of somebody who walks it. `bore` is what each has borne, and `tips` the
    /// lean that nothing holds.
    pub(super) fn step_on(
        &mut self,
        r: &Rider,
        bore: [f64; 2],
        tips: f64,
        ground: &impl Road,
        dt: f64,
    ) {
        let how = &r.ways.feet;
        let Some(mut steps) = self.stance.as_deref().map(|s| s.steps) else {
            return;
        };
        let [x, _, z] = self.forward();
        let level = unit_or([x, 0., z], Z);
        // How far each boot is ahead of its hip, and whether its leg still reaches it.
        let stretch = |foot: usize, at: Vec3| {
            let land = self.land(SIDES[foot], at, 0., ground);
            let ahead = dot(sub(at, land.hip), level) - BALL_AHEAD;
            (ahead, land.spare > 0.)
        };
        let goals = [0, 1].map(|k| self.foothold(r, SIDES[k], ground));
        let ahead = dot(self.velocity, level);
        // Where it tips to a boot that can hardly press any more as they heave, that one comes
        // down anew beside the hip.
        for (k, side) in SIDES.into_iter().enumerate() {
            let tired =
                steps.plants[k].is_some_and(|at| self.land(side, at, 0., ground).bears(1.) < 1.);
            if steps.heaves() && tired && side * tips > r.tips {
                steps.lift(k, self.position);
            }
        }
        for k in 0..2 {
            if steps.plants[k].is_none() {
                // On the way back it has time, unless it comes from its peg and the push waits for
                // it, or the other leg will not last until this boot comes down.
                let left = scale(level, ahead * how.swings * (1. - steps.swings[k]));
                let lasts = steps.plants[1 - k].is_some_and(|at| stretch(1 - k, sub(at, left)).1);
                let hurries = steps.heaves() || steps.left[k].is_none() || !lasts;
                let takes = if hurries { how.sets } else { how.swings };
                steps.swings[k] = (steps.swings[k] + dt / takes).min(1.);
                // It comes down at once where the machine falls to that side.
                let falls = SIDES[k] * tips > r.tips && steps.swings[k] * takes > how.reaches[1];
                if falls {
                    steps.plants[k] = goals[k];
                    if steps.plants[k].is_some() && !steps.heaves() {
                        steps.lead = SIDES[k];
                    }
                }
            }
        }
        if steps.heaves() {
            // Both boots beside the rear wheel, one after the other, and then one long push.
            let fresh = |k: usize, at: Option<Vec3>| {
                at.is_some_and(|at| {
                    let (ahead, reaches) = stretch(k, at);
                    reaches && ahead > -how.heaves[0] - 0.5 * r.sole
                })
            };
            if steps.pushes > 0. {
                steps.pushes += dt;
                let ends = [0, 1].into_iter().any(|k| {
                    steps.plants[k].is_none_or(|at| {
                        let (ahead, reaches) = stretch(k, at);
                        ahead < -how.heaves[1] || !reaches && steps.pushes > how.builds
                    })
                });
                if ends || steps.pushes > how.longest {
                    let gained = dot(sub(self.position, steps.from), level);
                    steps.vain = if gained < how.gains {
                        steps.vain + 1.
                    } else {
                        0.
                    };
                    // A stalled heave can leave both soles within
                    // reach of their old prints but with no leg travel
                    // left. Move the lighter boot first if a new place
                    // would give at least half a boot more stroke.
                    if steps.vain > 0. && steps.plants.iter().all(Option::is_some) {
                        let k = usize::from(bore[1] < bore[0]);
                        if let (Some(at), Some(goal)) = (steps.plants[k], goals[k])
                            && dot(sub(goal, at), level) > 0.5 * r.sole
                            && fresh(k, Some(goal))
                        {
                            steps.lift(k, self.position);
                        }
                    }
                    steps.pushes = 0.;
                }
            }
            if steps.pushes == 0. {
                for k in 0..2 {
                    if steps.plants[k].is_none() && steps.swings[k] == 1. {
                        steps.plants[k] = goals[k];
                    }
                }
                if (0..2).all(|k| fresh(k, steps.plants[k])) {
                    (steps.from, steps.pushes) = (self.position, dt);
                } else if steps.plants.iter().all(Option::is_some) {
                    // The one that bears less goes first.
                    let first = usize::from(bore[1] < bore[0]);
                    let next = if fresh(first, steps.plants[first]) {
                        1 - first
                    } else {
                        first
                    };
                    steps.lift(next, self.position);
                }
            }
        } else {
            for k in 0..2 {
                if steps.plants[k].is_none() && steps.swings[k] == 1. {
                    // As soon as the next boot stands the machine comes over to it.
                    steps.plants[k] = goals[k];
                    if steps.plants[k].is_some() {
                        steps.lead = SIDES[k];
                    }
                }
            }
            steps.pushes += dt;
            // Both push. One that its leg does not reach goes, and otherwise the one that is
            // farther behind the push, in time for the other leg to last until it stands again.
            // Where a push does not get it to move, it goes to where that leg has more of a way.
            if let [Some(left), Some(right)] = steps.plants {
                let speed = self.velocity[0].hypot(self.velocity[2]);
                let stands = [stretch(0, left), stretch(1, right)];
                let farthest = usize::from(stands[1].0 > stands[0].0);
                let last = (0..2).find(|&k| !stands[k].1).unwrap_or(farthest);
                let other = 1 - last;
                let next = add([left, right][other], scale(level, speed * how.swings));
                let gains = |goal| stands[last].0 - stretch(last, goal).0 > 0.5 * r.sole;
                let stuck =
                    speed < how.back && steps.pushes > how.builds && goals[last].is_some_and(gains);
                let goes = if stands[last].1 {
                    (stuck || !stretch(other, next).1) && bore[last] < bore[other]
                } else {
                    bore[last] < how.light.max(bore[other])
                };
                if goes {
                    steps.lift(last, self.position);
                }
            }
        }
        self.stance.as_deref_mut().expect("somebody rides").steps = steps;
    }

    /// Where that boot is now, on the ground or on its way to the next foothold.
    pub(super) fn stride_at(
        &self,
        r: &Rider,
        foot: usize,
        ground: &impl Road,
    ) -> Option<(Landing, bool)> {
        let side = SIDES[foot];
        let steps = &self.stance.as_deref()?.steps;
        if let Some(at) = steps.plants[foot] {
            return Some((self.land(side, at, 0., ground), true));
        }
        let goal = self.foothold(r, side, ground)?;
        let t = steps.swings[foot];
        let at = match steps.left[foot] {
            Some(left) if t < 1. => {
                let from = add(self.position, left);
                add(from, scale(sub(goal, from), ease(t)))
            }
            _ => goal,
        };
        // It waits just off the ground for its turn.
        let how = &r.ways.feet;
        let rise = how.lifts * (std::f64::consts::PI * t).sin() + how.waits * t;
        Some((self.land(side, at, rise, ground), false))
    }
}
