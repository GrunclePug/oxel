//! A pair of adjacent simulation formats and the information one cannot carry.
use crate::{Address, Span, Time, Version};

/// Use extensive quantities in common units, including the difference in
/// the coarse accounting. Supply bounded, preallocated output storage.
pub trait Formats {
    type Coarse;
    type Fine: PartialEq;
    type Detail;
    type Amounts: PartialEq;

    fn down(&self, fine: &Self::Fine, coarse: &mut Self::Coarse, detail: &mut Self::Detail);
    fn up(&self, coarse: &Self::Coarse, detail: &Self::Detail, fine: &mut Self::Fine);
    fn coarse_amounts(&self, coarse: &Self::Coarse, detail: &Self::Detail) -> Self::Amounts;
    fn fine_amounts(&self, fine: &Self::Fine) -> Self::Amounts;
}

/// The only constructor exercises both conversions on a caller's fixture.
/// Register once at startup, then share the checked conversion with workers.
pub struct Pair<F>(F);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    Amounts,
    Detail,
}

impl<F: Formats> Pair<F> {
    pub fn register(
        law: F,
        sample: &F::Fine,
        coarse: &mut F::Coarse,
        detail: &mut F::Detail,
        restored: &mut F::Fine,
    ) -> Result<Self, Loss> {
        law.down(sample, coarse, detail);
        let original = law.fine_amounts(sample);
        if original != law.coarse_amounts(coarse, detail) {
            return Err(Loss::Amounts);
        }
        law.up(coarse, detail, restored);
        if original != law.fine_amounts(restored) {
            return Err(Loss::Amounts);
        }
        if sample != restored {
            return Err(Loss::Detail);
        }
        Ok(Self(law))
    }
    pub fn down(&self, fine: &F::Fine, coarse: &mut F::Coarse, detail: &mut F::Detail) {
        self.0.down(fine, coarse, detail);
    }
    pub fn up(&self, coarse: &F::Coarse, detail: &F::Detail, fine: &mut F::Fine) {
        self.0.up(coarse, detail, fine);
    }
}

/// Integrate a face once over the open border span from systems. Accumulate
/// signed quantities in a common frame on both sides, even for sleeping peers.
/// Overflow leaves both ledgers untouched.
pub fn exchange<const N: usize>(
    left: &mut [i128; N],
    right: &mut [i128; N],
    flux: [i128; N],
) -> bool {
    let (mut a, mut b) = (*left, *right);
    for i in 0..N {
        let Some(l) = a[i].checked_sub(flux[i]) else {
            return false;
        };
        let Some(r) = b[i].checked_add(flux[i]) else {
            return false;
        };
        (a[i], b[i]) = (l, r);
    }
    (*left, *right) = (a, b);
    true
}

/// The snapshot used to start an asynchronous conversion. Increment the
/// version on every external edit or exchange not covered by catch-up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub address: Address,
    pub version: Version,
    pub at: Time,
}

impl Snapshot {
    /// A mismatched result must return to the pool. For a match the law
    /// applies this entire span once, before publishing to the solver.
    pub fn catch_up(self, current: Self) -> Option<Span> {
        (self.address == current.address
            && self.version == current.version
            && self.at <= current.at
            && current.at.0.checked_sub(self.at.0).is_some())
        .then_some(Span {
            from: self.at,
            to: current.at,
        })
    }
}

/// The current solver's answer is total, including while a job is outstanding.
#[derive(Debug, PartialEq)]
pub enum Answer<'a, C, F> {
    Coarse { value: &'a C, late: bool },
    Fine(&'a F),
}
pub fn answer<'a, C, F>(coarse: &'a C, fine: Option<&'a F>, requested: bool) -> Answer<'a, C, F> {
    match (requested, fine) {
        (true, Some(fine)) => Answer::Fine(fine),
        _ => Answer::Coarse {
            value: coarse,
            late: requested,
        },
    }
}
