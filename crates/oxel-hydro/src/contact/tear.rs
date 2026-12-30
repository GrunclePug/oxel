//! When connected water tears, and into what.
//!
//! Two things wear a patch of water out, and their rates add. Air makes it
//! flap: waves of the length 4πσ/(ρ_air U²) grow at U √(ρ_air/ρ) / √(λ h)
//! (Squire 1953, Villermaux and Clanet 2002) and break it after a fixed number
//! of e-folds, as Kooij and others (2018) measured on spray nozzles. The
//! eddies it was born with pull it open at their own pace, which a smooth
//! nozzle does not have and a tyre does. So a fast or a thin sheet tears
//! sooner, and nothing else says how far it flies.
use super::splash::{LAYERS, dice};
use super::*;
use std::f64::consts::PI;

const AIR: f64 = 1.225;
use oxel_systems::GRAVITY as G;
/// E-folds of flapping that break a sheet. From the flat fan of Kooij 2018,
/// figure 5(c), with a thickness that falls as one over the distance.
const FLAPS: f64 = 5.;
/// Turns of its largest eddies in which they pull a sheet open. In one turn they only fold
/// it. No film of a tyre shows how many it takes, so this is by eye: the wing beside a
/// pickup that wades hangs together for about half a metre.
const TURNS: f64 = 4.;
/// Growth of the waves on a thread until they pinch it. What the holes leave
/// is uneven from the start.
const PINCH: f64 = 1.5;
/// Drag of the wind across a thread.
const THREAD_DRAG: f64 = 1.2;
/// Largest radius in m of the threads that water bursts into on a panel.
const BURST_M: f64 = 5e-4;

/// Length and growth rate of the waves that air raises on a sheet.
fn flap(thick: f64, wind: f64) -> (f64, f64) {
    let wind = wind.max(0.1);
    let long = 4. * PI * SURFACE_TENSION / (AIR * wind * wind);
    let rate = wind * (AIR / WATER_DENSITY).sqrt() / (long * thick.max(1e-6)).sqrt();
    (long, rate)
}
/// Share of its life that a sheet loses per second. `unrest` and `eddy` are
/// the speed and size of the largest eddies in it, which pull it apart in a few
/// turns.
fn wear(thick: f64, wind: f64, unrest: f64, eddy: f64) -> f64 {
    flap(thick, wind).1 / FLAPS + unrest / (TURNS * eddy.max(1e-6))
}
/// Speed at which the edge of a hole runs back (Taylor 1959, Culick 1960).
pub(super) fn rim_speed(thick: f64) -> f64 {
    (2. * SURFACE_TENSION / (WATER_DENSITY * thick.max(1e-6))).sqrt()
}
/// Growth rate of the waves that pinch a thread (Rayleigh 1879).
fn pinch_rate(radius: f64) -> f64 {
    0.343 * (SURFACE_TENSION / (WATER_DENSITY * radius.max(1e-7).powi(3))).sqrt()
}

/// Drops of one thread spread around their mean as a gamma distribution of
/// this order (Villermaux and others 2004 found 4 to 5).
const ORDER: usize = 5;
/// Mean diameter over the radius of a thread. It pinches into one drop per
/// wave, whose mean volume has the diameter 3.78 radii (Rayleigh 1879), and
/// their mean diameter is smaller by ((n + 1)(n + 2)/n²)^(1/3).
const PINCHED: f64 = 3.78 / 1.189;
/// Diameter over the mean below which 95 % of the water lies. The limits in
/// `mean_drop` are tests of the largest drop.
const LARGEST: f64 = 2.63;

/// Diameter over the mean of one drop in the water. Each has its share by
/// volume, which makes the order three higher.
fn spread(seed: u32) -> f64 {
    let dice = |k: usize| 1. - dice(seed ^ (k as u32 + 1).wrapping_mul(0x9e37_79b9));
    let sum: f64 = (0..ORDER + 3).map(|k| -dice(k).ln()).sum();
    (sum / ORDER as f64).min(LARGEST)
}
/// Diameter over the mean of drops with the same area per volume as all of
/// them together.
const SAUTER: f64 = 1.4;
/// The largest drop that this wind leaves whole, at Weber number 11 in the air
/// (Hinze 1955), m.
pub fn whole_drop(wind: f64) -> f64 {
    11. * SURFACE_TENSION / (AIR * wind * wind).max(1e-9)
}
/// Mean diameter of the drops from threads of this radius. None is larger than
/// what this wind leaves whole, nor than what the eddies do, of which `stir`
/// in W/kg is left (Hinze 1955).
fn mean_drop(thread: f64, wind: f64, stir: f64) -> f64 {
    let calm = 0.725 * (SURFACE_TENSION / WATER_DENSITY).powf(0.6) * stir.max(1e-9).powf(-0.4);
    (PINCHED * thread).min(whole_drop(wind).min(calm) / LARGEST)
}

/// Where in a splash a patch of water left. Patches next to each other there
/// are parts of one sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Seam {
    /// A number for the edge it left from. Zero for a patch without neighbours.
    pub edge: u32,
    /// Rows that left that edge before it. The next one hangs on at the end to
    /// which `spray_strip` points.
    pub row: u32,
    /// Its place in the row. The next one hangs on where `spray_arc` points.
    pub place: u32,
    /// Where its crest and its foot lay in the water it left: metres along the
    /// edge and down from the crest. Holes keep their place there, however the
    /// patch is drawn out in the air.
    pub weave: [[f32; 2]; 2],
}

/// What a patch of thrown water knows as long as it hangs together. Its mass,
/// place and speed are those of the `Spray` it belongs to, whose strip and arc
/// are its two edges: one along the road it left from, one from the crest of
/// the wave down to its foot. They grow by its own flight, so it needs no
/// neighbours, and its thickness is its volume over their area.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Sheet {
    /// Seconds from its launch to the middle of the step that launched it.
    pub flown: f64,
    pub seam: Seam,
    /// Growth of the two edges in m/s.
    pub(super) grow: [V; 2],
    /// Speed in m/s and size in m of the largest eddies in it.
    pub(super) unrest: f64,
    pub(super) eddy: f64,
    /// How long it holds, over the usual time.
    pub(super) tough: f64,
    /// Threads it tears into.
    pub(super) threads: f64,
    /// Diameters of the drops it is drawn as, at its launch and once torn.
    pub(super) drops: [f64; 2],
    /// Seconds since its launch.
    pub(super) age: f64,
    /// Share of its life that is gone. From one on it is a bundle of threads.
    pub(super) worn: f64,
    /// Growth of the waves that pinch the threads.
    pub(super) pinch: f64,
}

impl Sheet {
    /// A sheet that leaves an edge `wide` metres long. One end of it is faster
    /// than the other by `change`.
    pub fn fresh(change: V, unrest: f64, thick: f64, wide: f64, tough: f64) -> Self {
        Self {
            grow: [change, [0.; 3]],
            unrest,
            eddy: thick,
            tough,
            threads: super::splash::threads(wide, thick),
            ..Default::default()
        }
    }
    /// Fresh water is a bar along the road until its edges have spread.
    fn thickness(&self, s: &Spray) -> f64 {
        let area = norm(cross(s.spray_strip, s.spray_arc));
        (s.volume / area.max(1e-9))
            .min((s.volume / norm(s.spray_strip).max(1e-9)).sqrt())
            .min(self.eddy)
    }
    pub(super) fn torn(&self) -> bool {
        self.worn >= 1.
    }
    /// How well it still hangs together: 2 when it leaves, 1 when it is worn
    /// through and only threads are left, 0 when they have pinched into drops.
    pub fn joined(&self) -> f64 {
        2. - self.worn.min(1.) - (self.pinch / PINCH).min(1.)
    }
    /// Radius of its threads, or of those it would tear into now.
    fn thread(&self, s: &Spray) -> f64 {
        (norm(s.spray_strip) * self.thickness(s) / (PI * self.threads)).sqrt()
    }
    /// Mean diameter of the drops that threads of this radius leave now.
    fn size(&self, thread: f64, wind: f64) -> f64 {
        let stir = self.unrest.powi(3) / self.eddy * self.older().powf(-DECAY);
        mean_drop(thread, wind, stir)
    }
    /// How much older its eddies are than when it left, over the age they had then.
    /// Nothing feeds them in flight, so they die out as behind a grid.
    fn older(&self) -> f64 {
        1. + self.age * self.unrest / self.eddy.max(1e-6) / 1.8
    }
    /// Speed that its eddies still have. What they lose per second is the stirring.
    fn stirs(&self) -> f64 {
        self.unrest * self.older().powf(0.5 * (1. - DECAY))
    }
    /// Share of its life that a joined sheet loses per second.
    fn pace(&self, s: &Spray, wind: f64) -> f64 {
        wear(self.thickness(s), wind, self.unrest, self.eddy) / self.tough
    }
    /// Mean diameter of the drops it will leave if nothing gets in its way.
    fn forecast(mut self, mut s: Spray) -> f64 {
        for _ in 0..FARTHEST {
            // A fifth of its life as a sheet, or of that of its threads.
            let hurry = if self.torn() {
                pinch_rate(self.thread(&s)) / PINCH
            } else {
                self.pace(&s, norm(s.velocity))
            };
            if !self.fly(&mut s, [0.; 3], (0.2 / hurry).min(1. / 60.)) {
                break;
            }
        }
        self.size(self.thread(&s), norm(s.velocity))
    }
    /// Draw it from the start as the drops it will tear into, so that nothing
    /// jumps when it does. Fresh water shows the whole spread of them, and
    /// ends as the one size out of it that `seed` picks.
    pub fn fill(&mut self, s: &mut Spray, seed: u32) {
        let mean = self.forecast(*s);
        self.drops = [SAUTER * mean, spread(seed) * mean];
        s.diameter = self.drops[0];
    }
    /// One step through air that moves with `wind`. Joined water feels no
    /// drag, its threads do. False once it is drops.
    pub fn fly(&mut self, s: &mut Spray, wind: V, dt: f64) -> bool {
        let slip = add(s.velocity, mul(wind, -1.));
        let fast = norm(slip);
        if self.torn() {
            let thread = self.thread(s);
            self.pinch += pinch_rate(thread) * dt;
            let pull = AIR * THREAD_DRAG / (PI * WATER_DENSITY * thread) * fast * dt;
            s.velocity = add(s.velocity, mul(slip, -pull.min(0.5)));
        } else {
            self.worn += self.pace(s, fast) * dt;
            let [fresh, torn] = self.drops.map(|d| 1. / d);
            s.diameter = 1. / (fresh + (torn - fresh) * self.worn.min(1.));
        }
        s.position = add(s.position, mul(s.velocity, dt));
        s.position[1] -= 0.5 * G * dt * dt;
        s.velocity[1] -= G * dt;
        s.spray_strip = add(s.spray_strip, mul(self.grow[0], dt));
        s.spray_arc = add(s.spray_arc, mul(self.grow[1], dt));
        // The eddies loosen it while it still holds.
        s.scatter_m += 0.5 * self.stirs() * dt;
        self.age += dt;
        if self.pinch < PINCH {
            return true;
        }
        s.scatter_mps = LOOSE * self.stirs();
        false
    }
    /// Water that hits a panel bursts into small drops.
    pub fn burst(&self, s: &mut Spray) {
        let thread = (0.25 * self.thickness(s)).min(BURST_M);
        s.diameter = s.diameter.min(self.size(thread, norm(s.velocity)));
        s.scatter_mps = LOOSE * self.unrest;
    }
}
/// The air among the drops of a torn sheet. A single drop meets still air,
/// but where the water in a splash outweighs the air it sets that moving and
/// flies on through it. The rows and sheets beside this one fill the space
/// next to it, so its own edges give the room it has.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Wake {
    mass: f64,
    velocity: V,
}
impl Wake {
    /// One step of the drops, whose velocity is relative to the air around the
    /// splash. False once they are too few to matter to the air.
    pub fn step(&mut self, s: &mut Spray, dt: f64) -> bool {
        // As thick as an even layer with this deviation.
        let thick = 12_f64.sqrt() * s.scatter_m;
        let room = norm(s.spray_strip) * (norm(s.spray_arc) + thick / LAYERS as f64) * thick;
        // As they spread, more of the air outside comes in.
        let mass = (AIR * room).max(self.mass).max(1e-9);
        self.velocity = mul(self.velocity, self.mass / mass);
        self.mass = mass;
        let load = WATER_DENSITY * s.volume / mass;
        let before = add(s.velocity, mul(self.velocity, -1.));
        s.velocity = before;
        s.step(dt);
        s.position = add(s.position, mul(self.velocity, dt));
        let mut drag = add(before, mul(s.velocity, -1.));
        drag[1] -= G * dt;
        // What the drops lose the air gains, so the two meet sooner.
        let lost = (norm(drag) / norm(before).max(1e-9)).clamp(1e-9, 0.98);
        let part = (1. - (1. - lost).powf(1. + load)) / ((1. + load) * lost);
        let kept = mul(drag, 1. - part);
        s.position = add(s.position, mul(kept, 0.5 * dt));
        s.velocity = add(add(s.velocity, kept), self.velocity);
        self.velocity = add(self.velocity, mul(drag, load * part));
        load > 0.05
    }
}
/// Random speed of the drops over that of the eddies that made them.
const LOOSE: f64 = 0.7;
/// Exponent with which stirring in decaying turbulence falls.
const DECAY: f64 = 2.2;
/// Steps after which a forecast ends. The highest waves are down again.
const FARTHEST: usize = 60;

#[cfg(test)]
mod tests {
    use super::*;

    /// Way in m until a sheet is worn through. Its thickness falls as `k` over
    /// the distance once it is wider than its source, `root` thick.
    fn reach(speed: f64, k: f64, root: f64) -> f64 {
        let dt = 1e-4 / speed;
        let (mut way, mut worn) = (0., 0.);
        while worn < 1. && way < 100. {
            worn += wear(root.min(k / f64::max(way, 1e-9)), speed, 0., root) * dt;
            way += speed * dt;
        }
        way
    }
    /// A spray nozzle: effective opening, and spread of its sheet in radians.
    fn nozzle(weber: f64, area: f64, turn: f64) -> f64 {
        let b = (2. * area / (3. * PI)).sqrt();
        reach(
            (weber * SURFACE_TENSION / (WATER_DENSITY * b)).sqrt(),
            area / turn,
            b,
        )
    }

    #[test]
    fn sheets_tear_where_those_of_spray_nozzles_do() {
        // Kooij and others (2018), figure 5: a flat fan, and a cone that no
        // constant here was fitted to.
        for (weber, mm) in [(960., 41.), (1950., 37.), (3000., 31.), (4000., 27.)] {
            let model = 1e3 * nozzle(weber, 0.94 * 8.3e-7, 110_f64.to_radians());
            assert!((model / mm - 1.).abs() < 0.2, "{model} mm for {mm}");
        }
        for (weber, mm) in [(780., 19.5), (1600., 16.), (2350., 13.)] {
            let turn = 2. * PI * 40_f64.to_radians().sin();
            let model = 1e3 * nozzle(weber, 0.34 * 1.1e-6, turn);
            assert!(
                (model / mm).ln().abs() < 1.5_f64.ln(),
                "{model} mm for {mm}"
            );
        }
    }

    fn patch(unrest: f64) -> (Spray, Sheet) {
        let water = Spray {
            velocity: [6., 6., 0.],
            volume: 5e-5,
            spray_strip: [0., 0., 0.08],
            spray_arc: [0., 0., 0.03],
            ..Default::default()
        };
        let sheet = Sheet {
            grow: [[0., 0.4, 0.], [-1., -2., 0.]],
            unrest,
            eddy: 0.03,
            tough: 1.,
            threads: 32.,
            ..Default::default()
        };
        (water, sheet)
    }

    #[test]
    fn a_sheet_falls_freely_until_it_tears_and_ends_as_drops() {
        let dt = 1. / 60.;
        let (mut s, mut sheet) = patch(1.);
        let mut ticks = 0;
        let size = sheet.forecast(s);
        while sheet.fly(&mut s, [0.; 3], dt) {
            ticks += 1;
            if !sheet.torn() {
                assert!((s.velocity[0] - 6.).abs() < 1e-12);
                let t = ticks as f64 * dt;
                assert!((s.position[1] - (6. * t - 0.5 * G * t * t)).abs() < 1e-9);
            }
            assert!(ticks < 60, "it never tears");
        }
        assert!((1..30).contains(&ticks), "{ticks} ticks");
        assert!(s.velocity[0] < 6. && s.volume == 5e-5);
        assert!((3e-4..3e-3).contains(&size), "{size} m");
    }

    /// Water torn out with eddies a tenth as fast as itself does not fall apart where it
    /// leaves. In one turn of theirs it came 0.2 m far.
    #[test]
    fn a_sheet_from_a_tyre_hangs_together_for_half_a_metre() {
        let (mut s, mut sheet) = patch(1.);
        let from = s.position[0];
        while !sheet.torn() {
            sheet.fly(&mut s, [0.; 3], 1. / 240.);
        }
        let way = s.position[0] - from;
        assert!((0.4..1.).contains(&way), "{way} m");
    }

    /// Its drops kept the full speed of the first eddies, and a wing became a ball of
    /// steam within a third of a second.
    #[test]
    fn drops_fly_on_with_what_is_left_of_the_eddies() {
        let (mut s, mut sheet) = patch(1.);
        while sheet.fly(&mut s, [0.; 3], 1. / 240.) {}
        let turns = sheet.age * 1. / 0.03;
        assert!(turns > 3., "{turns} turns");
        let left = s.scatter_mps / LOOSE;
        assert!(
            (0.3..0.7).contains(&left),
            "{left} of 1 m/s after {turns} turns"
        );
        // Those that tear at once have lost nothing.
        let fresh = Sheet { age: 0., ..sheet };
        assert_eq!(fresh.stirs(), 1.);
    }

    #[test]
    fn more_eddies_and_faster_air_tear_it_sooner() {
        let life = |unrest: f64, wind: f64| {
            let (mut s, mut sheet) = patch(unrest);
            let mut t = 0;
            while sheet.fly(&mut s, [-wind, 0., 0.], 1e-3) {
                t += 1;
            }
            t
        };
        assert!(life(1.5, 0.) < life(0.5, 0.));
        assert!(life(0.5, 25.) < life(0.5, 0.));
    }

    fn drops(volume: f64) -> Spray {
        Spray {
            velocity: [6., 6., 0.],
            volume,
            diameter: 5e-4,
            spray_strip: [0., 0., 0.08],
            spray_arc: [0., 0.2, 0.],
            scatter_m: 0.05,
            ..Default::default()
        }
    }

    #[test]
    fn dense_spray_takes_its_air_along_and_books_the_momentum() {
        let dt = 1. / 60.;
        let (mut s, mut wake) = (drops(5e-5), Wake::default());
        for k in 1..=20 {
            assert!(wake.step(&mut s, dt));
            let water = WATER_DENSITY * s.volume;
            let all = add(mul(s.velocity, water), mul(wake.velocity, wake.mass));
            let start = [6., 6. - G * dt * f64::from(k), 0.].map(|v| v * water);
            assert!(
                norm(add(all, mul(start, -1.))) < 1e-9,
                "{all:?} of {start:?}"
            );
        }
        // Alone, drops this small stop within a metre.
        let mut lone = drops(5e-5);
        (0..20).for_each(|_| lone.step(dt));
        assert!(s.position[0] > 1.4 * lone.position[0], "{s:?}");
    }

    #[test]
    fn thin_spray_flies_like_single_drops() {
        let (mut a, mut b, mut wake) = (drops(1e-9), drops(1e-9), Wake::default());
        for _ in 0..20 {
            a.step(1. / 60.);
            assert!(!wake.step(&mut b, 1. / 60.));
        }
        assert!(norm(add(a.position, mul(b.position, -1.))) < 2e-3);
    }
}
