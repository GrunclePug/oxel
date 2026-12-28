//! How two sides book one amount.

/// One side of an exchange: a level (K, m/s, m) and the amount that raises it
/// by one (J/K, kg, m²). Infinite for something that never changes.
#[derive(Clone, Copy, Debug)]
pub struct Side {
    pub level: f64,
    pub capacity: f64,
}
/// The amount that flows from `a` to `b` in `dt` through a conductance (W/K,
/// kg/s), with both levels answering. It never overshoots, however long `dt`.
/// The level of a taker includes what others have given it, `Giving::due`.
pub fn settle(a: Side, b: Side, conductance: f64, dt: f64) -> f64 {
    let wrong = [a.level, a.capacity, b.level, b.capacity, conductance, dt]
        .iter()
        .any(|v| v.is_nan());
    assert!(
        !wrong,
        "settle with NaN: {a:?}, {b:?}, conductance {conductance}, dt {dt}"
    );
    let gap = a.level - b.level;
    let both = 1. / (1. / a.capacity + 1. / b.capacity);
    if both <= 0. || conductance <= 0. || gap == 0. {
        0.
    } else if both.is_infinite() {
        gap * conductance * dt
    } else {
        gap * both * -(-conductance * dt / both).exp_m1()
    }
}

/// Take an amount out of a store. Give away what this returns: it is what left
/// after rounding, so both sides book the same.
pub fn draw(store: &mut f64, amount: f64) -> f64 {
    let old = std::mem::replace(store, *store - amount);
    old - *store
}
