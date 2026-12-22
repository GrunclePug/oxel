//! The windowed client's device. Neither the mixer nor the simulation waits on it.

use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};

use anyhow::Context;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};
use oxel_audio::{AudioError, CHANNELS, FRAMES_PER_TICK, Output, SAMPLE_RATE};

const SAMPLES: usize = FRAMES_PER_TICK * CHANNELS;
type Block = [f32; SAMPLES];

pub(crate) struct DeviceOutput {
    stream: Option<cpal::Stream>,
    blocks: SyncSender<Block>,
    errors: Receiver<cpal::Error>,
}

impl DeviceOutput {
    pub(crate) fn open() -> anyhow::Result<Self> {
        let device = cpal::default_host()
            .default_output_device()
            .context("no default output device")?;
        let config = device
            .supported_output_configs()?
            .filter(|c| usize::from(c.channels()) == CHANNELS)
            .filter_map(|c| c.try_with_sample_rate(SAMPLE_RATE))
            .filter(|c| matches!(c.sample_format(), SampleFormat::F32 | SampleFormat::I16))
            .min_by_key(|c| c.sample_format() != SampleFormat::F32)
            .context("device needs 48 kHz stereo f32 or i16 output")?;
        if config.sample_format() == SampleFormat::F32 {
            Self::start::<f32>(&device, config.config())
        } else {
            Self::start::<i16>(&device, config.config())
        }
    }

    fn start<T: SizedSample + FromSample<f32>>(
        device: &cpal::Device,
        config: cpal::StreamConfig,
    ) -> anyhow::Result<Self> {
        // One full catch-up frame fits. Never let a slow device delay play.
        let (blocks, receiver) = sync_channel(crate::MAX_TICKS_PER_FRAME as usize);
        let mut reader = Reader::new(receiver);
        let (failed, errors) = sync_channel(1);
        let stream = device.build_output_stream(
            config,
            move |data: &mut [T], _| reader.fill(data),
            move |err| {
                if !matches!(
                    err.kind(),
                    ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged
                ) {
                    let _ = failed.try_send(err);
                }
            },
            None,
        )?;
        stream.play()?;
        Ok(Self {
            stream: Some(stream),
            blocks,
            errors,
        })
    }
}

impl Output for DeviceOutput {
    fn name(&self) -> &str {
        "cpal"
    }

    fn submit(&mut self, frames: &[f32]) -> Result<(), AudioError> {
        if self.stream.is_none() {
            return Ok(());
        }
        if let Ok(err) = self.errors.try_recv() {
            self.stream = None;
            return Err(AudioError::Output(err.to_string()));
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

    fn fill<T: SizedSample + FromSample<f32>>(&mut self, mut out: &mut [T]) {
        while !out.is_empty() {
            if self.offset == SAMPLES {
                let Ok(block) = self.blocks.try_recv() else {
                    out.fill(T::EQUILIBRIUM);
                    return;
                };
                self.current = block;
                self.offset = 0;
            }
            let n = out.len().min(SAMPLES - self.offset);
            for (dst, &src) in out[..n].iter_mut().zip(&self.current[self.offset..]) {
                *dst = T::from_sample(src);
            }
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
        tx.try_send([0.5; SAMPLES]).unwrap();
        let mut pcm = [0_i16; 2];
        reader.fill(&mut pcm);
        assert_eq!(pcm, [16384; 2]);
    }
}
