//! Only the owner predicts a pickup. Other clients draw a chassis, and
//! outside the contact horizon derive its wheels from the fleet build.
use super::*;
use glam::{DQuat, DVec3};
use oxel_vehicle::{rigid::Wheel, traffic::Traffic};

#[derive(Clone, Copy)]
struct Observer {
    at: Location,
    velocity: DVec3,
}

impl Observer {
    fn far(self, p: &Pose) -> bool {
        if p.at.chart != self.at.chart {
            return true;
        }
        let traffic = Traffic::default();
        let dr = DVec3::from(p.at.relative_to(self.at));
        let dv = DVec3::from(p.velocity) - self.velocity;
        // Restore full wheels before a fast approach reaches the near
        // zone. Both players still get the exact chassis on every turn.
        let time = if dv.length_squared() == 0. {
            0.
        } else {
            (-dr.dot(dv) / dv.length_squared()).clamp(0., traffic.ahead)
        };
        (dr + dv * time).length() > traffic.near + traffic.margin
    }
}

impl Frame {
    fn observer(&self) -> Option<Observer> {
        self.mine().map(|row| Observer {
            at: row.pose.at,
            velocity: row.pose.velocity.into(),
        })
    }

    pub(super) fn shorten(&mut self) {
        let Some(eye) = self.observer() else { return };
        for row in &mut self.guests {
            if !row.pose.hubs.is_empty() && eye.far(&row.pose) {
                row.pose.hubs.clear();
            }
        }
    }

    pub(super) fn wheels(&mut self) -> std::io::Result<()> {
        let eye = self.observer();
        for row in &mut self.guests {
            if row.kind == Kind::Person {
                let p = &row.pose;
                let count = p.hubs.len();
                let unit = |q| (DQuat::from_array(q).length_squared() - 1.).abs() <= 1e-5;
                // Only two hands on a bike, a complete fall or no extra pivots.
                if !matches!(count, 0 | 2 | oxel_walker::skeleton::MAJOR_JOINTS)
                    || !unit(p.turn)
                    || !p.velocity.into_iter().all(f64::is_finite)
                    || !p.at.local.into_iter().all(f64::is_finite)
                    || p.hubs
                        .iter()
                        .any(|&(at, q)| !unit(q) || !at.local.into_iter().all(f64::is_finite))
                {
                    return Err(state::invalid("invalid walker picture"));
                }
                continue;
            }
            let Some(build) = row.kind.build() else {
                continue;
            };
            let p = &mut row.pose;
            if p.hubs.len() == build.mounts.len() {
                continue;
            }
            if !p.hubs.is_empty() || !eye.is_some_and(|v| v.far(p)) {
                return Err(state::invalid("missing wheels on a nearby vehicle"));
            }
            let rotation = DQuat::from_array(p.turn);
            p.hubs
                .extend(build.mounts.iter().enumerate().map(|(i, mount)| {
                    let mut wheel = Wheel::on(*mount);
                    if let Some(mm) = row.trim.as_ref().and_then(|t| t.travel.get(i)) {
                        wheel.travel = f64::from(*mm) * 1e-3;
                    }
                    let delta = rotation * DVec3::from(wheel.local_position());
                    (p.at.translated(delta.to_array()), p.turn)
                }));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::restart::Rig;
    fn view(z: f64, closing: f64, other: Kind) -> Frame {
        let guests = [Kind::Pickup, other]
            .into_iter()
            .enumerate()
            .map(|(id, kind)| {
                let at = Location::new(0., 0., if id == 0 { 0. } else { z });
                let mut rig = Rig::on_map(id, at, 4 + 8 * id, kind.build().expect("road vehicle"));
                if id == 1 {
                    rig.body.orientation = DQuat::from_rotation_y(0.4).to_array();
                    rig.body.velocity[2] = -closing;
                    for (i, w) in rig.body.wheels.iter_mut().enumerate() {
                        w.spin = 0.73 * (i + 1) as f64;
                    }
                }
                rig.body.sync_wheels();
                GuestRow {
                    id,
                    kind,
                    driver: Some(id as u8),
                    owner: Some(id as u8),
                    length: 0.,
                    trim: (kind == Kind::Pickup).then(|| rig.trim()),
                    finish: None,
                    aboard: None,
                    crew: None,
                    pose: rig.picture(),
                }
            })
            .collect();
        Frame {
            guests,
            tick: 42,
            seat: 0,
            dug: [0; SEATS],
            prints: None,
            lag_ms: 0,
            says: None,
            cells: vec![],
            area: Window::new(Location::ZERO, [0; 32]),
        }
    }

    #[test]
    fn a_distant_driver_keeps_full_wheels_at_home_and_regains_them_on_approach() -> Result<()> {
        for kind in [
            Kind::Pickup,
            Kind::Motorcycle,
            Kind::Sixwheeler,
            Kind::Sedan,
            Kind::Buggy,
            Kind::Rally,
        ] {
            for (z, closing, short) in [(110., 5., true), (80., 25., false), (30., 0., false)] {
                let mut original = view(z, closing, kind);
                if kind == Kind::Motorcycle {
                    original.guests[1].pose.stand = 137;
                }
                let seats = original.guests.clone();
                let full = miniz_oxide::deflate::compress_to_vec_zlib(
                    &state::encode(*b"VIEW", VERSION, &original)?,
                    6,
                );
                let bytes = original.pages().next().expect("one page")?;
                let mut page = None;
                Frame::append(&mut page, &bytes, &mut Default::default())?;
                let mut f = page.expect("view");
                assert_eq!(f.guests[0].pose.hubs.len(), 4);
                assert_eq!(f.guests[1].pose.hubs.is_empty(), short);
                if short {
                    println!(
                        "{kind:?} with full wheels {} B, distant {} B",
                        full.len(),
                        bytes.len()
                    );
                    assert!(bytes.len() < full.len());
                }
                f.wheels()?;
                for (sent, got) in seats.iter().zip(&f.guests) {
                    assert_eq!(got.pose.at, sent.pose.at);
                    assert_eq!(got.pose.velocity, sent.pose.velocity);
                    assert_eq!(got.pose.turn, sent.pose.turn);
                    assert_eq!(got.pose.stand, sent.pose.stand);
                    assert_eq!(got.pose.hubs.len(), sent.pose.hubs.len());
                    for (a, b) in sent.pose.hubs.iter().zip(&got.pose.hubs) {
                        assert!(DVec3::from(a.0.relative_to(b.0)).length() < 0.001);
                    }
                }
                if !short {
                    f.guests[1].pose.hubs.clear();
                    assert!(f.wheels().is_err());
                }
            }
        }
        Ok(())
    }
}
