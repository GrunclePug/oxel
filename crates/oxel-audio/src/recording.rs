//! Keep embedded audio in process memory for a live session. The same
//! recording is usable directly from the executable for offline renders.
use std::sync::OnceLock;

pub struct Recording {
    embedded: &'static [u8],
    copy: OnceLock<Box<[u8]>>,
}

impl Recording {
    pub const fn new(embedded: &'static [u8]) -> Self {
        Self {
            embedded,
            copy: OnceLock::new(),
        }
    }

    /// Call on a loading thread before connecting the live mixer.
    pub fn prepare(&self) -> &[u8] {
        self.copy.get_or_init(|| self.embedded.into())
    }

    /// Never starts or waits for a copy.
    pub fn bytes(&self) -> &[u8] {
        self.copy.get().map_or(self.embedded, Box::as_ref)
    }
}

#[test]
fn a_recording_keeps_one_exact_copy() {
    let tape = Recording::new(b"field");
    let raw = tape.bytes();
    let held = tape.prepare();
    assert_eq!(raw, held);
    assert!(!std::ptr::eq(raw, held));
    assert!(std::ptr::eq(held, tape.prepare()));
    assert!(std::ptr::eq(held, tape.bytes()));
}
