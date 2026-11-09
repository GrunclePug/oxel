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
        arms: DVec3::new(0.03, -1.56, -0.04),
        body: DVec3::new(0.149, 1.37, -0.467),
        clips: &CLIPS,
        // The rest hand's inverse transform applied to `body` and to upright.
        in_hand: DVec3::new(-0.0889, 0.0165, -0.0366),
        in_hand_rot: DQuat::from_xyzw(0.399863, 0.372838, -0.386385, 0.742838).normalize(),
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

const IDLE: [DVec3; 1] = [DVec3::new(0.1490, 1.3801, -0.4625)];
const RUN: [DVec3; 40] = [
    DVec3::new(0.0872, 1.2356, -0.5222),
    DVec3::new(0.0879, 1.2336, -0.5221),
    DVec3::new(0.0902, 1.2277, -0.5218),
    DVec3::new(0.0939, 1.2226, -0.5212),
    DVec3::new(0.0991, 1.2189, -0.5204),
    DVec3::new(0.1054, 1.2169, -0.5193),
    DVec3::new(0.1128, 1.2169, -0.5180),
    DVec3::new(0.1211, 1.2188, -0.5163),
    DVec3::new(0.1300, 1.2226, -0.5144),
    DVec3::new(0.1394, 1.2279, -0.5123),
    DVec3::new(0.1490, 1.2341, -0.5100),
    DVec3::new(0.1585, 1.2407, -0.5075),
    DVec3::new(0.1677, 1.2470, -0.5049),
    DVec3::new(0.1765, 1.2526, -0.5023),
    DVec3::new(0.1846, 1.2568, -0.4998),
    DVec3::new(0.1917, 1.2592, -0.4975),
    DVec3::new(0.1977, 1.2597, -0.4954),
    DVec3::new(0.2027, 1.2582, -0.4937),
    DVec3::new(0.2063, 1.2549, -0.4924),
    DVec3::new(0.2084, 1.2500, -0.4916),
    DVec3::new(0.2091, 1.2399, -0.4914),
    DVec3::new(0.2084, 1.2379, -0.4916),
    DVec3::new(0.2063, 1.2318, -0.4924),
    DVec3::new(0.2027, 1.2264, -0.4937),
    DVec3::new(0.1977, 1.2224, -0.4954),
    DVec3::new(0.1917, 1.2200, -0.4975),
    DVec3::new(0.1846, 1.2195, -0.4998),
    DVec3::new(0.1765, 1.2208, -0.5023),
    DVec3::new(0.1677, 1.2239, -0.5049),
    DVec3::new(0.1585, 1.2286, -0.5075),
    DVec3::new(0.1490, 1.2341, -0.5100),
    DVec3::new(0.1394, 1.2400, -0.5123),
    DVec3::new(0.1300, 1.2457, -0.5144),
    DVec3::new(0.1211, 1.2506, -0.5163),
    DVec3::new(0.1128, 1.2542, -0.5180),
    DVec3::new(0.1054, 1.2561, -0.5193),
    DVec3::new(0.0991, 1.2562, -0.5204),
    DVec3::new(0.0939, 1.2544, -0.5212),
    DVec3::new(0.0902, 1.2508, -0.5218),
    DVec3::new(0.0879, 1.2457, -0.5221),
];
const SPRINT: [DVec3; 34] = [
    DVec3::new(0.0768, 1.1375, -0.5506),
    DVec3::new(0.0780, 1.1293, -0.5505),
    DVec3::new(0.0817, 1.1230, -0.5500),
    DVec3::new(0.0877, 1.1197, -0.5492),
    DVec3::new(0.0958, 1.1197, -0.5480),
    DVec3::new(0.1056, 1.1233, -0.5464),
    DVec3::new(0.1170, 1.1298, -0.5443),
    DVec3::new(0.1293, 1.1386, -0.5418),
    DVec3::new(0.1423, 1.1486, -0.5389),
    DVec3::new(0.1556, 1.1584, -0.5356),
    DVec3::new(0.1684, 1.1667, -0.5322),
    DVec3::new(0.1805, 1.1727, -0.5286),
    DVec3::new(0.1915, 1.1756, -0.5252),
    DVec3::new(0.2009, 1.1749, -0.5220),
    DVec3::new(0.2086, 1.1710, -0.5194),
    DVec3::new(0.2143, 1.1644, -0.5173),
    DVec3::new(0.2178, 1.1560, -0.5160),
    DVec3::new(0.2189, 1.1469, -0.5156),
    DVec3::new(0.2178, 1.1385, -0.5160),
    DVec3::new(0.2143, 1.1318, -0.5173),
    DVec3::new(0.2086, 1.1277, -0.5194),
    DVec3::new(0.2009, 1.1267, -0.5220),
    DVec3::new(0.1915, 1.1290, -0.5252),
    DVec3::new(0.1805, 1.1340, -0.5286),
    DVec3::new(0.1684, 1.1412, -0.5322),
    DVec3::new(0.1556, 1.1495, -0.5356),
    DVec3::new(0.1423, 1.1575, -0.5389),
    DVec3::new(0.1293, 1.1641, -0.5418),
    DVec3::new(0.1170, 1.1685, -0.5443),
    DVec3::new(0.1056, 1.1699, -0.5464),
    DVec3::new(0.0958, 1.1679, -0.5480),
    DVec3::new(0.0877, 1.1630, -0.5492),
    DVec3::new(0.0817, 1.1556, -0.5500),
    DVec3::new(0.0780, 1.1468, -0.5505),
];
const WALK: [DVec3; 48] = [
    DVec3::new(0.1079, 1.2864, -0.4878),
    DVec3::new(0.1086, 1.2961, -0.4877),
    DVec3::new(0.1094, 1.3059, -0.4876),
    DVec3::new(0.1114, 1.3067, -0.4872),
    DVec3::new(0.1135, 1.3075, -0.4868),
    DVec3::new(0.1167, 1.3205, -0.4862),
    DVec3::new(0.1200, 1.3335, -0.4855),
    DVec3::new(0.1242, 1.3371, -0.4846),
    DVec3::new(0.1285, 1.3406, -0.4837),
    DVec3::new(0.1334, 1.3406, -0.4826),
    DVec3::new(0.1383, 1.3407, -0.4815),
    DVec3::new(0.1437, 1.3407, -0.4802),
    DVec3::new(0.1490, 1.3408, -0.4789),
    DVec3::new(0.1542, 1.3408, -0.4775),
    DVec3::new(0.1595, 1.3409, -0.4761),
    DVec3::new(0.1644, 1.3409, -0.4747),
    DVec3::new(0.1692, 1.3410, -0.4733),
    DVec3::new(0.1734, 1.3374, -0.4721),
    DVec3::new(0.1776, 1.3338, -0.4708),
    DVec3::new(0.1807, 1.3293, -0.4698),
    DVec3::new(0.1839, 1.3248, -0.4688),
    DVec3::new(0.1859, 1.3242, -0.4682),
    DVec3::new(0.1879, 1.3236, -0.4675),
    DVec3::new(0.1886, 1.3053, -0.4673),
    DVec3::new(0.1893, 1.2871, -0.4671),
    DVec3::new(0.1886, 1.2968, -0.4673),
    DVec3::new(0.1879, 1.3066, -0.4675),
    DVec3::new(0.1859, 1.3073, -0.4682),
    DVec3::new(0.1839, 1.3081, -0.4688),
    DVec3::new(0.1807, 1.3211, -0.4698),
    DVec3::new(0.1776, 1.3341, -0.4708),
    DVec3::new(0.1734, 1.3375, -0.4721),
    DVec3::new(0.1692, 1.3410, -0.4733),
    DVec3::new(0.1644, 1.3409, -0.4747),
    DVec3::new(0.1595, 1.3409, -0.4761),
    DVec3::new(0.1542, 1.3408, -0.4775),
    DVec3::new(0.1490, 1.3408, -0.4789),
    DVec3::new(0.1437, 1.3407, -0.4802),
    DVec3::new(0.1383, 1.3407, -0.4815),
    DVec3::new(0.1334, 1.3406, -0.4826),
    DVec3::new(0.1285, 1.3406, -0.4837),
    DVec3::new(0.1242, 1.3369, -0.4846),
    DVec3::new(0.1200, 1.3332, -0.4855),
    DVec3::new(0.1167, 1.3287, -0.4862),
    DVec3::new(0.1135, 1.3242, -0.4868),
    DVec3::new(0.1114, 1.3235, -0.4872),
    DVec3::new(0.1094, 1.3229, -0.4876),
    DVec3::new(0.1086, 1.3046, -0.4877),
];
