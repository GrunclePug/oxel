//! What a player meets first on Divide.
use oxel_divide::{Divide, Scenario};
use oxel_ground::{Geology, GroundCell};

fn ground(map: &Divide, c: [i128; 2]) -> GroundCell {
    map.ground(c, -2.).0
}

/// The mat was laid to a line. Its edge is a cell wide, however it has crumbled.
#[test]
fn asphalt_ends_at_an_edge() {
    let map = Divide::new(Scenario::Rollover, 42);
    let (mut paved, mut partly) = (0, 0);
    for z in -300..500 {
        for x in -120..120 {
            let a = ground(&map, [x, z]).asphalt;
            paved += usize::from(a >= 1.);
            partly += usize::from(a > 0. && a < 1.);
        }
    }
    eprintln!("{paved} paved cells, {partly} at the edge");
    assert!(paved > 30_000 && partly * 20 < paved);
}
