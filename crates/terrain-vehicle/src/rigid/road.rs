//! What a ground gives to a truck beyond what it gives to everybody.
use super::{bed, Cargo, Tread, TyreKind, Vehicle};
use terrain_systems::ground::{Contact, Ground, Immersion, Reaction, Strength};
use terrain_systems::math::Vec3;

pub(super) const DEFAULT_GRAVEL_D50: f64 = 0.0187;
/// Pressures in Pa at which a bed is asked for its strength, around those under
/// a pickup tyre.
pub const PLATE_PRESSURES: [f64; 2] = [5e4, 1e5];

/// How a wheel stands on its [`Contact`].
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Rolling {
    pub tyre: TyreKind,
    /// Middle of the wheel and its axle.
    pub hub: Vec3,
    pub axle: Vec3,
    /// Middle of the rubber that bears, from the middle of the tyre along the axle, m.
    /// On the side of a rut that is less than the whole tyre.
    pub across: f64,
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

/// A [`Ground`] with wheels on it. Everything here has an answer for a road that
/// is hard, dry and clean.
pub trait Road: Ground {
    /// How the vehicle stands and its wheels turn, once in every step of at most
    /// [`MAX_STEP`](super::MAX_STEP) and before they meet the ground in it.
    fn turns(&mut self, _vehicle: &Vehicle, _dt: f64) {}

    /// The load of a wheel, whose tread is as it was before the ground takes from it
    /// and gives to it. A clean one gives none.
    fn roll(&mut self, contact: Contact, _rolling: Rolling, _tread: Option<&Tread>) {
        self.apply(contact)
    }
    /// The answers of `find` for the four wheels. It only reads the ground,
    /// so a ground with threads to spare can ask for all four at once.
    fn wheels<T: Send>(&self, find: impl Fn(&Self, usize) -> T + Sync) -> [T; 4]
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
    /// Let the four wheels `meet` the water, each by its number. All of them find it
    /// as it is before any of them moves it, so none comes first, and a ground with
    /// threads to spare can let them meet it at once.
    fn wade<T: Send>(&mut self, _dt: f64, meet: impl Fn(&mut dyn Road, usize) -> T + Sync) -> [T; 4]
    where
        Self: Sized,
    {
        std::array::from_fn(|i| meet(self, i))
    }
    /// One additional world-space impulse (N s, N m s) on the sprung
    /// body about vehicle.position. All eleven immersion queries see this
    /// same pose, before traction, braking and suspension projection.
    fn finish_immersion(&mut self, _vehicle: &Vehicle, _dt: f64) -> Reaction {
        Reaction::default()
    }
}
