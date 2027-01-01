//! Ownership survives disconnects. A shared key lends the controls only.
use crate::rig::{DT, wheel_surface};
use anyhow::{Result, ensure};
use oxel_coat::Base;
use oxel_ground::{
    Domain, Ground, Location, Worn,
    systems::{Push, ground::Surface, pieces::Pieces, state},
};
use oxel_vehicle::{
    Controls, Detail, Road, Vehicle,
    rigid::{Lent, Parking},
    traffic::Candidate,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub enum Keys {
    #[default]
    Owner,
    SharedWhenParked,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Seat {
    origin: Location,
    owner: u64,
    driver: Option<u64>,
    controls: Controls,
}

#[derive(Clone)]
pub struct Rig {
    seat: Seat,
    pub body: Vehicle,
    pub coats: Vec<Worn>,
    pub park: Parking,
    /// Whoever has their hands on it.
    pub hold: oxel_walker::motorcycle::Hold,
    // The requested solver for this tick. Vehicle carries the one that
    // actually ran, including fallback, across both ticks and saves.
    detail: Detail,
    // Only the saved copy owns this. Live pushes belong to the graph.
    pub(super) pending: Push,
    // Rebuilt once from the saved build. The solver recognises its
    // geometry by the identity of the shared piece list.
    // With somebody in it, and without.
    solid: [Option<Pieces>; 2],
    #[cfg(test)]
    pub(super) pushes: Vec<Push>,
    // Transient edge since the last handoff to the writer.
    left: bool,
    sleeping: bool,
    // Whether the driver wants to get off a motorcycle.
    parts: bool,
    parting: oxel_walker::motorcycle::Parting,
}

#[derive(Default)]
pub struct Concrete;
impl Ground for Concrete {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
}
impl Road for Concrete {}

/// The height and the water of the world from a place, to put something down there.
struct Dry<'a>(&'a Domain, Location);
impl Ground for Dry<'_> {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let here = self.0.sample(self.1.translated([x, 0., z]));
        Surface {
            height: here.height - self.1.local[1],
            water_depth: here.water,
            normal: here.normal,
            ..Surface::default()
        }
    }
}
impl Road for Dry<'_> {}

impl Rig {
    pub fn new(id: usize) -> Self {
        Self {
            seat: Seat {
                origin: Location::at_cell(id as i128 * 512, 0),
                owner: id as u64,
                driver: None,
                controls: Controls {
                    brake: true,
                    ..Controls::default()
                },
            },
            body: Vehicle {
                first: 4 * id,
                ..Vehicle::default()
            },
            coats: vec![],
            park: Parking::default(),
            hold: Default::default(),
            detail: Detail::Full,
            pending: Push::default(),
            solid: [None, None],
            #[cfg(test)]
            pushes: vec![],
            left: false,
            sleeping: false,
            parts: false,
            parting: Default::default(),
        }
    }

    pub fn take(&mut self, player: u64, keys: Keys) -> Result<()> {
        ensure!(self.seat.driver.is_none(), "seat occupied");
        ensure!(
            self.seat.owner == player
                || (matches!(keys, Keys::SharedWhenParked) && self.park.asleep()),
            "no key for this vehicle"
        );
        self.seat.driver = Some(player);
        self.seat.controls.engine_off = false;
        self.body.side_stand(false);
        self.detail = Detail::Full;
        self.park.wake();
        Ok(())
    }

    pub fn drive(&mut self, player: u64, input: Controls) -> Result<()> {
        ensure!(self.seat.driver == Some(player), "not driving this vehicle");
        self.body.side_stand(false);
        self.parts = false;
        self.seat.controls = input;
        Ok(())
    }

    /// Nobody can pick it up where it lies.
    pub fn lost(&self, world: &Domain) -> bool {
        let at = self.seat.origin.translated(self.body.position);
        self.hold.lost(&self.body, world.sample(at).water)
    }

    /// Set it upright on dry ground, as near as there is any.
    pub fn rescue(&mut self, world: &mut Domain) {
        let origin = self.seat.origin;
        let [x, z] = self.body.dry(&Dry(world, origin));
        world.load_ground_at(origin.translated([x, 0., z]));
        let ground = Dry(world, origin);
        let yaw = self.body.faces([x, z], self.body.yaw(), &ground);
        self.body.relocate(x, z, yaw, &Dry(world, origin));
        world.let_go(self.body.first);
        if self.seat.driver.is_none() {
            self.body.rest_on_stand();
        }
        self.hold = Default::default();
        self.park.wake();
    }

    pub fn ready_to_leave(&mut self) -> bool {
        if self.parting.lets_go(&self.body) {
            return true;
        }
        self.parts = true;
        self.brake();
        self.seat.controls.steer = 0.;
        self.body.side_stand(true);
        false
    }

    /// One tick in which the driver may be waiting to get off.
    pub fn waits(&mut self, dt: f64) {
        let wants = self.parts && self.seat.driver.is_some();
        self.parting.step(wants, &self.body, dt);
    }

    pub fn leave(&mut self, player: u64) {
        if self.seat.driver == Some(player) {
            self.seat.driver = None;
            self.left = true;
            self.body.release_rider();
            self.seat.controls = Controls {
                brake: true,
                engine_off: self.body.stance.is_some(),
                tyre: self.seat.controls.tyre,
                ..Controls::default()
            };
        }
    }

    pub fn save_now(&mut self) -> bool {
        let asleep = self.park.asleep();
        let settled = asleep && !self.sleeping;
        self.sleeping = asleep;
        std::mem::take(&mut self.left) || settled
    }

    pub fn step(&mut self, road: &mut impl Road) {
        if self.park.rests(&self.body, road) {
            return;
        }
        self.body.step(DT, self.seat.controls, road);
        if self.seat.driver.is_none() {
            self.park.settle(&mut self.body, road, DT);
        }
    }

    pub fn driving_car(id: usize, car: &crate::rig::Car) -> Result<Vec<u8>> {
        Self::from_car(id, car)?.encode()
    }
    pub fn from_car(id: usize, car: &crate::rig::Car) -> Result<Self> {
        let mut rig = Self::new(id);
        rig.take(id as u64, Keys::Owner)?;
        let crate::rig::Car {
            body,
            coats,
            origin,
            controls,
            calls: _,
        } = car;
        rig.seat.origin = *origin;
        rig.drive(id as u64, *controls)?;
        rig.body = body.clone();
        rig.coats = coats.clone();
        Ok(rig)
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        let vehicle = oxel_vehicle::state::encode(&self.body, &self.park)?;
        let coats: Vec<Vec<u8>> = self
            .coats
            .iter()
            .map(|w| oxel_coat::state::encode(&w.coat))
            .collect::<std::io::Result<_>>()?;
        Ok(state::encode(
            *b"SEAT",
            4,
            &(self.seat, vehicle, coats, self.pending),
        )?)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let (seat, vehicle, raw_coats, pending): (Seat, Vec<u8>, Vec<Vec<u8>>, Push) =
            if let Ok(row) = state::decode(*b"SEAT", 4, bytes) {
                row
            } else {
                let (seat, vehicle, coats) = state::decode(*b"SEAT", 3, bytes)?;
                (seat, vehicle, coats, Push::default())
            };
        ensure!(
            pending.six.into_iter().all(f64::is_finite),
            "bad vehicle push"
        );
        let (mut body, park) = oxel_vehicle::state::decode(&vehicle)?;
        let mut seat = seat;
        if seat.driver.is_none() && body.stance.is_some() && !seat.controls.engine_off {
            // Older rigs did not distinguish a parked bike from one with a
            // rider at the controls. An upright one was left on its stand.
            seat.controls.engine_off = true;
            body.rest_on_stand();
        }
        ensure!(
            raw_coats.is_empty() || raw_coats.len() == body.wheels.len(),
            "incompatible wheel coat count"
        );
        let coats = raw_coats
            .iter()
            .zip(&body.wheels)
            .map(|(raw, w)| {
                let (surface, _) = wheel_surface(w.mount.tyre.radius, w.mount.tyre.width);
                oxel_coat::state::decode(raw, surface, Base::RUBBER).map(Worn::new)
            })
            .collect::<std::io::Result<Vec<_>>>()?;
        ensure!(
            seat.origin.local.into_iter().all(f64::is_finite)
                && (seat.driver.is_some() || seat.controls.brake && seat.controls.throttle == 0.)
                && (seat.driver.is_none() || !park.asleep()),
            "invalid seat"
        );
        Ok(Self {
            seat,
            body,
            coats,
            pending,
            detail: Detail::Full,
            sleeping: park.asleep(),
            parts: false,
            parting: Default::default(),
            park,
            hold: Default::default(),
            solid: [None, None],
            #[cfg(test)]
            pushes: vec![],
            left: false,
        })
    }

    pub fn parked(id: usize) -> Result<Self> {
        let mut rig = Self::new(id);
        rig.take(id as u64, Keys::Owner)?;
        rig.leave(id as u64);
        for _ in 0..360 {
            rig.step(&mut Concrete);
            if rig.park.asleep() {
                return Ok(rig);
            }
        }
        anyhow::bail!("pickup failed to settle")
    }

    pub fn relocate_parked(&mut self, id: usize) {
        self.seat.owner = id as u64;
        self.seat.origin = Location::at_cell(id as i128 * 512, 0);
        self.body.first = id * 4;
    }
}

impl Rig {
    pub fn trim(&self) -> crate::Trim {
        let mut trim = crate::Trim {
            brake: self.seat.controls.brake,
            gaze: (self.seat.controls.steer * f64::from(i8::MAX)).round() as i8,
            ..Default::default()
        };
        for (i, w) in self.body.wheels.iter().take(4).enumerate() {
            trim.travel[i] = (w.travel * 1e3).round() as i16;
            if w.normal_load > 0. {
                trim.squash[i] = (w.deflection * 1e3).round() as u8;
            }
        }
        trim
    }
    pub fn picture(&self) -> crate::Pose {
        let at = |p| self.seat.origin.translated(p);
        crate::Pose {
            at: at(self.body.position),
            turn: self.body.orientation,
            velocity: self.body.velocity,
            hubs: self
                .body
                .wheels
                .iter()
                .map(|w| (at(w.position), w.orientation))
                .collect(),
            stand: (self.body.stand_travel() * 255.).round() as u8,
            squat: [0; 2],
            asleep: self.park.asleep(),
        }
    }

    pub fn brake(&mut self) {
        self.seat.controls.throttle = 0.;
        self.seat.controls.brake = true;
    }
    pub fn abandon(&mut self) {
        if let Some(driver) = self.seat.driver {
            self.leave(driver);
        }
    }

    pub fn owner(&self) -> u64 {
        self.seat.owner
    }
    pub fn on_map(
        id: usize,
        at: Location,
        first: usize,
        build: std::sync::Arc<oxel_vehicle::Build>,
    ) -> Self {
        let mut rig = Self::new(id);
        rig.body = Vehicle::new(build);
        rig.body.first = first;
        rig.body.rest_on_stand();
        rig.seat.controls.engine_off = rig.body.stance.is_some();
        rig.coats = crate::rig::wheel_coats(&rig.body);
        rig.seat.origin = at;
        rig
    }

    pub fn candidate(&mut self) -> Option<Candidate<'_>> {
        if self.seat.driver.is_some() {
            return None;
        }
        Some(Candidate {
            at: self.seat.origin.translated(self.body.position),
            vehicle: &self.body,
            asleep: self.park.asleep(),
            next: &mut self.detail,
        })
    }

    pub fn wears(&self) -> bool {
        !self.park.asleep() && self.body.detail() == Detail::Full
    }

    pub fn wear(&mut self, world: &mut oxel_ground::Domain) {
        crate::rig::wear_wheels(&self.body, self.seat.origin, &mut self.coats, world, DT);
    }

    fn centre(&mut self, origin: Location) {
        if self.seat.origin != origin {
            self.body.translate(self.seat.origin.relative_to(origin));
            self.seat.origin = origin;
        }
    }
}

impl oxel_bodies::bumps::Mover for Rig {
    fn solid(&mut self) -> Vec<(oxel_ground::systems::Body, Pieces)> {
        let at = oxel_ground::Guest::at(self);
        let body = oxel_bodies::bumps::vehicle_body(&self.body, at, DT);
        let alone = self.seat.driver.is_none();
        let pieces = self.solid[usize::from(alone)].get_or_insert_with(|| {
            // The shell and fixed hubs stand in for the vehicle in body and
            // trunk contacts. Letting them intercept thrown soil feeds the
            // tyres' own spray back into the ruts and pushes the truck again.
            let build = &self.body.build;
            let full = if alone {
                build.pieces_alone()
            } else {
                build.pieces()
            };
            Pieces::new(full.iter().cloned().map(|mut p| {
                p.meets.grains = false;
                p
            }))
            .rubbing(full.friction)
        });
        vec![(body, pieces.clone())]
    }

    fn shove(&mut self, _: usize, push: oxel_ground::systems::Push) {
        #[cfg(test)]
        self.pushes.push(push);
        if oxel_bodies::bumps::shove_vehicle(&mut self.body, &mut self.park, push) {
            self.detail = Detail::Full;
        }
    }
}

impl oxel_ground::Guest for Rig {
    fn first_wheel(&self) -> Option<usize> {
        Some(self.body.first)
    }
    fn at(&self) -> Location {
        self.seat.origin.translated(self.body.position)
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        if self.detail == Detail::Far {
            return;
        }
        for wheel in &self.body.wheels {
            hold(self.seat.origin.translated(wheel.position));
        }
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!("pickup borrows a road")
    }
    fn undisturbed(&mut self, road: &dyn Road, origin: Location) -> bool {
        self.centre(origin);
        if self.seat.driver.is_some() {
            return false;
        }
        let slept = self.park.asleep();
        if !self.park.rests(&self.body, road) {
            if slept {
                self.detail = Detail::Full;
            }
            self.park.settle(&mut self.body, road, DT);
        }
        self.park.asleep()
    }
    fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, Controls)> {
        self.centre(origin);
        // Keep the concrete road and parallel wheel searches for full contact.
        (self.detail == Detail::Full).then_some((&mut self.body, self.seat.controls))
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        self.centre(origin);
        let was = self.body.detail();
        self.body
            .step_at(self.detail, dt, self.seat.controls, &mut Lent(road));
        if was == Detail::Full && self.body.detail() == Detail::Far {
            // Keep every gram of tread load. With no fine exchanges on
            // coarse cells, the next dip must start at the returning axle.
            for w in &mut self.coats {
                w.moved();
            }
        }
    }
}
#[test]
fn leave_brakes_until_still_and_only_lends_with_the_switch() -> Result<()> {
    let mut rig = Rig::new(7);
    rig.take(7, Keys::Owner)?;
    rig.drive(
        7,
        Controls {
            throttle: 0.5,
            ..Controls::default()
        },
    )?;
    for _ in 0..60 {
        rig.step(&mut Concrete);
    }
    assert!(rig.body.speed() > 0.);
    rig.leave(7);
    assert!(rig.seat.controls.brake && rig.seat.controls.throttle == 0.);
    assert!(rig.take(8, Keys::SharedWhenParked).is_err());
    for _ in 0..480 {
        rig.step(&mut Concrete);
    }
    let mut rig = Rig::decode(&rig.encode()?)?;
    assert!(rig.park.asleep());
    let still = rig.encode()?;
    for _ in 0..120 {
        rig.step(&mut Concrete);
    }
    assert_eq!(still, rig.encode()?);
    assert!(rig.take(8, Keys::Owner).is_err());
    rig.take(8, Keys::SharedWhenParked)?;
    assert!(!rig.park.asleep());
    assert!(rig.take(7, Keys::Owner).is_err());
    rig.leave(8);
    rig.take(7, Keys::Owner)?;
    assert!(rig.drive(8, Controls::default()).is_err());
    Ok(())
}

#[test]
fn restored_sedan_brakes_like_the_same_rig_that_kept_driving() -> Result<()> {
    let build = oxel_vehicle::fleet::sedan();
    assert_ne!(build.aids.slip, oxel_vehicle::fleet::pickup().aids.slip);
    let mut running = Rig::new(1);
    running.body = Vehicle::new(build.clone());
    running.body.first = 4;
    running.take(1, Keys::Owner)?;
    running.drive(
        1,
        Controls {
            throttle: 0.75,
            ..Controls::default()
        },
    )?;
    for _ in 0..120 {
        running.step(&mut Concrete);
    }
    assert!(running.body.speed() > 0.);
    let saved = running.encode()?;
    let mut back = Rig::decode(&saved)?;
    assert_eq!(back.body.build.name, build.name);
    assert_eq!(back.body.build.aids, build.aids);
    assert_eq!(back.encode()?, saved);
    for car in [&mut running, &mut back] {
        car.drive(
            1,
            Controls {
                brake: true,
                ..Controls::default()
            },
        )?;
        for _ in 0..120 {
            car.step(&mut Concrete);
        }
    }
    assert_eq!(back.encode()?, running.encode()?);
    Ok(())
}

#[test]
fn an_empty_motorcycle_needs_its_stand_after_a_restart() -> Result<()> {
    let mut bike = Rig::on_map(1, Location::ZERO, 8, oxel_vehicle::fleet::motorcycle());
    bike.take(1, Keys::Owner)?;
    bike.drive(
        1,
        Controls {
            brake: true,
            ..Controls::default()
        },
    )?;
    for _ in 0..120 {
        bike.step(&mut Concrete);
    }
    for _ in 0..240 {
        if bike.ready_to_leave() {
            break;
        }
        bike.step(&mut Concrete);
    }
    assert!(bike.body.stand_shoe().is_some());
    bike.leave(1);
    for _ in 0..480 {
        bike.step(&mut Concrete);
    }
    for mut rig in [bike.clone(), Rig::decode(&bike.encode()?)?] {
        for _ in 0..480 {
            rig.step(&mut Concrete);
        }
        assert!(rig.body.stand_load() > 100. && !rig.body.fallen);
        assert_eq!(rig.body.feet(), [0.; 2]);
        assert!((rig.body.mass() - 204.).abs() < 1e-5);
    }
    Ok(())
}
