//! Base-resolution cells shared by a host, a restarting host and its guests.
//! A finer sheet sends its mean up before the end of the step. Import goes
//! the other way, through the same path as an edit above a live sheet.
use crate::{
    Domain, GroundCell, Location,
    atlas::{Key, SIDE, local, tile},
};
use oxel_vehicle::Vehicle;

impl Domain {
    pub fn generated_cell(&self, cell: Key) -> GroundCell {
        self.bed.map.site.initial(cell)
    }
    /// Visit changed tiles between steps. A caller compares the cells against
    /// its previous view. The return value is the cursor for the next call.
    pub fn visit_edits(&self, since: u64, mut visit: impl FnMut(Key, GroundCell)) -> u64 {
        let map = &self.bed.map;
        for t in &map.patches {
            if t.altered && t.stamp > since {
                for i in 0..SIDE * SIDE {
                    let key = [
                        t.key[0] * SIDE as i128 + (i % SIDE) as i128,
                        t.key[1] * SIDE as i128 + (i / SIDE) as i128,
                    ];
                    visit(key, t.fine(i));
                }
            }
        }
        map.serial
    }

    /// Validate the entire batch before exposing either side of a rut.
    pub fn replace_cells(&mut self, changes: &[(Key, GroundCell)]) -> bool {
        if !changes.iter().all(|(_, c)| c.is_sound()) {
            return false;
        }
        if changes.is_empty() {
            return true;
        }
        let map = &mut self.bed.map;
        map.serial += 1;
        for &(key, cell) in changes {
            let id = map.ensure(tile(key), 0);
            let t = &mut map.patches[id];
            let i = local(key);
            t.data[i] = cell;
            t.wet |= cell.env.water.depth > 0.;
            t.soil_active = true;
            t.touch_cell(map.serial, i);
        }
        map.hand_all_down();
        true
    }

    /// Keep wheel coordinates in the same chart while reconciling a prediction.
    pub fn correct_pickup(&mut self, correct: impl FnOnce(Location, &mut Vehicle)) {
        if self.has_pickup() {
            correct(self.bed.origin, &mut self.truck);
            self.show_pickup();
        }
    }
}

#[test]
fn edits_across_a_tile_boundary_arrive_together() {
    let mut world = Domain::new_empty(crate::TestBed::default());
    let keys = [[-1, 0], [0, 0]];
    let mut cells = keys.map(|k| (k, world.physics_cell(k)));
    cells[0].1.asphalt = 0.5;
    cells[1].1.asphalt = 1.;
    assert!(world.replace_cells(&cells));
    for &(k, c) in &cells {
        assert_eq!(world.physics_cell(k), c);
    }
    cells[0].1.asphalt = 0.;
    cells[1].1.env.water.depth = f64::NAN;
    assert!(!world.replace_cells(&cells));
    assert_eq!(world.physics_cell(keys[0]).asphalt, 0.5);
}
