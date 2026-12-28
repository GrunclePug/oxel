//! Predict when a moving camera will see a page. The plan is independent
//! of the order in which workers finish and never waits for a completion.
use crate::{horizon::Horizon, surface::Pages};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy)]
pub struct Motion {
    /// Metres relative to the chart anchor, then metres per second.
    pub eye: [f32; 2],
    pub velocity: [f32; 2],
    /// Clockwise from the positive second axis, in radians and radians/s.
    pub yaw: f32,
    pub turn: f32,
    pub half_fov_tan: f32,
    pub ahead_s: f32,
}

#[derive(Clone, Copy)]
struct Footprint {
    centre: [f32; 2],
    half: f32,
}

#[derive(Clone)]
pub struct Interest(Arc<[AtomicBool]>);
impl Interest {
    /// Workers check again at pickup, and after IO before generating columns.
    pub fn wanted(&self, id: usize) -> bool {
        self.0[id].load(Ordering::Relaxed)
    }
}

pub struct Travel {
    tiles: Vec<Footprint>,
    interest: Interest,
    pending: Vec<bool>,
    order: Vec<(u32, usize)>,
}

impl Travel {
    pub fn new(view: &Horizon) -> Self {
        let n = view.tiles().len();
        let mut tiles = vec![
            Footprint {
                centre: [0.; 2],
                half: 0.
            };
            n
        ];
        for node in view.nodes().iter().filter(|n| n[7] != 0) {
            let pitch = f32::from_bits(node[2]);
            let half = 8. * node[6] as f32 * pitch;
            tiles[node[7] as usize - 1] = Footprint {
                centre: [0, 1].map(|i| f32::from_bits(node[i]) * pitch + half),
                half,
            };
        }
        Self {
            tiles,
            interest: Interest((0..n).map(|_| AtomicBool::new(false)).collect()),
            pending: vec![false; n],
            order: Vec::with_capacity(n),
        }
    }
    pub fn interest(&self) -> Interest {
        self.interest.clone()
    }
    /// Pin the present field first. Rank the rest by time to the swept
    /// field and then by distance. Never queue two reads of the same page.
    pub fn plan(&mut self, pages: &mut Pages, motion: Motion, limit: usize) -> &[(u32, usize)] {
        assert_eq!(self.tiles.len(), pages.directory_len());
        self.order.clear();
        pages.begin();
        let (s, c) = (libm::sinf(motion.yaw), libm::cosf(motion.yaw));
        let w = motion.half_fov_tan;
        let [dx, dy] = motion.velocity.map(|v| v * motion.ahead_s);
        let turn = motion.turn * motion.ahead_s;
        let angle = turn.abs();
        // A sweep narrower than a half-circle stays inside the starting
        // plane on the trailing side. Only the leading side opens.
        let narrow = angle + 2. * libm::atanf(w) < std::f32::consts::PI;
        let trailing = if !narrow {
            3
        } else if turn > 0. {
            1
        } else {
            2
        };
        let planes = [[s, c], [w * s + c, w * c - s], [w * s - c, w * c + s]]
            .map(|[a, b]| [a, b, a.abs() + b.abs(), -a * dx - b * dy]);
        for (
            id,
            &Footprint {
                centre: [x, y],
                half,
            },
        ) in self.tiles.iter().enumerate()
        {
            let [x, y] = [x - motion.eye[0], y - motion.eye[1]];
            // Rotating a plane normal changes its projection by at most
            // |normal| * swept angle * range. Bound range over all corners
            // and times by the endpoint L1 norms. This keeps the middle of
            // a turn even when neither endpoint sees a particular leaf.
            let rotation =
                angle * ((x.abs() + y.abs()).max((x - dx).abs() + (y - dy).abs()) + 2. * half);
            let mut enter = 0f32;
            let mut exit = 1f32;
            for (i, [a, b, n, shift]) in planes.into_iter().enumerate() {
                let side = a * x + b * y + n * half;
                let delta = if i == trailing {
                    shift
                } else {
                    shift + n * rotation
                };
                if side < 0. {
                    // Reject work entirely behind the eye at pickup, even
                    // when reversing would eventually reveal it again.
                    if i == 0 || side + delta < 0. {
                        enter = 2.;
                        break;
                    }
                    enter = enter.max(-side / delta);
                } else if side + delta < 0. {
                    exit = exit.min(-side / delta);
                }
            }
            if enter > exit || pages.prefix_len(id as u32) == 256 {
                self.interest.0[id].store(false, Ordering::Relaxed);
                continue;
            }
            let distance = x.abs().max(y.abs());
            // Quantise arrival to milliseconds, then prefer nearby terrain.
            let ms = (enter * motion.ahead_s * 1000.) as u32;
            let priority = (ms.min(65535) << 16) | ((distance * 4.) as u32).min(65535);
            self.order.push((priority, id));
        }
        // A distant resident cannot pin the last slot against closer
        // arrivals. Pending reads compete for the same finite working set.
        let slots = pages.capacity();
        if self.order.len() > slots {
            self.order.select_nth_unstable(slots);
            for &(_, id) in &self.order[slots..] {
                self.interest.0[id].store(false, Ordering::Relaxed);
            }
            self.order.truncate(slots);
        }
        self.order.retain(|&(_, id)| {
            self.interest.0[id].store(true, Ordering::Relaxed);
            pages.touch(id as u32).is_none() && !self.pending[id]
        });
        if self.order.len() > limit {
            self.order.select_nth_unstable(limit);
            self.order.truncate(limit);
        }
        self.order.sort_unstable();
        &self.order
    }
    pub fn submitted(&mut self, ids: &[usize]) {
        for &id in ids {
            self.pending[id] = true;
        }
    }
    /// Returns false when the camera has passed a job. Its bytes should
    /// go straight back to the worker pool, leaving current pages alone.
    pub fn completed(&mut self, id: usize) -> bool {
        self.pending[id] = false;
        self.interest.wanted(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (Travel, Pages, Motion, impl Fn([i128; 2]) -> usize) {
        let chart = Horizon::new(
            [0; 2],
            1.,
            7,
            [0., 0., 1.],
            0.0001,
            |_, _| [0., 2.],
            |_, _| true,
        );
        let motion = Motion {
            eye: [0.; 2],
            velocity: [0.; 2],
            yaw: 0.,
            turn: 0.,
            half_fov_tan: 0.8,
            ahead_s: 1.,
        };
        (
            Travel::new(&chart),
            Pages::with_limit(chart.tiles().len(), chart.tiles().len()),
            motion,
            move |site| chart.tiles().iter().position(|t| t.first == site).unwrap(),
        )
    }
    #[test]
    fn translation_during_a_turn_sweeps_the_middle_too() {
        let (mut t, mut p, mut m, at) = setup();
        m.velocity = [120., 0.];
        m.turn = std::f32::consts::FRAC_PI_2;
        t.plan(&mut p, m, 256);
        assert!(t.interest().wanted(at([64, 16])));
    }
    #[test]
    fn reverse_motion_does_not_keep_work_behind_the_eye() {
        let (mut t, mut p, mut m, at) = setup();
        m.eye = [0., 48.];
        m.velocity = [0., -80.];
        t.plan(&mut p, m, 256);
        assert!(!t.interest().wanted(at([0, 16])));
    }
    #[test]
    fn near_work_can_replace_a_visible_distant_page() {
        let (mut t, p, mut m, at) = setup();
        let mut p = Pages::with_limit(1, p.directory_len());
        let far = at([0, 96]);
        let near = at([0, 0]);
        m.eye = [8., 1.];
        p.install(far as u32, &[7; 256]).unwrap();
        let order = t.plan(&mut p, m, 1);
        assert_eq!(order[0].1, near);
        assert!(p.install(near as u32, &[8; 256]).is_some());
        assert!(!t.interest().wanted(far));
    }
    #[test]
    fn velocity_and_turn_advance_deadlines_and_cancel_old_work() {
        let chart = Horizon::new(
            [0; 2],
            1.,
            7,
            [0., 0., 1.],
            0.0001,
            |_, _| [0., 2.],
            |_, _| true,
        );
        let mut travel = Travel::new(&chart);
        let mut p = Pages::with_limit(256, chart.tiles().len());
        let at = |site| chart.tiles().iter().position(|t| t.first == site).unwrap();
        let moving = Motion {
            eye: [0.; 2],
            velocity: [80., 0.],
            yaw: 0.,
            turn: 0.,
            half_fov_tan: 0.25,
            ahead_s: 1.,
        };
        let lateral = at([64, 16]);
        let old = at([0, 16]);
        let worker = travel.interest();
        let requests = travel.plan(&mut p, moving, 256);
        let eta = |id| requests.iter().find(|(_, i)| *i == id).unwrap().0 >> 16;
        assert!(eta(old) < eta(lateral));
        travel.submitted(&[lateral, old]);
        assert!(worker.wanted(old));
        let stopped = Motion {
            velocity: [0.; 2],
            ..moving
        };
        travel.plan(&mut p, stopped, 256);
        assert!(!worker.wanted(lateral));
        assert!(!travel.completed(lateral));
        travel.plan(
            &mut p,
            Motion {
                turn: 1.4,
                ..stopped
            },
            256,
        );
        assert!(worker.wanted(lateral));
        travel.plan(
            &mut p,
            Motion {
                turn: -1.4,
                ..stopped
            },
            256,
        );
        assert!(!worker.wanted(lateral));
        travel.plan(
            &mut p,
            Motion {
                eye: [0., 48.],
                ..stopped
            },
            256,
        );
        assert!(!worker.wanted(old));
        assert!(!travel.completed(old));
    }
}
