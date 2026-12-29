//! The windowed client's device. Neither the mixer nor the simulation waits on it.

use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};

use oxel_audio::device::Device;
use oxel_audio::{AudioError, CHANNELS, FRAMES_PER_TICK, Output};

const SAMPLES: usize = FRAMES_PER_TICK * CHANNELS;
type Block = [f32; SAMPLES];

/// The default output device, fed one tick at a time.
pub struct DeviceOutput {
    stream: Option<Device>,
    blocks: SyncSender<Block>,
}

impl DeviceOutput {
    /// Opens the default output.
    ///
    /// # Errors
    ///
    /// Fails when there is no output or it can't be opened.
    pub fn open() -> anyhow::Result<Self> {
        // One full catch-up frame fits. Never let a slow device delay play.
        let (blocks, receiver) = sync_channel(crate::MAX_TICKS_PER_FRAME as usize);
        let mut reader = Reader::new(receiver);
        let stream = Device::open(move |data| reader.fill(data))?;
        Ok(Self {
            stream: Some(stream),
            blocks,
        })
    }
}

impl Output for DeviceOutput {
    fn name(&self) -> &str {
        "cpal"
    }

    fn submit(&mut self, frames: &[f32]) -> Result<(), AudioError> {
        let Some(stream) = self.stream.as_mut() else {
            return Ok(());
        };
        if let Some(error) = stream.error() {
            let message = error.to_string();
            self.stream = None;
            return Err(AudioError::Output(message));
        }
        let block = frames
            .try_into()
            .map_err(|_| AudioError::Output("expected one tick of samples".into()))?;
        match self.blocks.try_send(block) {
            Ok(()) | Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Disconnected(_)) => {
                self.stream = None;
                Err(AudioError::Output("device disconnected".into()))
            }
        }
    }
}

// Device buffers may span several ticks or end partway through a tick.
struct Reader {
    blocks: Receiver<Block>,
    current: Block,
    offset: usize,
}

impl Reader {
    fn new(blocks: Receiver<Block>) -> Self {
        Self {
            blocks,
            current: [0.0; SAMPLES],
            offset: SAMPLES,
        }
    }

    fn fill(&mut self, mut out: &mut [f32]) {
        while !out.is_empty() {
            if self.offset == SAMPLES {
                let Ok(block) = self.blocks.try_recv() else {
                    out.fill(0.);
                    return;
                };
                self.current = block;
                self.offset = 0;
            }
            let n = out.len().min(SAMPLES - self.offset);
            out[..n].copy_from_slice(&self.current[self.offset..self.offset + n]);
            self.offset += n;
            out = &mut out[n..];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbitrary_callback_lengths_preserve_stereo_then_fill_silence() {
        let (tx, rx) = sync_channel(2);
        let mut first = [0.25; SAMPLES];
        first[SAMPLES - 1] = -0.25;
        tx.try_send(first).unwrap();
        tx.try_send([0.5; SAMPLES]).unwrap();
        let mut reader = Reader::new(rx);
        reader.fill(&mut [0.0_f32; SAMPLES - 2]);
        let mut out = [1.0_f32; SAMPLES + 4];
        reader.fill(&mut out);
        assert_eq!(&out[..4], &[0.25, -0.25, 0.5, 0.5]);
        assert_eq!(&out[SAMPLES..], &[0.5, 0.5, 0.0, 0.0]);
    }
}
