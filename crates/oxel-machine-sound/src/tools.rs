//! Convert the work at a tool and the recoil of flying debris into short sounds.
use oxel_audio::live::impacts::{Blow, Material};

#[derive(Clone, Copy, Default)]
pub struct Wrench {
    pub nut: usize,
    pub tool: usize,
    pub radians: f64,
    pub torque: f64,
    pub blows: u32,
    pub held: bool,
}

impl Wrench {
    /// One click per tooth of a 24-tooth ratchet, or the actual hammer
    /// blows of an impact driver. Fingers alone have no metal to strike.
    pub fn click(self, old: Self) -> Blow {
        if self.tool == 0 {
            return Blow::default();
        }
        if self.tool != old.tool || self.nut != old.nut || self.held != old.held {
            return Blow::lever();
        }
        if !self.held {
            return Blow::default();
        }
        if self.blows > old.blows {
            return Blow::hit(Material::Steel, 0.055, 1.4, 3.);
        }
        let tooth = std::f64::consts::TAU / 24.;
        if (self.radians / tooth).round() != (old.radians / tooth).round() {
            return Blow::hit(Material::Steel, 0.027, 0.04 + self.torque.abs() * 0.002, 1.);
        }
        Blow::default()
    }
}

#[derive(Clone, Copy)]
pub enum Work {
    Dig,
    Tip,
    Pour,
    Blast,
    Grade,
}

impl Work {
    /// Approximate one scoop or cluster of drops at a time. Rate is in
    /// simulated seconds, independent of how many ticks fit in one.
    pub fn stroke(
        self,
        ground: Material,
        radius: f64,
        strength: f64,
        elapsed: &mut f64,
        dt: f64,
    ) -> Blow {
        let (period, speed, size) = match self {
            Self::Dig => (0.13, 2.4, 0.19),
            Self::Tip => (0.06, 1.8, 0.08),
            Self::Pour => (0.04, 3., 0.11),
            Self::Blast => (0.22, 15., 1.),
            Self::Grade => (0.09, 0.8, 0.21),
        };
        *elapsed -= dt;
        if *elapsed > 0. {
            return Blow::default();
        }
        // A slow tick can cover several strokes. Only the latest is heard.
        *elapsed = (*elapsed + period).max(0.);
        let load = strength.abs() * radius.max(0.);
        if matches!(self, Self::Blast) {
            return Blow::blast(load * 200.);
        }
        let material = if matches!(self, Self::Pour) {
            Material::Water
        } else {
            ground
        };
        Blow::hit(material, size, load, speed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_pour_cannot_leave_overdue_strokes() {
        let mut until = 0.;
        for _ in 0..150 {
            Work::Pour.stroke(Material::Water, 1., 1., &mut until, 1. / 15.);
        }
        Work::Pour.stroke(Material::Water, 1., 1., &mut until, 1. / 240.);
        assert!(until > 0. && until < 0.04);
    }
}
