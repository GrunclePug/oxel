//! Which cores a simulation runs on.
//!
//! Some processors have two groups of cores, and only one of them has a large cache.
//! The other one has the higher clock, so the system sends busy threads there. A tick
//! reads far more than fits into the smaller cache: on a dual-CCD processor a dry-land
//! tick takes 10.3 ms on the cores with 32 MB of cache and 7.7 ms on those with 96 MB,
//! and a wet tick takes 13.1 ms and 10.6 ms. Whatever draws can stay on the fast ones.

/// From now on this thread runs only on the cores that share the largest cache, out
/// of those that it may run on now. Threads that it starts do the same. Nothing changes
/// where all caches are equally large, or where the system is none that we know.
pub fn near_the_cache() {
    #[cfg(target_os = "linux")]
    linux::near_the_cache();
}

/// The numbers in a list like `0-7,16-23`.
#[cfg(any(target_os = "linux", test))]
fn listed(list: &str) -> Vec<usize> {
    let number = |s: &str| s.trim().parse().ok();
    let range = |s: &str| {
        let (from, to) = s.split_once('-').unwrap_or((s, s));
        Some(number(from)?..=number(to)?)
    };
    list.split(',').filter_map(range).flatten().collect()
}

/// The group with the largest cache, if there is a smaller one. Each core comes with
/// the size of its cache in kB and with all that share it.
#[cfg(any(target_os = "linux", test))]
fn roomy(cores: &[(u64, Vec<usize>)]) -> Option<&[usize]> {
    /// Fewer than these cannot do what the threads of a tick do.
    const FEW: usize = 4;
    let (most, group) = cores.iter().max_by_key(|c| c.0)?;
    let smaller = cores.iter().any(|c| c.0 < *most);
    (smaller && group.len() >= FEW).then_some(group)
}

#[cfg(target_os = "linux")]
mod linux {
    use rustix::thread::{CpuSet, sched_getaffinity, sched_setaffinity};
    use std::{fs::read_to_string, sync::LazyLock};

    /// Cores as they were free to choose from when somebody first asked.
    static BEST: LazyLock<Option<CpuSet>> = LazyLock::new(|| {
        let free = sched_getaffinity(None).ok()?;
        let cores: Vec<_> = (0..CpuSet::MAX_CPU)
            .filter(|&core| free.is_set(core))
            .filter_map(|core| {
                let of = |what| {
                    read_to_string(format!(
                        "/sys/devices/system/cpu/cpu{core}/cache/index3/{what}"
                    ))
                    .ok()
                };
                let size = of("size")?.trim().strip_suffix('K')?.parse().ok()?;
                let mut group = super::listed(&of("shared_cpu_list")?);
                group.retain(|&core| core < CpuSet::MAX_CPU && free.is_set(core));
                Some((size, group))
            })
            .collect();
        let mut best = CpuSet::new();
        for &core in super::roomy(&cores)? {
            best.set(core);
        }
        Some(best)
    });

    pub fn near_the_cache() {
        if let Some(best) = &*BEST {
            // Whoever may not choose runs where the system wants.
            let _ = sched_setaffinity(None, best);
        }
    }
}
