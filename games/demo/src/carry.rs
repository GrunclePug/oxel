//! The demo's carried lantern (SPEC 7.7): where it sits before the eye in
//! first person, where her right hand holds it in third, and the tables its
//! light follows while she idles, walks, runs and sprints.

use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{Carry, HeldOffsets};

use crate::assets::anim;

/// The bone of the woman's skeleton the carried lantern hangs from.
pub const HELD_BONE: &str = "hand_r";

/// The demo's carry: the viewmodel offsets the hold pose was made for, the
/// lantern's place in `hand_r`'s frame, and the light's gait tables.
pub fn carry() -> Carry {
    Carry {
        eye: DVec3::new(0.18, -0.19, -0.51),
        // `body` is where her rest hold pose puts the lamp; the viewmodel's
        // feet stand so that same hand lands on `eye`.
        arms: DVec3::new(0.0483, -1.4791, -0.0804),
        body: DVec3::new(0.1307, 1.2891, -0.4266),
        clips: &CLIPS,
        // The rest hand's inverse transform applied to `body` and to upright.
        in_hand: DVec3::new(-0.0889, 0.0165, -0.0366),
        in_hand_rot: DQuat::from_xyzw(0.425050, 0.336437, -0.388292, 0.745234).normalize(),
    }
}

/// The light's tables for her gait clips: the lantern attached to her
/// `hand_r` at `carry().in_hand`, measured with
/// `oxel_render::held_offsets` (a `HOLD` world body: the arm held from
/// `upperarm_r` down, every other bone playing) at each whole tick of the
/// clip; idle, which strays about 1 cm, keeps the centre of the smallest
/// ball around its cycle. Regenerate them with `cargo test -p oxel-demo
/// --test carry print_carry_tables -- --ignored --nocapture`.
const CLIPS: [HeldOffsets; 4] = [
    HeldOffsets {
        anim: anim::IDLE,
        offsets: &IDLE,
    },
    HeldOffsets {
        anim: anim::RUN,
        offsets: &RUN,
    },
    HeldOffsets {
        anim: anim::SPRINT,
        offsets: &SPRINT,
    },
    HeldOffsets {
        anim: anim::WALK,
        offsets: &WALK,
    },
];

const IDLE: [DVec3; 1] = [DVec3::new(0.1307, 1.2983, -0.4226)];
const RUN: [DVec3; 40] = [
    DVec3::new(0.0755, 1.1567, -0.4778),
    DVec3::new(0.0762, 1.1623, -0.4778),
    DVec3::new(0.0782, 1.1567, -0.4775),
    DVec3::new(0.0816, 1.1520, -0.4770),
    DVec3::new(0.0862, 1.1485, -0.4762),
    DVec3::new(0.0918, 1.1466, -0.4753),
    DVec3::new(0.0984, 1.1466, -0.4741),
    DVec3::new(0.1059, 1.1485, -0.4727),
    DVec3::new(0.1138, 1.1520, -0.4710),
    DVec3::new(0.1222, 1.1568, -0.4692),
    DVec3::new(0.1307, 1.1626, -0.4671),
    DVec3::new(0.1393, 1.1688, -0.4649),
    DVec3::new(0.1475, 1.1748, -0.4627),
    DVec3::new(0.1553, 1.1800, -0.4604),
    DVec3::new(0.1626, 1.1839, -0.4582),
    DVec3::new(0.1689, 1.1861, -0.4562),
    DVec3::new(0.1743, 1.1865, -0.4543),
    DVec3::new(0.1788, 1.1851, -0.4528),
    DVec3::new(0.1819, 1.1820, -0.4517),
    DVec3::new(0.1839, 1.1775, -0.4510),
    DVec3::new(0.1845, 1.1605, -0.4508),
    DVec3::new(0.1839, 1.1661, -0.4510),
    DVec3::new(0.1819, 1.1603, -0.4517),
    DVec3::new(0.1788, 1.1553, -0.4528),
    DVec3::new(0.1743, 1.1515, -0.4543),
    DVec3::new(0.1689, 1.1493, -0.4562),
    DVec3::new(0.1626, 1.1488, -0.4582),
    DVec3::new(0.1553, 1.1502, -0.4604),
    DVec3::new(0.1475, 1.1532, -0.4627),
    DVec3::new(0.1393, 1.1574, -0.4649),
    DVec3::new(0.1307, 1.1626, -0.4671),
    DVec3::new(0.1222, 1.1682, -0.4692),
    DVec3::new(0.1138, 1.1736, -0.4710),
    DVec3::new(0.1059, 1.1783, -0.4727),
    DVec3::new(0.0984, 1.1817, -0.4741),
    DVec3::new(0.0918, 1.1834, -0.4753),
    DVec3::new(0.0862, 1.1835, -0.4762),
    DVec3::new(0.0816, 1.1818, -0.4770),
    DVec3::new(0.0782, 1.1784, -0.4775),
    DVec3::new(0.0762, 1.1737, -0.4778),
];
const SPRINT: [DVec3; 34] = [
    DVec3::new(0.0662, 1.0645, -0.5047),
    DVec3::new(0.0674, 1.0653, -0.5046),
    DVec3::new(0.0706, 1.0595, -0.5041),
    DVec3::new(0.0760, 1.0563, -0.5034),
    DVec3::new(0.0832, 1.0564, -0.5024),
    DVec3::new(0.0920, 1.0597, -0.5010),
    DVec3::new(0.1022, 1.0659, -0.4992),
    DVec3::new(0.1132, 1.0740, -0.4970),
    DVec3::new(0.1248, 1.0832, -0.4945),
    DVec3::new(0.1366, 1.0924, -0.4916),
    DVec3::new(0.1481, 1.1002, -0.4885),
    DVec3::new(0.1589, 1.1057, -0.4854),
    DVec3::new(0.1687, 1.1084, -0.4824),
    DVec3::new(0.1772, 1.1077, -0.4796),
    DVec3::new(0.1840, 1.1040, -0.4773),
    DVec3::new(0.1891, 1.0977, -0.4754),
    DVec3::new(0.1922, 1.0898, -0.4743),
    DVec3::new(0.1933, 1.0727, -0.4739),
    DVec3::new(0.1922, 1.0734, -0.4743),
    DVec3::new(0.1891, 1.0672, -0.4754),
    DVec3::new(0.1840, 1.0633, -0.4773),
    DVec3::new(0.1772, 1.0625, -0.4796),
    DVec3::new(0.1687, 1.0647, -0.4824),
    DVec3::new(0.1589, 1.0695, -0.4854),
    DVec3::new(0.1481, 1.0763, -0.4885),
    DVec3::new(0.1366, 1.0840, -0.4916),
    DVec3::new(0.1248, 1.0916, -0.4945),
    DVec3::new(0.1132, 1.0979, -0.4970),
    DVec3::new(0.1022, 1.1021, -0.4992),
    DVec3::new(0.0920, 1.1034, -0.5010),
    DVec3::new(0.0832, 1.1016, -0.5024),
    DVec3::new(0.0760, 1.0970, -0.5034),
    DVec3::new(0.0706, 1.0900, -0.5041),
    DVec3::new(0.0674, 1.0817, -0.5046),
];
#[expect(
    clippy::approx_constant,
    reason = "-0.4342 is a measured offset, not log10(e)"
)]
const WALK: [DVec3; 48] = [
    DVec3::new(0.0941, 1.2004, -0.4457),
    DVec3::new(0.0947, 1.2112, -0.4455),
    DVec3::new(0.0954, 1.2219, -0.4454),
    DVec3::new(0.0972, 1.2205, -0.4451),
    DVec3::new(0.0990, 1.2191, -0.4447),
    DVec3::new(0.1019, 1.2357, -0.4442),
    DVec3::new(0.1048, 1.2523, -0.4436),
    DVec3::new(0.1087, 1.2570, -0.4429),
    DVec3::new(0.1125, 1.2617, -0.4421),
    DVec3::new(0.1169, 1.2618, -0.4411),
    DVec3::new(0.1213, 1.2619, -0.4401),
    DVec3::new(0.1260, 1.2619, -0.4390),
    DVec3::new(0.1307, 1.2620, -0.4378),
    DVec3::new(0.1355, 1.2620, -0.4366),
    DVec3::new(0.1402, 1.2621, -0.4354),
    DVec3::new(0.1445, 1.2621, -0.4342),
    DVec3::new(0.1488, 1.2621, -0.4329),
    DVec3::new(0.1526, 1.2584, -0.4318),
    DVec3::new(0.1563, 1.2546, -0.4307),
    DVec3::new(0.1591, 1.2498, -0.4299),
    DVec3::new(0.1619, 1.2450, -0.4290),
    DVec3::new(0.1637, 1.2436, -0.4284),
    DVec3::new(0.1655, 1.2421, -0.4278),
    DVec3::new(0.1661, 1.2216, -0.4276),
    DVec3::new(0.1668, 1.2010, -0.4274),
    DVec3::new(0.1661, 1.2118, -0.4276),
    DVec3::new(0.1655, 1.2225, -0.4278),
    DVec3::new(0.1637, 1.2211, -0.4284),
    DVec3::new(0.1619, 1.2197, -0.4290),
    DVec3::new(0.1591, 1.2362, -0.4299),
    DVec3::new(0.1563, 1.2527, -0.4307),
    DVec3::new(0.1526, 1.2574, -0.4318),
    DVec3::new(0.1488, 1.2620, -0.4329),
    DVec3::new(0.1445, 1.2621, -0.4342),
    DVec3::new(0.1402, 1.2621, -0.4354),
    DVec3::new(0.1355, 1.2620, -0.4366),
    DVec3::new(0.1307, 1.2620, -0.4378),
    DVec3::new(0.1260, 1.2619, -0.4390),
    DVec3::new(0.1213, 1.2619, -0.4401),
    DVec3::new(0.1169, 1.2619, -0.4411),
    DVec3::new(0.1125, 1.2618, -0.4421),
    DVec3::new(0.1087, 1.2580, -0.4429),
    DVec3::new(0.1048, 1.2542, -0.4436),
    DVec3::new(0.1019, 1.2493, -0.4442),
    DVec3::new(0.0990, 1.2444, -0.4447),
    DVec3::new(0.0972, 1.2430, -0.4451),
    DVec3::new(0.0954, 1.2415, -0.4454),
    DVec3::new(0.0947, 1.2210, -0.4455),
];
