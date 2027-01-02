//! An unfinished batch must never become visible to a ray. Every draw gets
//! fresh transforms, even when a static mesh takes several draws to arrive.
use std::collections::VecDeque;

const PER_DRAW: usize = 64;

/// Edits to a mesh already waiting for its turn replace its old description.
/// Ground patches have a separate allowance because they change continuously.
pub struct Builds<T> {
    waiting: VecDeque<(u64, T)>,
    admitted: usize,
    missing: bool,
    bounded: bool,
}

impl<T> Default for Builds<T> {
    fn default() -> Self {
        Self {
            waiting: VecDeque::new(),
            admitted: 0,
            missing: false,
            bounded: false,
        }
    }
}

impl<T> Builds<T> {
    pub fn begin(&mut self, bounded: bool) {
        self.bounded = bounded;
        self.missing = false;
        self.admitted = 0;
    }

    /// Large collections can also postpone allocation and index conversion.
    pub fn admit(&mut self, count: usize) -> bool {
        if self.bounded && self.admitted + count > PER_DRAW {
            self.missing = true;
            return false;
        }
        self.admitted += count;
        true
    }

    pub fn request(&mut self, name: u64, job: T) {
        if let Some((_, old)) = self.waiting.iter_mut().find(|v| v.0 == name) {
            *old = job;
        } else {
            self.waiting.push_back((name, job));
        }
    }

    /// What has not got its turn.
    pub fn waiting(&self) -> impl Iterator<Item = &T> {
        self.waiting.iter().map(|(_, job)| job)
    }

    pub fn take(&mut self, into: &mut Vec<T>) -> bool {
        let n = self.waiting.len();
        let count = if self.bounded { n.min(PER_DRAW) } else { n };
        into.extend(self.waiting.drain(..count).map(|(_, job)| job));
        !self.missing && self.waiting.is_empty()
    }
}
