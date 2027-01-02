//! The gate of layers against each other, for whatever a step does to them.
use glam::{DVec3, Vec3A};
use oxel_bodies::cloth::{
    Fabric, Sheet, Weave,
    near::{Near, crossed},
    wide::{N, Trio},
};

/// Small numbers without a pattern, from -1 to 1.
struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 23) as f32 - 1.
    }
    fn way(&mut self) -> Vec3A {
        Vec3A::new(self.roll(), self.roll(), self.roll())
    }
}

/// Steps that throw points anywhere, by up to four cells: all of them on their own, in
/// waves, or together to one place. Hands lead some of them, and those do not give way.
/// How many points were stopped, and how often that ran out of its turns.
fn throw(turns: Option<usize>, seeds: std::ops::Range<u64>) -> [usize; 2] {
    let f = Fabric::canvas();
    let sheet = Sheet::rectangle([9, 9], 0.1, &f);
    let cut = Weave::new(sheet.clone(), f);
    let (n, at) = (cut.len(), |k: usize| k / 9 * cut.wide + k % 9);
    let mut sum = [0; 2];
    for seed in seeds {
        let mut dice = Dice((seed + 1) * 0x9e37_79b9_7f4a_7c15);
        let mut near = Near::new(&sheet, cut.wide, cut.rows, f.thick as f32, 0.3);
        near.turns = turns.unwrap_or(near.turns);
        let free = 1. - 0.1 * (seed % 8) as f32;
        let light: Vec<f32> = (0..n + N).map(|_| f32::from(dice.roll() < free)).collect();
        let (start, mut go) = (Trio::new(n + N), Trio::new(n + N));
        for k in 0..81 {
            let flat = Vec3A::new((k % 9) as f32, 0., (k / 9) as f32);
            go.set(at(k), flat * 0.1);
        }
        for step in 0..120 {
            let from = go.clone();
            let far = 0.4 * (0.5 + 0.5 * dice.roll()).powi(3);
            let (one, two) = (dice.way(), dice.way() * 9.);
            let middle = (0..81).map(|k| from.get(at(k))).sum::<Vec3A>() / 81.;
            for k in (0..81).map(at) {
                let x = from.get(k);
                let more = match step % 4 {
                    0 => dice.way() * far,
                    1 => one * (far * (two.dot(x) + two.x).sin()),
                    2 => (middle - x) * (0.5 + 0.7 * dice.roll()),
                    _ => (one * far + (middle - x) * 0.3) * two.dot(x).cos(),
                };
                go.set(k, x + more);
            }
            let mut place = go.clone();
            near.look(&from, &place);
            near.gate(&start, &mut place, &mut go, &light, &from);
            let x: Vec<DVec3> = (0..n).map(|k| go.get(k).as_dvec3()).collect();
            assert!(x.iter().all(|x| x.is_finite()));
            let count = crossed(&sheet, &x, at);
            assert_eq!(count, 0, "seed {seed}, step {step}");
        }
        sum = [sum[0] + near.tally.stopped, sum[1] + near.tally.spent];
    }
    sum
}

/// It ends, whatever a step does, and with nothing crossed. Without a limit it went round
/// for ever in one of the first of these.
#[test]
fn no_throw_puts_a_cloth_through_itself() {
    let [stopped, spent] = throw(None, 0..80);
    println!("{stopped} points stopped in 9600 steps, {spent} times out of turns");
    assert!(stopped > 1000, "only {stopped} points had to be stopped");
    assert!(spent < 96, "it ran out of turns {spent} times");
}
/// The same where the turns are used up at once, all the time.
#[test]
fn nor_when_the_turns_run_out() {
    for turns in [0, 1, 2] {
        let [stopped, spent] = throw(Some(turns), 0..24);
        println!("{turns} turns: {stopped} points stopped, {spent} times out of turns");
        assert!(spent > 20, "{turns} turns ran out only {spent} times");
    }
}
