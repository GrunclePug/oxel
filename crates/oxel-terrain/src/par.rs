//! Row-parallel loops on scoped threads. Each output element is computed by a
//! pure function of its index, so results never depend on the thread count.

/// Calls `f(row, row_slice)` for every row of `data` (rows of `width`
/// elements), spread over up to `threads` threads.
pub(crate) fn rows<T: Send>(
    data: &mut [T],
    width: usize,
    threads: usize,
    f: impl Fn(usize, &mut [T]) + Sync,
) {
    let rows = data.len() / width.max(1);
    let threads = threads.clamp(1, rows.max(1));
    if threads == 1 {
        for (r, row) in data.chunks_mut(width).enumerate() {
            f(r, row);
        }
        return;
    }
    let per = rows.div_ceil(threads);
    let f = &f;
    std::thread::scope(|s| {
        for (b, band) in data.chunks_mut(per * width).enumerate() {
            s.spawn(move || {
                for (k, row) in band.chunks_mut(width).enumerate() {
                    f(b * per + k, row);
                }
            });
        }
    });
}

/// Builds an `nx * nz` grid (`nz` rows of `nx` elements) with `f(index)` per element.
pub(crate) fn map<T: Send + Clone + Default>(
    nx: usize,
    nz: usize,
    threads: usize,
    f: impl Fn(usize) -> T + Sync,
) -> Vec<T> {
    let mut out = vec![T::default(); nx * nz];
    rows(&mut out, nx, threads, |r, row| {
        for (c, v) in row.iter_mut().enumerate() {
            *v = f(r * nx + c);
        }
    });
    out
}

/// The machine's thread count, for callers that don't choose one.
pub fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}
