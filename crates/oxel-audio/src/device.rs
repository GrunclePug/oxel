//! The shared 48 kHz stereo output for windowed games.

use crate::{CHANNELS, SAMPLE_RATE};
use anyhow::Context;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};
pub struct Device {
    _stream: cpal::Stream,
    errors: triple_buffer::Output<Option<cpal::Error>>,
}

impl Device {
    /// Put a live scene on the device thread. Keep the device alive in the
    /// window and send new values from wherever the game advances.
    pub fn play<S>(scene: S) -> anyhow::Result<(Self, crate::live::Sender<S::Tick>)>
    where
        S: crate::live::Scene + Send + 'static,
    {
        let (send, mut play) = crate::live::Playback::new(scene);
        let device = Self::open(move |out| play.fill(out))?;
        Ok((device, send))
    }

    /// The callback supplies whole interleaved frames and must never block.
    pub fn open(fill: impl FnMut(&mut [f32]) + Send + 'static) -> anyhow::Result<Self> {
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
            Self::start::<f32>(&device, config.config(), fill)
        } else {
            Self::start::<i16>(&device, config.config(), fill)
        }
    }

    fn start<T: SizedSample + FromSample<f32>>(
        device: &cpal::Device,
        config: cpal::StreamConfig,
        mut fill: impl FnMut(&mut [f32]) + Send + 'static,
    ) -> anyhow::Result<Self> {
        let (mut notify, errors) = triple_buffer::triple_buffer(&None);
        let stream = device.build_output_stream(
            config,
            move |data: &mut [T], _| convert(data, &mut fill),
            move |err| {
                if !matches!(
                    err.kind(),
                    ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged
                ) {
                    notify.write(Some(err));
                }
            },
            None,
        )?;
        stream.play()?;
        Ok(Self {
            _stream: stream,
            errors,
        })
    }

    /// The last fatal stream error. Format it away from the device thread.
    pub fn error(&mut self) -> Option<&cpal::Error> {
        self.errors.read().as_ref()
    }
}

fn convert<T: SizedSample + FromSample<f32>>(data: &mut [T], fill: &mut impl FnMut(&mut [f32])) {
    let mut scratch = [0.; 256 * CHANNELS];
    for chunk in data.chunks_mut(scratch.len()) {
        let block = &mut scratch[..chunk.len()];
        fill(block);
        for (dst, &src) in chunk.iter_mut().zip(block.iter()) {
            *dst = T::from_sample(src);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_across_short_blocks() {
        let mut pcm = [0_i16; 514];
        convert(&mut pcm, &mut |out| out.fill(0.5));
        assert_eq!(pcm, [16384; 514]);
    }
}
