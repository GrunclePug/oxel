//! Trace from one source to the head and four points half a metre away.
//! The world thread supplies the terrain and rigid-body intersection test.
use crate::Listener;
use glam::DVec3;

pub fn obstruction(
    listener: &Listener,
    from: DVec3,
    mut blocks: impl FnMut(DVec3, DVec3) -> bool,
) -> f32 {
    let side = listener.right * 0.5;
    let up = listener.right.cross(listener.forward) * 0.5;
    let hits = [DVec3::ZERO, side, -side, up, -up]
        .into_iter()
        .filter(|&d| blocks(from, listener.pos + d))
        .count();
    hits as f32 * 0.2
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    measured: Option<f64>,
    last: f64,
    target: f32,
    share: f32,
}
impl Screen {
    /// The share that was covered at the last [`Self::update`].
    pub fn share(&self) -> f32 {
        self.share
    }
    /// Time in seconds on the world clock. Reading a paused world twice
    /// cannot run the filter twice or cast another set of rays.
    pub fn update(&mut self, now: f64, probe: impl FnOnce() -> f32) -> f32 {
        let fresh = self.measured.is_none() || now < self.last || now - self.last > 0.5;
        if fresh || self.measured.is_some_and(|t| now - t >= 0.1 - 1e-9) {
            self.measured = Some(now);
            self.target = probe().clamp(0., 1.);
        }
        if fresh {
            self.share = self.target;
        } else {
            let step = -libm::expm1(-(now - self.last) / 0.08) as f32;
            self.share += step * (self.target - self.share);
        }
        self.last = now;
        self.share
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_doorway_covers_part_of_the_head_and_probes_follow_elapsed_time() {
        let share = obstruction(&Listener::default(), DVec3::Z * 6., |_, b| b.x <= 0.);
        assert_eq!(share, 0.8);
        let mut screen = Screen::default();
        assert_eq!(screen.update(0., || 0.), 0.);
        assert_eq!(screen.update(0.099, || panic!()), 0.);
        let first = screen.update(0.1, || share);
        assert!(first > 0. && first < share);
        assert_eq!(screen.update(0.1, || panic!()), first);
        assert!(screen.update(0.18, || panic!()) > 0.5);
        assert_eq!(screen.update(0., || 1.), 1.);
    }
}
