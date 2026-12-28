//! Ground bounce and a short, sparse outdoor return. The source already
//! travelled to the ears, so each delay is only the extra distance.
pub(super) struct Return {
    past: Box<[[f32; 2]]>,
    head: usize,
    left: usize,
    low: [f32; 2],
}
impl Default for Return {
    fn default() -> Self {
        Self {
            past: vec![[0.; 2]; 2048].into_boxed_slice(),
            head: 0,
            left: 0,
            low: [0.; 2],
        }
    }
}
impl Return {
    pub fn reset(&mut self) {
        self.left = 0;
    }

    pub fn mix(&mut self, direct: [f32; 2], out: &mut [f32; 2]) {
        if direct != [0.; 2] {
            if self.left == 0 {
                self.head = 0;
                self.low = [0.; 2];
            }
            self.left = 9600;
        } else if self.left == 0 {
            return;
        }
        self.left -= 1;
        let read = |lag: usize, ear: usize| {
            if self.head < lag {
                0.
            } else {
                self.past[(self.head - lag) & 2047][ear]
            }
        };
        let mut next = [0.; 2];
        for i in 0..2 {
            let ground = read(47 + 3 * i, i);
            let tail = read(1031 + 236 * i, 1 - i) + read(1801 - 408 * i, i);
            self.low[i] += 0.32 * (direct[i] - self.low[i]);
            next[i] = self.low[i] + 0.18 * tail;
            out[i] += 0.17 * ground + 0.044 * tail;
        }
        self.past[self.head & 2047] = next;
        self.head += 1;
    }
}
