//! Take the flow, loads and spray from the same step that made the visible wake.
use glam::DVec3;
use oxel_audio::live::Path;
use oxel_boat::Boat;
use oxel_ground::Domain;
use oxel_machine_sound::Water;

pub(super) fn water(boat: &Boat, world: &Domain, path: Path) -> Water {
    let mut water = Water {
        path,
        ..Water::default()
    };
    if boat.rests() {
        return water;
    }
    let v = &boat.vessel;
    let [x, z] = world.sample(boat.pose().at).flow;
    let current = DVec3::new(x, 0., z);
    if v.wet.volume > 0. {
        let way = v.body.velocity - current;
        water.speed = way.with_y(0.).length() as f32;
        // The forward half of the wetted length moves aft as the bow rises.
        // Remove the steady support of displaced water from each line.
        let loads = &v.wet.loads;
        water.bow = loads[loads.len() / 2..]
            .iter()
            .map(|&(_, _, [force, buoyancy])| (force - buoyancy).max(0.))
            .sum::<f64>() as f32;
        water.spray = v.wet.spray.iter().map(|s| s.flow).sum::<f64>() as f32;
    }
    // Power left in the water after thrust does work on the boat.
    for d in &v.drives {
        let lean = d.lean(v.wheel);
        let hub = d.pivot + lean * (d.hub - d.pivot);
        let arm = v.body.turn * (hub - v.centre);
        let along = (v.body.point(arm) - current).dot(v.body.turn * lean * DVec3::Z);
        water.wash += (d.torque * d.spin - d.thrust * along).max(0.) as f32;
    }
    water
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_boat::body::Sea;
    use oxel_ground::{Column, Location};

    #[test]
    fn hull_noise_requires_contact_but_propellers_can_stir_water_at_rest() {
        let world = Domain::new_empty(|_: [f64; 2]| Column {
            height: -5.,
            water_level: Some(0.),
            ..Column::default()
        });
        let mut boat = Boat::landing_craft(Location::ZERO, 0.);
        let controls = |boat: &Boat| water(boat, &world, Path::default());
        boat.vessel.body.velocity = DVec3::Z * 8.;
        boat.vessel.step(&Sea::default(), 1. / 120.);
        assert!(controls(&boat).speed > 7.);
        boat.vessel.body.velocity = DVec3::ZERO;
        boat.vessel.body.spin = DVec3::ZERO;
        let drive = &mut boat.vessel.drives[0];
        drive.spin = 100.;
        drive.torque = 40.;
        let still = controls(&boat);
        assert_eq!(still.speed, 0.);
        assert!(still.wash >= 4000.);

        boat.vessel.body.at.y += 5.;
        boat.vessel.body.velocity = DVec3::Z * 8.;
        boat.vessel.step(&Sea::default(), 1. / 120.);
        let dry = controls(&boat);
        assert_eq!([dry.speed, dry.spray, dry.bow], [0.; 3]);
    }
}
