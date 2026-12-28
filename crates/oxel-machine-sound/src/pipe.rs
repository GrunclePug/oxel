//! One-dimensional travelling pressure waves, from the collector through
//! two expansion chambers to the tip. Distance in metres, hot gas at 480 m/s.
use super::motor::{RATE, noise};

struct Tube<const N: usize> {
    waves: [[f32; 2]; N],
    cursor: usize,
}

impl<const N: usize> Tube<N> {
    const fn empty() -> Self {
        Self {
            waves: [[0.; 2]; N],
            cursor: 0,
        }
    }

    // Forward pressure reaching the right end, backward reaching the left.
    fn ends(&self, samples: f32) -> [f32; 2] {
        let samples = samples.clamp(1., (N - 1) as f32);
        let n = samples as usize;
        let i = (self.cursor + N - n) % N;
        let a = self.waves[i];
        let b = self.waves[(i + N - 1) % N];
        let t = samples - n as f32;
        [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
    }

    fn put(&mut self, forward: f32, backward: f32) {
        self.waves[self.cursor] = [forward, backward];
        self.cursor = (self.cursor + 1) % N;
    }
}

// Continuity of pressure and volume velocity at a step in section.
// r = (left area - right area) / (left area + right area).
fn junction(a: f32, b: f32, r: f32) -> (f32, f32) {
    let reflected = r * (a - b);
    (b + reflected, a + reflected)
}

pub(super) struct Pipe {
    feed: Tube<1024>,
    front: Tube<128>,
    neck: Tube<64>,
    rear: Tube<64>,
    tail: Tube<256>,
    delay: f32,
    lip: f32,
    low: f32,
    drift: f32,
    wind: f32,
    air: f32,
}

impl Pipe {
    pub fn new() -> Self {
        Self {
            feed: Tube::empty(),
            front: Tube::empty(),
            neck: Tube::empty(),
            rear: Tube::empty(),
            tail: Tube::empty(),
            delay: 0.,
            lip: 0.,
            low: 0.,
            drift: 0.,
            wind: 0.,
            air: 0.,
        }
    }

    pub fn reset(&mut self) {
        self.feed.waves.fill([0.; 2]);
        self.front.waves.fill([0.; 2]);
        self.neck.waves.fill([0.; 2]);
        self.rear.waves.fill([0.; 2]);
        self.tail.waves.fill([0.; 2]);
        self.delay = 0.;
        self.lip = 0.;
        self.low = 0.;
        self.wind = 0.;
        self.air = 0.;
        self.drift = 0.;
    }

    // The bends and the return through the pickup silencer add about
    // 28% to the run. Two lossy volumes roll off the upper orders at
    // roughly 140 Hz each. The reflected wave makes the round trip.
    pub fn truck(
        &mut self,
        pressure: f32,
        metres: f32,
        charge: f32,
        speed: f32,
        seed: &mut u32,
    ) -> (f32, f32) {
        let length = metres * (1.28 * RATE / 480.);
        if self.delay == 0. {
            self.delay = length;
        }
        self.delay += (length - self.delay) * 0.001;
        let [out, returning] = self.feed.ends(self.delay);
        self.lip += 0.018 * (out - self.lip);
        self.low += 0.018 * (self.lip - self.low);
        self.feed.put(pressure + 0.4 * returning, -self.low);
        // Pressure pulses modulate the turbulent wake. Slow eddies
        // carry the rumble. The air box radiates the faster ones.
        let air = noise(seed);
        self.air += 0.125 * (air - self.air);
        self.drift += 0.018 * (self.air - self.drift);
        self.wind += 0.15 * (self.air - self.wind);
        let flow = (0.64 * charge + speed * 0.005).min(1.8) * (0.32 + 6. * self.low.abs());
        let wake = flow * (1.55 * self.drift + 0.55 * (self.wind - self.drift));
        (
            0.43 * self.low + wake,
            0.75 * (self.wind - self.drift + 0.40 * (self.air - self.wind)),
        )
    }

    pub fn sample(&mut self, pressure: f32, metres: f32) -> f32 {
        let length = metres * (RATE / 480.);
        if self.delay == 0. {
            self.delay = length;
        }
        self.delay += (length - self.delay) * 0.001;
        let d = self.delay;
        let [a, returning] = self.feed.ends(0.61 * d);
        let [b, e] = self.front.ends(0.067 * d);
        let [c, f] = self.neck.ends(0.038 * d);
        let [h, g] = self.rear.ends(0.048 * d);
        let [out, i] = self.tail.ends(0.237 * d);
        // Effective chamber areas 3 and 2.33 times the pipe. Some of
        // each travelling wave is absorbed by the perforated lining.
        let (back, front) = junction(a, e, -0.5);
        let (front_back, neck) = junction(b, f, 0.5);
        let (neck_back, rear) = junction(c, g, -0.4);
        let (rear_back, tail) = junction(h, i, 0.4);
        self.feed.put(pressure + 0.42 * returning, back);
        self.front.put(0.91 * front, 0.91 * front_back);
        self.neck.put(neck, neck_back);
        self.rear.put(0.93 * rear, 0.93 * rear_back);
        // Open end: low frequencies reflect with reversed pressure,
        // high frequencies radiate more readily. Far-field sound follows
        // the rate of change of volume flow out of the aperture.
        self.lip += 0.25 * (out - self.lip);
        self.tail.put(tail, -0.83 * self.lip);
        let flow = out + 0.83 * self.lip;
        self.low += 0.014 * (flow - self.low);
        flow - self.low
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silencer_has_a_flight_time_and_decaying_returns() {
        for metres in [1., 4., 10.] {
            let mut pipe = Pipe::new();
            let arrival = (metres * RATE / 480.) as usize;
            let ir: Vec<_> = (0..arrival * 40)
                .map(|i| pipe.sample(f32::from(i == 0), metres))
                .collect();
            assert!(ir[..arrival - 4].iter().all(|&x| x == 0.));
            assert!(ir[arrival - 4..arrival + 5].iter().any(|&x| x > 0.05));
            assert!(ir[arrival + 6..arrival * 3].iter().any(|&x| x < -0.01));
            assert!(ir[arrival * 35..].iter().all(|x| x.abs() < 1e-5));
        }
    }
}
