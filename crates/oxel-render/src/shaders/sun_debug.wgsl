// Match WaterDebug in water.rs.
const SUN_CASTERS: u32 = 15u;
const SUN_COVERAGE: u32 = 16u;
const FOLIAGE_COLUMNS: u32 = 21u;

// Move the [-400, 400] m projection away from zero before packing.
const SUN_CATEGORY_DEPTH_OFFSET: f32 = 512.0;

fn show_sun_debug(mode: u32) -> bool {
    return mode == SUN_CASTERS || mode == SUN_COVERAGE || mode == FOLIAGE_COLUMNS;
}
