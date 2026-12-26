//! Snow thrown off a tyre: lumps of pressed snow and the powder around them.
use super::{haze::Puff, *};
use oxel_soil::{air_drag_rate, shards, snow, throw_of_dice};
use oxel_systems::math::{Vec3, cross, dot, norm};
use oxel_vehicle::Cargo;

/// Loose crystals and their clusters.
const POWDER_M: f64 = 0.0006;

/// Diameters in m of the grains around `Torn::grain` that a lug grinds off dry
/// snow. Snow that blows along the ground has 0.1 to 0.3 mm. These two have
/// 49 m² of surface per kg, near the 42 to 153 of fresh snow (Yamaguchi and
/// others 2019).
const GRAINS_M: [f64; 2] = [1e-4, 2e-4];
/// Loose snow that the air around a rolling truck lifts, in kg per metre at
/// `LIFTS_AT` m/s. It grows with the pressure of that air from the speed at
/// which its gusts move that kind of snow. No test gives the amount either. This
/// estimate is 0.4 % of what lies on the truck's way in 3 cm of fresh snow at
/// 16 m/s.
const LIFTED: f64 = 0.05;
const LIFTS_AT: f64 = 20.;
/// Friction speed of those gusts over the speed of the truck.
const GUSTS: f64 = 1. / 16.;
/// Snow denser than this has bonded and stays, kg/m³.
const BONDED: f64 = 350.;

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
fn torn(r: &Cargo) -> snow::Torn {
    kind(r).torn(norm(r.velocity))
}

impl Debris {
    /// Grind part of a throw to grains that hang in the air. Returns the rest.
    pub(super) fn grind(&mut self, origin: Location, mut r: Cargo, burst: f64) -> Cargo {
        let share = (burst * torn(&r).dust).min(0.8);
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
            .blown(kg / length.max(0.02), roost::LUG_M * width);
            self.powder(puff, kg, r.snow_temperature);
        }
        r
    }

    pub(super) fn powder(&mut self, puff: Puff, kg: f64, celsius: f64) {
        self.aloft.hazed_kg[1] += kg;
        for diameter in GRAINS_M {
            let part = kg / GRAINS_M.len() as f64;
            let (id, snow) = (self.number(), [part, part * celsius]);
            let puff = Puff {
                id,
                diameter,
                density: 917.,
                snow,
                ..puff
            };
            self.haze.add(puff, self.emission_offset);
        }
    }

    /// Loose snow beside a rolling tyre that its gust lifts.
    pub(super) fn powder_from(
        &mut self,
        map: &mut Atlas,
        dt: f64,
        at: Location,
        speed: f64,
        burst: f64,
        puff: Puff,
    ) {
        let Some((t, i)) = map.index(at.cell) else {
            return;
        };
        let tile = &mut map.patches[t];
        let stock = 1000. * tile.area() * tile.data[i].env.snow_swe;
        let cell = &mut tile.data[i];
        let kind = cell.env.snow(map.now);
        let loose = (2. - 2. * cell.density() / BONDED).clamp(0., 1.);
        let above = (speed * speed - (kind.drifts_at() / GUSTS).powi(2)).max(0.);
        let per_m = 0.25 * LIFTED * above / LIFTS_AT.powi(2);
        let kg = (burst * per_m * speed * dt * loose * kind.dry()).min(0.2 * stock);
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
        self.powder(puff, kg, kind.temperature);
    }
}

/// One lump, or many equal ones that share a path.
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
        let whole = torn(&r);
        let slab = match whole.clings {
            true => volume.cbrt(),
            false => slab,
        };
        let whole = if r.source_omega == 0. {
            slab
        } else {
            whole.lump
        };
        let strip = scale(r.source_axle, width);
        let arc = scale(r.source_tangent, length);
        let turn = |at: Vec3| scale(cross(r.source_axle, at), r.source_omega);
        let first = out.len();
        let mut lean = [0.; 3];
        for (k, s) in shards(volume, whole.min(slab).max(POWDER_M), POWDER_M)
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
    pub(super) fn crumbs(origin: Location, r: Cargo, id: u32, birth: f64, scatter: f64) -> Self {
        let volume = r.snow_kg / r.snow_density.clamp(50., 917.);
        let [length, width] = r.source_extent;
        Self {
            origin,
            start: r.point,
            tag: Tag {
                id,
                age: 0.,
                birth,
                rides: Ride::default(),
                free: Vacuum::new(r.point, r.velocity),
            },
            radius: 0.5 * POWDER_M,
            count: volume / (std::f64::consts::PI / 6. * POWDER_M.powi(3)),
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
        let off = f.count != 1. && f.tag.rides.on(struck, flight);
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
