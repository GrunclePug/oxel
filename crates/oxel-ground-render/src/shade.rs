//! The light that everything in the air takes from each other.
use crate::camera::Lens;
use glam::Vec3;

/// A parcel as it stands in the way of light.
#[derive(Clone, Copy)]
pub struct Lump {
    pub at: Vec3,
    /// The longest edge of the box it fills.
    pub long: Vec3,
    /// Projected area of its bodies in m².
    pub area: f32,
}
impl Lump {
    pub fn new(at: Vec3, edges: [Vec3; 3], area: f32) -> Self {
        let long = edges
            .into_iter()
            .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
        Self {
            at,
            long: long.unwrap_or_default(),
            area,
        }
    }
    /// In how many parts it shares out its area along its longest edge, and
    /// the area of each. One part lies in the middle.
    fn parts(&self) -> (usize, f32) {
        let count = (self.long.length() / Shade::CELL).ceil().clamp(1., 7.) as usize | 1;
        (count, self.area / count as f32)
    }
}

/// How much of the light the bodies in the air take from each other. Coarse
/// cells that lie still in the world hold their projected area, and every
/// parcel looks towards the sun and up through them. Parcels share their area
/// among the cells around them and look from between them, so that neither
/// their own movement nor the camera's makes a whole splash jump in
/// brightness.
pub struct Shade {
    corner: Vec3,
    /// Where the corner would be if the cells moved with the camera.
    loose: Vec3,
    /// From a cell to the others on the way to the sun and to the sky.
    ways: [[Slot; Self::STEPS]; 2],
    area: Vec<f32>,
    /// Depths towards the sun and the sky from cells looked up so far.
    known: Vec<[f32; 2]>,
    /// Cells to clear before the next picture.
    used: Vec<usize>,
}
/// Place of a cell among the others.
type Slot = [i64; 3];
impl Shade {
    const SIDE: [usize; 3] = [256, 24, 256];
    /// Cells between the corner and the point the camera looks at.
    const HALF: Vec3 = Vec3::new(128., 9.6, 128.);
    /// Two cells of the ground, so that a place falls on the same one wherever
    /// the frame of the picture begins.
    const CELL: f32 = (2. * oxel_ground::CELL) as f32;
    const STEPS: usize = 7;
    /// Metres over which the light of others comes in at the last cells.
    const FADE: f32 = 0.6;
    pub fn new() -> Self {
        let cells = Self::SIDE.iter().product();
        Self {
            corner: Vec3::ZERO,
            loose: Vec3::ZERO,
            ways: [[[0; 3]; Self::STEPS]; 2],
            area: vec![0.; cells],
            known: vec![[f32::NAN; 2]; cells],
            used: Vec::new(),
        }
    }
    fn index(slot: Slot) -> Option<usize> {
        let inside = |k: usize| (0..Self::SIDE[k] as i64).contains(&slot[k]);
        let [i, j, k] = slot.map(|v| v as usize);
        (inside(0) && inside(1) && inside(2)).then(|| i + Self::SIDE[0] * (j + Self::SIDE[1] * k))
    }
    /// The first of the eight cells whose middles surround `p`, and how far
    /// it lies towards the last.
    fn between(&self, p: Vec3) -> (Slot, Vec3) {
        let q = (p - self.corner) / Self::CELL - 0.5;
        (q.floor().to_array().map(|v| v as i64), q - q.floor())
    }
    /// All eight, and how much each counts.
    fn beside(&self, p: Vec3) -> [(Slot, f32); 8] {
        let (first, part) = self.between(p);
        std::array::from_fn(|n| {
            let last = [n & 1, n >> 1 & 1, n >> 2];
            let share = |k: usize| if last[k] == 1 { part[k] } else { 1. - part[k] };
            let slot = std::array::from_fn(|k| first[k] + last[k] as i64);
            (slot, share(0) * share(1) * share(2))
        })
    }
    pub fn fill(&mut self, lens: &Lens, sun: Vec3, lumps: impl Iterator<Item = Lump>) {
        for i in self.used.drain(..) {
            self.area[i] = 0.;
            self.known[i] = [f32::NAN; 2];
        }
        // How far the frame of the picture begins past the edge of a cell.
        let [x, z] = lens.anchor.phase();
        let past =
            [x, lens.anchor.local[1], z].map(|v| v.rem_euclid(2. * oxel_ground::CELL) as f32);
        let past = Vec3::from_array(past);
        self.loose = lens.focus - Self::HALF * Self::CELL;
        self.corner = ((self.loose + past) / Self::CELL).floor() * Self::CELL - past;
        self.ways = [sun, Vec3::Y].map(|ray| {
            std::array::from_fn(|k| (ray * (k + 1) as f32).round().to_array().map(|v| v as i64))
        });
        for lump in lumps {
            let (count, each) = lump.parts();
            for k in 0..count {
                let p = lump.at + lump.long * ((k as f32 + 0.5) / count as f32 - 0.5);
                for (slot, share) in self.beside(p) {
                    if let Some(i) = Self::index(slot) {
                        if self.area[i] == 0. {
                            self.used.push(i);
                        }
                        self.area[i] += each * share;
                    }
                }
            }
        }
    }
    /// Optical depths beyond the parcel's own place, towards the sun and the
    /// sky, and of that place.
    pub fn around(&mut self, lump: &Lump) -> [f32; 4] {
        let p = lump.at;
        let mut sums = [0.; 3];
        for (slot, share) in self.beside(p) {
            let Some(i) = Self::index(slot) else {
                continue;
            };
            if self.known[i][0].is_nan() {
                self.known[i] = self.ways.map(|way| {
                    way.into_iter()
                        .map_while(|by| Self::index(std::array::from_fn(|k| slot[k] + by[k])))
                        .map(|i| self.area[i])
                        .sum()
                });
                self.used.push(i);
            }
            let [a, b] = self.known[i];
            for (sum, area) in sums.iter_mut().zip([a, b, self.area[i]]) {
                *sum += share * area;
            }
        }
        // The parcel's own area among it depends on where it lies between the
        // cells. All of it belongs to its own place instead.
        let (_, own) = lump.parts();
        let (_, part) = self.between(p);
        let near = part * (1. - part);
        let met = |by: Slot| -> f32 {
            let along = |k: usize| {
                if by[k] == 0 {
                    1. - 2. * near[k]
                } else {
                    near[k]
                }
            };
            own * along(0) * along(1) * along(2)
        };
        for (sum, way) in sums.iter_mut().zip(self.ways) {
            let beside = way
                .into_iter()
                .take_while(|by| by.iter().all(|v| v.abs() < 2));
            *sum -= beside.map(met).sum::<f32>();
        }
        sums[2] += own - met([0; 3]);
        // Nothing is known of bodies beyond the last cells.
        let side = Vec3::from_array(Self::SIDE.map(|n| n as f32 * Self::CELL));
        let room = (p - self.loose).min(self.loose + side - p).min_element();
        let fade = ((room - 1.5 * Self::CELL) / Self::FADE).clamp(0., 1.);
        let [a, b, here] = sums.map(|v| fade * v.max(0.) / (Self::CELL * Self::CELL));
        [a, b, here, 1.]
    }
    /// Share of the light from a place that gets past the bodies between it and the
    /// eye, those right around it left out.
    pub fn passes(&self, p: Vec3, eye: Vec3) -> f32 {
        let far = p.distance(eye);
        let ray = (eye - p) / far.max(1e-3);
        let area: f32 = (0..Self::STEPS)
            .map(|k| (k as f32 + 1.5) * Self::CELL)
            .map(|t| {
                let there = ((far - t) / Self::CELL).clamp(0., 1.);
                let area = |(slot, share)| Self::index(slot).map_or(0., |i| share * self.area[i]);
                there * self.beside(p + ray * t).into_iter().map(area).sum::<f32>()
            })
            .sum();
        (-area / (Self::CELL * Self::CELL)).exp()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Orbit;
    use oxel_ground::Location;

    fn lens(anchor: Location, target: [f64; 3]) -> Lens {
        let orbit = Orbit {
            target: Location::ZERO.translated(target),
            yaw: 0.,
            pitch: 0.1,
            range: 8.,
            following: false,
            align: false,
            ..Orbit::default()
        };
        orbit.lens(anchor, [1920, 1080], -10.)
    }
    fn lump(at: [f64; 3], anchor: Location, long: f32, area: f32) -> Lump {
        let at = Location::ZERO
            .translated(at)
            .relative_to(anchor)
            .map(|v| v as f32);
        Lump::new(
            Vec3::from_array(at),
            [Vec3::new(long, 0., 0.), Vec3::ZERO, Vec3::ZERO],
            area,
        )
    }

    #[test]
    fn light_among_bodies_follows_no_cell_and_no_camera() {
        // The cells moved with the camera, and whole parcels jumped from one
        // to the next.
        let place = |k: u32| {
            [
                0.13 * (k % 7) as f64,
                1. + 0.11 * (k % 5) as f64,
                0.09 * k as f64 % 1.,
            ]
        };
        let splash = |anchor: Location, by: f64| -> Vec<Lump> {
            (0..60)
                .map(|k| {
                    let [x, y, z] = place(k);
                    let lone = if k == 0 { by } else { 0. };
                    lump([x + lone, y + lone, z], anchor, 0.4 * (k % 3) as f32, 0.063)
                })
                .collect()
        };
        let sun = Vec3::new(0.5, 0.6, 0.62).normalize();
        let mut shade = Shade::new();
        let mut light = |anchor: Location, target: [f64; 3], by: f64| -> Vec<[f32; 4]> {
            let lumps = splash(anchor, by);
            shade.fill(&lens(anchor, target), sun, lumps.iter().copied());
            lumps.iter().map(|l| shade.around(l)).collect()
        };
        let off = |a: &[[f32; 4]], b: &[[f32; 4]]| -> f32 {
            let gaps = a
                .iter()
                .zip(b)
                .flat_map(|(a, b)| [0, 1, 2].map(|k| (a[k] - b[k]).abs()));
            gaps.fold(0., f32::max)
        };
        let still = light(Location::ZERO, [0., 1., 0.], 0.);
        let most = still
            .iter()
            .flat_map(|l| &l[..3])
            .fold(0_f32, |a, b| a.max(*b));
        assert!(most > 2., "a dense splash, {most}");
        for k in 1..40 {
            let t = 0.07 * k as f64;
            let moved = light(Location::ZERO, [t, 1. + 0.3 * t, 0.5 * t], 0.);
            assert!(off(&still, &moved) < 1e-3 * most, "camera at {t} m");
            let framed = light(Location::new(t, -0.4 * t, 0.3 * t), [0., 1., 0.], 0.);
            assert!(off(&still, &framed) < 1e-3 * most, "frame at {t} m");
        }
        // One parcel that flies through the rest changes little per step.
        let mut last = still;
        for k in 1..60 {
            let next = light(Location::ZERO, [0., 1., 0.], 0.01 * k as f64);
            let gap = off(&last, &next);
            assert!(gap < 0.05 * most, "{gap} of {most} over a centimetre");
            last = next;
        }
        // Alone it keeps its own shade wherever it is.
        let lens = lens(Location::ZERO, [0., 1., 0.]);
        for k in 0..20 {
            let one = lump(
                [0.03 * k as f64, 1. + 0.05 * k as f64, 0.],
                Location::ZERO,
                0.,
                0.0063,
            );
            shade.fill(&lens, sun, std::iter::once(one));
            let [a, b, own, _] = shade.around(&one);
            let area = one.area / Shade::CELL.powi(2);
            assert!(
                a < 1e-4 && b < 1e-4 && (own / area - 1.).abs() < 0.01,
                "{a} {b} {own} {area}"
            );
        }
    }

    #[test]
    fn a_cloud_shades_what_lies_behind_it_from_the_sun() {
        let cloud: Vec<_> = (0..60)
            .map(|k| lump([0.05 * k as f64, 1., 0.], Location::ZERO, 0., 0.0094))
            .collect();
        let lens = lens(Location::ZERO, [0., 1., 0.]);
        let mut shade = Shade::new();
        shade.fill(&lens, Vec3::X, cloud.iter().copied());
        let [deep, _, _, _] = shade.around(&cloud[2]);
        let [lit, _, _, _] = shade.around(&cloud[58]);
        assert!(deep > lit + 0.3, "{deep} against {lit}");
        assert_eq!(
            shade.around(&lump([500.; 3], Location::ZERO, 0., 0.01)),
            [0., 0., 0., 1.]
        );
        // An eye behind the cloud does not see through it.
        let past = |x: f32| shade.passes(Vec3::Y, Vec3::new(x, 1., 0.));
        assert!(
            past(4.) < 0.5 && past(-4.) > 0.95,
            "{} {}",
            past(4.),
            past(-4.)
        );
        // Nothing of one picture is left in the next.
        shade.fill(&lens, Vec3::X, std::iter::empty());
        assert_eq!(shade.around(&cloud[2])[..2], [0., 0.]);
    }
}
