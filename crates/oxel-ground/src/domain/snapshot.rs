//! A server checkpoint describes a tick boundary. The surrounding world supplies
//! the same authored site, attached systems, and vehicle build on both machines.
use super::*;
use crate::checkpoint::{fields, invalid, take};
use oxel_systems::state;
use std::io;

const KIND: [u8; 4] = *b"OXGD";
const VERSION: u16 = 5;
// Only the portable domain envelope gains a ledger. The column bands of
// an existing WorldStore are unchanged.
const WITH_HEAT: u16 = 6;
const WITH_BODY_IMPULSE: u16 = 7;
const WITH_SPENT_TAGS: u16 = 8;
const SEPARATE: &[&str] = &["ground", "pickup", "faces", "orders"];

// The session owns every slot in these ports and restores complete contact
// groups through oxel-bodies. A normal Domain checkpoint still refuses a yard.
const WITH_BODY_ROWS: &[&str] = &[
    "ground", "pickup", "faces", "orders", "yard", "bodies", "pieces", "skins", "pushes",
];

fields!(
    Coupling, origin, marks, soil, trace, debris, shots, murk, foam, swell, pressure, memory,
    hulls, party, hull, guest, elapsed, wet_near, skins
);

impl Domain {
    /// Exact state between ticks, including the graph timeline, active solver
    /// surfaces, sleeping ground, contacts, airborne matter and reference pickup.
    /// The caller must checkpoint its own drivers and externally owned laws too.
    pub fn checkpoint(&self) -> io::Result<Vec<u8>> {
        self.checkpoint_except(SEPARATE)
    }
    /// The caller saves all body slots, contact groups and their geometry
    /// separately in the same commit. Only for an externally owned yard.
    pub fn checkpoint_with_body_rows(&self) -> io::Result<Vec<u8>> {
        self.checkpoint_except(WITH_BODY_ROWS)
    }
    /// Capture the same tick as [`Self::checkpoint_with_body_rows`] for a worker.
    /// The worker owns the snapshot and may encode it again after a failed save.
    pub fn freeze_with_body_rows(
        &self,
    ) -> io::Result<impl Fn() -> io::Result<Vec<u8>> + Send + 'static + use<>> {
        let terrain = self
            .bed
            .map
            .freeze(self.checkpoint_prefix(WITH_BODY_ROWS)?)?;
        let dynamics = self.write_dynamics(Vec::new())?;
        let version = self.checkpoint_version();
        Ok(move || {
            let mut out = terrain()?;
            out.extend_from_slice(&dynamics);
            state::envelope(KIND, version, &out)
        })
    }

    fn checkpoint_except(&self, separate: &[&str]) -> io::Result<Vec<u8>> {
        let out = self.checkpoint_prefix(separate)?;
        let out = self.bed.map.write_fields(out)?;
        let out = self.bed.map.write_sleeping(out)?;
        state::envelope(KIND, self.checkpoint_version(), &self.write_dynamics(out)?)
    }

    fn checkpoint_version(&self) -> u16 {
        if self.bed.debris.has_spent_tags() {
            WITH_SPENT_TAGS
        } else if self.bed.trace.body_solid_impulse_ns != [0.; 3] {
            WITH_BODY_IMPULSE
        } else if self.bed.map.samples_heat() {
            WITH_HEAT
        } else {
            VERSION
        }
    }

    fn checkpoint_prefix(&self, separate: &[&str]) -> io::Result<Vec<u8>> {
        self.can_snapshot()?;
        let graph = self.tick.graph.save_except(separate).map_err(invalid)?;
        // The Domain's load-bearing rest state lives in the atlas. Only a
        // free-standing server rig uses the separate vehicle parking aid.
        let vehicle = self
            .pickup
            .then(|| rig::state::encode(&self.truck, &rig::rigid::Parking::default()))
            .transpose()?;
        let out = postcard::to_extend(
            &(
                self.bed.map.site.corners(),
                self.bed.map.site.is_fine(),
                self.pickup,
                (self.forcing, self.air_law),
                self.tide,
                &self.laden,
                self.centre,
                self.focus,
                self.tick.graph.look(&self.tick.orders).detail == Detail::Far,
                self.placements,
                self.safe,
                self.tick.guest_steps,
                vehicle,
                graph,
            ),
            Vec::new(),
        )
        .map_err(invalid)?;
        self.bed.write_fields(out)
    }

    fn write_dynamics(&self, out: Vec<u8>) -> io::Result<Vec<u8>> {
        let out = postcard::to_extend(&**self.tick.graph.look(&self.tick.dynamics), out)
            .map_err(invalid)?;
        let out = postcard::to_extend(&self.bed.map.resolution, out).map_err(invalid)?;
        if self.bed.debris.has_spent_tags() {
            let out = postcard::to_extend(&self.bed.map.samples_heat(), out).map_err(invalid)?;
            let out = self.bed.map.write_heat(out)?;
            let out =
                postcard::to_extend(&self.bed.trace.body_solid_impulse_ns, out).map_err(invalid)?;
            postcard::to_extend(&self.bed.debris.spent_tags(), out).map_err(invalid)
        } else if self.bed.trace.body_solid_impulse_ns != [0.; 3] {
            let out = postcard::to_extend(&self.bed.map.samples_heat(), out).map_err(invalid)?;
            let out = self.bed.map.write_heat(out)?;
            postcard::to_extend(&self.bed.trace.body_solid_impulse_ns, out).map_err(invalid)
        } else {
            self.bed.map.write_heat(out)
        }
    }

    fn can_snapshot(&self) -> io::Result<()> {
        if self.above.is_some() || self.counted.is_some() || self.bed.map.sea.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "checkpoint the external sky or open sea with its owner",
            ));
        }
        Ok(())
    }

    /// Resume a trusted checkpoint from the same generator and system set.
    /// The version and checksum are checked before anything is decoded.
    pub fn restore(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.restore_except(bytes, SEPARATE)
    }
    /// Restore into a fresh graph with the same systems, before installing
    /// the complete external body rows from this checkpoint's commit.
    pub fn restore_with_body_rows(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.restore_except(bytes, WITH_BODY_ROWS)
    }
    fn restore_except(&mut self, bytes: &[u8], separate: &[&str]) -> io::Result<()> {
        self.can_snapshot()?;
        #[cfg(feature = "store")]
        if self.store_enabled() {
            return Err(io::Error::other(
                "close the ground store before replacing the world",
            ));
        }
        let (mut input, version) = state::payload(KIND, WITH_SPENT_TAGS, bytes)
            .map(|d| (d, WITH_SPENT_TAGS))
            .or_else(|_| {
                state::payload(KIND, WITH_BODY_IMPULSE, bytes).map(|d| (d, WITH_BODY_IMPULSE))
            })
            .or_else(|_| state::payload(KIND, WITH_HEAT, bytes).map(|d| (d, WITH_HEAT)))
            .or_else(|_| state::payload(KIND, VERSION, bytes).map(|d| (d, VERSION)))
            .or_else(|_| state::payload(KIND, 3, bytes).map(|d| (d, 3)))?;
        let site = &self.bed.map.site;
        let (walls, fine, pickup): (Option<[Location; 2]>, bool, bool) = take(&mut input)?;
        let (
            (forcing, air_law),
            tide,
            laden,
            centre,
            focus,
            distant,
            placements,
            safe,
            guest_steps,
        ) = take(&mut input)?;
        let (vehicle, graph): (Option<&[u8]>, &[u8]) = take(&mut input)?;
        if site.corners() != walls
            || site.is_fine() != fine
            || self.pickup != pickup
            || vehicle.is_some() != pickup
        {
            return Err(invalid("ground checkpoint belongs to another domain"));
        }
        let truck = match vehicle {
            Some(bytes) => rig::state::decode(bytes)?.0,
            None => self.truck.clone(),
        };
        let mut bed = Coupling::new(Atlas::new(site.clone()), Location::ZERO);
        bed.read_fields(&mut input)?;
        bed.map.read_fields(&mut input)?;
        bed.map.read_sleeping(&mut input)?;
        bed.map.reindex()?;
        bed.map.parked.resume(&truck);
        bed.map.imprints.guest = !pickup;
        bed.map.pickup = pickup;
        let dynamics: Dynamics = take(&mut input)?;
        if version == 3 {
            bed.map.resolution.heights.resize(bed.map.centres.len(), 0.);
        } else {
            bed.map.resolution = take(&mut input)?;
            if !bed.map.resolution.valid(bed.map.centres.len()) {
                return Err(invalid("invalid ground step table or centres"));
            }
        }
        if version == WITH_HEAT {
            bed.map.read_heat(&mut input)?;
        } else if version == WITH_BODY_IMPULSE || version == WITH_SPENT_TAGS {
            let has_heat: bool = take(&mut input)?;
            if has_heat {
                bed.map.read_heat(&mut input)?;
            }
            bed.trace.body_solid_impulse_ns = take(&mut input)?;
            if version == WITH_SPENT_TAGS {
                let spent: Vec<(u32, u32)> = take(&mut input)?;
                bed.debris.restore_spent_tags(&spent)?;
            }
        }
        if !input.is_empty() {
            return Err(invalid("trailing ground checkpoint bytes"));
        }
        // Preserve existing public port handles and installed guest systems.
        let old = self.tick.graph.save_except(separate).map_err(invalid)?;
        let water = self.bed.map.water.detail != WaterDetail::Off;
        let previous = std::mem::take(&mut **self.tick.graph.edit(&self.tick.dynamics));
        self.tick.flow(bed.map.water.detail != WaterDetail::Off);
        let previous_air = std::mem::replace(
            &mut *self.tick.graph.edit(&self.tick.ports.air),
            Self::air_field(air_law),
        );
        // Restore separately saved inputs before the graph restores each
        // reader's last seen revision. A later edit would dirty those readers.
        **self.tick.graph.edit(&self.tick.dynamics) = dynamics;
        let previous_detail = std::mem::replace(
            &mut self.tick.graph.edit(&self.tick.orders).detail,
            if distant { Detail::Far } else { Detail::Full },
        );
        if let Err(error) = self.tick.graph.load_except(graph, separate) {
            self.tick.flow(water);
            self.tick.graph.edit(&self.tick.orders).detail = previous_detail;
            *self.tick.graph.edit(&self.tick.ports.air) = previous_air;
            **self.tick.graph.edit(&self.tick.dynamics) = previous;
            self.tick
                .graph
                .load_except(&old, separate)
                .map_err(invalid)?;
            return Err(invalid(error));
        }
        self.tick.guest_steps = guest_steps;
        self.id = Self::next_id();
        #[cfg(feature = "store")]
        self.show_prints(None);
        self.bed = bed;
        self.truck = truck;
        self.forcing = forcing;
        self.tide = tide;
        self.laden = laden;
        self.centre = centre;
        self.focus = focus;
        self.placements = placements;
        self.safe = safe;
        self.air_law = air_law;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_domain_restores_the_same_system_clocks() -> io::Result<()> {
        let make = || Domain::new_empty(|_: [f64; 2]| crate::Column::default());
        let a = make();
        let bytes = a.checkpoint()?;
        let mut b = make();
        b.restore(&bytes)?;
        assert!(b.checkpoint()? == bytes);
        Ok(())
    }

    #[test]
    fn version_three_had_default_rings_and_no_altitudes() {
        let mut world =
            Domain::new_box(|_: [f64; 2]| crate::Column::default(), [[0., 0.], [1., 1.]]);
        world.set_centres(&[Location::at_cell(64, 32)]);
        world.step_empty(1. / 60., Location::ZERO);
        let current = world.checkpoint().unwrap();
        let body = state::payload(KIND, VERSION, &current).unwrap();
        let appendix = postcard::to_allocvec(&world.bed.map.resolution).unwrap();
        let old =
            state::envelope(KIND, 3, body.strip_suffix(appendix.as_slice()).unwrap()).unwrap();
        world.set_centres(&[]);
        world.set_resolution(crate::Resolution {
            adaptive: false,
            ..Default::default()
        });
        world.restore(&old).unwrap();
        assert_eq!(world.resolution(), crate::Resolution::default());
        assert!(world.resolution_zones().is_empty());
        assert_eq!(world.bed.map.resolution.heights, [0.]);
        assert!(world.checkpoint().unwrap() == current);
    }

    #[test]
    fn body_solid_impulse_round_trips_and_legacy_v5_still_restores() -> io::Result<()> {
        let make = || Domain::new_empty(|_: [f64; 2]| crate::Column::default());
        let (mut a, mut b) = (make(), make());
        let legacy = a.checkpoint()?;
        assert!(state::payload(KIND, VERSION, &legacy).is_ok());
        a.bed.trace.body_solid_impulse_ns = [0.01, -0.02, 0.03];
        let v7 = a.checkpoint()?;
        assert!(state::payload(KIND, WITH_BODY_IMPULSE, &v7).is_ok());
        b.restore(&v7)?;
        assert_eq!(b.diagnostics().body_solid_impulse_ns, [0.01, -0.02, 0.03]);
        assert!(b.checkpoint()? == v7);
        b.restore(&legacy)?;
        assert_eq!(b.diagnostics().body_solid_impulse_ns, [0.; 3]);
        Ok(())
    }

    #[test]
    fn old_two_grain_checkpoint_restores_and_spent_round_trips() -> io::Result<()> {
        #[derive(serde::Serialize)]
        struct OldTag {
            id: u32,
            age: f64,
            birth: f64,
            rides: f64,
            free: ([f64; 3], [f64; 3], [f64; 3]),
        }
        let make = || Domain::new_empty(|_: [f64; 2]| crate::Column::default());
        let (mut a, mut b) = (make(), make());
        let mut expected_old_tags = Vec::new();
        for i in 0..2 {
            let pos = [i as f64 * 0.1, 1., 0.];
            let g = oxel_soil::Grain::new(pos, [0.; 3], [0., 0., 0., 1e-4]);
            a.bed.debris.throw(Location::ZERO, g);
            expected_old_tags.push(OldTag {
                id: (i + 1) as u32,
                age: 0.,
                birth: 0.,
                rides: 0.,
                free: (pos, [0.; 3], pos),
            });
        }
        let old_tag_bytes = postcard::to_allocvec(&expected_old_tags).unwrap();
        let current = a.checkpoint()?;
        let body = state::payload(KIND, VERSION, &current)?;
        // Verify the two-grain v5 checkpoint uses the exact legacy Tag layout (no inline spent bool).
        assert!(
            body.windows(old_tag_bytes.len())
                .any(|w| w == old_tag_bytes.as_slice()),
            "expected two-grain Tag vector in legacy pre-spent layout"
        );
        b.restore(&current)?;
        assert_eq!(b.bed.debris.soil_in_flight(), 2);
        assert_eq!(
            b.bed
                .debris
                .cloud_grains()
                .iter()
                .map(|&(_, spent)| spent)
                .collect::<Vec<_>>(),
            vec![false, false]
        );
        // Verify a spent grain emits version 8 and round-trips spent flags cleanly.
        let mut c = make();
        let g1 = oxel_soil::Grain::new([0., 1., 0.], [0.; 3], [0., 0., 0., 1e-4]);
        let g2 = oxel_soil::Grain::new([0.1, 1., 0.], [0.; 3], [0., 0., 0., 1e-4]);
        c.bed.debris.throw_spent(Location::ZERO, g1, false);
        c.bed.debris.throw_spent(Location::ZERO, g2, true);
        let saved = c.checkpoint()?;
        assert!(state::payload(KIND, WITH_SPENT_TAGS, &saved).is_ok());
        let mut d = make();
        d.restore(&saved)?;
        assert_eq!(d.bed.debris.soil_in_flight(), 2);
        assert_eq!(
            d.bed
                .debris
                .cloud_grains()
                .iter()
                .map(|&(_, spent)| spent)
                .collect::<Vec<_>>(),
            vec![false, true]
        );
        assert!(d.checkpoint()? == saved);
        Ok(())
    }
}
