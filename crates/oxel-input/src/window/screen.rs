use crate::window::{Pace, now};
use anyhow::{Context, Result, bail};
use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use wgpu::{
    CurrentSurfaceTexture as Frame, Device, Instance, Queue, Surface, SurfaceConfiguration,
    SurfaceTexture,
};
use winit::{dpi::PhysicalSize, event_loop::ControlFlow, window::Window};

/// A timeout may be a covered window on a platform without occlusion events.
const RETRY: Duration = Duration::from_millis(65);

/// Both renderers select their own format. Once selected it stays fixed,
/// including across surface replacement, so their pipelines stay valid.
pub struct Screen {
    surface: Surface<'static>,
    pub window: Arc<Window>,
    instance: Instance,
    device: Device,
    config: SurfaceConfiguration,
    lost: Arc<OnceLock<String>>,
    timing: Timing,
}

struct Timing {
    last: Instant,
    retry: Option<Instant>,
    hidden: bool,
    minimized: bool,
    dirty: bool,
}

impl Timing {
    fn new(last: Instant, minimized: bool) -> Self {
        Self {
            last,
            retry: None,
            hidden: false,
            minimized,
            dirty: false,
        }
    }

    fn resize(&mut self, size: PhysicalSize<u32>, time: Instant) {
        let zero = size.width == 0 || size.height == 0;
        if self.minimized != zero {
            self.last = time;
            self.minimized = zero;
        }
        self.dirty = true;
    }

    fn tick(&mut self, time: Instant) -> Duration {
        time.duration_since(std::mem::replace(&mut self.last, time))
    }

    fn schedule(&self, pace: Pace, time: Instant, zero: bool) -> (bool, ControlFlow) {
        if self.hidden || zero {
            return (false, ControlFlow::Wait);
        }
        if let Some(until) = self.retry
            && time < until
        {
            return (false, ControlFlow::WaitUntil(until));
        }
        if let Pace::Opening(interval) = pace {
            let due = self.last + interval;
            return if due > time {
                (false, ControlFlow::WaitUntil(due))
            } else {
                (true, ControlFlow::WaitUntil(time + interval))
            };
        }
        (true, ControlFlow::Wait)
    }
}

fn fit(size: PhysicalSize<u32>, max: u32) -> Option<(u32, u32)> {
    (size.width > 0 && size.height > 0).then(|| (size.width.min(max), size.height.min(max)))
}

fn check_device(lost: &OnceLock<String>) -> Result<()> {
    if let Some(reason) = lost.get() {
        bail!("GPU device lost ({reason}). Restart the game to reopen it.");
    }
    Ok(())
}

impl Screen {
    /// A swap chain for renderers that encode the final colours themselves.
    /// Prefer a linear format so the hardware does not convert to sRGB twice.
    pub fn linear(
        window: Arc<Window>,
        instance: &Instance,
        adapter: &wgpu::Adapter,
        device: &Device,
        surface: Surface<'static>,
    ) -> Result<(Self, wgpu::TextureFormat)> {
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(adapter, size.width.max(1), size.height.max(1))
            .context("no suitable window format")?;
        let caps = surface.get_capabilities(adapter);
        if let Some(format) = caps.formats.into_iter().find(|f| {
            matches!(
                f,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
            )
        }) {
            config.format = format;
        }
        config.present_mode = wgpu::PresentMode::Fifo;
        config.desired_maximum_frame_latency = 2;
        let format = config.format;
        Ok((Self::new(window, instance, device, surface, config), format))
    }

    pub fn new(
        window: Arc<Window>,
        instance: &Instance,
        device: &Device,
        surface: Surface<'static>,
        mut config: SurfaceConfiguration,
    ) -> Self {
        let lost = Arc::new(OnceLock::new());
        let report = lost.clone();
        let wake = Arc::downgrade(&window);
        device.set_device_lost_callback(move |reason, message| {
            if let Some(window) = wake.upgrade() {
                let _ = report.set(format!("{reason:?}: {message}"));
                window.request_redraw();
            }
        });
        let size = fit(
            window.inner_size(),
            device.limits().max_texture_dimension_2d,
        );
        (config.width, config.height) = size.unwrap_or((1, 1));
        surface.configure(device, &config);
        Self {
            surface,
            window,
            instance: instance.clone(),
            device: device.clone(),
            config,
            lost,
            timing: Timing::new(now(), size.is_none()),
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    pub fn reset(&mut self) {
        self.timing.last = now();
    }

    /// Sample after loading or acquisition, at the client's clock boundary.
    pub fn tick(&mut self) -> (Instant, Duration) {
        let time = now();
        (time, self.timing.tick(time))
    }

    pub(crate) fn check(&self) -> Result<()> {
        check_device(&self.lost)
    }

    pub(crate) fn resize(&mut self, size: PhysicalSize<u32>) {
        self.timing.resize(size, now());
        if !self.timing.minimized {
            self.window.request_redraw();
        }
    }

    pub(crate) fn occluded(&mut self, hidden: bool) {
        self.timing.hidden = hidden;
        self.reset();
        if !hidden {
            self.window.request_redraw();
        }
    }

    pub(crate) fn schedule(&self, pace: Pace, time: Instant) -> (bool, ControlFlow) {
        let size = self.window.inner_size();
        self.timing
            .schedule(pace, time, size.width == 0 || size.height == 0)
    }

    pub(crate) fn prepare(&mut self, time: Instant) -> Result<bool> {
        self.check()?;
        let actual = self.window.inner_size();
        let size = fit(actual, self.device.limits().max_texture_dimension_2d);
        if self.timing.minimized != size.is_none() {
            self.timing.resize(actual, time);
        }
        let Some(size) = size.filter(|_| !self.timing.hidden) else {
            self.timing.last = time;
            return Ok(false);
        };
        if self.timing.retry.is_some_and(|until| time < until) {
            return Ok(false);
        }
        self.timing.retry = None;
        if self.timing.dirty || self.size() != size {
            (self.config.width, self.config.height) = size;
            self.surface.configure(&self.device, &self.config);
            self.timing.dirty = false;
        }
        Ok(true)
    }

    pub fn acquire(&mut self) -> Result<Option<SurfaceTexture>> {
        self.check()?;
        let frame = self.surface.get_current_texture();
        let image = self.timing.resolve(frame, now(), || {
            check_device(&self.lost)?;
            self.surface = self
                .instance
                .create_surface(self.window.clone())
                .context("recreate lost surface")?;
            Ok(())
        })?;
        Ok(image)
    }

    pub fn present(&self, queue: &Queue, image: SurfaceTexture) {
        self.window.pre_present_notify();
        queue.present(image);
    }
}

impl Timing {
    fn resolve(
        &mut self,
        frame: Frame,
        time: Instant,
        replace: impl FnOnce() -> Result<()>,
    ) -> Result<Option<SurfaceTexture>> {
        match frame {
            Frame::Success(image) => return Ok(Some(image)),
            Frame::Suboptimal(image) => {
                self.dirty = true;
                return Ok(Some(image));
            }
            Frame::Outdated => self.dirty = true,
            Frame::Lost => {
                replace()?;
                self.dirty = true;
            }
            Frame::Timeout | Frame::Occluded => {
                self.last = time;
                self.retry = Some(time + RETRY);
            }
            Frame::Validation => bail!("GPU rejected the window surface"),
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_size_waits_and_a_large_window_fits_the_device() {
        let t = now();
        let timing = Timing::new(t, false);
        assert_eq!(fit(PhysicalSize::new(0, 80), 96), None);
        assert_eq!(fit(PhysicalSize::new(160, 0), 96), None);
        assert_eq!(fit(PhysicalSize::new(160, 80), 96), Some((96, 80)));
        assert_eq!(
            timing.schedule(Pace::Play, t, true),
            (false, ControlFlow::Wait)
        );
        assert_eq!(
            timing.schedule(Pace::Play, t, false),
            (true, ControlFlow::Wait)
        );
    }

    #[test]
    fn an_unmapped_start_does_not_owe_the_first_frame_any_ticks() {
        let t = now();
        let mut timing = Timing::new(t, true);
        let first = t + Duration::from_secs(5);
        timing.resize(PhysicalSize::new(960, 540), first);
        assert_eq!(timing.tick(first), Duration::ZERO);
    }

    #[test]
    fn loss_replaces_once_outdated_only_reconfigures() {
        let t = now();
        let mut timing = Timing::new(t, false);
        let mut made = 0;
        for frame in [Frame::Outdated, Frame::Lost] {
            timing.dirty = false;
            let image = timing
                .resolve(frame, t, || {
                    made += 1;
                    Ok(())
                })
                .unwrap();
            assert!(image.is_none() && timing.dirty);
        }
        assert_eq!(made, 1);
        assert!(
            timing
                .resolve(Frame::Validation, t, || unreachable!())
                .is_err()
        );
    }

    #[test]
    fn device_loss_reaches_the_client_instead_of_rebuilding_the_surface() {
        let t = now();
        let lost = OnceLock::new();
        check_device(&lost).unwrap();
        lost.set("driver reset".into()).unwrap();
        let mut timing = Timing::new(t, false);
        let failure = timing
            .resolve(Frame::Lost, t, || check_device(&lost))
            .unwrap_err();
        assert!(failure.to_string().contains("driver reset"));
        assert!(!timing.dirty);
    }

    #[test]
    fn timeouts_back_off_and_occlusion_does_not_spin() {
        let t = now();
        for frame in [Frame::Timeout, Frame::Occluded] {
            let mut timing = Timing::new(t, false);
            timing.resolve(frame, t, || unreachable!()).unwrap();
            assert_eq!(
                timing.schedule(Pace::Play, t, false),
                (false, ControlFlow::WaitUntil(t + RETRY))
            );
            assert!(timing.schedule(Pace::Play, t + RETRY, false).0);
            timing.hidden = true;
            assert_eq!(
                timing.schedule(Pace::Play, t + RETRY, false),
                (false, ControlFlow::Wait)
            );
        }
    }

    #[test]
    fn uneven_frames_carry_elapsed_time_exactly_and_pause_discards_the_gap() {
        let start = now();
        let mut timing = Timing::new(start, false);
        let mut time = start;
        let mut sum = Duration::ZERO;
        for ms in [7, 38, 5, 22, 17, 11].into_iter().cycle().take(600) {
            time += Duration::from_millis(ms);
            sum += timing.tick(time);
        }
        assert_eq!(sum, Duration::from_secs(10));
        let interval = Duration::from_millis(33);
        assert!(!timing.schedule(Pace::Opening(interval), time, false).0);
        assert!(
            timing
                .schedule(Pace::Opening(interval), time + interval, false)
                .0
        );
        timing.resize(PhysicalSize::new(0, 0), time);
        let restored = time + Duration::from_secs(130);
        timing.resize(PhysicalSize::new(1280, 720), restored);
        assert_eq!(timing.tick(restored + interval), interval);
    }
}
