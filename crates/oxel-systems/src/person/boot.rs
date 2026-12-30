//! The heel and ball that press on a bed, on foot or astride a vehicle.
use super::mm;
use crate::ground::Underside;
use std::sync::LazyLock;

/// Boot of size 43: length and width of the sole.
pub const SOLE: [f64; 2] = [mm(295), mm(110)];
/// One half of the sole, m². It bears all of the weight while somebody walks:
/// first the heel and then the ball. Richmond et al. 2019 count with 52 kPa
/// under a soldier.
pub const AREA: f64 = 0.5 * SOLE[0] * SOLE[1];
/// From the middle of the sole to the middle of each half, m.
pub const HALVES: f64 = 0.25 * SOLE[0];

/// Recess between the rows and columns of lugs.
pub const LUG: f64 = mm(4);
/// From the centre of the sole back to the ankle.
pub const BEHIND: f64 = 0.5 * mm(149);

/// A bend in the forefoot lets the heel lift before the toes do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Heel,
    Ball,
    Toes,
}
impl Part {
    /// Centre along the sole and length of the part in contact, m.
    pub fn patch(self, length: f64) -> [f64; 2] {
        let quarter = 0.25 * length;
        match self {
            Self::Heel => [-quarter, 2. * quarter],
            Self::Ball => [quarter, 2. * quarter],
            Self::Toes => [quarter + 0.5 * quarter, quarter],
        }
    }
}

/// One pair for each fit. A change of load does not rebuild the tread.
#[derive(Debug)]
pub struct Soles {
    size: [f64; 2],
    parts: [[Underside; 2]; 3],
    area: [f64; 3],
}
impl PartialEq for Soles {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size
    }
}
impl Soles {
    pub fn new(size: [f64; 2]) -> Self {
        let parts = [Part::Heel, Part::Ball, Part::Toes]
            .map(|part| [true, false].map(|left| half(left, part, size)));
        let area = parts.each_ref().map(|s| s[0].bearing(LUG).max(LUG * LUG));
        Self { size, parts, area }
    }
    /// The lugs actually resting on the bed, m².
    pub fn area(&self, part: Part) -> f64 {
        self.area[part as usize]
    }
    pub fn get(&self, left: bool, part: Part) -> &Underside {
        &self.parts[part as usize][usize::from(!left)]
    }
}

/// The size of the boots in the mesh.
pub static STOCK: LazyLock<Soles> = LazyLock::new(|| Soles::new(SOLE));

/// The lower side of one half, seen from its middle.
pub fn sole(left: bool, toes: bool) -> &'static Underside {
    STOCK.get(left, if toes { Part::Ball } else { Part::Heel })
}

/// Outline of the boots of `assets/person.glb` (from `assets/build/sole.py`): millimetres in
/// front of the middle of the sole, half the width there, how far its middle lies outwards,
/// and how high it is over the ground. A work boot sits flat on both its 25–35 mm heel block
/// and its forefoot lugs (0 mm at ground contact), with a 14–15 mm recessed arch between them.
const BOOT: [[i16; 4]; 17] = [
    [-147, 7, -11, 3],
    [-143, 15, -10, 1],
    [-136, 23, -9, 0],
    [-126, 29, -9, 0],
    [-97, 40, -8, 0],
    [-75, 42, -6, 0],
    [-68, 44, -7, 15],
    [-29, 46, -4, 14],
    [-13, 49, -3, 3],
    [5, 51, -2, 0],
    [39, 54, -2, 0],
    [63, 54, -3, 0],
    [87, 50, -4, 1],
    [106, 45, -5, 5],
    [126, 34, -6, 12],
    [141, 21, -9, 17],
    [147, 5, -7, 20],
];

fn half(left: bool, part: Part, [length, width]: [f64; 2]) -> Underside {
    // A print has soft edges. The halves lap, or a ridge would stay between them.
    const LAP: f64 = mm(6);
    const WAIST: f64 = mm(-20);
    let [along, across] = [length / SOLE[0], width / SOLE[1]];
    let [from, _] = part.patch(SOLE[0]);
    let [back, front] = match part {
        Part::Heel => [mm(BOOT[0][0]), WAIST + LAP],
        Part::Ball => [WAIST - LAP, mm(BOOT[BOOT.len() - 1][0])],
        Part::Toes => [HALVES - LAP, mm(BOOT[BOOT.len() - 1][0])],
    };
    let shape = move |ahead: f64, aside: f64| {
        let z = ahead / along + from;
        if !(back..=front).contains(&z) {
            return None;
        }
        let k = BOOT
            .iter()
            .position(|b| mm(b[0]) > z)
            .unwrap_or(BOOT.len() - 1)
            .max(1);
        let (a, b) = (BOOT[k - 1], BOOT[k]);
        let t = (z - mm(a[0])) / (mm(b[0]) - mm(a[0]));
        let [wide, out, rise] = [1, 2, 3].map(|i| mm(a[i]) + (mm(b[i]) - mm(a[i])) * t);
        let x = (if left { aside } else { -aside }) / across - out;
        if x.abs() > wide {
            return None;
        }
        // Four lugs across, 25 mm row pitch and 5 mm grooves.
        let row = (z - if part == Part::Heel { mm(-97) } else { mm(-1) }) / mm(25);
        let line = 2. * x / wide;
        let groove = [
            mm(25) * (row - row.round()).abs(),
            0.5 * wide * (line - line.round().clamp(-1., 1.)).abs(),
        ];
        let open = groove[0].min(groove[1]) < 0.5 * mm(5) && rise < mm(9);
        Some([rise, if open { LUG } else { 0. }])
    };
    let extent = mm(70) * across;
    Underside::new(
        [
            [(back - from) * along, (front - from) * along],
            [-extent, extent],
        ],
        shape,
    )
}

/// How far a sole sinks beyond the surface it finds, metres. Snow gives
/// under the plate. On soil, a rut has already paid for part of the depth.
pub fn sink(
    ground: &dyn crate::ground::Ground,
    s: crate::ground::Surface,
    x: f64,
    z: f64,
    pressure: f64,
    width: f64,
) -> f64 {
    if s.snow_depth > LUG {
        (s.height - ground.loaded(x, z, pressure, width)).clamp(0., s.snow_depth)
    } else if s.soil_depth > 0. {
        let whole = ground
            .strength(x, z, pressure, width)
            .map_or(0., |k| k.sinkage);
        (whole - ground.rut(x, z)).clamp(0., s.soil_depth)
    } else {
        0.
    }
}
