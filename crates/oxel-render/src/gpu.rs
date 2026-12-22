//! Adapter and device selection.

use std::fmt;
use std::future::Future;
use std::pin::pin;
use std::str::FromStr;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use crate::RenderError;

// Vulkan loader driver discovery/negotiation can race between Instance::new
// calls (observed with NVIDIA alongside lavapipe). Initialize once and retain
// the instance for the process, avoiding concurrent initialization or teardown.
static INSTANCE: LazyLock<wgpu::Instance> = LazyLock::new(|| {
    wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    })
});

// Adapter discovery and device opening on the shared instance appear to race
// inside the NVIDIA driver too: one crash dump had three threads discovering
// adapters at once (two in `vkEnumeratePhysicalDevices`, one in
// `expose_adapter`) with the fault in `libnvidia-glcore`. Opening a device is
// serialized as a mitigation; rendering on opened devices is not.
static OPEN: Mutex<()> = Mutex::new(());

/// The renderer's lighting tier. `Raster` lights with shadow maps and
/// screen-space ambient occlusion everywhere; `Rt` also traces rays for some
/// of that light and needs a device with ray queries. The tier is chosen
/// when the device opens and never by detection alone: `Raster` is the
/// default, and forcing `Rt` where it's unavailable fails.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tier {
    /// Shadow maps and screen-space ambient occlusion.
    #[default]
    Raster,
    /// Ray-traced terms over the raster tier.
    Rt,
}

impl FromStr for Tier {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "raster" => Ok(Self::Raster),
            "rt" => Ok(Self::Rt),
            other => Err(format!("unknown tier {other:?}: raster or rt")),
        }
    }
}

impl fmt::Display for Tier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Raster => "raster",
            Self::Rt => "rt",
        })
    }
}

/// The fewest acceleration structures a shader stage must bind for the
/// ray-traced tier: a static and a dynamic top level.
pub const RT_ACCELERATION_STRUCTURES: u32 = 2;

/// Which adapter to render with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AdapterChoice {
    /// The best hardware adapter: discrete, then integrated, then anything.
    #[default]
    Auto,
    /// Lavapipe, Mesa's CPU driver. Golden-image tests always use this.
    Software,
    /// The first adapter whose name contains this text, ignoring case.
    Named(String),
}

impl FromStr for AdapterChoice {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "auto" => Self::Auto,
            "software" => Self::Software,
            name => Self::Named(name.to_string()),
        })
    }
}

impl fmt::Display for AdapterChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => write!(f, "auto"),
            Self::Software => write!(f, "software"),
            Self::Named(name) => write!(f, "{name}"),
        }
    }
}

/// The GPU objects every pass needs.
pub struct Gpu {
    /// The lighting tier the device was opened for.
    pub tier: Tier,
    /// The wgpu instance.
    pub instance: wgpu::Instance,
    /// The chosen adapter.
    pub adapter: wgpu::Adapter,
    /// The device.
    pub device: wgpu::Device,
    /// Its queue.
    pub queue: wgpu::Queue,
    /// Whether it was opened for a window surface ([`Gpu::open`] with one):
    /// an interactive run rather than an offscreen capture.
    pub windowed: bool,
}

impl Gpu {
    /// A handle to the shared process-wide Vulkan instance.
    pub fn instance() -> wgpu::Instance {
        INSTANCE.clone()
    }

    /// Opens a Vulkan device on the chosen adapter, with no window.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::NoAdapter`] when no adapter matches, listing the ones found,
    /// or [`RenderError::RequestDevice`] when the device can't be opened.
    pub fn new(choice: &AdapterChoice) -> Result<Self, RenderError> {
        Self::open(Self::instance(), choice, None)
    }

    /// A device on the shared instance for `tier`, without a window.
    ///
    /// # Errors
    ///
    /// As [`Gpu::open_tier`].
    pub fn new_tier(choice: &AdapterChoice, tier: Tier) -> Result<Self, RenderError> {
        Self::open_tier(Self::instance(), choice, None, tier)
    }

    /// Opens a device on `instance`. With `surface`, only adapters that can
    /// present to it are considered.
    ///
    /// # Errors
    ///
    /// As [`Gpu::new`].
    pub fn open(
        instance: wgpu::Instance,
        choice: &AdapterChoice,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, RenderError> {
        Self::open_tier(instance, choice, surface, Tier::Raster)
    }

    /// Opens a device on `instance` for `tier`. With `surface`, only adapters
    /// that can present to it are considered. The `Rt` tier also requests
    /// ray queries and the adapter's acceleration-structure limits.
    ///
    /// # Errors
    ///
    /// As [`Gpu::new`], and [`RenderError::RtUnavailable`] for `Rt` on an
    /// adapter without ray queries, without `Depth32FloatStencil8`, or with
    /// fewer than [`RT_ACCELERATION_STRUCTURES`] acceleration structures per
    /// stage.
    pub fn open_tier(
        instance: wgpu::Instance,
        choice: &AdapterChoice,
        surface: Option<&wgpu::Surface<'_>>,
        tier: Tier,
    ) -> Result<Self, RenderError> {
        // Held until the device is open; a panic while holding it leaves
        // nothing half-initialized that a later opener could trip over.
        let _open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
        let all = block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
        let usable: Vec<wgpu::Adapter> = all
            .iter()
            .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
            .cloned()
            .collect();
        let adapter = pick(&usable, choice)
            .cloned()
            .ok_or_else(|| RenderError::NoAdapter {
                choice: match surface {
                    Some(_) => format!("{choice} that can present to the window"),
                    None => choice.to_string(),
                },
                available: all.iter().map(|a| describe(&a.get_info())).collect(),
            })?;
        // Optional pass timing and early rejection for coverage-tested foliage.
        let mut required_features = adapter.features()
            & (wgpu::Features::TIMESTAMP_QUERY
                | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
                | wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES
                | wgpu::Features::SHADER_EARLY_DEPTH_TEST);
        let mut required_limits = wgpu::Limits::default();
        let mut experimental_features = wgpu::ExperimentalFeatures::disabled();
        if tier == Tier::Rt {
            let limits = adapter.limits();
            let reason = if !adapter
                .features()
                .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
            {
                Some("no ray queries".to_string())
            } else if !adapter
                .features()
                .contains(wgpu::Features::DEPTH32FLOAT_STENCIL8)
            {
                Some("no Depth32FloatStencil8".to_string())
            } else if limits.max_acceleration_structures_per_shader_stage
                < RT_ACCELERATION_STRUCTURES
            {
                Some(format!(
                    "{} acceleration structures per shader stage, {RT_ACCELERATION_STRUCTURES} needed",
                    limits.max_acceleration_structures_per_shader_stage
                ))
            } else {
                None
            };
            if let Some(reason) = reason {
                return Err(RenderError::RtUnavailable {
                    adapter: describe(&adapter.get_info()),
                    reason,
                });
            }
            required_features |=
                wgpu::Features::EXPERIMENTAL_RAY_QUERY | wgpu::Features::DEPTH32FLOAT_STENCIL8;
            required_limits = required_limits.using_acceleration_structure_values(limits);
            experimental_features = oxel_experimental::ray_query_opt_in();
        }
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("oxel"),
            required_features,
            required_limits,
            experimental_features,
            ..Default::default()
        }))?;
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            windowed: surface.is_some(),
            tier,
        })
    }

    /// A one-line description of the adapter: name, driver and type.
    pub fn describe(&self) -> String {
        describe(&self.adapter.get_info())
    }

    /// Whether the adapter is a CPU (software) adapter.
    pub fn is_software(&self) -> bool {
        self.adapter.get_info().device_type == wgpu::DeviceType::Cpu
    }
}

fn describe(info: &wgpu::AdapterInfo) -> String {
    format!(
        "{} ({} {}, {:?})",
        info.name, info.driver, info.driver_info, info.device_type
    )
}

fn pick<'a>(adapters: &'a [wgpu::Adapter], choice: &AdapterChoice) -> Option<&'a wgpu::Adapter> {
    let info = |a: &wgpu::Adapter| a.get_info();
    match choice {
        // Other CPU drivers (SwiftShader) rasterize differently from the goldens.
        AdapterChoice::Software => adapters.iter().find(|a| {
            let i = info(a);
            i.device_type == wgpu::DeviceType::Cpu && i.name.starts_with("llvmpipe")
        }),
        AdapterChoice::Named(name) => {
            let name = name.to_lowercase();
            adapters
                .iter()
                .find(|a| info(a).name.to_lowercase().contains(&name))
        }
        AdapterChoice::Auto => {
            let rank = |a: &&wgpu::Adapter| match info(a).device_type {
                wgpu::DeviceType::DiscreteGpu => 0,
                wgpu::DeviceType::IntegratedGpu => 1,
                wgpu::DeviceType::VirtualGpu => 2,
                wgpu::DeviceType::Other => 3,
                wgpu::DeviceType::Cpu => 4,
            };
            adapters.iter().min_by_key(rank)
        }
    }
}

/// Runs a future to completion on this thread.
///
/// wgpu's native futures resolve during `device.poll` or immediately, so a
/// thread-parking executor is all that's needed.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
        thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adapter_choices() {
        let cases = [
            ("auto", AdapterChoice::Auto),
            ("software", AdapterChoice::Software),
            ("RTX", AdapterChoice::Named("RTX".into())),
        ];
        for (text, want) in cases {
            let got: AdapterChoice = text.parse().expect("infallible");
            assert_eq!(got, want);
            assert_eq!(got.to_string(), text);
        }
    }

    #[test]
    fn block_on_ready_future() {
        assert_eq!(block_on(async { 7 }), 7);
    }
}
