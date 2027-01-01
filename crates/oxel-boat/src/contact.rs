//! Collect the implicit hull solver's substeps for a single world tick.
//! Keep the endpoints in hull axes until after drift and any origin change.
use crate::whitewater::{HullContact, Strip};
use crate::{Pose, foil::RHO, vessel::Vessel};
use glam::DVec3;
use std::sync::Arc;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default)]
struct Sample {
    inner: DVec3,
    root: DVec3,
    chine: DVec3,
    source: [DVec3; 2],
    load: DVec3,
    impulse: DVec3,
    carried: DVec3,
    volume: f64,
    thick_time: f64,
    touched: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub(crate) struct Contact {
    pub picture: Arc<HullContact>,
    rows: Vec<[Sample; 2]>,
    total: DVec3,
    other: DVec3,
}

impl Contact {
    pub fn rest(&mut self, dt: f64) {
        let report = Arc::make_mut(&mut self.picture);
        report.dt = dt;
        report.total = [0.; 3];
        report.other = [0.; 3];
        for s in &mut report.strips {
            s.load = [0.; 3];
            s.impulse = [0.; 3];
            s.velocity = [0.; 3];
            s.flow = 0.;
            s.thick = 0.;
        }
    }

    pub fn begin(&mut self, count: usize) {
        self.rows.clear();
        self.rows.resize(count, [Sample::default(); 2]);
        self.total = DVec3::ZERO;
        self.other = DVec3::ZERO;
    }

    pub fn read(&mut self, v: &Vessel, h: f64) {
        let wet = &v.wet;
        self.total -= DVec3::from_slice(&wet.impulse);
        self.other += wet.other;
        for (sums, feet) in self.rows.iter_mut().zip(&v.hull.bottom) {
            for (row, foot) in sums.iter_mut().zip(feet) {
                let Some(foot) = foot else {
                    // A station that dried in this tick may still owe spray.
                    row.root = row.inner;
                    continue;
                };
                row.touched = true;
                row.inner = foot.inner;
                row.root = foot.root;
                row.load += foot.load;
                if row.volume == 0. {
                    row.chine = foot.chine;
                }
                if let Some(jet) = foot.jet.filter(|&i| wet.spray[i].flow > 0.) {
                    row.source = [foot.inner, foot.root];
                    row.chine = foot.chine;
                    let s = &wet.spray[jet];
                    let volume = s.flow * h;
                    row.volume += volume;
                    row.carried += s.velocity * volume;
                    row.impulse += (s.velocity - s.current) * (RHO * volume);
                    row.thick_time += s.thick * h;
                }
            }
        }
    }

    /// The footprint that actually supplied the sheet, even if the last
    /// substep was dry. The instantaneous root is only for the picture.
    pub fn source(&self, s: &Strip) -> [DVec3; 2] {
        self.rows[s.station][usize::from(s.side < 0)].source
    }

    pub fn finish(&mut self, pose: &Pose, dt: f64, length: f64, width: f64) {
        // The previous picture may still be on its way to a display.
        if Arc::get_mut(&mut self.picture).is_none() {
            self.picture = Arc::default();
        }
        let contact = Arc::make_mut(&mut self.picture);
        contact.dt = dt;
        contact.length = length;
        contact.total = self.total.to_array();
        contact.other = self.other.to_array();
        contact.strips.clear();
        for side in [-1, 1] {
            for (station, pair) in self.rows.iter().enumerate() {
                let row = &pair[usize::from(side < 0)];
                if !row.touched {
                    continue;
                }
                let velocity = if row.volume > 0. {
                    row.carried / row.volume
                } else {
                    DVec3::ZERO
                };
                contact.strips.push(Strip {
                    station,
                    side,
                    width,
                    inner: pose.place(row.inner),
                    root: pose.place(row.root),
                    chine: pose.place(row.chine),
                    load: row.load.to_array(),
                    impulse: row.impulse.to_array(),
                    velocity: velocity.to_array(),
                    flow: row.volume / dt,
                    thick: row.thick_time / dt,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Boat,
        hull::{Foot, Spray},
    };
    use oxel_ground::Location;

    #[test]
    fn a_strip_can_dry_before_its_sheet_leaves() {
        let mut boat = Boat::landing_craft(Location::ZERO, 0.);
        let v = &mut boat.vessel;
        let mut contact = Contact::default();
        contact.begin(v.hull.count());
        let source = [DVec3::ZERO, DVec3::X];
        v.hull.bottom[0][0] = Some(Foot {
            inner: source[0],
            root: source[1],
            chine: DVec3::X,
            load: DVec3::NEG_Y,
            jet: Some(0),
        });
        v.wet.spray.push(Spray {
            station: 0,
            side: 1.,
            at: DVec3::X,
            from: DVec3::X * 0.5,
            current: DVec3::ZERO,
            velocity: DVec3::X * 5.,
            thick: 0.001,
            flow: 0.002,
        });
        let h = 1. / 120.;
        contact.read(v, h);
        v.hull.bottom[0][0] = None;
        v.wet.spray.clear();
        for _ in 1..8 {
            contact.read(v, h);
        }
        contact.finish(&boat.pose(), 8. * h, 0., 0.4);
        let s = contact
            .picture
            .strips
            .iter()
            .find(|s| (s.side, s.station) == (1, 0))
            .expect("port transom strip");
        assert_eq!(s.root, s.inner);
        assert_eq!(contact.source(s), source);
        assert!((s.flow - 0.002 / 8.).abs() < 1e-12);
    }
}
