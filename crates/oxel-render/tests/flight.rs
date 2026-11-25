//! Flight benchmark: a fast camera flight over the demo's generated island,
//! timing each frame (docs/performance.md).

use std::sync::Arc;
use std::time::Instant;

use oxel_asset::mesh::{FLAG_PBR, Surface};
use oxel_asset::{AssetSet, MATERIAL_DENSITY, MaterialData, MaterialMaps, MeshData};
use oxel_core::glam::DVec3;
use oxel_core::libm;
use oxel_core::snapshot::Sky;
use oxel_core::{CameraState, Environment, Snapshot};
use oxel_render::{
    AdapterChoice, Gpu, RenderConfig, Renderer, TERRAIN_MATERIALS, Terrain, TerrainField,
    TerrainSamples,
};
use oxel_terrain::{Recipe, WaterKind, World};

/// The demo's island (the recipe its walk generates).
const RECIPE: &str = include_str!("../../oxel-terrain/recipes/small.ron");

/// A generated world sampled as the game samples it: the generator's patch
/// at each node, its surface masks as material weights.
struct Island(Arc<World>);

impl TerrainField for Island {
    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        (
            [-self.0.half_x, -self.0.half_z],
            [self.0.half_x, self.0.half_z],
        )
    }

    fn sea_level(&self) -> Option<f64> {
        Some(self.0.recipe.sea_level_m)
    }
    fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
        None
    }
    fn sea_look(&self) -> oxel_core::water::WaterLook {
        Default::default()
    }
    fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
        None
    }

    fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
        let c = self.0.patch(origin[0], origin[1], spacing, side);
        let water = c
            .water
            .iter()
            .zip(&c.water_level)
            .map(|(kind, level)| match kind {
                WaterKind::None => f32::NAN,
                _ => *level,
            })
            .collect();
        let weights = c
            .masks
            .iter()
            .map(|m| {
                let mut w = [0u8; TERRAIN_MATERIALS];
                for (s, &v) in m.iter().enumerate() {
                    w[s % TERRAIN_MATERIALS] = w[s % TERRAIN_MATERIALS].saturating_add(v);
                }
                w
            })
            .collect();
        TerrainSamples {
            side: c.side,
            heights: c.heights,
            normals: c.normals,
            weights,
            water,
        }
    }
}

fn test_assets() -> AssetSet {
    let pbr = Surface {
        flags: FLAG_PBR,
        ..Surface::textured(0, MATERIAL_DENSITY)
    };
    let meshes = vec![MeshData::cuboid_surfaced([1.0, 1.0, 1.0], pbr)];
    let mut materials = Vec::new();
    let mut asset_materials = Vec::new();
    for i in 0..TERRAIN_MATERIALS {
        materials.push(MaterialMaps::filled(
            &format!("mat_{i}"),
            [120, 140, 100],
            160,
            0,
        ));
        asset_materials.push(MaterialData {
            surface: Surface {
                flags: FLAG_PBR,
                layer: i as u32,
                ..Surface::textured(i as u32, MATERIAL_DENSITY)
            },
            color: [0.5, 0.5, 0.5],
        });
    }
    let mut assets = AssetSet::from_meshes(meshes, Vec::new());
    assets.maps = materials;
    assets.materials = asset_materials;
    assets
}

/// p50, p95 and worst of `times` (ms), and how many exceed one 60 Hz frame.
fn stats(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    let n = times.len();
    let over = times.iter().filter(|&&t| t > 16.7).count();
    format!(
        "p50 {:6.2}  p95 {:6.2}  worst {:7.2} ms  over 16.7 ms: {over}/{n}",
        times[n / 2],
        times[n * 95 / 100],
        times[n - 1]
    )
}

/// The flight over `world` on `adapter`: 300 frames at 10 m a frame (600 m/s
/// at 60 frames a second), diagonally from (-1500, -1500) to about
/// (621, 621), 400 m up, looking ahead and down, with the sun up so all four
/// shadow cascades take terrain casters; 3 km view distance. Prints the
/// renderer's CPU prepare time (terrain selection and patch building live
/// there) and each frame's wall time until the GPU has drawn it.
#[expect(
    clippy::disallowed_methods,
    reason = "a profiling benchmark times frames by the wall clock"
)]
fn flight(world: &Arc<World>, adapter: &AdapterChoice, label: &str, config: RenderConfig) {
    let gpu = Gpu::new(adapter).expect("adapter");
    let assets = test_assets();
    let mut r = Renderer::new(&gpu, config, &assets).expect("renderer");
    let terrain = Terrain {
        field: Arc::new(Island(Arc::clone(world))),
        materials: std::array::from_fn(|i| oxel_asset::MaterialId(i as u32)),
        view_distance: 3000.0,
    };
    r.set_terrain(&gpu, Some(terrain)).expect("set terrain");
    let e = 45f64.to_radians();
    let sun = DVec3::new(-libm::cos(e), libm::sin(e), 0.0);
    let step = DVec3::new(10.0, 0.0, 10.0) / 2f64.sqrt();
    let mut snap = Snapshot {
        camera: CameraState {
            pos: DVec3::new(-1500.0, 400.0, -1500.0),
            // Facing +x +z.
            yaw: libm::atan2(-step.x, -step.z),
            pitch: -15f64.to_radians(),
            ..Default::default()
        },
        environment: Environment {
            ambient: [0.0; 3],
            fog: None,
            weather: Default::default(),
            sky: Some(Sky {
                hour: 15.0,
                sun,
                moon: -sun,
                pole: DVec3::new(0.0, 0.7, -0.7).normalize(),
                illuminance: 8.0,
                haze: 1.0,
                daylight: 1.0,
            }),
        },
        ..Default::default()
    };
    // The first frame at the start point is the load, not the flight.
    let _ = r.render(&gpu, &snap, &snap, 1.0);
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let mut prepare = Vec::new();
    let mut frame = Vec::new();
    let (mut redraws, mut patches) = (0, 0);
    for _ in 0..300 {
        snap.camera.pos += step;
        let start = Instant::now();
        let info = r.render(&gpu, &snap, &snap, 1.0);
        // The frame ends when the GPU has drawn it.
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        frame.push(start.elapsed().as_secs_f64() * 1000.0);
        prepare.push(info.cpu.prepare.as_secs_f64() * 1000.0);
        redraws += info.cascade_redraws;
        patches += info.terrain_patches.1;
    }
    println!("{label} on {}", gpu.describe());
    println!("{label} prepare: {}", stats(prepare));
    println!("{label} frame:   {}", stats(frame));
    println!(
        "{label} cascade redraws {redraws}, patches drawn {:.0} a frame",
        f64::from(patches) / 300.0
    );
}

/// The flight in both modes on `adapter`.
fn benchmark(adapter: &AdapterChoice) {
    let recipe = Recipe::parse(RECIPE).expect("the demo's recipe is valid");
    let world = Arc::new(World::generate(&recipe, oxel_terrain::default_threads()));
    for (label, sync) in [("synchronous ", true), ("asynchronous", false)] {
        let config = RenderConfig {
            terrain_sync: Some(sync), // MODE
            ..RenderConfig::default()
        };
        flight(&world, adapter, label, config);
    }
}

/// Wall-clock timing, so not part of the default suite:
/// `make flight`.
#[test]
#[ignore = "wall-clock benchmark; run by hand in release"]
fn flight_benchmark_lavapipe() {
    benchmark(&AdapterChoice::Software);
}

/// As [`flight_benchmark_lavapipe`], on the machine's preferred adapter.
#[test]
#[ignore = "wall-clock benchmark; run by hand in release"]
fn flight_benchmark_gpu() {
    benchmark(&AdapterChoice::Auto);
}
