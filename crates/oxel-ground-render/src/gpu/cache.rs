//! The renderer hands its builders a bare wgpu Device. Keep only a weak
//! lookup here so builders on any compiler thread find the same settings.
//! The last Gpu drops the index entry, the file lock and all shader keys.
use std::{
    cell::RefCell,
    collections::VecDeque,
    hash::{BuildHasher, RandomState},
    marker::PhantomData,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex, OnceLock, Weak},
    time::Instant,
};

use oxel_experimental::PipelineCaches;
use wgpu::*;

use super::{Gpu, held};

static DEVICES: Mutex<Vec<(Device, Weak<Binding>)>> = Mutex::new(Vec::new());

/// One render or compute pipeline built on a watched thread.
#[derive(Clone, Debug)]
pub struct PipelineBuild {
    pub kind: &'static str,
    pub label: String,
    pub ms: f64,
}

thread_local! {
    static BUILDS: RefCell<Option<Vec<PipelineBuild>>> = const { RefCell::new(None) };
}

static LOG: LazyLock<bool> = LazyLock::new(|| {
    std::env::var_os("OXEL_LOG_PIPELINES").is_some_and(|v| !v.is_empty() && v != "0")
});

/// Records every pipeline built on the current thread until dropped. One at a time.
pub struct PipelineWatch(PhantomData<*const ()>);

impl PipelineWatch {
    /// Stop watching and return every pipeline built on this thread.
    pub fn into_builds(self) -> Vec<PipelineBuild> {
        BUILDS.take().unwrap_or_default()
    }
}

impl Drop for PipelineWatch {
    fn drop(&mut self) {
        let _ = BUILDS.try_with(|builds| builds.take());
    }
}

pub(super) struct Binding {
    store: OnceLock<PipelineCaches>,
    ids: RandomState,
    shaders: Mutex<VecDeque<(u64, [u8; 32])>>,
}

impl Binding {
    pub(super) fn register(device: &Device) -> Arc<Self> {
        let binding = Arc::new(Self {
            store: OnceLock::new(),
            ids: RandomState::new(),
            shaders: Mutex::default(),
        });
        if device.features().contains(Features::PIPELINE_CACHE) {
            held(&DEVICES).push((device.clone(), Arc::downgrade(&binding)));
        }
        binding
    }

    fn find(device: &Device) -> Option<Arc<Self>> {
        let devices = DEVICES.lock().ok()?;
        let mut matches = devices
            .iter()
            .filter(|(d, _)| d == device)
            .filter_map(|(_, binding)| binding.upgrade());
        let binding = matches.next()?;
        // Native handles from different wgpu Instances can compare equal.
        // Leave ambiguous devices uncached.
        matches.next().is_none().then_some(binding)
    }

    pub(super) fn remember(device: &Device, module: &ShaderModule, source: &str) {
        let Some(binding) = Self::find(device).filter(|b| b.store.get().is_some()) else {
            return;
        };
        let shader = PipelineCaches::shader(source);
        let mut shaders = held(&binding.shaders);
        // Keep short-lived module IDs, never the modules (and their IR).
        // A style reloaded many times can evict a key, costing only a miss.
        if shaders.len() == 512 {
            shaders.pop_front();
        }
        shaders.push_back((binding.ids.hash_one(module), shader));
    }

    fn shader(&self, module: &ShaderModule) -> Option<[u8; 32]> {
        let id = self.ids.hash_one(module);
        self.shaders
            .lock()
            .ok()?
            .iter()
            .rev()
            .find_map(|&(m, key)| (m == id).then_some(key))
    }
}

impl Drop for Binding {
    fn drop(&mut self) {
        // Drop any final Device clones after releasing the global registry lock.
        let mut devices = held(&DEVICES);
        let dead: Vec<_> = devices
            .extract_if(.., |(_, binding)| binding.strong_count() == 0)
            .collect();
        drop(devices);
        drop(dead);
    }
}

impl Gpu {
    /// Opt in before compiling shaders. Use only the player's private settings
    /// folder. Unsupported cards and unavailable storage work as usual.
    pub fn with_cache(self, folder: PathBuf) -> Self {
        if let Some(cache) = PipelineCaches::open(&self.device, &folder) {
            let _ = self.cache.store.set(cache);
        }
        self
    }

    /// Compile WGSL and remember its final source for cached pipeline builders.
    pub fn shader(device: &Device, label: &str, code: &[&str]) -> ShaderModule {
        super::shader(device, label, code)
    }

    /// Watch every render and compute pipeline built on the current thread
    /// until the returned guard is dropped. Background compiler threads are
    /// unaffected.
    pub fn watch_pipelines_on_thread() -> PipelineWatch {
        BUILDS.set(Some(Vec::new()));
        PipelineWatch(PhantomData)
    }

    /// Whether `OXEL_LOG_PIPELINES` is enabled for this process.
    pub fn logging_pipelines() -> bool {
        *LOG
    }

    fn record_pipeline<T>(kind: &'static str, label: Option<&str>, build: impl FnOnce() -> T) -> T {
        // A thread that is ending has none any more.
        let watched = BUILDS.try_with(|builds| builds.borrow().is_some());
        if !*LOG && !watched.unwrap_or(false) {
            return build();
        }
        let started = Instant::now();
        let out = build();
        let ms = started.elapsed().as_secs_f64() * 1e3;
        let label = label.unwrap_or("<unlabeled>").to_owned();
        if *LOG {
            let thread = std::thread::current();
            let who = thread.name().unwrap_or("unnamed");
            eprintln!("pipeline[{who}] {kind} {label:?} {ms:.2} ms");
        }
        let _ = BUILDS.try_with(|builds| {
            if let Some(all) = &mut *builds.borrow_mut() {
                all.push(PipelineBuild { kind, label, ms });
            }
        });
        out
    }

    /// As Device::create_render_pipeline, with persistence for shaders made by
    /// Gpu::shader. An explicit descriptor cache always takes precedence.
    pub fn render_pipeline(device: &Device, desc: &RenderPipelineDescriptor<'_>) -> RenderPipeline {
        Self::record_pipeline("render", desc.label, || {
            let vertex = &desc.vertex;
            if desc.cache.is_none()
                && let Some(binding) = Binding::find(device)
                && let Some(cache) = binding.store.get()
                && let Some(shader) = binding.shader(vertex.module)
                && let Some(fragment) = desc.fragment.as_ref().map_or(Some(None), |f| {
                    let key = binding.shader(f.module)?;
                    Some(Some((
                        key,
                        f.entry_point,
                        &f.compilation_options,
                        f.targets,
                    )))
                })
            {
                // Driver keys cover layout compatibility. Never persist transient
                // layout handles or include diagnostic labels in the file name.
                let variant = format!(
                    "render:{:?}",
                    (
                        vertex.entry_point,
                        &vertex.compilation_options,
                        vertex.buffers,
                        fragment,
                        desc.primitive,
                        &desc.depth_stencil,
                        desc.multisample,
                        desc.multiview_mask,
                    )
                );
                return cache.build(device, shader, &variant, |cache| {
                    device.create_render_pipeline(&RenderPipelineDescriptor {
                        cache,
                        ..desc.clone()
                    })
                });
            }
            device.create_render_pipeline(desc)
        })
    }

    /// The compute counterpart to Gpu::render_pipeline.
    pub fn compute_pipeline(
        device: &Device,
        desc: &ComputePipelineDescriptor<'_>,
    ) -> ComputePipeline {
        Self::record_pipeline("compute", desc.label, || {
            if desc.cache.is_none()
                && let Some(binding) = Binding::find(device)
                && let Some(cache) = binding.store.get()
                && let Some(shader) = binding.shader(desc.module)
            {
                let variant = format!(
                    "compute:{:?}:{:?}",
                    desc.entry_point, desc.compilation_options
                );
                return cache.build(device, shader, &variant, |cache| {
                    device.create_compute_pipeline(&ComputePipelineDescriptor {
                        cache,
                        ..desc.clone()
                    })
                });
            }
            device.create_compute_pipeline(desc)
        })
    }
}
