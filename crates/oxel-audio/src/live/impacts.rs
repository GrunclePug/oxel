//! Short sounds. A single mailbox update may skip simulation ticks. Carry the
//! last blows forward with serial numbers so a slow reader hears each once.
use super::{Path, RATE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Steel,
    Panel,
    Wood,
    Stone,
    Rubber,
    Gravel,
    Sand,
    Earth,
    Mud,
    Snow,
    Water,
}

impl Material {
    /// When the solid has no named material, use its bulk density (kg/m³).
    pub fn solid(density: f64) -> Self {
        if density > 4500. {
            Self::Steel
        } else if density > 1400. {
            Self::Stone
        } else {
            Self::Wood
        }
    }

    /// A yielding tyre absorbs the blow. A stiff sheet rings.
    pub fn skin(stiffness: f64) -> Self {
        if stiffness < 5e5 {
            Self::Rubber
        } else {
            Self::Panel
        }
    }

    /// Fundamental at a radius of 0.25 m, ring-down time, contact time,
    /// share of rough contact noise. Estimates for the shapes in the lab.
    fn voice(self) -> [f32; 4] {
        match self {
            Self::Steel => [710., 0.083, 0.00035, 0.08],
            Self::Panel => [280., 0.041, 0.0006, 0.25],
            Self::Wood => [230., 0.028, 0.0015, 0.30],
            Self::Stone => [510., 0.013, 0.0008, 0.45],
            Self::Rubber => [105., 0.019, 0.004, 0.16],
            Self::Gravel => [460., 0.040, 0.001, 1.5],
            Self::Sand => [172., 0.044, 0.006, 2.4],
            Self::Earth => [128., 0.031, 0.004, 0.9],
            Self::Mud => [86., 0.057, 0.009, 1.4],
            Self::Snow => [330., 0.069, 0.008, 2.1],
            Self::Water => [630., 0.062, 0.003, 2.6],
        }
    }
}

/// Two damped modes and a burst of friction or fracture noise.
#[derive(Clone, Copy, Default)]
pub struct Blow {
    hz: f32,
    decay: f32,
    contact: f32,
    noise: f32,
    level: f32,
    crackle: f32,
}

impl Blow {
    pub fn is_silent(&self) -> bool {
        self.level <= 0.
    }
    /// Effective mass times closing speed gives the impulse. Use Jv/2 as
    /// the energy scale, with a floor for resting constraints and tremor.
    pub fn hit(what: Material, radius: f64, impulse: f64, speed: f64) -> Self {
        if !(radius.is_finite() && impulse.is_finite() && speed.is_finite())
            || speed < 0.18
            || impulse < 0.002
        {
            return Self::default();
        }
        let [tone, decay, contact, noise] = what.voice();
        let scale = (0.25 / radius.clamp(0.015, 3.) as f32).sqrt();
        let energy = (0.5 * impulse * speed).min(1e6) as f32;
        let root = energy.sqrt();
        Self {
            hz: (tone * scale).clamp(58., 3100.),
            decay: decay / scale.sqrt(),
            contact: contact / scale.sqrt(),
            noise,
            level: 0.62 * root / (root + 1.7),
            crackle: match what {
                Material::Gravel | Material::Snow => 0.008,
                Material::Mud | Material::Water => 0.003,
                _ => 0.,
            },
        }
    }

    /// A sole rolls from heel to toe. Estimate the normal impulse from
    /// walking speed and the part of the leg that stops with the foot.
    pub fn boot(ground: Material, mass: f64, speed: f64, force: f64) -> Self {
        if !(mass.is_finite() && speed.is_finite() && force.is_finite())
            || speed < 0.08 && force < 1000.
        {
            return Self::default();
        }
        let down = (0.22 * speed + force.max(0.) / mass.max(1.) * 0.012).clamp(0.24, 3.);
        let mut b = Self::hit(ground, 0.26, 0.09 * mass * down, down);
        b.hz *= 0.68;
        b.decay = b.decay.max(0.035);
        b.contact = b.contact.max(0.003);
        b
    }

    pub fn lever() -> Self {
        Self::hit(Material::Steel, 0.13, 0.24, 1.4)
    }

    pub fn fracture(diameter: f64, joules: f64, saw: bool) -> Self {
        let mut b = Self::hit(Material::Wood, diameter * 0.5, joules, 2.);
        b.decay = if saw { 0.12 } else { 0.078 };
        b.noise = if saw { 2.7 } else { 1.2 };
        b.crackle = if saw { 0.034 } else { 0.004 };
        b
    }

    pub fn saw(diameter: f64) -> Self {
        Self::fracture(diameter, 140. * diameter, true)
    }

    /// One burst while teeth are cutting. A loaded engine slows and the
    /// rasp grows. Sum energy over elapsed time, even at high tick rates.
    pub fn chain(load: f64, dt: f64) -> Self {
        if !load.is_finite() || !dt.is_finite() || dt <= 0. || load <= 0. {
            return Self::default();
        }
        let load = load.min(1.) as f32;
        Self {
            hz: 200. - 55. * load,
            level: 0.75 * (load * dt.min(0.1) as f32).sqrt(),
            noise: 0.7 + load,
            // About three firings of the loaded motor. Even at 144
            // reports/s leave voices free for splinters and footfalls.
            decay: 0.016,
            contact: 0.002,
            crackle: 0.003,
        }
    }

    pub fn blast(energy: f64) -> Self {
        let mut b = Self::hit(Material::Earth, 1.8, energy, 2.);
        b.decay = 0.15;
        b.noise = 2.6;
        b.level *= 2.5;
        b
    }
}

const KEPT: usize = 16;

/// Contact data at emission, before a generator chooses timbre or duration.
#[derive(Clone, Copy)]
pub struct Contact {
    pub material: [Material; 2],
    /// Whole body masses in kg. None for terrain and water.
    pub mass: [Option<f64>; 2],
    /// Radius of curvature where known, and reach of each part, m.
    pub radius: [Option<f64>; 2],
    pub size: [f64; 2],
    /// Normal impulse in N s and closing speed in m/s.
    pub impulse: f64,
    pub speed: f64,
    /// Surface moisture fraction, one under water.
    pub wetness: f64,
}

/// One passage of a boot through the free surface, or a submerged stride.
/// Keep this separate from the impulse against the bed below it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wade {
    /// Free water over the supporting surface, m.
    pub depth: f32,
    /// Speed along the surface relative to the current, m/s.
    pub speed: f32,
    /// Speed normal to the surface on entry or withdrawal, m/s.
    pub normal: f32,
    /// Projected area opening the surface, m².
    pub area: f32,
    /// Speed of the water thrown up by the edge, m/s.
    pub spray: f32,
    /// Local gravitational acceleration, m/s².
    pub gravity: f32,
    /// Seconds from the start of the game tick to this motion.
    pub when: f32,
    pub action: WadeAction,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WadeAction {
    #[default]
    Enter,
    Leave,
    Stride,
}

/// One contact with deformable mud. Lifting uses the last *loaded* patch.
#[derive(Clone, Copy, Debug)]
pub struct Mud {
    pub action: MudAction,
    /// Area of the contact in m² and normal force in N.
    pub area: f32,
    pub load: f32,
    /// Closing, withdrawal or shear speed in m/s.
    pub speed: f32,
    /// Sinkage and free water over the soil, m.
    pub sunk: f32,
    pub water: f32,
    /// Pore saturation, 0 to 1.
    pub wetness: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MudAction {
    Press,
    Pull,
    Shear,
}

#[derive(Clone, Copy)]
pub enum Event {
    Mud(Mud),
    Wade(Wade),
    Contact(Contact),
    /// Rubber sole on the named surface. Mass in kg, body speed and slip
    /// in m/s, load in N, first tick's impulse in N s, sinkage in m.
    Step {
        surface: Material,
        mass: f64,
        speed: f64,
        load: f64,
        impulse: f64,
        slip: f64,
        sunk: f64,
        wetness: f64,
    },
    /// Recoil of a group of stones or drops on the bodywork, N s.
    Debris {
        water: bool,
        count: u64,
        impulse: f64,
    },
    Blow(Blow),
}

impl Event {
    fn blows(self) -> [Blow; 2] {
        let one = match self {
            Self::Mud(m) => Blow::hit(
                Material::Mud,
                f64::from(m.area.sqrt()),
                f64::from(0.01 * m.load),
                f64::from(m.speed),
            ),
            Self::Wade(w) => {
                let mass = 1000. * w.area * w.depth.min(0.1);
                let speed = libm::hypotf(w.normal, 0.3 * w.speed);
                Blow::hit(
                    Material::Water,
                    w.area.sqrt() as f64,
                    (mass * speed) as f64,
                    speed as f64,
                )
            }
            Self::Contact(c) => {
                return std::array::from_fn(|i| {
                    let size = if c.size[i] > 0. { c.size[i] } else { c.size[0] };
                    Blow::hit(c.material[i], size, c.impulse, c.speed)
                });
            }
            Self::Step {
                surface,
                mass,
                speed,
                load,
                ..
            } => Blow::boot(surface, mass, speed, load),
            Self::Debris {
                water: true,
                impulse,
                ..
            } => Blow::hit(Material::Water, 0.09, impulse, 4.),
            Self::Debris { impulse, .. } => Blow::hit(Material::Panel, 0.045, impulse, 12.),
            Self::Blow(blow) => blow,
        };
        [one, Blow::default()]
    }
}

#[derive(Clone, Copy, Default)]
pub struct Events {
    scene: u64,
    count: u64,
    recent: [Option<(Path, Event)>; KEPT],
}

/// Each consumer keeps its own position in the event stream.
#[derive(Default)]
pub struct Cursor {
    seen: u64,
    scene: u64,
}

impl Events {
    /// Return whether to discard old voices, then new events in emission order.
    /// Advance past the whole batch even if a full mixer stops reading early.
    pub fn read(
        &self,
        cursor: &mut Cursor,
    ) -> (bool, impl Iterator<Item = (u64, Path, Event)> + '_) {
        let reset = cursor.scene != self.scene || cursor.seen > self.count;
        let start = if reset { 0 } else { cursor.seen }.max(self.count.saturating_sub(KEPT as u64));
        cursor.scene = self.scene;
        cursor.seen = self.count;
        (
            reset,
            (start..self.count).filter_map(|serial| {
                self.recent[serial as usize % KEPT].map(|(path, event)| (serial, path, event))
            }),
        )
    }

    /// Discard pending arrivals from the old world, even if the callback
    /// misses the first few ticks of the new one.
    pub fn reset(&mut self) {
        self.scene = self.scene.wrapping_add(1);
        self.count = 0;
    }

    pub fn push(&mut self, path: Path, blow: Blow) {
        if !blow.is_silent() {
            self.record(path, Event::Blow(blow));
        }
    }

    pub fn record(&mut self, path: Path, event: Event) {
        if !path.audible() {
            return;
        }
        self.recent[self.count as usize % KEPT] = Some((path, event));
        self.count = self.count.wrapping_add(1);
    }
}

#[derive(Clone, Copy, Default)]
struct Mode {
    a: f32,
    b: f32,
    x: f32,
    y: f32,
}

impl Mode {
    fn new(hz: f32, decay: f32) -> Self {
        let step = std::f32::consts::TAU * hz / RATE;
        let loss = libm::expf(-1. / (RATE * decay));
        Self {
            a: 2. * loss * libm::cosf(step),
            b: loss * loss,
            x: 0.,
            y: -libm::sinf(step),
        }
    }

    fn sample(&mut self) -> f32 {
        (self.x, self.y) = (self.a * self.x - self.b * self.y, self.x);
        self.x
    }
}

#[derive(Clone, Copy, Default)]
struct Sounding {
    modes: [Mode; 2],
    path: Path,
    blow: Blow,
    wait: u32,
    age: usize,
    left: usize,
    seed: u32,
    attack: f32,
    envelope: f32,
    loss: f32,
    pulse: f32,
    rough: f32,
    low: f32,
    past: [f32; 32],
}

impl Sounding {
    fn new(path: Path, blow: Blow, serial: u64) -> Self {
        Self {
            modes: [
                Mode::new(blow.hz, blow.decay),
                Mode::new(2.71 * blow.hz, blow.decay * 0.57),
            ],
            path,
            blow,
            wait: path.delay.round() as u32,
            left: (RATE * blow.decay * 6.) as usize + 32,
            seed: (serial as u32 ^ 0xa6d7_38fa).max(1),
            envelope: 1.,
            loss: libm::expf(-1. / (RATE * blow.decay)),
            ..Self::default()
        }
    }

    fn mix(&mut self, out: &mut [f32; 2]) {
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let b = self.blow;
        self.attack = (self.attack + 1. / (RATE * b.contact)).min(1.);
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        let n = self.seed as i32 as f32 / 2_147_483_648.;
        if n.abs() < b.crackle {
            self.pulse = 1.;
        }
        self.pulse *= 0.982;
        self.rough += (0.45 / (1. + b.contact * 400.)) * (n - self.rough);
        let ringing = self.modes[0].sample() + 0.44 * self.modes[1].sample();
        let texture = self.envelope * (b.noise * self.rough + self.pulse * n);
        self.envelope *= self.loss;
        let input = b.level * self.attack * (0.58 * ringing + texture);
        self.low += self.path.filter * (input - self.low);
        self.past[self.age % 32] = self.low;
        let fade = (self.left as f32 / 64.).min(1.);
        for (i, lag) in [self.path.lag, -self.path.lag].into_iter().enumerate() {
            let index = (self.age + 32 - lag.max(0.).round() as usize) % 32;
            out[i] += self.path.gains[i] * fade * self.past[index];
        }
        self.age += 1;
        self.left -= 1;
    }
}

/// Fixed polyphony. In a pile-up let ringing voices finish instead of
/// cutting them off in the middle of a wave.
#[derive(Default)]
pub struct Impacts {
    voices: [Sounding; 24],
    playing: usize,
    cursor: Cursor,
}

impl Impacts {
    /// Also tell the continuous sources when the world changed.
    pub fn tune(&mut self, events: &Events) -> bool {
        let (reset, arrivals) = events.read(&mut self.cursor);
        if reset {
            self.playing = 0;
        }
        'batch: for (serial, path, event) in arrivals {
            for blow in event.blows() {
                if self.playing == self.voices.len() {
                    break 'batch;
                }
                if blow.level > 0. {
                    self.voices[self.playing] = Sounding::new(path, blow, serial);
                    self.playing += 1;
                }
            }
        }
        reset
    }

    pub fn sample(&mut self) -> [f32; 2] {
        let mut frame = [0.; 2];
        let mut i = 0;
        while i < self.playing {
            let voice = &mut self.voices[i];
            voice.mix(&mut frame);
            if voice.left == 0 {
                self.playing -= 1;
                self.voices.swap(i, self.playing);
            } else {
                i += 1;
            }
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Listener;
    use glam::DVec3;

    #[test]
    fn saw_bogs_down_under_load_and_pays_by_the_second() {
        assert!(Blow::chain(0., 1. / 30.).is_silent());
        for hz in [30., 60., 144.] {
            let dt = 1. / hz;
            let light = Blow::chain(0.2, dt);
            let full = Blow::chain(1., dt);
            assert!(full.hz < light.hz && full.level > light.level && full.noise > light.noise);
            let level = f64::from(full.level);
            let energy = level * level * hz;
            assert!((energy - 0.75 * 0.75).abs() < 1e-6);
        }
    }

    #[test]
    fn a_running_saw_leaves_voices_for_the_break() {
        let path = Path::new(&Listener::default(), 8. * DVec3::X, DVec3::ZERO, false);
        for hz in [30, 60, 144] {
            let mut events = Events::default();
            let mut ears = Impacts::default();
            for _ in 0..hz {
                events.push(path, Blow::chain(1., 1. / f64::from(hz)));
                let before = ears.playing;
                ears.tune(&events);
                assert_eq!(ears.playing, before + 1);
                assert!(ears.playing + 2 <= ears.voices.len());
                for _ in 0..RATE as i32 / hz {
                    ears.sample();
                }
            }
        }
    }

    #[test]
    fn two_readers_get_the_same_contact_without_losing_its_measures() {
        let path = Path::new(&Listener::default(), DVec3::X, DVec3::ZERO, false);
        let mut events = Events::default();
        let mut ears = [Cursor::default(), Cursor::default()];
        events.record(
            path,
            Event::Contact(Contact {
                material: [Material::Wood, Material::Panel],
                mass: [Some(15.), Some(900.)],
                radius: [Some(0.1), None],
                size: [0.3, 0.8],
                impulse: 8.,
                speed: 1.1,
                wetness: 0.4,
            }),
        );
        for ear in &mut ears {
            let (_, _, Event::Contact(hit)) = events.read(ear).1.next().unwrap() else {
                panic!("expected a contact")
            };
            assert_eq!(hit.material, [Material::Wood, Material::Panel]);
            assert_eq!(hit.radius, [Some(0.1), None]);
            assert_eq!(hit.mass, [Some(15.), Some(900.)]);
            assert_eq!([hit.impulse, hit.speed, hit.wetness], [8., 1.1, 0.4]);
            assert_eq!(events.read(ear).1.count(), 0);
        }
        events.reset();
        assert!(ears.iter_mut().all(|ear| events.read(ear).0));
    }

    #[test]
    fn a_late_reader_hears_each_blow_once_after_its_flight() {
        let path = Path::new(&Listener::default(), DVec3::X * 34.3, DVec3::ZERO, false);
        let mut events = Events::default();
        let mut hear = Impacts::default();
        events.push(path, Blow::hit(Material::Wood, 0.5, 80., 0.04));
        events.push(path, Blow::hit(Material::Wood, 0.5, 0.0001, 3.));
        hear.tune(&events);
        assert_eq!(hear.playing, 0);
        events.push(path, Blow::lever());
        events.push(path, Blow::fracture(0.3, 10., false));
        hear.tune(&events);
        assert_eq!(hear.playing, 2);
        for _ in 0..4800 {
            assert_eq!(hear.sample(), [0.; 2]);
        }
        assert_ne!(hear.sample()[1], 0.);
        for _ in 0..36_000 {
            hear.sample();
        }
        hear.tune(&events);
        assert_eq!(hear.playing, 0);
    }

    #[test]
    fn switching_worlds_cancels_a_distant_arrival() {
        let mut events = Events::default();
        let mut mix = Impacts::default();
        let path = |z| Path::new(&Listener::default(), DVec3::Z * z, DVec3::ZERO, false);
        events.push(path(200.), Blow::lever());
        mix.tune(&events);
        events.reset();
        events.push(path(0.), Blow::lever());
        mix.tune(&events);
        assert_eq!(mix.playing, 1);
        assert_ne!(mix.sample(), [0.; 2]);
        for _ in 0..35_000 {
            mix.sample();
        }
        assert_eq!(mix.playing, 0);
    }

    #[test]
    fn harder_hits_are_louder_and_large_hollow_bodies_ring_lower() {
        let knock = |r, j| Blow::hit(Material::Wood, r, j, 1.);
        assert!(knock(0.5, 20.).level > knock(0.5, 2.).level);
        assert!(knock(0.5, 2.).hz < knock(0.1, 2.).hz);
        assert!(knock(0.5, 2.).decay < Blow::hit(Material::Steel, 0.5, 2., 1.).decay);
    }
}
