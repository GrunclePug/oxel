//! Somebody who flies, the drill in their hands, and the block around them.
use crate::{
    levels::{Levels, Part},
    rock::{self, CUBE, Cell, Edits, PITCH},
    save::Save,
};
use anyhow::Result;
use std::{path::Path, time::Duration};

/// How close the eye gets to rock, in metres.
const REACH: f64 = 0.4;
/// How far the drill reaches from the eye, in metres.
const DRILL: f64 = 6.;

#[derive(Clone, Copy, Default)]
pub struct Input {
    /// Right, forward and up, each from -1 to 1.
    pub go: [f64; 3],
    pub fast: bool,
    pub drill: bool,
}

pub struct Game {
    /// The smallest cube with the eye, and metres from its low corner.
    pub cube: Cell,
    pub at: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    /// Metres per second.
    pub speed: f64,
    pub radius: f64,
    pub marks: bool,
    pub ghost: bool,
    pub help: bool,
    pub levels: Levels,
    pub edits: Edits,
    pub save: Option<Save>,
    pub clock: Duration,
    /// Slowest and usual recent picture in milliseconds.
    pub picture_ms: [f64; 2],
}

pub const START: ([f64; 3], f64, f64) = ([2., 2., 3.], 0.6, -0.25);

impl Game {
    pub fn new(file: Option<&Path>) -> Result<Self> {
        let (save, edits) = match file.map(Save::open).transpose()? {
            Some((save, edits)) => (Some(save), edits),
            None => (None, Edits::new()),
        };
        let mut levels = Levels::new()?;
        levels.changed(
            &edits
                .iter()
                .map(|(c, b)| (*c, b.clone()))
                .collect::<Vec<_>>(),
        );
        let (at, yaw, pitch) = START;
        Ok(Self {
            cube: [0; 3],
            at,
            yaw,
            pitch,
            speed: 10.,
            radius: 1.5,
            marks: false,
            ghost: false,
            help: true,
            levels,
            edits,
            save,
            clock: Duration::ZERO,
            picture_ms: [0.; 2],
        })
    }

    /// Where the eye looks, its right and its up. North is the second axis.
    pub fn axes(&self) -> [[f32; 3]; 3] {
        let (s, c) = (libm::sin(self.yaw), libm::cos(self.yaw));
        let (t, d) = (libm::sin(self.pitch), libm::cos(self.pitch));
        [[s * d, c * d, t], [c, -s, 0.], [-s * t, -c * t, d]].map(|a| a.map(|v| v as f32))
    }

    pub fn turn(&mut self, right: f64, up: f64) {
        self.yaw = (self.yaw + right).rem_euclid(std::f64::consts::TAU);
        self.pitch = (self.pitch + up).clamp(-1.55, 1.55);
    }

    pub fn jump(&mut self, cube: Cell) {
        self.cube = cube;
    }

    fn solid(&self, at: [f64; 3]) -> bool {
        rock::at(&self.edits, rock::cell(self.cube, at)) != 0
    }

    /// Take a ball out of the rock, in metres from the cube of the eye.
    pub fn dig(&mut self, at: [f64; 3], radius: f64) {
        let changed = rock::drill(&mut self.edits, self.cube, at, radius);
        self.levels.changed(&changed);
        if let Some(save) = &mut self.save {
            save.changed(&changed);
        }
    }

    pub fn step(&mut self, input: Input, dt: f64) {
        self.clock += Duration::from_secs_f64(dt);
        let [forward, right, _] = self.axes();
        if input.drill {
            // The tip is where the beam meets rock, or just ahead of the eye.
            let steps = (DRILL / PITCH) as i32 * 2;
            let along = |s: i32| {
                let far = f64::from(s) * PITCH / 2.;
                std::array::from_fn(|k| self.at[k] + f64::from(forward[k]) * far)
            };
            if let Some(tip) = (0..=steps).map(along).find(|&p| self.solid(p)) {
                self.dig(tip, self.radius);
            }
        }
        let pace = self.speed * if input.fast { 10. } else { 1. } * dt;
        let way: [f64; 3] = std::array::from_fn(|k| {
            let up = if k == 2 { input.go[2] } else { 0. };
            (f64::from(right[k]) * input.go[0] + f64::from(forward[k]) * input.go[1] + up) * pace
        });
        // Steps shorter than a cell, so that nobody flies through a wall.
        let long = way.iter().fold(0_f64, |a, v| a.max(v.abs()));
        let parts = if self.ghost || self.far_from_rock(long) {
            1.
        } else {
            (long / PITCH).ceil().max(1.)
        };
        for _ in 0..parts as u32 {
            for k in 0..3 {
                let d = way[k] / parts;
                let mut next = self.at;
                next[k] += d;
                let mut edge = next;
                edge[k] += REACH * d.signum();
                if self.ghost || d == 0. || !self.solid(edge) || self.solid(self.at) {
                    self.at = next;
                }
            }
        }
        for k in 0..3 {
            let over = (self.at[k] / CUBE).floor();
            self.cube[k] += over as i128;
            self.at[k] -= over * CUBE;
        }
    }
    fn far_from_rock(&self, way: f64) -> bool {
        self.cube[2] as f64 * CUBE + self.at[2] > way + 1.
    }

    /// Once a picture. Hands finished boxes to whoever draws them.
    pub fn stream(&mut self, upload: impl FnMut(usize, Part<'_>)) {
        self.levels.update(self.cube, upload);
        if let Some(save) = &mut self.save {
            save.update(self.clock, &self.edits);
        }
    }

    pub fn close(&mut self) -> Result<()> {
        self.save
            .take()
            .map_or(Ok(()), |save| save.close(&self.edits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drill_opens_the_way_that_rock_blocks() {
        let mut game = Game::new(None).unwrap();
        game.pitch = -1.55;
        let ahead = Input {
            go: [0., 1., 0.],
            ..Input::default()
        };
        let height = |g: &Game| g.cube[2] as f64 * CUBE + g.at[2];
        for _ in 0..120 {
            game.step(ahead, 1. / 60.);
        }
        assert!((0.0..1.).contains(&height(&game)), "stands on the block");
        for _ in 0..240 {
            game.step(
                Input {
                    drill: true,
                    ..ahead
                },
                1. / 60.,
            );
        }
        assert!(height(&game) < -20., "drilled down to {}", height(&game));
    }
}
