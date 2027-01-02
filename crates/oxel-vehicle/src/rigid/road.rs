//! What a ground gives to a truck beyond what it gives to everybody.
use super::{Cargo, Mould, Tread, TyreKind, Vehicle, bed};
use crate::build::Tyre;
use oxel_systems::{
    Body, Froth, Location, Push,
    ground::{
        Contact, Ground, Immersion, Jet, Reaction, Strength, Surface, Underside, Wave, Waves,
    },
    math::Vec3,
    skin::Skin,
};

pub(super) const DEFAULT_GRAVEL_D50: f64 = 0.0187;
/// Pressures in Pa at which a bed is asked for its strength, around those under
/// a pickup tyre.
pub const PLATE_PRESSURES: [f64; 2] = [5e4, 1e5];

/// How a wheel stands on its [`Contact`].
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Rolling {
    pub tyre: TyreKind,
    /// How large it is.
    pub size: Tyre,
    /// Middle of the wheel and its axle.
    pub hub: Vec3,
    pub axle: Vec3,
    /// Middle of the rubber that bears, from the middle of the tyre along the axle, m.
    /// On the side of a rut that is less than the whole tyre.
    pub across: f64,
    /// Snow carries this patch, including where individual lugs have cleared a cell.
    pub on_snow: bool,
    pub slip: f64,
    pub tread_speed: f64,
    /// Depth in m of the rut that the wheel comes to.
    pub rut: f64,
    /// Depth in m of the bed that slip drags along under the tyre as it rolls by.
    pub dragged: f64,
    /// Share of the voids between the lugs that is full, where no [`Tread`] says so.
    /// A tyre with 1 is smooth.
    pub coverage: f64,
    /// Angle in the material wheel frame at the pressure centre. Radians
    /// from -Y towards -Z about +X. Already accounts for spin and steering.
    pub patch_angle: f64,
}

/// A wheel or chassis contact with a solid in chart axes.
#[derive(Clone, Copy, Debug)]
pub struct SolidHit {
    /// Witness on the obstacle relative to the hub or chassis reference, m.
    pub arm: Vec3,
    /// Outward unit normal of the obstacle, pointing towards the vehicle.
    pub normal: Vec3,
    /// Obstacle index if mobile, `None` if immovable.
    pub body: Option<usize>,
    /// Velocity of the obstacle at the witness point for impulse resolution, m/s.
    pub velocity: Vec3,
    /// Kinematic witness drift rate of the interpolated obstacle pose over the tick, m/s.
    pub drift: Vec3,
    /// Kinematic angular velocity of the interpolated obstacle pose over the tick, rad/s.
    pub spin: Vec3,
    /// Effective 3×3 point mobility (m/(N s)) of the obstacle at the witness
    /// point after projecting out active immovable support directions.
    pub mobility: [Vec3; 3],
    /// Friction coefficient of the obstacle surface, if mobile.
    pub friction: Option<f64>,
}

/// Solids that can carry a wheel above the height field. They can present
/// an edge, a vertical face or an underside in any chart.
pub trait Obstacles: Send + Sync {
    /// Can anything reach the box about this point with these half sides?
    fn near(&self, at: Location, reach: f64) -> bool;
    /// Does any piece give way to a push? All vehicles share its place and the moment of
    /// [`Self::advance`], so they then take their turns one after the other.
    fn moves(&self) -> bool {
        false
    }
    /// Can a piece moving this tick reach the box? A loose piece at rest
    /// still counts for [`Self::moves`]. It need not wake a parked vehicle.
    fn moving_near(&self, at: Location, reach: f64) -> bool {
        self.moves() && self.near(at, reach)
    }
    /// Advance predicted mobile-body poses to fraction `alpha` in `[0, 1]` of this tick.
    fn advance(&self, _alpha: f64) {}
    /// For each piece within `travel` metres of the rubber, give its witness
    /// relative to the hub and its outward normal, both in chart axes.
    fn contacts(
        &self,
        hub: Location,
        tyre: &Mould,
        axle: Vec3,
        travel: f64,
        send: &mut dyn FnMut(SolidHit),
    );
    /// Obstacles whose owner leaves the chassis to this solver too. Send the witness
    /// relative to the body reference and the signed gap to its shell, in metres.
    fn hull(
        &self,
        _at: Location,
        _turn: oxel_systems::math::Quat,
        _shell: &[[Vec3; 2]],
        _travel: f64,
        _send: &mut dyn FnMut(SolidHit, f64),
    ) {
    }
    /// Deliver an impulse (N s) applied to mobile obstacle `body` at `point` along `normal`,
    /// returning the resulting angular velocity change (rad/s).
    fn push(&self, _body: usize, _point: Location, _normal: Vec3, _impulse: Vec3) -> Vec3 {
        [0.; 3]
    }
}

/// A [`Ground`] with wheels on it. Everything here has an answer for a road that
/// is hard, dry and clean.
pub trait Road: Ground {
    /// The origin of the local frame and the solid parts in reach this tick.
    fn obstacles(&self) -> Option<(Location, &dyn Obstacles)> {
        None
    }
    /// Just the surface fields a sliding chassis needs: height, normal
    /// and snow cover. Other fields need not be reconstructed.
    fn chassis(&self, x: f64, z: f64) -> Surface {
        self.sample(x, z)
    }
    /// Whether the whole box of half-width `reach` around a hub is
    /// above the ground. A road without a bound keeps the exact search.
    fn in_air(&self, _hub: Vec3, _reach: f64) -> bool {
        false
    }

    /// A just-promoted vehicle or a rejected far step needs fine supports
    /// before immersion and wheel contacts, even on a dormant patch.
    fn support(&mut self, _vehicle: &Vehicle) {}

    /// One reading of the coarse cell, its plate law and the height under
    /// pressure, with snow compaction work per unit area in J/m².
    /// Uniform test roads need no second representation.
    fn coarse(
        &self,
        x: f64,
        z: f64,
        pressure: f64,
        width: f64,
    ) -> (Surface, Option<bed::Bed>, f64, f64) {
        let s = self.sample(x, z);
        let work = if s.snow_depth > 0. {
            self.loading(x, z, pressure, width)
        } else {
            0.
        };
        (
            s,
            self.bed(x, z, width),
            self.loaded(x, z, pressure, width),
            work,
        )
    }
    /// The bearing of a distant wheel on hard pavement, without edits.
    fn pavement(&mut self, contact: Contact) {
        self.apply(contact);
    }
    /// Pressure and work left by a distant wheel without a tread raster.
    fn track(&mut self, contact: Contact) {
        self.apply(contact);
    }

    /// A run of distant vehicles on the same starting bed, in vehicle
    /// and wheel order. The flag says whether the tyre can leave a track.
    fn tracks(&mut self, prints: &mut dyn Iterator<Item = (Contact, bool)>) {
        for (contact, soft) in prints {
            if soft {
                self.track(contact);
            } else {
                self.pavement(contact);
            }
        }
    }

    /// Last completed revision. A road without change tracking samples the supports.
    fn revision(&self) -> u64 {
        0
    }
    /// True only if no ground or water within reach changed since that revision.
    fn unchanged(&self, _v: &Vehicle, _reach: f64, _since: u64) -> bool {
        false
    }
    /// How the vehicle stands and its wheels turn, once in every step of at most
    /// [`MAX_STEP`](super::MAX_STEP) and before they meet the ground in it.
    fn turns(&mut self, _vehicle: &Vehicle, _dt: f64) {}

    /// Deliver the solved contacts of one substep, in order. The solver
    /// calls only `roll` with this vehicle's treads and `apply` for its hull
    /// until it returns. The road can prepare those loads together.
    fn contacts(&mut self, vehicle: &mut Vehicle, send: impl FnOnce(&mut Vehicle, &mut Self))
    where
        Self: Sized,
    {
        send(vehicle, self);
    }

    /// The load of a wheel, whose tread is as it was before the ground takes from it
    /// and gives to it. A clean one gives none.
    fn roll(&mut self, contact: Contact, _rolling: Rolling, _tread: Option<&Tread>) {
        self.apply(contact)
    }
    /// Integrate each member against the ground at the start of a traffic
    /// step. Only the following serial pass can change that ground.
    fn traffic<T: Send>(&self, entries: &mut [T], run: impl Fn(&Self, &mut T) + Sync)
    where
        Self: Sized,
    {
        for e in entries {
            run(self, e);
        }
    }

    /// The answers of `find` for each wheel. It only reads the ground,
    /// so a ground with threads to spare can ask for all of them at once.
    fn wheels<T: Send, const W: usize>(&self, find: impl Fn(&Self, usize) -> T + Sync) -> [T; W]
    where
        Self: Sized,
    {
        std::array::from_fn(|i| find(self, i))
    }
    /// Work in J per square metre that it takes to press the ground down to
    /// [`Ground::loaded`] under the same load.
    fn loading(&self, _x: f64, _z: f64, _pressure: f64, _width: f64) -> f64 {
        0.
    }
    /// What a wheel this wide in m meets at a place that it comes to. None on
    /// ground that does not give way.
    fn bed(&self, x: f64, z: f64, width: f64) -> Option<bed::Bed> {
        let mut plates = [Strength::default(); 2];
        for (plate, p) in plates.iter_mut().zip(PLATE_PRESSURES) {
            *plate = self.strength(x, z, p, width)?;
        }
        Some(bed::Bed {
            rut: self.rut(x, z),
            ..bed::Bed::from_plates(PLATE_PRESSURES, plates)?
        })
    }

    /// Takes from the ground what sticks to a tyre, or gives back what falls off.
    fn exchange(&mut self, _request: Cargo) -> Cargo {
        Cargo::default()
    }
    /// Bulk kg per loose cubic metre in the same order as Cargo. A
    /// ground without a mineral inventory supplies no removable mass.
    fn mineral_density(&self) -> [f64; 4] {
        [0.; 4]
    }
    /// Local volume fractions in gravel, sand, dirt, mud order.
    fn mineral_fractions(&self, _x: f64, _z: f64) -> Option<[f64; 4]> {
        None
    }
    /// Median intermediate width in metres of the exposed gravel fraction.
    /// The default is the fine end of the measured gravel patches.
    fn gravel_d50(&self, _x: f64, _z: f64) -> f64 {
        DEFAULT_GRAVEL_D50
    }

    /// Depth in m of the undisturbed water that a wheel runs into, and how fast in
    /// m/s they meet. Ask before the wheel moves the water.
    fn oncoming_water(&mut self, _request: Immersion) -> [f64; 2] {
        [0.; 2]
    }
    /// [`Ground::immerse`] with the grooves of a tread. The wheel-fixed angle
    /// increases about +X from -Y toward -Z. Subtract spin from the angle in
    /// the supplied unspun fork frame.
    fn immerse_tread(&mut self, request: Immersion, _tread: &Tread, _spin: f64) -> Reaction {
        self.immerse(request)
    }
    /// The wheels of the vehicle whose first one has this number are about to meet the
    /// water for a step.
    fn wades(&mut self, _first: usize, _dt: f64) {}
    /// Let the wheels `meet` the water, each by its place on the vehicle. All of them find it
    /// as it is before any of them moves it, so none comes first, and a ground with
    /// threads to spare can let them meet it at once.
    fn wade<T: Send, const W: usize>(
        &mut self,
        first: usize,
        dt: f64,
        meet: impl Fn(&mut dyn Road, usize) -> T + Sync,
    ) -> [T; W]
    where
        Self: Sized,
    {
        self.wades(first, dt);
        std::array::from_fn(|i| meet(self, i))
    }
    /// One additional world-space impulse (N s, N m s) on the sprung
    /// body about vehicle.position. All other immersion queries see this
    /// same pose, before traction, braking and suspension projection.
    fn finish_immersion(&mut self, _vehicle: &Vehicle, _dt: f64) -> Reaction {
        Reaction::default()
    }
}

/// A road that somebody lends, for a vehicle that only gets a `dyn Road`. Its wheels
/// meet the ground one after the other.
pub struct Lent<'a>(pub &'a mut dyn Road);
impl Ground for Lent<'_> {
    fn gravity(&self) -> f64 {
        self.0.gravity()
    }
    fn sample(&self, x: f64, z: f64) -> Surface {
        self.0.sample(x, z)
    }
    fn height(&self, x: f64, z: f64) -> f64 {
        self.0.height(x, z)
    }
    fn loaded(&self, x: f64, z: f64, pressure: f64, width: f64) -> f64 {
        self.0.loaded(x, z, pressure, width)
    }
    fn rut(&self, x: f64, z: f64) -> f64 {
        self.0.rut(x, z)
    }
    fn strength(&self, x: f64, z: f64, pressure: f64, width: f64) -> Option<Strength> {
        self.0.strength(x, z, pressure, width)
    }
    fn apply(&mut self, contact: Contact) {
        self.0.apply(contact)
    }
    fn apply_shape(&mut self, contact: Contact, shape: &Underside) {
        self.0.apply_shape(contact, shape)
    }
    fn press(
        &mut self,
        who: u64,
        skin: &Skin,
        bodies: &[Body],
        due: &[Push],
        dt: f64,
    ) -> Vec<Push> {
        self.0.press(who, skin, bodies, due, dt)
    }
    fn immerse(&mut self, rod: Immersion) -> Reaction {
        self.0.immerse(rod)
    }
    fn stir(&mut self, point: Vec3, impulse: Vec3) -> Vec3 {
        self.0.stir(point, impulse)
    }
    fn peel(&mut self, jet: &Jet) -> Vec3 {
        self.0.peel(jet)
    }
    fn breathe(&mut self, point: Vec3, velocity: Vec3, air_m3: f64, largest_m: f64) {
        self.0.breathe(point, velocity, air_m3, largest_m)
    }
    fn froth(&mut self, from: Vec3, to: Vec3, radius: f64, froth: Froth) {
        self.0.froth(from, to, radius, froth)
    }
    fn wave(&self, x: f64, z: f64) -> Wave {
        self.0.wave(x, z)
    }
    fn wind_wave(&self, x: f64, z: f64) -> Wave {
        self.0.wind_wave(x, z)
    }
    fn waves(&mut self) -> Option<&mut dyn Waves> {
        self.0.waves()
    }
}
impl Road for Lent<'_> {
    fn obstacles(&self) -> Option<(Location, &dyn Obstacles)> {
        self.0.obstacles()
    }
    fn chassis(&self, x: f64, z: f64) -> Surface {
        self.0.chassis(x, z)
    }
    fn in_air(&self, hub: Vec3, reach: f64) -> bool {
        self.0.in_air(hub, reach)
    }
    fn coarse(
        &self,
        x: f64,
        z: f64,
        pressure: f64,
        width: f64,
    ) -> (Surface, Option<bed::Bed>, f64, f64) {
        self.0.coarse(x, z, pressure, width)
    }
    fn pavement(&mut self, contact: Contact) {
        self.0.pavement(contact);
    }
    fn track(&mut self, contact: Contact) {
        self.0.track(contact);
    }
    fn tracks(&mut self, prints: &mut dyn Iterator<Item = (Contact, bool)>) {
        self.0.tracks(prints);
    }

    fn revision(&self) -> u64 {
        self.0.revision()
    }
    fn unchanged(&self, v: &Vehicle, reach: f64, since: u64) -> bool {
        self.0.unchanged(v, reach, since)
    }
    fn support(&mut self, vehicle: &Vehicle) {
        self.0.support(vehicle);
    }
    fn turns(&mut self, vehicle: &Vehicle, dt: f64) {
        self.0.turns(vehicle, dt)
    }
    fn roll(&mut self, contact: Contact, rolling: Rolling, tread: Option<&Tread>) {
        self.0.roll(contact, rolling, tread)
    }
    fn loading(&self, x: f64, z: f64, pressure: f64, width: f64) -> f64 {
        self.0.loading(x, z, pressure, width)
    }
    fn bed(&self, x: f64, z: f64, width: f64) -> Option<bed::Bed> {
        self.0.bed(x, z, width)
    }
    fn exchange(&mut self, request: Cargo) -> Cargo {
        self.0.exchange(request)
    }
    fn mineral_density(&self) -> [f64; 4] {
        self.0.mineral_density()
    }
    fn mineral_fractions(&self, x: f64, z: f64) -> Option<[f64; 4]> {
        self.0.mineral_fractions(x, z)
    }
    fn gravel_d50(&self, x: f64, z: f64) -> f64 {
        self.0.gravel_d50(x, z)
    }
    fn oncoming_water(&mut self, request: Immersion) -> [f64; 2] {
        self.0.oncoming_water(request)
    }
    fn immerse_tread(&mut self, request: Immersion, tread: &Tread, spin: f64) -> Reaction {
        self.0.immerse_tread(request, tread, spin)
    }
    fn wades(&mut self, first: usize, dt: f64) {
        self.0.wades(first, dt)
    }
    fn finish_immersion(&mut self, vehicle: &Vehicle, dt: f64) -> Reaction {
        self.0.finish_immersion(vehicle, dt)
    }
}
