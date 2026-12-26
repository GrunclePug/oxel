//! What flies off trees, as copies of a few small shapes.
use super::{
    class::corners,
    torn::{Place, whole},
};
use oxel_ground::Location;
use oxel_ground_render::{
    Crowd, Gpu,
    crowd::{Copy, Model, Plot},
};
use oxel_plants::{
    bits::{Bit, Kind},
    grove::Name,
    shape::bit,
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

/// What they are at one tick.
#[derive(Clone, Debug, Default)]
pub struct Flown {
    pub origin: Location,
    pub all: Vec<Bit>,
    pub lasts: f64,
}
/// The kind, the species and the colour of its soil, and one of a few looks.
type Key = (Kind, &'static str, [i32; 3], u32);
const LOOKS: u32 = 3;
/// Steps of the logarithm of a colour.
const SHADE: f64 = 0.35;

/// Their shapes, and the plot that shows them in one frame after another.
#[derive(Default)]
pub struct Bits {
    shapes: HashMap<Key, usize>,
    plot: Option<Arc<Plot>>,
}
impl Bits {
    /// The moment at `ahead` seconds after `flown`.
    pub fn show(
        &mut self,
        crowd: &mut Crowd,
        gpu: &Gpu,
        flown: &Flown,
        ahead: f64,
        places: &BTreeMap<Name, Place>,
    ) -> Option<Arc<Plot>> {
        if flown.all.is_empty() {
            self.plot = None;
            return None;
        }
        // The last frame has let go of it, so its room serves again.
        let mut copies = self
            .plot
            .take()
            .and_then(Arc::into_inner)
            .map_or_else(Vec::new, Plot::into_copies);
        copies.clear();
        for one in &flown.all {
            let soil = match one.kind {
                Kind::Crumb => places.get(&one.of).map_or([0.1, 0.06, 0.035], Place::soil),
                _ => [1.; 3],
            };
            let look = (one.tone * f64::from(LOOKS)) as u32;
            let colour = soil.map(|v| (v.max(1e-3).ln() / SHADE).round() as i32);
            let key = (one.kind, one.tree.shape, colour, look);
            let shape = *self.shapes.entry(key).or_insert_with(|| {
                let soil = colour.map(|v| (f64::from(v) * SHADE).exp() as f32);
                let part = bit(one.kind, one.tree, soil, look);
                let mut coats = vec![];
                let (mut corners, indices) = corners(&[part], &mut coats, false);
                // Too small for rays.
                corners.iter_mut().for_each(|c| c.lies = true);
                let level = whole(corners, indices, f32::INFINITY);
                crowd.add(gpu, Model::new(&[level], gpu.rays), &coats)
            });
            let size = (one.size * one.left(flown.lasts)) as f32;
            copies.push(Copy {
                shape,
                at: (one.at + ahead * one.speed).as_vec3().to_array(),
                turn: one.turn.as_quat().to_array(),
                size: [size; 2],
                laden: 1.,
                tint: one.tone as f32,
                ..Copy::default()
            });
        }
        let plot = Arc::new(Plot::new(flown.origin, copies, vec![]));
        self.plot = Some(plot.clone());
        Some(plot)
    }
}
