//! A hull as stations along its keel. Each station has a polygon, which floats,
//! and four facets, which carry the momentum of the water beside them. Water
//! passes aft from station to station and keeps what a facet gave it. Planing
//! lift, slamming, side force and roll damping all come from that one term.
use crate::body::*;
use crate::foil::{NU, RHO, friction};
use glam::DVec3;
use oxel_ground::systems::params;
use std::f64::consts::PI;

/// Half of a section from the keel to the sheer, on the port side.
#[derive(Clone, Debug)]
pub struct Section {
    pub side: Vec<[f64; 2]>,
    /// The point of `side` where the bottom ends.
    pub chine: usize,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
struct Facet {
    /// Inner and outer edge.
    a: DVec3,
    b: DVec3,
    /// From the hull into the water.
    normal: DVec3,
    bottom: bool,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct Station {
    outline: Vec<[f64; 2]>,
    facets: [Facet; 4],
    z: f64,
    half: f64,
}

params! {
    /// Constants of the method. All others are geometry.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Law {
        /// Length over which the pressure falls to nothing at a dry transom, over
        /// beam and speed coefficient (Garme 2005).
        pub transom: f64 = 0.34, "pressure at the transom" [0.0..=3., "", 0.01];
        /// Limit of the dry transom's influence in beams. See TN 2876 in data/SOURCES.md.
        pub reach: f64 = 2., "longest pressure relief at the stern" [0.0..=10., "", 0.05];
        /// Beam speed coefficient at which half the static hollow is filled back in.
        pub filling: f64 = 5., "speed coefficient for half filling" [0.1..=20., "", 0.1];
        /// Squared Froude number of the transom's draught at which most of it is dry.
        pub leave: f64 = 2., "transom runs dry" [0.1..=20., "", 0.1];
        /// Drag of the transom when it goes astern, over its area under water.
        pub astern: f64 = 1.1, "drag of the transom astern" [0.0..=3., "", 0.05];
        /// Drag of a side or bottom that pushes the water.
        pub pushes: f64 = 1., "drag of what pushes" [0.0..=5., "", 0.05];
        /// Drag of a side or bottom that pulls away from the water.
        pub pulls: f64 = 0.5, "drag of what pulls" [0.0..=5., "", 0.05];
        /// How much further than the chine the water has to reach, over the width
        /// of the bottom, until the flow there has settled.
        pub settle: f64 = 0.4, "flow past the chine" [0.05..=3., "", 0.05];
        /// How much less hard a steep bottom throws the water, for each radian. Set by drop
        /// tests of a 20 degree hull (CSS/TR-97/25, 1997).
        pub soft: f64 = 0.78, "softened by deadrise" [0.0..=1.5, "", 0.01];
    }
}
/// Place of the pressure on a wet width: near the edge while the water still
/// climbs (Wagner), then as on a plate that speeds up.
const LEVER: [f64; 2] = [2. / PI, 4. / (3. * PI)];

/// Time in which the width and the depth over which a load presses on the waves
/// follow the hull, over the root of beam over g. The hollow of a hull that
/// floats spreads out no faster than waves run. Where it followed at once, the
/// light boat of 9.6 m kept heaving by 4 mm for good, and from ten times this
/// on it does so again.
const SPREAD: f64 = 0.6;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Hull {
    stations: Vec<Station>,
    dz: f64,
    /// The hull ends in a flat plate that the water can leave.
    pub transom: bool,
    pub law: Law,
    /// Share of the water's momentum that edges tear off: 1 for chines, less
    /// where a round bilge lets the water close again. At a half, the hull
    /// gets all of its energy back.
    sharp: f64,
    /// Momentum and moving mass of the water at each facet, per metre.
    held: Vec<[[f64; 2]; 4]>,
    /// Wet bottom in hull axes, retained across steps.
    pub(crate) bottom: Vec<[Option<Foot>; 2]>,
    /// Where the water ends at each station, to port and to starboard, m, as
    /// the waves know it.
    reach: Vec<[f64; 2]>,
    /// Depth of a box that floats as deep, as the waves know it.
    sunk: f64,
    /// Added to the friction of a smooth plate: 0.0004 for paint, weld seams
    /// and a season in the water, which is what planing hulls are designed with
    /// (ITTC 1978). Models in a tank are smooth.
    pub rough: f64,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Wet {
    pub impulse: Six,
    /// Per line across the hull: middle and half width of its wet part,
    /// vertical load and the part of it from floating alone, N.
    pub loads: Vec<(DVec3, DVec3, [f64; 2])>,
    pub volume: f64,
    pub draught: f64,
    /// Depth of a box that floats as deep: twice that of the mean of the
    /// volume.
    pub sunk: f64,
    pub length: f64,
    /// Length whose keel is under the local waterline, m. A heeled hull
    /// can have a wet side even at a station with a dry keel.
    pub keel: f64,
    /// Mean of port and starboard lengths reached by the spray root at the chine, m.
    pub chine: f64,
    /// Impulse of friction alone.
    pub rubbed: DVec3,
    /// Horizontal impulse from the slope of the hull's own waves. The waves
    /// carry its opposite off.
    pub waves: DVec3,
    /// Energy that each of those lines put into spray and torn water, J.
    pub torn: Vec<f64>,
    /// Energy of the water that friction drags along below the hull, where a dry
    /// transom lays it open, J. It has nowhere to go but into eddies at the surface.
    pub bared: f64,
    /// Speed of the hull at the end of the step.
    pub end: Six,
    pub spray: Vec<Spray>,
    /// Impulse on the water apart from dynamic bottom pressure, N s.
    pub other: DVec3,
}

/// One wetted half-station in hull axes. The solver fills the impulse after
/// it knows the hull's final velocity.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub(crate) struct Foot {
    pub inner: DVec3,
    pub root: DVec3,
    pub chine: DVec3,
    pub load: DVec3,
    pub jet: Option<usize>,
}

/// The jet that shoots out along the bottom from the root of the spray, as it
/// leaves one station at the chine.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct Spray {
    /// Number of the station, and 1 to port or -1 to starboard.
    pub station: usize,
    pub side: f64,
    /// Middle of the chine there, and the middle of the bottom inside it.
    pub at: DVec3,
    pub from: DVec3,
    /// Over the ground, m/s, and what the water was doing before.
    pub velocity: DVec3,
    pub current: DVec3,
    /// Thickness in m and flow in m³/s.
    pub thick: f64,
    pub flow: f64,
}

/// Water that moves with one facet.
#[derive(Clone, Copy, Debug, Default)]
struct Moved {
    row: Six,
    /// Per metre of length.
    mass: f64,
    /// Its speed along the row before the hull came.
    past: f64,
    /// Share of the pressure near a dry transom.
    ease: f64,
    /// Drag of parting at the edges, N s per m/s.
    part: f64,
    /// Momentum retained from the preceding step, N s/m.
    kept: f64,
}

/// Area of a polygon where `c + x a + y b < 0`, and its centre.
fn below(p: &[[f64; 2]], c: f64, a: f64, b: f64) -> (f64, [f64; 2]) {
    let f = |q: &[f64; 2]| c + a * q[0] + b * q[1];
    let mut kept: Vec<[f64; 2]> = Vec::with_capacity(p.len() + 2);
    for i in 0..p.len() {
        let (u, v) = (&p[i], &p[(i + 1) % p.len()]);
        let (fu, fv) = (f(u), f(v));
        if fu < 0. {
            kept.push(*u);
        }
        if (fu < 0.) != (fv < 0.) {
            let t = fu / (fu - fv);
            kept.push([u[0] + t * (v[0] - u[0]), u[1] + t * (v[1] - u[1])]);
        }
    }
    let (mut area, mut mx, mut my) = (0., 0., 0.);
    for i in 0..kept.len() {
        let (u, v) = (kept[i], kept[(i + 1) % kept.len()]);
        let w = u[0] * v[1] - v[0] * u[1];
        area += 0.5 * w;
        mx += w * (u[0] + v[0]) / 6.;
        my += w * (u[1] + v[1]) / 6.;
    }
    if area.abs() < 1e-12 {
        (0., [0.; 2])
    } else {
        (area.abs(), [mx / area, my / area])
    }
}

impl Hull {
    pub(crate) fn fits(&self) -> bool {
        let n = self.count();
        n >= 2
            && self.reach.len() == n
            && self.bottom.len() == n
            && (self.held.is_empty() || self.held.len() == n)
            && self.dz.is_finite()
            && self.dz > 0.
    }

    /// Stations every `dz` from the stern at `z = 0`. `shape` gives the
    /// section at a distance from the stern.
    pub fn new(length: f64, count: usize, transom: bool, shape: impl Fn(f64) -> Section) -> Self {
        let dz = length / count as f64;
        let stations = (0..count)
            .map(|i| {
                let z = (i as f64 + 0.5) * dz;
                let [back, here, front] =
                    [z - 0.5 * dz, z, z + 0.5 * dz].map(|z| shape(z.clamp(0., length)));
                let corner = |s: &Section, k: usize| {
                    [
                        s.side[0],
                        s.side[s.chine],
                        *s.side.last().expect("a section has points"),
                    ][k]
                };
                let facets = std::array::from_fn(|f| {
                    let (part, mirror) = (f % 2, if f < 2 { 1. } else { -1. });
                    let at = |s: &Section, k: usize, z: f64| {
                        let [x, y] = corner(s, k);
                        DVec3::new(x * mirror, y, z)
                    };
                    let (a, b) = (at(&here, part, z), at(&here, part + 1, z));
                    let mid = |s: &Section, z: f64| 0.5 * (at(s, part, z) + at(s, part + 1, z));
                    let along = mid(&front, z + 0.5 * dz) - mid(&back, z - 0.5 * dz);
                    let across = if (b - a).length() > 1e-9 {
                        b - a
                    } else {
                        DVec3::X * mirror
                    };
                    let mut normal = (across.cross(along) * mirror).normalize_or_zero();
                    // Water that a bottom pushes down stays pushed. Water that
                    // an upright side parts closes again behind it, and what
                    // it costs is in the waves. So the side feels no headway.
                    let (x, y) = (normal.x * normal.x, normal.y * normal.y);
                    normal.z *= y / (x + y).max(1e-12);
                    let normal = normal.normalize_or_zero();
                    Facet {
                        a,
                        b,
                        normal,
                        bottom: part == 0,
                    }
                });
                let mut outline = here.side.clone();
                outline.extend(
                    here.side
                        .iter()
                        .rev()
                        .filter(|p| p[0] > 1e-9)
                        .map(|p| [-p[0], p[1]]),
                );
                let half = here.side.iter().map(|p| p[0]).fold(0., f64::max);
                Station {
                    outline,
                    facets,
                    z,
                    half,
                }
            })
            .collect();
        let reach = vec![[0.; 2]; count];
        Self {
            stations,
            dz,
            transom,
            law: Law::default(),
            sharp: 1.,
            held: vec![],
            bottom: vec![[None; 2]; count],
            reach,
            sunk: 0.,
            rough: 0.,
        }
    }
    /// Closed sections from the stern to the bow, in axes of the hull.
    pub fn ribs(&self) -> Vec<Vec<DVec3>> {
        let rib = |s: &Station, z: f64| {
            s.outline
                .iter()
                .map(|p| DVec3::new(p[0], p[1], z))
                .collect::<Vec<_>>()
        };
        let end = |a: &Station, b: &Station, z: f64| -> Vec<DVec3> {
            let t = (z - a.z) / (b.z - a.z);
            rib(a, z)
                .into_iter()
                .zip(rib(b, z))
                .map(|(p, q)| p.lerp(q, t))
                .collect()
        };
        let n = self.stations.len();
        let mut ribs = vec![end(&self.stations[0], &self.stations[1], 0.)];
        ribs.extend(self.stations.iter().map(|s| rib(s, s.z)));
        ribs.push(end(
            &self.stations[n - 2],
            &self.stations[n - 1],
            self.length(),
        ));
        ribs
    }
    /// As rough as a real boat is.
    pub fn painted(self) -> Self {
        Self {
            rough: 0.0004,
            ..self
        }
    }
    pub fn forget(&mut self) {
        self.held.clear();
    }
    pub fn beam(&self) -> f64 {
        2. * self.stations.iter().map(|s| s.half).fold(0., f64::max)
    }
    pub fn length(&self) -> f64 {
        self.dz * self.stations.len() as f64
    }

    /// Lines across the wet part of the hull between its stations: middle and
    /// half width. A hull that read the water beside itself would smooth away
    /// the short waves that spread from its bow.
    pub fn lines(
        &self,
        body: &Body,
        centre: DVec3,
    ) -> impl Iterator<Item = (DVec3, DVec3)> + use<'_> {
        let (at, turn, n) = (body.at, body.turn, self.stations.len());
        (0..=n).map(move |i| {
            let (a, b) = (self.reach[i.max(1) - 1], self.reach[i.min(n - 1)]);
            let [port, starboard] = [0, 1].map(|k| 0.5 * (a[k] + b[k]));
            let middle = DVec3::new(0.5 * (port - starboard), 0., i as f64 * self.dz);
            (
                at + turn * (middle - centre),
                turn * DVec3::X * (0.5 * (port + starboard)),
            )
        })
    }
    /// A hull with a round bilge. `sharp` is the share of the water's momentum
    /// that its edges tear off, from a half to 1.
    pub fn round(mut self, sharp: f64) -> Self {
        self.sharp = sharp;
        for facet in self.stations.iter_mut().flat_map(|s| &mut s.facets) {
            facet.normal.z *= 2. * sharp - 1.;
            facet.normal = facet.normal.normalize_or_zero();
        }
        self
    }
    /// How many stations it has.
    pub fn count(&self) -> usize {
        self.stations.len()
    }
    /// Length of one station.
    pub fn spacing(&self) -> f64 {
        self.dz
    }
    /// Volume under a level surface and its centre, for a hull at rest.
    pub fn afloat(&self, body: &Body, centre: DVec3) -> (f64, DVec3) {
        let (mut volume, mut moment) = (0., DVec3::ZERO);
        for s in &self.stations {
            let base = body.at.y + (body.turn * (DVec3::new(0., 0., s.z) - centre)).y;
            let (x, y) = ((body.turn * DVec3::X).y, (body.turn * DVec3::Y).y);
            let (area, c) = below(&s.outline, base, x, y);
            volume += area * self.dz;
            moment += body.turn * (DVec3::new(c[0], c[1], s.z) - centre) * (area * self.dz);
        }
        (volume, moment / volume.max(1e-12))
    }

    /// Impulse of the water in one step. `centre` is the centre of mass in the
    /// axes of the hull and `free` what everything else adds to the twist.
    pub fn step(
        &mut self,
        body: &Body,
        centre: DVec3,
        free: &Six,
        water: &dyn Water,
        h: f64,
    ) -> Wet {
        let turn = body.turn;
        let ahead = turn * DVec3::Z;
        let up = turn * DVec3::Y;
        let port = turn * DVec3::X;
        let n = self.stations.len();
        let arm = |p: DVec3| turn * (p - centre);
        // Level on both sides of each station, at the two places that see a
        // straight slope and its square right.
        const SIDE: f64 = 0.577;
        let own =
            body.velocity - water.velocity(body.at + arm(DVec3::new(0., 0., 0.5 * self.length())));
        let speed = own.dot(ahead);
        // At rest the displacement pressure has had time to make its whole
        // hollow. At speed a hull leaves that hollow behind. Fade only the
        // static filling used for immersion, by the ratio of dynamic to
        // gravity pressure. The wave slope still does its full work below.
        let cv2 = speed.max(0.).powi(2) / (body.gravity * self.beam());
        let filled = 1. / (1. + cv2 / self.law.filling.powi(2));
        let level_at = |i| water.immersion(i, filled);
        let sides: Vec<[f64; 2]> = self
            .stations
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let p = body.at + arm(DVec3::new(0., 0., s.z));
                let own = 0.5 * (level_at(i) + level_at(i + 1));
                [1., -1.].map(|m| {
                    let q = p + port * (m * SIDE * s.half);
                    water.level(q.x, q.z) + own
                })
            })
            .collect();
        let middle = |i: usize| 0.5 * (sides[i][0] + sides[i][1]);
        let mut out = Wet::default();
        let (mut a, mut b) = ([[0.; 6]; 6], [0.; 6]);
        let fresh = self.held.len() != n;
        let slow = 1. - (-h / (SPREAD * (self.beam() / body.gravity).sqrt())).exp();
        if fresh {
            self.held = vec![[[f64::NAN; 2]; 4]; n];
        }
        let beam = 2. * self.stations[0].half;
        let gap = self.law.transom * speed.max(0.) * (beam / body.gravity).sqrt();
        // A relief length growing without bound eventually unloads even
        // the leading edge of a short, fast planing surface.
        let gap = gap.min(self.law.reach * beam);
        let mut now: Vec<[Moved; 4]> = Vec::with_capacity(n);
        let mut buoyant = vec![0.; n];
        let mut spray = vec![];
        let length = self.length();
        for (i, s) in self.stations.iter().enumerate() {
            let base = body.at + arm(DVec3::new(0., 0., s.z));
            let tilt = (sides[i][0] - sides[i][1]) / (2. * SIDE * s.half);
            let (area, c) = below(&s.outline, base.y - middle(i), port.y - tilt, up.y);
            let ease = if self.transom && gap > 1e-6 {
                (2.5 * s.z / gap).tanh()
            } else {
                1.
            };
            if area > 0. {
                let [front, back] = [1, 0].map(|k| {
                    let p = base + ahead * ((k as f64 - 0.5) * self.dz);
                    water.level(p.x, p.z) + water.own(i + k)
                });
                let rise = (front - back) / self.dz;
                let mine = (water.own(i + 1) - water.own(i)) / self.dz;
                let flat = |v: DVec3| DVec3::new(v.x, 0., v.z).normalize_or_zero();
                let lift = DVec3::Y - flat(port) * tilt - flat(ahead) * rise;
                let at = arm(DVec3::new(c[0], c[1], s.z));
                let weight = RHO * body.gravity * area * self.dz * ease;
                // Where the water leaves a dry transom it is at the pressure of
                // the air, so the bottom loses load there.
                let full = lift * (weight / ease);
                let force = full - up * (weight / ease - weight);
                add(&mut b, h, &wrench(at, force));
                out.other -= h * force;
                buoyant[i] = weight;
                out.waves -= flat(ahead) * (mine * weight / ease * h);
                out.volume += area * self.dz;
                out.sunk +=
                    area * self.dz * (middle(i) - (base + at - arm(DVec3::new(0., 0., s.z))).y);
                out.length += self.dz;
            }
            // Mass of water that moves with each facet, and its speed.
            let deep = middle(i) - (base + turn * DVec3::new(0., s.outline[0][1], 0.)).y;
            out.draught = out.draught.max(deep);
            if deep > 0. {
                out.keel += self.dz;
            }
            // Water that swings along with the side of a full hull, over that
            // of a flat plate as deep (Lewis 1929, in the form of Clarke 1983).
            let wide = 2. * s.half / deep.max(1e-9);
            let full = (area / (2. * s.half * deep.max(1e-9))).min(1.);
            let swept = 1. + 0.4 * full * wide.min(8.);
            let mut reach = [0f64; 2];
            self.bottom[i] = [None; 2];
            now.push(std::array::from_fn(|f| {
                let facet = &s.facets[f];
                let level = sides[i][usize::from(f >= 2)];
                let (ya, yb) = (
                    (body.at + arm(facet.a)).y - level,
                    (body.at + arm(facet.b)).y - level,
                );
                let whole = (facet.b - facet.a).length();
                if ya.min(yb) >= 0. || whole < 1e-9 {
                    return Moved::default();
                }
                let share = if ya < 0. && yb < 0. {
                    1.
                } else {
                    ya.min(yb) / (ya.min(yb) - ya.max(yb))
                };
                let normal = turn * facet.normal;
                let along = (facet.b - facet.a) / whole;
                let place = |wide: f64| {
                    // Measured from the edge that lies deeper.
                    if ya <= yb {
                        facet.a + along * wide
                    } else {
                        facet.b - along * wide
                    }
                };
                let seen = |p: DVec3| {
                    let q = arm(p);
                    (body.point(q) - water.velocity(body.at + q)).dot(normal)
                };
                let mut wide = whole * share;
                let first = seen(place(0.5 * wide));
                let (mass, spot, mut apart);
                let mut sheet = 0.;
                if facet.bottom {
                    // Water piles up beside a bottom that comes down faster
                    // than gravity can level it (Wagner).
                    let push = first.max(0.).powi(2);
                    let pile =
                        1. + (0.5 * PI - 1.) * push / (push + 0.1 * body.gravity * deep.max(1e-3));
                    let reach = wide * pile / whole;
                    if reach >= 1. {
                        out.chine += 0.5 * self.dz;
                    }
                    apart = ((reach - 1.) / self.law.settle).clamp(0., 1.);
                    wide = whole * reach.min(1.);
                    let mut foot = Foot {
                        inner: place(0.),
                        root: place(wide),
                        chine: facet.b,
                        load: DVec3::ZERO,
                        jet: None,
                    };
                    // Until the water reaches the chine, a thin sheet of spray
                    // runs up the bottom ahead of it, as wide again, and drags
                    // along its own way (Savitsky, DeLorme and Datla 2007).
                    let steep = along.y.abs().clamp(0.05, 0.95).asin();
                    let edge = (0.5 * PI * first.max(0.) / (speed.max(0.1) * steep.tan())).atan();
                    sheet = wide.min(whole - wide) * (2. * edge / steep.cos()).cos().max(0.);
                    // The root of the spray runs outwards at the speed of the
                    // wet width, the jet twice as fast, and as thick as takes
                    // the energy it is owed (Wagner 1932). Both count from the
                    // water, over which a heeled bottom rises more or less. The
                    // root of a trimmed one lies at an angle to the keel, and
                    // the jet leaves square to it (Savitsky 1964).
                    let outwards = turn * DVec3::X * if f < 2 { 1. } else { -1. };
                    let rise = normal.dot(DVec3::new(outwards.x, 0., outwards.z));
                    if first > 0.05 && apart < 1. && rise > 0. {
                        let rise = rise.max(0.05);
                        let run = 0.5 * PI * first / rise;
                        let part =
                            push / (push + 0.1 * body.gravity * deep.max(1e-3)) * (1. - apart);
                        let thick = PI * wide * (first / run).powi(2) / 8.;
                        let bow = turn * DVec3::Z;
                        let slant =
                            0.5 * PI * normal.dot(DVec3::new(bow.x, 0., bow.z)).max(0.) / rise;
                        let away = (along + DVec3::Z * slant) * (2. * run / (1. + slant * slant));
                        let velocity = turn * (away + facet.normal * first);
                        // Meanwhile the hull runs on.
                        let back = speed.max(0.) * (whole - wide) / (2. * run);
                        if back < s.z {
                            let chine =
                                self.stations[((s.z - back) / self.dz) as usize].facets[f].b;
                            foot.chine = DVec3::new(chine.x, chine.y, s.z - back);
                            foot.jet = Some(spray.len());
                            spray.push(Spray {
                                station: i,
                                side: if f < 2 { 1. } else { -1. },
                                at: body.at + arm(foot.chine),
                                current: water.velocity(body.at + arm(foot.root)),
                                from: body.at + arm(place(0.5 * wide)),
                                velocity,
                                thick,
                                flow: part * thick * run * self.dz,
                            });
                        }
                    }
                    self.bottom[i][f / 2] = Some(foot);
                    // A steep bottom throws the water less hard, until it has
                    // run past the chine (Zhao and Faltinsen 1993).
                    let soft = self.law.soft * (along.y.abs().min(1.)).asin();
                    mass = 0.25 * PI * RHO * wide * wide * (1. - soft * (1. - apart));
                    spot = place((LEVER[0] + (LEVER[1] - LEVER[0]) * apart) * wide);
                } else {
                    // Depth below the surface of the edges, over the draught.
                    let foot = (-ya.min(yb)).max(0.);
                    let total = deep.max(foot);
                    mass = 0.25 * PI * RHO * swept * (total * total - (total - foot).powi(2));
                    spot = place(0.5 * wide);
                    apart = 1.;
                }
                let side = usize::from(f >= 2);
                reach[side] = reach[side].max(place(wide).x.abs());
                let row = wrench(arm(spot), normal);
                let past = water.velocity(body.at + arm(spot)).dot(normal);
                // Friction along the facet.
                let q = arm(spot);
                let slip = body.point(q) - water.velocity(body.at + q);
                let slide = slip - normal * slip.dot(normal);
                let rate = slide.length();
                if rate > 1e-9 {
                    let cf = friction(rate * length / NU) + self.rough;
                    let rub = -slide * (0.5 * RHO * cf * rate * (wide + sheet) * self.dz * h);
                    add(&mut b, 1., &wrench(q, rub));
                    out.rubbed += rub;
                    out.other -= rub;
                }
                // Drag of water that parts at the edges.
                let u = seen(spot);
                let cross = if u < 0. {
                    self.law.pulls
                } else {
                    self.law.pushes
                } * self.sharp;
                apart *= cross;
                let part = 0.5 * RHO * apart * wide * u.abs() * self.dz * h * ease;
                for k in 0..6 {
                    add(&mut a[k], part * row[k], &row);
                }
                add(&mut b, part * past, &row);
                Moved {
                    row,
                    mass,
                    past,
                    ease,
                    part,
                    kept: 0.,
                }
            }));
            let ease = if fresh { 1. } else { slow };
            for (old, new) in self.reach[i].iter_mut().zip(reach) {
                // Never narrower than the hull is wet now: a load on less
                // water than it floats on would lift the hull out by itself.
                *old = new.max(*old + (new - *old) * ease);
            }
        }
        out.spray = spray;
        out.sunk *= 2. / out.volume.max(1e-12);
        self.sunk += (out.sunk - self.sunk) * if fresh { 1. } else { slow };
        out.sunk = self.sunk;
        // Nothing pushes on a transom that the water has left.
        let stern = &self.stations[0];
        let base = body.at + arm(DVec3::new(0., 0., 0.));
        let (area, c) = below(&stern.outline, base.y - middle(0), port.y, up.y);
        if self.transom && area > 0. && speed > 0. {
            let depth = middle(0) - (base + turn * DVec3::new(c[0], c[1], 0.)).y;
            let reach = speed * speed / (body.gravity * 2. * depth);
            let dry = 1. - (-reach / self.law.leave).exp();
            let pull = -ahead * (RHO * body.gravity * area * depth * dry);
            add(&mut b, h, &wrench(arm(DVec3::new(c[0], c[1], 0.)), pull));
            out.other -= h * pull;
            // Where the speed in it grows with the distance from the bottom to the power
            // of 1/7, a seventh of the work of the friction is still on its way.
            out.bared = dry * out.rubbed.length() * speed / 7.;
        }
        // Astern it pushes the water ahead of it, as a flat plate does.
        if self.transom && area > 0. && speed < 0. {
            let drag = ahead * (0.5 * RHO * self.law.astern * area * speed * speed);
            add(&mut b, h, &wrench(arm(DVec3::new(c[0], c[1], 0.)), drag));
            out.other -= h * drag;
        }
        // Momentum that each facet gave the water, and that the water brings
        // along from the station before. It keeps what is no longer pushed.
        let flow = h * speed.abs();
        let sharp = self.sharp;
        let passed = |from: f64, to: f64| from.min(to) * sharp + from * (1. - sharp);
        // A round stern gives back what a drift pushed aside, but the water
        // that a turn swings across it leaves for good.
        let carry = |from: &Moved, to: f64| -> Six {
            let (drift, turn) = (passed(from.mass, to), from.mass.min(to));
            std::array::from_fn(|k| from.row[k] * if k < 3 { drift } else { turn })
        };
        for i in 0..n {
            for f in 0..4 {
                let Moved {
                    row,
                    mass,
                    past,
                    ease,
                    ..
                } = now[i][f];
                let [before, was] = self.held[i][f];
                if mass <= 0. {
                    continue;
                }
                let kept = if before.is_nan() {
                    mass * (dot(&row, &body.twist()) - past)
                } else {
                    before
                        * if was > mass {
                            passed(was, mass) / was
                        } else {
                            1.
                        }
                };
                now[i][f].kept = kept;
                // The transom relieves steady planing pressure. A wet
                // section still accelerates its water in heave and pitch.
                let own = mass * (self.dz + ease * flow);
                for k in 0..6 {
                    add(&mut a[k], own * row[k], &row);
                }
                add(&mut b, own * past + kept * self.dz, &row);
                let j = if speed >= 0. {
                    i + 1
                } else {
                    i.wrapping_sub(1)
                };
                if j < n && now[j][f].mass > 0. {
                    let other = &now[j][f];
                    let carried = carry(other, mass);
                    for k in 0..6 {
                        add(&mut a[k], -ease * flow * row[k], &carried);
                    }
                    add(
                        &mut b,
                        -ease * flow * passed(other.mass, mass) * other.past,
                        &row,
                    );
                }
            }
        }
        let mobility = body.mobility();
        let mut twist = body.twist();
        add(&mut twist, 1., free);
        let mut rhs = b;
        add(&mut rhs, -1., &times(&a, &twist));
        let system = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                f64::from(i == j) + (0..6).map(|k| a[i][k] * mobility[k][j]).sum::<f64>()
            })
        });
        out.impulse = solve(system, rhs);
        let end = {
            let mut t = twist;
            add(&mut t, 1., &times(&mobility, &out.impulse));
            t
        };
        out.end = end;
        let mut on = vec![[0.; 3]; n + 1];
        for i in 0..n {
            let mut load = buoyant[i];
            let mut torn = 0.;
            for f in 0..4 {
                let Moved {
                    row,
                    mass,
                    past,
                    ease,
                    part,
                    kept,
                } = now[i][f];
                let new = mass * (dot(&row, &end) - past);
                self.held[i][f] = [new, mass];
                if mass > 0. {
                    let j = if speed >= 0. {
                        i + 1
                    } else {
                        i.wrapping_sub(1)
                    };
                    let brought = if j < n && now[j][f].mass > 0. {
                        let other = &now[j][f];
                        dot(&carry(other, mass), &end) - passed(other.mass, mass) * other.past
                    } else {
                        0.
                    };
                    // Only what the hull leaves behind makes waves. The water
                    // that swings with it comes back: as a load it would take
                    // away most of the waves of a hull that heaves.
                    load -= ease * speed.abs() * (new - brought) * row[1];
                    // What parts at the chines is left behind as well.
                    let along = dot(&row, &end) - past;
                    load -= part / h * along * row[1];
                    // Half of what sets new water in motion is thrown off in
                    // the jet beside it (Wagner 1932).
                    let fresh = if j < n { mass - now[j][f].mass } else { mass };
                    let jet = 0.25 * ease * flow * fresh.max(0.) * along * along;
                    torn += part * along * along + jet;
                    // Recover exactly the pressure impulse used by the implicit
                    // solve above, including the unsteady added mass. Only the
                    // advected part goes into the travelling waves.
                    let pressure =
                        self.dz * (new - kept) + ease * flow * (new - brought) + part * along;
                    let load = DVec3::new(row[0], row[1], row[2]) * pressure;
                    if f % 2 == 1 {
                        out.other += load;
                    } else if let Some(foot) = &mut self.bottom[i][f / 2] {
                        foot.load = load;
                        if let Some(k) = foot.jet {
                            let s = &mut out.spray[k];
                            // Work in the incoming water's frame. The sheet
                            // can spend at most the available energy and push.
                            let speed = s.velocity.length();
                            let momentum = (RHO * h * speed * s.flow).max(1e-12);
                            let paid = (2. * jet / (momentum * speed).max(1e-12))
                                .min(pressure.max(0.) / momentum)
                                .min(1.);
                            s.flow *= paid;
                            s.thick *= paid;
                            s.velocity += s.current;
                        }
                    }
                }
            }
            // Half to each line beside the station, because it reads the level
            // of its water there. A load anywhere else would feed the waves.
            for k in [i, i + 1] {
                for (sum, more) in on[k].iter_mut().zip([load, buoyant[i], torn]) {
                    *sum += 0.5 * more;
                }
            }
        }
        for ((at, half), [load, buoyant, torn]) in self.lines(body, centre).zip(on) {
            if buoyant > 0. {
                out.loads.push((at, half, [load, buoyant]));
                out.torn.push(torn);
            }
        }
        out
    }
}
