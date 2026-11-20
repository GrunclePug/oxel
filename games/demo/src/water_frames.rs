//! Repeatable camera views for checking river, lake and sea surfaces.

use std::sync::{Arc, OnceLock};

use oxel_app::{Client, Terrain, TerrainEnv};
use oxel_core::glam::{DVec2, DVec3};
use oxel_core::{
    ChunkCoord, ChunkSource, ChunkView, Dump, DumpError, Game, InputFrame, NoChunks, Sim, Snapshot,
};
use oxel_terrain::{Recipe, World};

use crate::{Act, walk};

/// Stable names in capture order.
pub const FRAMES: [&str; 6] = [
    "bend-bank",
    "bend-above",
    "lake-shore",
    "ocean-horizon",
    "lake-under",
    "lake-bed",
];

/// Ticks sampled for the three above-water motion sequences.
pub const WAVE_TICKS: [u64; 3] = [0, 30, 60];

fn world() -> &'static Arc<World> {
    static WORLD: OnceLock<Arc<World>> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut recipe = Recipe::parse(walk::RECIPE).expect("the demo terrain recipe parses");
        recipe.rivers.min_width_m = 15.0;
        recipe.rivers.max_width_m = 26.0;
        recipe.rivers.width_m_per_sqrt_km2 = 31.0;
        Arc::new(World::generate(&recipe, oxel_terrain::default_threads()))
    })
}

fn terrain_hook(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(terrain())
}

/// Terrain shared by every water frame.
pub fn terrain() -> Terrain {
    walk::terrain(world(), crate::client::ISLAND_VIEW)
}

/// Client used by the fixed water frames.
pub fn client() -> Client<Act> {
    Client::new(
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        crate::assets::asset_set,
    )
    .look(walk::look())
    .terrain(terrain_hook)
    .autosave_minutes(0)
}

fn river_cameras(world: &World) -> Option<[(DVec3, DVec3); 2]> {
    let half = DVec2::splat(world.half);
    let mut best: Option<(f64, [(DVec3, DVec3); 2])> = None;
    for (_, river) in world.river_courses_in(-half, half) {
        for points in river.points().windows(3) {
            let [a, b, c] = [points[0], points[1], points[2]].map(|p| p.position);
            let ab = DVec2::new(b.x - a.x, b.z - a.z);
            let bc = DVec2::new(c.x - b.x, c.z - b.z);
            let dot = ab.normalize().dot(bc.normalize());
            let width_change = (points[0].half_width - points[2].half_width).abs();
            if dot > 0.5
                || dot < -0.7
                || (points[0].half_width - points[1].half_width)
                    .abs()
                    .max(width_change)
                    < 0.05
            {
                continue;
            }
            let center = (a + 6.0 * b + c) / 8.0;
            let outer = (ab.normalize() - bc.normalize()).normalize();
            let side = DVec3::new(outer.x, 0.0, outer.y);
            let mut bank = center + side * (points[1].half_width + 5.0);
            bank.y = world.height_at(bank.x, bank.z) + 2.1;
            let above = center + side * 16.0 + DVec3::Y * 50.0;
            let grade = ((a.y - b.y).abs() / ab.length()).max((b.y - c.y).abs() / bc.length());
            let score = width_change.min(2.0) - grade * 30.0 + dot;
            if best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((score, [(bank, center), (above, center)]));
            }
        }
    }
    best.map(|(_, views)| views)
}

fn lake_cameras(world: &World) -> Option<[(DVec3, DVec3); 3]> {
    let (id, lake) = world
        .lakes
        .iter()
        .enumerate()
        .max_by_key(|(_, l)| l.cells)?;
    let id = u32::try_from(id).ok()? + 1;
    let deepest = world
        .lake
        .iter()
        .enumerate()
        .filter(|&(_, &l)| l == id)
        .min_by(|&(a, _), &(b, _)| world.height[a].total_cmp(&world.height[b]))?
        .0;
    let (x, z) = world.cell_centre(deepest);
    let level = f64::from(lake.level);
    let center = DVec3::new(x, level, z);
    for direction in [DVec3::X, DVec3::Z, DVec3::NEG_X, DVec3::NEG_Z] {
        let Some(shore) = (1..=256)
            .map(|d| center + direction * f64::from(d))
            .find(|p| world.height_at(p.x, p.z) > level + 0.05)
        else {
            continue;
        };
        let mut eye = shore + direction * 7.0;
        eye.y = world.height_at(eye.x, eye.z) + 2.4;
        if (level + 2.0..level + 9.0).contains(&eye.y) {
            let ground = world.height_at(x, z);
            let under = DVec3::new(x, (level + ground) * 0.5, z);
            let bed = DVec3::new(x, ground + (level - ground).min(2.0) * 0.4, z);
            return Some([
                (eye, shore - direction * 11.0),
                (under, under + direction + DVec3::Y * 1.5),
                (bed, bed + direction * 6.0 - DVec3::Y),
            ]);
        }
    }
    None
}

/// One fixed frame, with the same camera used in the capture and profile runs.
pub fn snapshot(shot: usize) -> anyhow::Result<Snapshot> {
    let world = world();
    let spots = walk::Spots::find(world);
    let mut frame = walk::snapshot(&crate::assets::asset_set(), world, &walk::shots(&spots)[1]);
    if shot < 2 {
        let [(bank, bend), (above, center)] = river_cameras(world).ok_or_else(|| {
            anyhow::anyhow!("no wide, changing 60 degree bend in the water fixture")
        })?;
        frame.camera = if shot == 0 {
            walk::look_at(bank, bend)
        } else {
            walk::look_at(above, center)
        };
    } else if let Some(lake_shot) = [2, 4, 5].into_iter().position(|index| index == shot) {
        let cameras = lake_cameras(world)
            .ok_or_else(|| anyhow::anyhow!("no lake bank in the water fixture"))?;
        let (eye, target) = cameras[lake_shot];
        frame.camera = walk::look_at(eye, target);
    } else {
        let ahead = frame.camera.rotation() * DVec3::NEG_Z;
        frame.camera.pos += DVec3::new(ahead.x, 0.0, ahead.z).normalize() * 70.0;
        frame.camera.pos.y = world.recipe.sea_level_m + 3.8;
        frame.camera.pitch = -6.0_f64.to_radians();
    }
    Ok(frame)
}

/// A stationary camera with advancing simulation time for capture and timing.
pub struct Fixed<const SHOT: usize>(Snapshot);

impl<const SHOT: usize> Game for Fixed<SHOT> {
    type Action = Act;
    type Chunk = ();

    fn chunk_source() -> Box<dyn ChunkSource<()>> {
        Box::new(NoChunks)
    }
    fn start_chunks() -> Vec<ChunkCoord> {
        Vec::new()
    }
    fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}
    fn new(_: &mut Sim, _: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
        Ok(Self(snapshot(SHOT)?))
    }
    fn tick(
        &mut self,
        _: &mut Sim,
        _: &ChunkView<'_, ()>,
        _: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    fn extract(&self, _: &Sim, out: &mut Snapshot) {
        out.clone_from(&self.0);
    }
    fn dump(&self, _: &Sim, _: &mut Dump) -> Result<(), DumpError> {
        Ok(())
    }
}
