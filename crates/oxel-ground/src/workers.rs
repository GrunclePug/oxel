//! One small pool shared by every Domain in this process, and separate
//! ones for live and background meshes. The first one stays on the cores with the largest cache, see
//! [`oxel_systems::cores`]. The caller retains the serial solver when the platform
//! cannot create workers.
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
#[cfg(not(target_arch = "wasm32"))]
static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
/// In a shared pool, a worker of the tick that waits for a part would pick up
/// the whole mesh of the tick before, and the world would wait for a picture.
#[cfg(not(target_arch = "wasm32"))]
static ARTISTS: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
/// A whole horizon can keep every artist busy for seconds. The next
/// frame still needs them to update the ground under a moving wheel.
#[cfg(not(target_arch = "wasm32"))]
static HORIZON: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();

#[cfg(not(target_arch = "wasm32"))]
fn build(
    name: &'static str,
    count: usize,
    start: impl Fn(usize) + Send + Sync + 'static,
) -> Option<rayon::ThreadPool> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(count)
        .thread_name(move |i| format!("{name}-{i}"))
        .start_handler(start)
        .build()
        .ok()
}

#[cfg(not(target_arch = "wasm32"))]
impl crate::Domain {
    /// Initialize the shared solver pool before first use. The host
    /// can request 2 to 8 available threads and set up each worker by index.
    /// A world inside a rayon pool of the host uses these threads as well.
    /// Returns false for invalid sizes, an existing pool or a failed build.
    /// The callback runs on each worker, never on the calling thread. The
    /// threads that make meshes are others, as many again.
    pub fn start_workers(count: usize, start: impl Fn(usize) + Send + Sync + 'static) -> bool {
        if !(2..=8).contains(&count)
            || std::thread::available_parallelism().map_or(1, usize::from) < count
        {
            return false;
        }
        let mut created = false;
        POOL.get_or_init(|| {
            let pool = build("ground", count, start);
            created = pool.is_some();
            pool
        });
        created
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy)]
pub(crate) enum Crew {
    /// The one of our pools that the current thread already works in.
    Own,
    Of(&'static rayon::ThreadPool),
}
#[cfg(not(target_arch = "wasm32"))]
impl Crew {
    pub fn install<R: Send>(self, body: impl FnOnce() -> R + Send) -> R {
        match self {
            Self::Own => body(),
            Self::Of(pool) => pool.install(body),
        }
    }
}

/// Whether the current thread is one of ours, and not one of the host's.
pub(crate) fn employed() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return [&POOL, &ARTISTS, &HORIZON]
        .iter()
        .filter_map(|pool| pool.get()?.as_ref())
        .any(|pool| pool.current_thread_index().is_some());
    #[cfg(target_arch = "wasm32")]
    false
}

/// Who shares a piece of work from here, or nobody on a single processor.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pool() -> Option<Crew> {
    if employed() {
        return Some(Crew::Own);
    }
    solvers().map(Crew::Of)
}

#[cfg(not(target_arch = "wasm32"))]
fn solvers() -> Option<&'static rayon::ThreadPool> {
    POOL.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let target = std::env::var("OXEL_GROUND_WORKERS")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or((cores / 2).max(4))
            .clamp(1, cores.min(8));
        if target <= 1 {
            return None;
        }
        build("ground", target, |_| oxel_systems::cores::near_the_cache())
    })
    .as_ref()
}

/// Run a stretch of work with many parallel parts on a worker. Every part then
/// starts at once on the thread that asks for it, and the others only help.
/// From outside the pool each part waits until a sleeping worker has woken up,
/// which takes long when other programs keep the processor busy.
pub(crate) fn inside<R: Send>(body: impl FnOnce() -> R + Send) -> R {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(pool) = pool() {
        return pool.install(body);
    }
    body()
}

/// Do `here` on this thread while a worker does `aside`. Without a free pool one follows the
/// other.
pub(crate) fn meanwhile<A: Send, B>(
    aside: impl FnOnce() -> A + Send,
    here: impl FnOnce() -> B,
) -> (A, B) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(Crew::Of(pool)) = pool() {
        let mut found = None;
        let other = pool.in_place_scope(|scope| {
            scope.spawn(|_| found = Some(aside()));
            here()
        });
        return (found.expect("the scope waits for its worker"), other);
    }
    (aside(), here())
}

/// The same as [`inside`] for work beside a tick that no tick may wait for.
pub(crate) fn beside<R: Send>(background: bool, body: impl FnOnce() -> R + Send) -> R {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let pool = if background {
            HORIZON.get_or_init(|| {
                build(
                    "horizon",
                    solvers()?.current_num_threads().div_ceil(2),
                    |_| {},
                )
            })
        } else {
            ARTISTS.get_or_init(|| build("ground-mesh", solvers()?.current_num_threads(), |_| {}))
        };
        if let Some(pool) = pool {
            return pool.install(body);
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = background;
    body()
}

/// A place for work that a later tick will need. One thread does it, no tick waits for it, and
/// while two pieces of it are waiting there is no place for more. Ask for one before
/// any thought about what to do with it.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Ahead(&'static rayon::ThreadPool);
#[cfg(not(target_arch = "wasm32"))]
static WAITS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(not(target_arch = "wasm32"))]
impl Ahead {
    pub fn place() -> Option<Self> {
        use std::sync::atomic::Ordering::Relaxed;
        let pool = scouts()?;
        WAITS
            .try_update(Relaxed, Relaxed, |waits| (waits < 2).then_some(waits + 1))
            .ok()?;
        Some(Self(pool))
    }
    pub fn work(self, work: impl FnOnce() + Send + 'static) {
        self.0.spawn(move || {
            // Whoever needs the result meets the same mistake in a tick, which can report it.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            drop(self);
        });
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Ahead {
    fn drop(&mut self) {
        WAITS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}
/// Nobody works beside a tick there.
#[cfg(target_arch = "wasm32")]
pub(crate) enum Ahead {}
#[cfg(target_arch = "wasm32")]
impl Ahead {
    pub fn place() -> Option<Self> {
        None
    }
    pub fn work(self, _: impl FnOnce() + Send + 'static) {
        match self {}
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn scouts() -> Option<&'static rayon::ThreadPool> {
    static SCOUTS: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    SCOUTS
        .get_or_init(|| solvers().and_then(|_| build("ground-ahead", 1, |_| {})))
        .as_ref()
}
/// Tests that count on a place ahead, or hold one, take turns.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn in_turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Wait until all work [`Ahead`] is done.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn caught_up() {
    if let Some(pool) = scouts() {
        pool.install(|| ());
    }
}

/// Answers that do not depend on each other, for the wheels of a vehicle.
/// Inside the pool a part that no worker picks up costs no more than a call.
pub(crate) fn few<T: Send, const N: usize>(f: impl Fn(usize) -> T + Sync) -> [T; N] {
    few_in([(); N], |i, ()| f(i))
}
/// Same as [`few`], handing each lane its own reusable scratch value.
pub(crate) fn few_in<S: Send, T: Send, const N: usize>(
    state: [S; N],
    f: impl Fn(usize, S) -> T + Sync,
) -> [T; N] {
    #[cfg(not(target_arch = "wasm32"))]
    if N > 1 && employed() {
        let mut work = state.map(|s| (Some(s), None));
        fill(0, &mut work, &f);
        return work.map(|(_, a)| a.expect("each half fills its own"));
    }
    let mut items = state.into_iter().enumerate();
    std::array::from_fn(|_| {
        let (i, s) = items.next().expect("each item matches its slot");
        f(i, s)
    })
}
#[cfg(not(target_arch = "wasm32"))]
fn fill<S: Send, T: Send>(
    from: usize,
    work: &mut [(Option<S>, Option<T>)],
    f: &(impl Fn(usize, S) -> T + Sync),
) {
    match work {
        [] => {}
        [(state, answer)] => {
            let state = state.take().expect("each slot runs once");
            *answer = Some(f(from, state));
        }
        many => {
            let half = many.len() / 2;
            let (a, b) = many.split_at_mut(half);
            rayon::join(|| fill(from, a, f), || fill(from + half, b, f));
        }
    }
}

/// Run two independent parts of the same step on the solver pool.
pub(crate) fn together(a: impl FnOnce() + Send, b: impl FnOnce() + Send) {
    #[cfg(not(target_arch = "wasm32"))]
    if employed() {
        rayon::join(a, b);
        return;
    }
    a();
    b();
}

/// Share one piece of work that `split` cuts in two until it is too small for that.
pub(crate) fn halves<T: Send>(
    work: T,
    split: &(impl Fn(T) -> Result<[T; 2], T> + Sync),
    body: &(impl Fn(T) + Sync),
) {
    #[cfg(not(target_arch = "wasm32"))]
    if employed() {
        match split(work) {
            Ok([a, b]) => {
                rayon::join(|| halves(a, split, body), || halves(b, split, body));
            }
            Err(small) => body(small),
        }
        return;
    }
    #[cfg(target_arch = "wasm32")]
    let _ = split;
    body(work);
}

/// Evaluate independent mutable units. Result reduction always happens in
/// physical key order on the caller, so worker scheduling cannot affect play.
pub(crate) fn each<T: Send>(items: &mut [T], min_len: usize, body: impl Fn(usize, &mut T) + Sync) {
    #[cfg(not(target_arch = "wasm32"))]
    if items.len() > min_len
        && let Some(pool) = pool()
    {
        use rayon::prelude::*;
        pool.install(|| {
            items
                .par_iter_mut()
                .enumerate()
                .with_min_len(min_len)
                .for_each(|(i, v)| body(i, v))
        });
        return;
    }
    #[cfg(target_arch = "wasm32")]
    let _ = min_len;
    for (i, v) in items.iter_mut().enumerate() {
        body(i, v);
    }
}

/// What `body` makes of each, in the same order.
#[cfg(feature = "store")]
pub(crate) fn map<T: Send, R: Send>(
    items: impl IntoIterator<Item = T>,
    min_len: usize,
    body: impl Fn(T) -> R + Sync,
) -> Vec<R> {
    let slots = items.into_iter().map(|item| (Some(item), None));
    let mut slots: Vec<_> = slots.collect();
    each(&mut slots, min_len, |_, (item, out)| {
        *out = item.take().map(&body);
    });
    let made = slots.into_iter().map(|(_, out)| out.expect("made"));
    made.collect()
}

pub(crate) fn zip<A: Send, B: Send>(
    a: &mut [A],
    b: &mut [B],
    body: impl Fn(&mut A, &mut B) + Sync,
) {
    zip_each(a, b, |_, a, b| body(a, b));
}
/// The same with the index of each pair.
pub(crate) fn zip_each<A: Send, B: Send>(
    a: &mut [A],
    b: &mut [B],
    body: impl Fn(usize, &mut A, &mut B) + Sync,
) {
    assert_eq!(a.len(), b.len());
    #[cfg(not(target_arch = "wasm32"))]
    if a.len() > 16
        && let Some(pool) = pool()
    {
        use rayon::prelude::*;
        pool.install(|| {
            a.par_iter_mut()
                .zip(b.par_iter_mut())
                .enumerate()
                .with_min_len(4)
                .for_each(|(i, (a, b))| body(i, a, b))
        });
        return;
    }
    for (i, (a, b)) in a.iter_mut().zip(b).enumerate() {
        body(i, a, b);
    }
}

/// Each output corresponds to one fixed source range. Reduction follows this
/// range order for every worker count, including the single-threaded path.
pub(crate) fn ranges<A: Send, B: Send>(
    a: &mut [A],
    batch: usize,
    values: &mut [B],
    f: impl Fn(&mut [A]) -> B + Sync,
) {
    assert_eq!(a.len().div_ceil(batch), values.len());
    #[cfg(not(target_arch = "wasm32"))]
    if values.len() >= 4
        && let Some(pool) = pool()
    {
        use rayon::prelude::*;
        pool.install(|| {
            a.par_chunks_mut(batch)
                .zip(values.par_iter_mut())
                .for_each(|(chunk, v)| *v = f(chunk))
        });
        return;
    }
    for (chunk, v) in a.chunks_mut(batch).zip(values) {
        *v = f(chunk);
    }
}

#[cfg(test)]
mod tests {
    /// Each waits for the other, so this only ends if they run at the same time.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn two_readers_of_a_finished_step_run_at_the_same_time() {
        if super::pool().is_none() {
            return;
        }
        let both = std::sync::Barrier::new(2);
        let who = || {
            both.wait();
            std::thread::current().id()
        };
        for _ in 0..100 {
            let (aside, here) = super::meanwhile(who, who);
            assert_eq!(here, std::thread::current().id());
            assert_ne!(aside, here);
        }
        // A worker that is alone with both does one after the other.
        assert_eq!(super::inside(|| super::meanwhile(|| 1, || 2)), (1, 2));
    }

    /// Worlds on eight threads ask at once, and whoever gets a place keeps it until all have asked.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn worlds_that_ask_at_once_share_two_places_ahead() {
        const WORLDS: usize = 8;
        let _turn = super::in_turn();
        let start = std::sync::Barrier::new(WORLDS);
        let asked = std::sync::Barrier::new(WORLDS);
        for _ in 0..2000 {
            let got = std::thread::scope(|scope| {
                let worlds: [_; WORLDS] = std::array::from_fn(|_| {
                    scope.spawn(|| {
                        start.wait();
                        let place = super::Ahead::place();
                        asked.wait();
                        place.is_some()
                    })
                });
                worlds
                    .into_iter()
                    .map(|world| world.join().unwrap())
                    .filter(|got| *got)
                    .count()
            });
            assert!(got <= 2, "{got} places at once");
        }
    }

    #[test]
    fn few_answers_come_back_in_order_from_inside_and_outside_the_pool() {
        let ask =
            || super::few(|i| (0..1000).fold(i as u64, |a, b| a.wrapping_mul(31).wrapping_add(b)));
        let alone: [u64; 6] = std::array::from_fn(|i| {
            (0..1000).fold(i as u64, |a, b| a.wrapping_mul(31).wrapping_add(b))
        });
        for _ in 0..100 {
            assert_eq!(ask(), alone);
            assert_eq!(super::inside(ask), alone);
        }
    }
}
