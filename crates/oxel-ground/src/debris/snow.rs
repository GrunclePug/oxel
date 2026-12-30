//! Snow thrown off a tyre: lumps of pressed snow and the powder around them.
use super::{haze::Puff, *};
use oxel_soil::{air_drag_rate, shards_with, snow, throw_of_dice};
use oxel_systems::math::{Vec3, cross, dot, norm};
use oxel_vehicle::Cargo;

/// How snow comes apart in the air, and how much of it a rolling truck lifts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnowDebrisParams {
    /// Diameter in m of the smallest pieces of dry snow that fly one by one: loose
    /// crystals and their clusters.
    pub powder_m: f64,
    /// The same for snow that clings together. Its grains stick to the lumps, and what
    /// comes off them are crumbs. An estimate.
    pub crumbs_m: f64,
    /// Diameters in m of the grains around `Torn::grain` that a lug grinds off dry
    /// snow. Snow that blows along the ground has 0.1 to 0.3 mm.
    pub grains_m: [f64; 2],
    /// Density in kg/m³ of such a grain with the air between its branches. Broken
    /// crystals fall at 0.1 to 0.3 m/s (Mellor 1965, Pomeroy and Male 1992), which balls
    /// of ice of this size do two to five times as fast.
    pub grain_density: f64,
    /// How much more of a throw ends as single grains than `Torn::dust` says, and the
    /// largest share of it. Nobody weighed the smoke behind a tyre.
    pub smokes: f64,
    pub smokes_most: f64,
    /// Loose snow that the air around a rolling truck lifts, in kg per metre at
    /// `lifts_at` m/s. It grows with the pressure of that air from the speed at
    /// which its gusts move that kind of snow. No test gives the amount either. This
    /// estimate is 0.4 % of what lies on the truck's way in 3 cm of fresh snow at
    /// 16 m/s.
    pub lifted: f64,
    pub lifts_at: f64,
    /// It is the same share of deeper snow, which the tyres plough through, from the
    /// first of these depths in m up to the second. That one is an estimate too: with
    /// 25 cm a third of the powder of an 8 s drive still hung in the air after 400 s.
    pub ploughs_m: [f64; 2],
    /// Friction speed of those gusts over the speed of the truck, and the share of
    /// tyre slip speed that acts like a full-width chassis wake.
    pub gusts: f64,
    pub slip_gust: f64,
    /// Share of the speed of such a tread that stirs the air behind the tyre.
    pub stirs: f64,
    /// Snow denser than this has bonded and stays, kg/m³.
    pub bonded: f64,
    /// Share of the snow in a cell that may leave it at once.
    pub gives: f64,
}
impl SnowDebrisParams {
    const FITTED: Self = Self {
        powder_m: 0.0006,
        crumbs_m: 0.004,
        grains_m: [1.4e-4, 1.8e-4],
        grain_density: 420.,
        smokes: 0.65,
        smokes_most: 0.55,
        lifted: 0.015,
        lifts_at: 20.,
        ploughs_m: [0.03, 0.048],
        gusts: 1. / 16.,
        slip_gust: 0.45,
        stirs: 0.08,
        bonded: 350.,
        gives: 0.2,
    };
    /// Smallest pieces of snow that is so `dry` to the touch, m.
    fn finest(&self, dry: f64) -> f64 {
        self.crumbs_m + dry * (self.powder_m - self.crumbs_m)
    }
    /// kg in a second that one tyre lifts off snow on which nothing holds. It goes at
    /// `speed` m/s, its tread turns at `tread` and slips at `slip`, and the snow is
    /// `depth` m deep and drifts from a friction speed of `drifts_at` m/s.
    fn lifts(&self, [speed, tread, slip]: [f64; 3], depth: f64, drifts_at: f64) -> f64 {
        // The tyre jet is narrower than the chassis wake, so slip contributes a
        // fraction of the full-body gust energy.
        let jet = self.slip_gust * slip;
        let gusts = speed * speed + jet * jet;
        let above = (gusts - (drifts_at / self.gusts).powi(2)).max(0.);
        let [thin, most] = self.ploughs_m;
        let deep = (depth / thin).clamp(1., most / thin);
        // A quarter for each tyre, for each metre of snow that its tread works on.
        0.25 * self.lifted * above / self.lifts_at.powi(2) * deep * tread
    }
}
impl Default for SnowDebrisParams {
    fn default() -> Self {
        Self::FITTED
    }
}
const LAW: SnowDebrisParams = SnowDebrisParams::FITTED;

/// The snow of a throw as it was on the ground.
pub(super) fn kind(r: &Cargo) -> snow::Snow {
    snow::Snow {
        depth: 1.,
        swe: 0.001 * r.snow_density.clamp(50., snow::ICE),
        temperature: r.snow_temperature,
        bond: r.snow_bond,
        grain: r.snow_grain,
        ..Default::default()
    }
}
/// What tearing it out at the speed at which it flies made of this snow.
fn torn(r: &Cargo, soil: &oxel_soil::SoilParams) -> snow::Torn {
    kind(r).torn_with(norm(r.velocity), &soil.snow_loft, &soil.snow_bonds)
}

impl Debris {
    /// Grind part of a throw to grains that hang in the air. Returns the rest.
    pub(super) fn grind(&mut self, origin: Location, mut r: Cargo, burst: f64) -> Cargo {
        let share = (burst * LAW.smokes * torn(&r, &self.soil).dust).min(LAW.smokes_most);
        let kg = share * r.snow_kg;
        if kg > 0. {
            r.snow_kg -= kg;
            let [length, width] = r.source_extent;
            let wake = self.wake(r.wheel);
            let puff = Puff {
                stir: wake.speed,
                ride: wake.ride(),
                ..Puff::new(origin, r.point, r.velocity, 0)
            }
            .blown(kg / length.max(0.02), self.roost.lug_m * width);
            self.powder(puff, kg, r.snow_temperature);
        }
        r
    }

    pub(super) fn powder(&mut self, puff: Puff, kg: f64, celsius: f64) {
        self.aloft.hazed_kg[1] += kg;
        for diameter in LAW.grains_m {
            let part = kg / LAW.grains_m.len() as f64;
            let (id, snow) = (self.number(), [part, part * celsius]);
            let puff = Puff {
                id,
                diameter,
                density: LAW.grain_density,
                snow,
                ..puff
            };
            self.haze.add(puff, self.emission_offset);
        }
    }

    /// Loose snow beside a tyre that its gust lifts. The speeds are those of the wheel,
    /// of its tread around it and of the slip between tread and ground, in m/s.
    pub(super) fn powder_from(
        &mut self,
        map: &mut Atlas,
        dt: f64,
        at: Location,
        [speed, tread, slip]: [f64; 3],
        burst: f64,
        puff: Puff,
    ) {
        let Some((t, i)) = map.index(at.cell) else {
            return;
        };
        let tile = &mut map.patches[t];
        let stock = 1000. * tile.area() * tile.data[i].env.snow_swe;
        let cell = &mut tile.data[i];
        let kind = cell
            .env
            .snow_with(map.now, &self.soil.snow_age, &self.soil.snow_bonds);
        let loose = (2. - 2. * cell.density() / LAW.bonded).clamp(0., 1.);
        let drifts = kind.drifts_at_with(&self.soil.snow_loft, &self.soil.snow_bonds);
        let lifts = LAW.lifts([speed, tread, slip], kind.depth, drifts);
        let kg = (burst * lifts * dt * loose * kind.dry_with(&self.soil.snow_loft))
            .min(LAW.gives * stock);
        if kg <= roost::TRACE * dt {
            return;
        }
        let keep = 1. - kg / stock;
        let e = &mut cell.env;
        for v in [&mut e.snow_swe, &mut e.snow_depth, &mut e.snow_pressed_m] {
            *v *= keep;
        }
        cell.sync();
        tile.strew(map.serial, i);
        let puff = Puff {
            stir: puff.stir.hypot(LAW.stirs * slip),
            ..puff
        };
        self.powder(puff, kg, kind.temperature);
    }
}

/// One lump, or many equal ones that share a path.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Flakes {
    origin: Location,
    pub cargo: Cargo,
    start: Vec3,
    tag: Tag,
    radius: f64,
    count: f64,
    pose: [f64; 4],
    spin: Vec3,
    strip: Vec3,
    arc: Vec3,
    /// How fast the turning tyre draws `arc` out, in m/s.
    drawn: Vec3,
    scatter: [f64; 2],
}

impl Flakes {
    /// Break what one lug sheds. Mass and linear momentum stay those of `r`.
    pub fn shatter(
        origin: Location,
        r: Cargo,
        id: u32,
        birth: f64,
        leaves: Leaves,
        soil: &oxel_soil::SoilParams,
        out: &mut Vec<Self>,
    ) {
        if r.snow_kg <= 0. {
            return;
        }
        let density = r.snow_density.clamp(50., 917.);
        let volume = r.snow_kg / density;
        let [length, width] = r.source_extent;
        let slab = if r.source_area > 0. && length > 0. && width > 0. {
            length.min(width).min(2. * volume / r.source_area)
        } else {
            volume.cbrt()
        };
        // A block that nothing turned was thrown whole, and balls are thicker than
        // the film they came from.
        let whole = torn(&r, soil);
        let slab = match whole.clings {
            true => volume.cbrt(),
            false => slab,
        };
        let whole = if r.source_omega == 0. {
            slab
        } else {
            whole.lump
        };
        let finest = LAW.finest(kind(&r).dry_with(&soil.snow_loft));
        let strip = scale(r.source_axle, width);
        let arc = scale(r.source_tangent, length);
        let turn = |at: Vec3| scale(cross(r.source_axle, at), r.source_omega);
        let first = out.len();
        let mut lean = [0.; 3];
        for (k, s) in shards_with(volume, whole.min(slab).max(finest), finest, &soil.breakup)
            .into_iter()
            .enumerate()
        {
            if s.share <= 0. {
                continue;
            }
            // Far apart, or lumps of a later lug would get the same number.
            let key = id
                .wrapping_mul(0x9e37_79b9)
                .wrapping_add((k as u32).wrapping_mul(0x85eb_ca6b));
            let alone = s.count == 1.;
            let [a, b] = [0, 1].map(|j| {
                if alone {
                    0.5 * throw_of_dice(key, j)
                } else {
                    0.
                }
            });
            let (b, (late, hub)) = match leaves.over > 0. {
                true => (0., leaves.late(b)),
                false => (b, (0., [0.; 3])),
            };
            let at = add(scale(strip, a), scale(arc, b));
            lean = add(lean, scale(at, s.share));
            let pose: [f64; 4] = std::array::from_fn(|j| throw_of_dice(key, 2 + j as u32));
            let size = pose.iter().map(|q| q * q).sum::<f64>().sqrt().max(1e-3);
            out.push(Self {
                origin,
                cargo: Cargo {
                    snow_kg: r.snow_kg * s.share,
                    velocity: add(r.velocity, turn(at)),
                    point: add(add(r.point, at), hub),
                    ..r
                },
                start: r.point,
                tag: Tag {
                    id: key,
                    age: 0.,
                    birth: birth + late,
                    rides: Ride::default(),
                    free: Vacuum::new(add(r.point, at), add(r.velocity, turn(at))),
                    spent: false,
                },
                radius: 0.5 * s.diameter,
                count: s.count,
                pose: pose.map(|q| q / size),
                spin: scale(r.source_axle, r.source_omega),
                strip: if alone { [0.; 3] } else { strip },
                arc: if alone { [0.; 3] } else { arc },
                drawn: if alone { [0.; 3] } else { turn(arc) },
                scatter: if alone {
                    [0.; 2]
                } else {
                    [0.08 * norm(r.velocity), 0.]
                },
            });
        }
        for f in &mut out[first..] {
            f.cargo.point = sub(f.cargo.point, lean);
            f.cargo.velocity = sub(f.cargo.velocity, turn(lean));
            f.tag.free = Vacuum::new(f.cargo.point, f.cargo.velocity);
        }
    }

    /// Clusters of crystals that something took off the ground one by one. They
    /// leave together over the whole patch of `r`.
    pub(super) fn crumbs(
        origin: Location,
        r: Cargo,
        id: u32,
        birth: f64,
        scatter: f64,
        loft: &snow::SnowLoftParams,
    ) -> Self {
        let volume = r.snow_kg / r.snow_density.clamp(50., 917.);
        let [length, width] = r.source_extent;
        let size = LAW.finest(kind(&r).dry_with(loft));
        Self {
            origin,
            start: r.point,
            tag: Tag {
                id,
                age: 0.,
                birth,
                rides: Ride::default(),
                free: Vacuum::new(r.point, r.velocity),
                spent: false,
            },
            radius: 0.5 * size,
            count: volume / (std::f64::consts::PI / 6. * size.powi(3)),
            pose: [0., 0., 0., 1.],
            spin: [0.; 3],
            strip: scale(r.source_axle, width),
            arc: scale(r.source_tangent, length),
            drawn: [0.; 3],
            scatter: [scatter, 0.],
            cargo: r,
        }
    }

    fn advance(&mut self, dt: f64, air: &Air) {
        let c = &mut self.cargo;
        // Drag knows only the speed against the air.
        let wind = air.at(self.origin, c.point);
        self.tag.free.fall(dt, wind);
        c.velocity = sub(c.velocity, wind);
        // Drag on one lump, frozen over a step short against its response.
        let density = c.snow_density.clamp(50., 917.);
        let mut left = dt;
        while left > 1e-9 {
            let rate = air_drag_rate(norm(c.velocity), self.radius, density);
            let h = left.min(0.2 / rate.max(1e-9));
            let keep = (-rate * h).exp();
            let glide = if rate * h > 1e-6 {
                (1. - keep) / rate
            } else {
                h
            };
            c.point = add(c.point, scale(c.velocity, glide));
            c.velocity = scale(c.velocity, keep);
            let sink = G * glide;
            c.point[1] -= if rate * h > 1e-4 {
                G * (h - glide) / rate
            } else {
                0.5 * G * h * h
            };
            c.velocity[1] -= sink;
            self.arc = add(self.arc, scale(self.drawn, glide));
            self.drawn = scale(self.drawn, keep);
            self.scatter[1] += self.scatter[0] * glide;
            self.scatter[0] *= keep;
            left -= h;
        }
        c.velocity = add(c.velocity, wind);
        c.point = add(c.point, scale(wind, dt));
        let w = scale(self.spin, 0.5 * dt);
        let [x, y, z, q] = self.pose;
        let v = [x, y, z];
        let r = add(add(v, scale(w, q)), cross(w, v));
        let t = q - dot(w, v);
        let n = (dot(r, r) + t * t).sqrt();
        self.pose = [r[0] / n, r[1] / n, r[2] / n, t / n];
    }

    /// How far it is from a place, m.
    pub(super) fn off(&self, place: Location) -> f64 {
        norm(sub(place.relative_to(self.origin), self.cargo.point))
    }
    /// What a coat could take of it.
    pub(super) fn offers(&self, dt: f64) -> stuck::Thrown {
        stuck::Thrown {
            at: self.origin.translated(self.cargo.point),
            velocity: self.cargo.velocity,
            wide: stuck::wide([self.strip, self.arc], self.scatter[1]),
            piece: 2. * self.radius,
            mineral_kg: [0.; 4],
            moisture: 0.,
            snow_kg: self.cargo.snow_kg,
            dt,
            flies: self.tag.rides.0 <= 0.,
        }
    }

    pub(super) fn picture(&self, position: Location) -> Particle {
        Particle {
            position,
            velocity: self.cargo.velocity,
            orientation: self.pose,
            angular_velocity: self.spin,
            drift: single(self.tag.free.drift(self.cargo.point)),
            radius: (self.radius * self.count.cbrt()) as f32,
            solid_radius: self.radius as f32,
            solid_count: self.count as f32,
            strip: single(self.strip),
            arc: single(self.arc),
            scatter: self.scatter[1] as f32,
            material: crate::Material::Snow,
            id: self.tag.id,
            age_s: self.tag.age as f32,
            ..Default::default()
        }
    }
}

/// Fly every lump and lay the ones that land back into the snow cover.
#[expect(
    clippy::too_many_arguments,
    reason = "each one is a different part of the world, and they are lent apart"
)]
pub(super) fn fly(
    flakes: &mut Vec<Flakes>,
    map: &mut Atlas,
    dt: f64,
    air: &Air,
    shell: &Shell,
    sweep: &Sweep,
    reactions: &mut Reactions,
    particles: &mut Vec<Particle>,
    tails: &mut Vec<Tail>,
    laid: &mut Vec<Laid>,
) {
    flakes.retain_mut(|f| {
        let flight = (dt - std::mem::take(&mut f.tag.birth)).max(0.);
        f.tag.age += flight;
        let previous = f.cargo.point;
        f.advance(flight, air);
        let r = &mut f.cargo;
        let struck = sweep.constrain(
            shell,
            f.origin,
            previous,
            &mut r.point,
            &mut r.velocity,
            r.snow_kg,
            f.radius,
            0.,
            flight,
            reactions,
            |_, _| false,
        );
        if struck {
            f.tag.free = Vacuum::new(r.point, r.velocity);
        }
        if f.count > 1. {
            let mut crowd = Crowd {
                sides: [f.strip, f.arc],
                scatter: f.scatter[1],
            };
            if let Some(by) = shell.confine(f.origin, r.point, &mut crowd) {
                r.point = add(r.point, by);
                f.tag.free = f.tag.free.beside(by);
                [f.strip, f.arc] = crowd.sides;
                (f.scatter[1], f.drawn) = (crowd.scatter, [0.; 3]);
            }
        }
        let p = f.origin.translated(f.cargo.point);
        let pace = scale(sub(f.cargo.point, previous), 1. / dt.max(flight));
        let off = f.tag.rides.on(struck, flight);
        let hit = off
            || f.cargo.velocity[1] <= 0.
                && landing(map, p, f.cargo.point[1] - f.radius, false).is_some();
        let seen = Particle {
            pace: single(pace),
            ..f.picture(p)
        };
        if !hit {
            particles.push(seen);
            return true;
        }
        if f.count != 1. {
            tails.extend(Tail::of(seen));
        } else {
            laid.push(Laid::new(seen));
        }
        if off {
            // The air takes the speed of the truck from it as it falls.
            f.cargo.velocity = [0.; 3];
        }
        let start = f.origin.translated(f.start);
        let sides = [f.strip, f.arc];
        blown::drift(&f.cargo, sides, f.scatter[1], f.tag.id, p, start, map);
        false
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Domain, Geology};

    const DT: f64 = 1. / 60.;
    struct Snowfield {
        depth: f64,
        celsius: f64,
    }
    impl Geology for Snowfield {
        fn column(&self, _: [i128; 2]) -> Column {
            Column {
                snow_depth: self.depth,
                snow_density: 100.,
                ..Column::default()
            }
        }
        fn temperature(&self) -> f64 {
            self.celsius
        }
    }
    /// kg/s that a tyre lifts, by the speeds of the wheel, its tread and the slip.
    fn lifted(depth: f64, celsius: f64, speeds: [f64; 3]) -> f64 {
        let mut w = Domain::new_empty(Snowfield { depth, celsius });
        w.set_weather(0., celsius, false);
        w.step_empty(DT, Location::ZERO);
        let ice = |w: &Domain| {
            let all = w.inventory();
            1000. * (all.snow_swe_m3 + all.airborne_snow_m3)
        };
        let before = ice(&w);
        let b = &mut w.bed;
        let at = Location::new(0.07, 0., 0.07);
        let puff = Puff::new(Location::ZERO, [0.07, depth, 0.07], [0., 0., -1.], 1);
        b.debris.powder_from(&mut b.map, DT, at, speeds, 1., puff);
        let kg = b.debris.haze.snow_kg();
        assert!((ice(&w) - before).abs() < 1e-9, "{} kg", ice(&w) - before);
        kg / DT
    }

    /// Tyres that spun at 14 m/s under a truck at 4.5 m/s lifted nothing at all.
    #[test]
    fn a_tyre_that_spins_raises_powder_at_a_slow_speed() {
        let spins = lifted(0.3, -8., [4.5, 14., 9.5]);
        assert!((0.002..0.5).contains(&spins), "{spins} kg/s");
        assert_eq!(lifted(0.3, -8., [0.; 3]), 0.);
        assert_eq!(lifted(0.3, -8., [2., 2., 0.]), 0.);
        let faster = lifted(0.3, -8., [4.5, 18., 13.5]);
        assert!(faster > spins, "{faster} kg/s after {spins}");
    }

    #[test]
    fn deep_powder_flies_and_wet_snow_does_not() {
        let [thin, deep] = [0.03, 0.3].map(|depth| lifted(depth, -8., [9., 9.5, 0.5]));
        assert!(thin > 0. && deep > 1.5 * thin, "{deep} kg/s after {thin}");
        assert_eq!(lifted(0.3, 0., [9., 14., 5.]), 0.);
    }

    #[test]
    fn powder_hangs_and_wet_snow_flies_in_lumps() {
        let thrown = |celsius: f64| {
            let mut debris = Debris::default();
            debris.shed_snow(
                Location::ZERO,
                Cargo {
                    snow_kg: 0.2,
                    snow_density: 150.,
                    snow_temperature: celsius,
                    velocity: [0., 5., -10.],
                    source_area: 0.02,
                    source_extent: [0.1, 0.2],
                    source_axle: [1., 0., 0.],
                    source_tangent: [0., 1., 0.],
                    source_omega: 27.,
                    ..Cargo::default()
                },
            );
            assert!((1000. * debris.airborne_snow() - 0.2).abs() < 1e-12);
            let finest = debris.flakes.iter().map(|f| f.radius);
            (
                debris.haze.snow_kg(),
                2. * finest.fold(f64::INFINITY, f64::min),
            )
        };
        let [(dry, crystals), (wet, crumbs)] = [-10., 0.].map(thrown);
        assert!(
            dry > 0.003 && wet == 0.,
            "{dry} and {wet} kg hang in the air"
        );
        assert!(
            crystals < 1e-3 && crumbs >= 0.004,
            "{crystals} and {crumbs} m"
        );
    }

    /// Broken crystals fall at 0.1 to 0.3 m/s (Mellor 1965, Pomeroy and Male 1992).
    #[test]
    fn powder_falls_as_slowly_as_broken_crystals() {
        for d in SnowDebrisParams::default().grains_m {
            // Where the drag of `Puff::drift` holds the weight.
            let mut fall = 0.1;
            for _ in 0..50 {
                let re = haze::AIR * fall * d / 1.81e-5;
                let rate = 18. * 1.81e-5 / (LAW.grain_density * d * d);
                fall = G / (rate * (1. + 0.15 * re.powf(0.687)));
            }
            assert!((0.05..0.31).contains(&fall), "{d} m falls at {fall} m/s");
        }
    }
}
