//! How far the local frame may lie from what is in it.
pub use terrain_systems::CELL;
pub const PAGE_CELLS: i128 = 16;

/// Stay inside the inner three pages. Leave a full page of hysteresis on reversal.
pub fn recenter(metres: f64) -> i32 {
    let pages = metres / (CELL * PAGE_CELLS as f64);
    if !pages.is_finite() || pages.abs() < 1.5 {
        return 0;
    }
    let limit = i32::MAX / PAGE_CELLS as i32;
    (pages.round() as i32).clamp(-limit, limit) * PAGE_CELLS as i32
}
