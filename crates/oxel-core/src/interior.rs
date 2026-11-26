//! Interior spaces: rooms with their own light and air, entered through
//! doorways (SPEC 5.22).
//!
//! An [`InteriorSpace`] is a box of realm space (the inside of a building's
//! walls) with an [`EnvironmentOverride`]: indoor ambient light, indoor fog,
//! no sky, and a scale on the light seen inside. Across each of its
//! [`Doorway`]s the environment changes smoothly over `blend` metres either
//! side of the threshold; everywhere else the walls separate inside from
//! out, so the change is a step nobody sees.
//!
//! [`Indoors::at`] finds how far inside a point is; [`Indoors::environment`]
//! mixes the outdoor environment with the interior's. The game evaluates it
//! at the camera each tick and puts the result in its snapshot, so the
//! renderer only ever sees an ordinary [`Environment`].

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::save::Registry;
use crate::sim::{EntityKey, Sim};
use crate::snapshot::{Environment, Fog, Sky};

/// Fog distance, in metres, standing for "no fog" where fog fades in or out
/// on one side of a doorway only.
const FAR_FOG: f32 = 1e4;

/// Registers [`InteriorSpace`] with a save registry, as `"InteriorSpace"`.
pub fn register(registry: &mut Registry) {
    registry.component::<InteriorSpace>("InteriorSpace");
}

/// Fog inside: linear colour, and where it starts and is full, in metres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndoorFog {
    /// Linear RGB colour.
    pub color: [f32; 3],
    /// Distance where it starts.
    pub start: f32,
    /// Distance where it is full.
    pub end: f32,
}

impl From<IndoorFog> for Fog {
    fn from(f: IndoorFog) -> Self {
        Self {
            color: f.color,
            start: f.start,
            end: f.end,
        }
    }
}

/// An interior's own environment. Indoors there is never a sky: the sun,
/// moon and sky light are off (`Environment::sky` is `None`), and the room's
/// ambient and lamps light it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentOverride {
    /// Linear RGB ambient light.
    pub ambient: [f32; 3],
    /// Indoor fog, if any.
    pub fog: Option<IndoorFog>,
    /// Scale on the light seen inside, 1 for none. The snapshot carries no
    /// exposure, so it multiplies the light itself: the ambient and fog
    /// colour here, and the game's point lights through [`Indoors::light`].
    pub exposure: f32,
}

/// An opening into an interior that the environment changes across.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Doorway {
    /// Door sealing this opening; absent for an open arch. A missing linked
    /// entity is treated as closed. Openness is derived from the saved door.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub door: Option<EntityKey>,
    /// The middle of the threshold on the floor, in the plane of the wall.
    pub center: DVec3,
    /// Horizontal unit vector pointing into the interior.
    pub inward: DVec3,
    /// Half the opening's width.
    pub half_width: f64,
    /// The opening's height.
    pub height: f64,
}

/// A room with its own environment: the box from `min` to `max` (the inside
/// of its walls) and the doorways into it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InteriorSpace {
    /// The game's name for it.
    pub name: String,
    /// The corner with the lowest x, y and z.
    pub min: DVec3,
    /// The corner with the highest x, y and z.
    pub max: DVec3,
    /// Optional local-to-world frame `(origin, rotation)` for non-cardinal rooms.
    /// When `Some`, `min` and `max` are local bounds around `origin` rotated by `rotation`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<(DVec3, DQuat)>,
    /// Its doorways.
    pub doorways: Vec<Doorway>,
    /// Metres either side of a doorway's threshold over which the
    /// environment changes, more than 0.
    pub blend: f64,
    /// The environment inside.
    pub environment: EnvironmentOverride,
}

impl InteriorSpace {
    /// Whether `p` is inside the box, edges included.
    pub fn contains(&self, p: DVec3) -> bool {
        let local = match self.frame {
            Some((origin, rot)) => rot.inverse() * (p - origin),
            None => p,
        };
        local.cmpge(self.min).all() && local.cmple(self.max).all()
    }

    /// How far inside `p` is, 0 outside to 1 inside. Away from the doorways
    /// it is 1 in the box and 0 out of it. Across a doorway it eases (a
    /// smoothstep) from 0 at `blend` outside the threshold through 0.5 on it
    /// to 1 at `blend` inside, and beside the opening it eases back to the
    /// box's value over another `blend`, so it never jumps where it can be
    /// seen. Where two doorways' bands overlap, the first one's counts.
    /// The door-aware query mixes each band in by its door's eased
    /// openness, over what the later bands give, so a closing door's band
    /// fades out smoothly and a closed one leaves the others visible.
    /// This geometric query treats all doors as open; use [`Indoors::at`]
    /// to include their current simulation state.
    pub fn weight(&self, p: DVec3) -> f64 {
        self.weight_with(p, |_| 1.0)
    }

    fn weight_with(&self, p: DVec3, openness: impl Fn(EntityKey) -> f64) -> f64 {
        let base = if self.contains(p) { 1.0 } else { 0.0 };
        let blend = self.blend.max(1e-6);
        // Each band's value and its door's openness, in doorway order.
        let mut bands = Vec::new();
        for d in &self.doorways {
            let off = p - d.center;
            let along = off.dot(d.inward);
            if along.abs() > blend || off.y < -blend || off.y > d.height + blend {
                continue;
            }
            let side = DVec3::new(-d.inward.z, 0.0, d.inward.x);
            let beside = off.dot(side).abs() - d.half_width;
            if beside > blend {
                continue;
            }
            let through = smoothstep((along + blend) / (2.0 * blend));
            let near = 1.0 - smoothstep(beside / blend);
            let open = d.door.map_or(1.0, &openness);
            bands.push((base + (through - base) * near, open));
        }
        // Earlier bands take precedence: each mixes over the later ones by
        // its openness, so a fully open first band is all that counts and a
        // shut one counts for nothing.
        bands
            .iter()
            .rev()
            .fold(base, |under, &(value, open)| under + (value - under) * open)
    }
}

/// `3t² - 2t³` of `t` clamped to 0..1.
fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where a point is with respect to the interiors: the one it is most
/// inside, and how far.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Indoors {
    /// The interior, if the point is in one or near one's doorway.
    pub interior: Option<EntityKey>,
    /// How far inside, 0 to 1: the door-aware weight from [`Indoors::at`],
    /// which equals [`InteriorSpace::weight`] only where every linked door is
    /// fully open.
    pub weight: f64,
    /// The interior's environment.
    #[serde(skip)]
    pub environment: Option<EnvironmentOverride>,
}

impl Indoors {
    /// Where `p` is among the interiors of `sim`: the one with the greatest
    /// weight there, the lowest key on a tie; nowhere when every weight is 0.
    pub fn at(sim: &Sim, p: DVec3) -> Self {
        let mut query = sim.world.query::<(&EntityKey, &InteriorSpace)>();
        let mut best = Self::default();
        for (&key, space) in query.iter() {
            let w = space.weight_with(p, |key| {
                sim.entity(key)
                    .and_then(|e| sim.world.get::<&crate::door::Door>(e).ok())
                    .map_or(0.0, |door| smoothstep(door.open))
            });
            if w > best.weight
                || (w == best.weight && w > 0.0 && best.interior.is_none_or(|b| key < b))
            {
                best = Self {
                    interior: Some(key),
                    weight: w,
                    environment: Some(space.environment),
                };
            }
        }
        best
    }

    /// Whether the point is past the threshold: more than halfway in.
    pub fn inside(&self) -> bool {
        self.weight >= 0.5
    }

    /// `outdoor` mixed with the interior's environment across the doorway
    /// band, continuously everywhere. Over the outer half (weight 0 to the
    /// threshold at 0.5) the ambient moves linearly to the interior's, with
    /// its exposure on its side. Over the inner half (0.5 to 1, eased) the
    /// sky's light fades out through `Sky::daylight`, which also moves the
    /// renderer's exposure from the sky's to the look's, and the fog moves
    /// to the interior's (colour linearly, distances by their reciprocals,
    /// from far off where only one side has fog). The sky is dropped only at
    /// weight 1, where its daylight is already 0. At weight 0 this is
    /// `outdoor` exactly, and at 1 the interior's.
    pub fn environment(&self, outdoor: &Environment) -> Environment {
        let Some(inside) = self.environment.filter(|_| self.weight > 0.0) else {
            return *outdoor;
        };
        let indoor_fog = inside.fog.map(|f| {
            let mut f = Fog::from(f);
            f.color = f.color.map(|c| c * inside.exposure);
            f
        });
        let indoor_ambient = inside.ambient.map(|c| c * inside.exposure);
        if self.weight >= 1.0 {
            return Environment {
                ambient: indoor_ambient,
                fog: indoor_fog,
                weather: outdoor.weather,
                sky: None,
            };
        }
        let f = (2.0 * self.weight).min(1.0) as f32;
        let ambient = std::array::from_fn(|i| {
            outdoor.ambient[i] + (indoor_ambient[i] - outdoor.ambient[i]) * f
        });
        // The inner half's share, eased so the fade starts and ends gently.
        let g = smoothstep(2.0 * self.weight - 1.0) as f32;
        let mix = |a: f32, b: f32| a + (b - a) * g;
        // By reciprocals, so the fog closes in steadily rather than all at
        // once near the end.
        let recip = |x: f32, y: f32| 1.0 / mix(1.0 / x.max(1e-3), 1.0 / y.max(1e-3));
        let fog = match (outdoor.fog, indoor_fog) {
            _ if g <= 0.0 => outdoor.fog,
            (Some(a), Some(b)) => Some(Fog {
                color: std::array::from_fn(|i| mix(a.color[i], b.color[i])),
                start: recip(a.start, b.start),
                end: recip(a.end, b.end),
            }),
            (None, Some(b)) => Some(Fog {
                color: b.color,
                start: recip(FAR_FOG, b.start),
                end: recip(FAR_FOG, b.end),
            }),
            (Some(a), None) => Some(Fog {
                color: a.color,
                start: recip(a.start, FAR_FOG),
                end: recip(a.end, FAR_FOG),
            }),
            (None, None) => None,
        };
        Environment {
            ambient,
            fog,
            weather: outdoor.weather,
            sky: outdoor.sky.map(|s| Sky {
                daylight: s.daylight * (1.0 - g),
                ..s
            }),
        }
    }

    /// The factor for the game's point lights: the interior's exposure,
    /// eased in as [`Indoors::environment`] mixes (whole from the
    /// threshold on), 1 outdoors.
    pub fn light(&self) -> f32 {
        match self.environment {
            Some(e) if self.weight > 0.0 => {
                1.0 + (e.exposure - 1.0) * (2.0 * self.weight).min(1.0) as f32
            }
            _ => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linked_door_seals_and_eases_the_original_band() {
        use crate::door::{Door, Hinge};
        let mut sim = Sim::new(0);
        let (entity, key) = sim.spawn((Door::new(
            Hinge {
                pos: DVec3::ZERO,
                yaw: 0.0,
                swing: 90.0,
            },
            DVec3::new(1.2, 2.1, 0.08),
        ),));
        let mut room = house();
        room.doorways[0].door = Some(key);
        sim.spawn((room.clone(),));
        // Original smoothstep samples, recorded from the pre-change formula:
        // along -1, -0.5, 0, 0.5, 1 with blend 1.
        for (z, original) in [
            (6.2, 0.0),
            (5.7, 0.15625),
            (5.2, 0.5),
            (4.7, 0.84375),
            (4.2, 1.0),
        ] {
            let p = DVec3::new(3.0, 1.0, z);
            let base = if room.contains(p) { 1.0 } else { 0.0 };
            assert_eq!(Indoors::at(&sim, p).weight, base);
            assert!((house().weight(p) - original).abs() < 1e-12);
            sim.world.get::<&mut Door>(entity).unwrap().toggle();
            let mut last = base;
            let mut last_open = 0.0;
            for _ in 0..30 {
                let open = {
                    let mut door = sim.world.get::<&mut Door>(entity).unwrap();
                    door.step();
                    door.angle() / 90.0
                };
                let weight = Indoors::at(&sim, p).weight;
                assert!(
                    (weight - last).abs() <= (original - base).abs() * (open - last_open) + 1e-12
                );
                assert!((weight - base).abs() + 1e-12 >= (last - base).abs());
                last = weight;
                last_open = open;
            }
            assert!((last - original).abs() < 1e-12);
            *sim.world.get::<&mut Door>(entity).unwrap() = Door::new(
                Hinge {
                    pos: DVec3::ZERO,
                    yaw: 0.0,
                    swing: 90.0,
                },
                DVec3::new(1.2, 2.1, 0.08),
            );
        }
        for x in [0.0, 2.0, 3.0, 4.0, 6.0] {
            for i in 0..=40 {
                let p = DVec3::new(x, 1.0, 4.2 + f64::from(i) * 0.05);
                assert_eq!(
                    Indoors::at(&sim, p).weight,
                    if room.contains(p) { 1.0 } else { 0.0 }
                );
            }
        }
        let outside = Indoors::at(&sim, DVec3::new(3.0, 1.0, 5.7));
        assert_eq!(outside.environment(&outdoor()), outdoor());
        assert_eq!(outside.light(), 1.0);
        let inside = Indoors::at(&sim, DVec3::new(3.0, 1.0, 4.7));
        assert_eq!(inside.weight, 1.0);
        assert_eq!(inside.environment(&outdoor()).sky, None);
        sim.despawn(key);
        assert_eq!(Indoors::at(&sim, DVec3::new(3.0, 1.0, 5.7)).weight, 0.0);
    }

    #[test]
    fn closed_door_does_not_hide_overlapping_open_band() {
        let mut room = house();
        let mut closed = room.doorways[0];
        closed.center.x -= 1.0;
        closed.door = Some(EntityKey(1));
        room.doorways.insert(0, closed);
        let mut previous = 0.0;
        for cm in 0..=400 {
            let x = 1.0 + f64::from(cm) / 100.0;
            let weight = room.weight_with(DVec3::new(x, 1.0, 5.7), |_| 0.0);
            // At z 5.7 the open band's through weight is 0.15625.
            let beside = (x - 3.0).abs() - 0.6;
            let expected = 0.15625 * (1.0 - smoothstep(beside));
            assert!((weight - expected).abs() < 1e-12, "x {x}: {weight}");
            assert!((weight - previous).abs() <= 0.15625 * 1.5 * 0.01 + 1e-12);
            previous = weight;
        }
    }

    #[test]
    fn closing_door_over_an_open_band_eases_to_the_last_tick() {
        use crate::door::{Door, Hinge};
        let mut sim = Sim::new(0);
        let (entity, key) = sim.spawn((Door::new(
            Hinge {
                pos: DVec3::ZERO,
                yaw: 0.0,
                swing: 90.0,
            },
            DVec3::new(1.2, 2.1, 0.08),
        ),));
        let mut room = house();
        let mut linked = room.doorways[0];
        linked.center += DVec3::new(-1.0, 0.0, 0.3);
        linked.door = Some(key);
        room.doorways.insert(0, linked);
        sim.spawn((room.clone(),));
        let p = DVec3::new(2.0, 1.0, 5.7);
        // The linked band alone, and the open band alone.
        let linked_only = room.weight_with(p, |_| 1.0);
        let open_only = room.weight_with(p, |_| 0.0);
        assert!((linked_only - open_only).abs() > 0.2);
        sim.world.get::<&mut Door>(entity).unwrap().toggle();
        for _ in 0..200 {
            sim.world.get::<&mut Door>(entity).unwrap().step();
        }
        assert!((Indoors::at(&sim, p).weight - linked_only).abs() < 1e-12);
        sim.world.get::<&mut Door>(entity).unwrap().toggle();
        let mut last = Indoors::at(&sim, p).weight;
        let mut last_open = 1.0;
        let mut closed = false;
        for _ in 0..200 {
            let open = {
                let mut door = sim.world.get::<&mut Door>(entity).unwrap();
                door.step();
                smoothstep(door.open)
            };
            let weight = Indoors::at(&sim, p).weight;
            assert!(
                (weight - last).abs()
                    <= (linked_only - open_only).abs() * (open - last_open).abs() + 1e-12,
                "open {open}: {last} -> {weight}"
            );
            closed |= open == 0.0;
            last = weight;
            last_open = open;
        }
        assert!(closed);
        assert!((last - open_only).abs() < 1e-12);
    }

    fn house() -> InteriorSpace {
        InteriorSpace {
            name: "house".into(),
            min: DVec3::new(0.0, 0.0, 0.0),
            max: DVec3::new(6.0, 3.0, 5.0),
            frame: None,
            // In the south wall at z = 5, facing north into the room.
            doorways: vec![Doorway {
                door: None,
                center: DVec3::new(3.0, 0.0, 5.2),
                inward: DVec3::NEG_Z,
                half_width: 0.6,
                height: 2.1,
            }],
            blend: 1.0,
            environment: EnvironmentOverride {
                ambient: [0.2, 0.15, 0.1],
                fog: Some(IndoorFog {
                    color: [0.05, 0.04, 0.03],
                    start: 2.0,
                    end: 12.0,
                }),
                exposure: 2.0,
            },
        }
    }

    fn outdoor() -> Environment {
        Environment {
            ambient: [0.002, 0.002, 0.003],
            fog: None,
            weather: Default::default(),
            sky: Some(Sky {
                hour: 15.0,
                sun: DVec3::Y,
                moon: DVec3::NEG_Y,
                pole: DVec3::Z,
                illuminance: 8.0,
                haze: 1.0,
                daylight: 1.0,
            }),
        }
    }

    #[test]
    fn the_weight_eases_across_the_doorway() {
        let h = house();
        let at = |z: f64| h.weight(DVec3::new(3.0, 1.0, z));
        assert_eq!(at(8.0), 0.0);
        assert_eq!(at(6.2), 0.0);
        assert!((at(5.2) - 0.5).abs() < 1e-12);
        assert_eq!(at(4.2), 1.0);
        assert_eq!(at(2.0), 1.0);
        // Rising all the way through, and smoothly: no step bigger than
        // the smoothstep's steepest slope allows.
        let mut last = 0.0;
        for i in 0..=300 {
            let z = 7.0 - f64::from(i) * 0.01;
            let w = at(z);
            assert!(
                w >= last && w - last <= 1.5 * 0.01 / 2.0 + 1e-12,
                "z {z}: {last} -> {w}"
            );
            last = w;
        }
        // Beside the opening, inside: back to fully in over a blend.
        assert_eq!(h.weight(DVec3::new(0.5, 1.0, 4.9)), 1.0);
        // Outside along the wall away from the door: fully out.
        assert_eq!(h.weight(DVec3::new(0.5, 1.0, 5.6)), 0.0);
    }

    #[test]
    fn the_environment_moves_from_outdoor_to_indoor() {
        let mut sim = Sim::new(0);
        let (_, key) = sim.spawn((house(),));
        let out = outdoor();
        let far = Indoors::at(&sim, DVec3::new(3.0, 1.0, 20.0));
        assert_eq!(far.interior, None);
        assert_eq!(far.environment(&out), out);
        assert_eq!(far.light(), 1.0);

        let inner = Indoors::at(&sim, DVec3::new(3.0, 1.0, 2.0));
        assert_eq!(inner.interior, Some(key));
        assert!(inner.inside());
        let env = inner.environment(&out);
        assert_eq!(env.sky, None);
        assert_eq!(env.ambient, [0.4, 0.3, 0.2]);
        let fog = env.fog.expect("indoor fog");
        assert_eq!((fog.start, fog.end), (2.0, 12.0));
        assert_eq!(inner.light(), 2.0);

        // Outside the threshold the sky is whole and the fog still away.
        let porch = Indoors::at(&sim, DVec3::new(3.0, 1.0, 5.6));
        assert!(porch.weight > 0.0 && porch.weight < 0.5);
        let env = porch.environment(&out);
        assert_eq!(env.sky.map(|s| s.daylight), Some(1.0));
        assert!(env.ambient[0] > out.ambient[0] && env.ambient[0] < 0.4);
        assert_eq!(env.fog, None);
        // Past it, still in the band: the sky fading, not gone, and the
        // room's fog closing in.
        let hall = Indoors::at(&sim, DVec3::new(3.0, 1.0, 4.8));
        assert!(hall.inside() && hall.weight < 1.0);
        let env = hall.environment(&out);
        let daylight = env.sky.expect("sky still fading").daylight;
        assert!(daylight > 0.0 && daylight < 1.0, "{daylight}");
        let fog = env.fog.expect("fog coming in");
        assert!(fog.start > 2.0 && fog.start < FAR_FOG, "{}", fog.start);

        // Through the whole band nothing jumps: ambient and lamp scale rise
        // over the outer half, the daylight falls and the fog closes in over
        // the inner half, each by small steps, ending at the room's.
        for outside in [out, {
            Environment {
                fog: Some(Fog {
                    color: [0.1, 0.1, 0.1],
                    start: 50.0,
                    end: 200.0,
                }),
                ..out
            }
        }] {
            let (mut ambient, mut light, mut day, mut start) = (0.0, 1.0, 1.0, f32::INFINITY);
            let mut sky_gone = false;
            for i in 0..=250 {
                let z = 6.3 - f64::from(i) * 0.01;
                let here = Indoors::at(&sim, DVec3::new(3.0, 1.0, z));
                let env = here.environment(&outside);
                let d = env.sky.map_or(0.0, |s| s.daylight);
                // Fog distance as a reciprocal (closeness): steady steps.
                let s = env.fog.map_or(1.0 / FAR_FOG, |f| 1.0 / f.start);
                let s0 = 1.0 / start.min(FAR_FOG);
                assert!(
                    env.ambient[0] >= ambient && env.ambient[0] - ambient < 0.02,
                    "z {z}: ambient {ambient} -> {}",
                    env.ambient[0]
                );
                assert!(here.light() >= light, "z {z}");
                assert!(d <= day && day - d < 0.04, "z {z}: daylight {day} -> {d}");
                assert!(
                    s >= s0 && s - s0 < 0.02,
                    "z {z}: fog {start} -> {:?}",
                    env.fog
                );
                assert!(!sky_gone || env.sky.is_none(), "z {z}: the sky came back");
                sky_gone = env.sky.is_none();
                start = env.fog.map_or(f32::INFINITY, |f| f.start);
                (ambient, light, day) = (env.ambient[0], here.light(), d);
            }
            assert!(sky_gone, "no sky in the room");
            assert_eq!((ambient, light, day, start), (0.4, 2.0, 0.0, 2.0));
        }
    }

    #[test]
    fn the_greatest_weight_wins() {
        let mut sim = Sim::new(0);
        let (_, a) = sim.spawn((house(),));
        let mut other = house();
        other.min.x = 6.0;
        other.max.x = 12.0;
        other.doorways.clear();
        let (_, b) = sim.spawn((other,));
        assert_eq!(
            Indoors::at(&sim, DVec3::new(9.0, 1.0, 2.0)).interior,
            Some(b)
        );
        assert_eq!(
            Indoors::at(&sim, DVec3::new(2.0, 1.0, 2.0)).interior,
            Some(a)
        );
        // On the shared wall both are 1: the lower key.
        assert_eq!(
            Indoors::at(&sim, DVec3::new(6.0, 1.0, 2.0)).interior,
            Some(a)
        );
    }

    #[test]
    fn angled_room_uses_oriented_bounds() {
        let origin = DVec3::new(10.0, 2.0, -4.0);
        let rot = DQuat::from_rotation_y(37.0_f64.to_radians());
        let mut room = house();
        room.min = DVec3::new(-3.0, 0.0, -2.0);
        room.max = DVec3::new(3.0, 3.0, 2.0);
        room.frame = Some((origin, rot));
        room.doorways.clear();
        let inside = origin + rot * DVec3::new(2.5, 1.0, -1.5);
        let outside = origin + rot * DVec3::new(3.5, 1.0, 0.0);
        assert!(room.contains(inside));
        assert!(!room.contains(outside));
    }
}
