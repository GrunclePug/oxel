//! The renderer hands its builders a bare wgpu Device. Keep only a weak
//! lookup here so builders on any compiler thread find the same settings.
//! The last Gpu drops the index entry, the file lock and all shader keys.
use std::{
    collections::VecDeque,
    hash::{BuildHasher, RandomState},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, PoisonError, Weak},
};

use oxel_experimental::PipelineCaches;
use wgpu::*;

use super::Gpu;

static DEVICES: Mutex<Vec<(Device, Weak<Binding>)>> = Mutex::new(Vec::new());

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
            DEVICES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((device.clone(), Arc::downgrade(&binding)));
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
        if matches.next().is_some() {
            return None;
        }
        Some(binding)
    }

    pub(super) fn remember(device: &Device, module: &ShaderModule, source: &str) {
        let Some(binding) = Self::find(device) else {
            return;
        };
        if binding.store.get().is_none() {
            return;
        }
        let shader = PipelineCaches::shader(source);
        let mut shaders = binding
            .shaders
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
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
        let mut dead = Vec::new();
        let mut devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut i = 0;
        while i < devices.len() {
            if devices[i].1.strong_count() == 0 {
                dead.push(devices.swap_remove(i));
            } else {
                i += 1;
            }
        }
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

    /// As Device::create_render_pipeline, with persistence for shaders made by
    /// Gpu::shader. An explicit descriptor cache always takes precedence.
    pub fn render_pipeline(device: &Device, desc: &RenderPipelineDescriptor<'_>) -> RenderPipeline {
        let vertex = &desc.vertex;
        if desc.cache.is_none()
            && let Some(binding) = Binding::find(device)
            && let Some(cache) = binding.store.get()
            && let Some(shader) = binding.shader(vertex.module)
        {
            let fragment = match desc.fragment.as_ref() {
                None => None,
                Some(f) => {
                    let Some(key) = binding.shader(f.module) else {
                        return device.create_render_pipeline(desc);
                    };
                    Some((key, f.entry_point, &f.compilation_options, f.targets))
                }
            };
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
    }

    /// The compute counterpart to Gpu::render_pipeline.
    pub fn compute_pipeline(
        device: &Device,
        desc: &ComputePipelineDescriptor<'_>,
    ) -> ComputePipeline {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_noop_device_builds_without_touching_the_disk() {
        let instance = Instance::new(InstanceDescriptor {
            backends: Backends::NOOP,
            backend_options: BackendOptions {
                noop: NoopBackendOptions::enabled(),
                ..Default::default()
            },
            ..InstanceDescriptor::new_without_display_handle()
        });
        let settings = tempfile::tempdir().expect("settings");
        let gpu = Gpu::new(&instance, None)
            .expect("noop")
            .with_cache(settings.path().into());
        assert!(gpu.cache.store.get().is_none());
        let device = &gpu.device;
        let module = Gpu::shader(
            device,
            "test",
            &[
                "@compute @workgroup_size(1) fn work() {}",
                "@vertex fn vs() -> @builtin(position) vec4f { return vec4f(0.); }",
                "@fragment fn fs() -> @location(0) vec4f { return vec4f(0.); }",
            ],
        );
        super::super::compute(device, &module, "compute", "work", &[]);
        super::super::Pipeline {
            label: "render",
            shader: &module,
            layouts: &[],
            buffers: &[],
            vertex: "vs",
            fragment: Some("fs"),
            format: TextureFormat::Rgba8Unorm,
            depth: None,
            blend: None,
            cull: None,
            samples: 1,
        }
        .create(device);
        assert_eq!(settings.path().read_dir().expect("settings").count(), 0);
        let binding = Arc::downgrade(&gpu.cache);
        let copy = gpu.beside();
        drop(gpu);
        assert!(binding.upgrade().is_some());
        drop(copy);
        assert!(binding.upgrade().is_none());
    }
}
