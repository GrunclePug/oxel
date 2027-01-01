//! Only a cut piece owns new triangles. Its branches, including the shoots
//! instanced on them, still draw from the shared tree of its class.
use super::{Class, Crowd, Drawn, Gpu, HashMap, Model, torn};
use crate::class::{corners, skirt};
use oxel_plants::{
    forest::Edge,
    shape::{Detail, EndGrain, Timber},
};

#[derive(Clone, Copy, PartialEq)]
struct Key {
    class: Class,
    span: [f32; 2],
    ends: [Edge; 2],
    grain: EndGrain,
}

#[derive(Clone, Copy)]
pub(super) struct Section {
    key: Key,
    pub shape: usize,
    pub branches: bool,
}

#[derive(Default)]
pub(super) struct Sections {
    trees: HashMap<Class, [Timber; 4]>,
    // A slot may pass on to another log. Reuse its space on the card, too.
    slots: HashMap<u32, Section>,
}

impl Sections {
    pub fn get(
        &mut self,
        gpu: &Gpu,
        crowd: &mut Crowd,
        class: Class,
        piece: &Drawn,
        source: usize,
        (up, grain): (f32, EndGrain),
    ) -> Option<Section> {
        let ends = piece.ends;
        if ends == [Edge::Grown; 2] {
            return None;
        }
        let span = piece.span().map(|z| z as f32 / up);
        let key = Key {
            class,
            span,
            ends,
            grain,
        };
        let slot = piece.slot.index();
        let old = self.slots.get(&slot);
        if let Some(&section) = old
            && section.key == key
        {
            return Some(section);
        }

        let source_wood = self.trees.entry(class).or_insert_with(|| {
            let model = class.model(&class.tree());
            [Detail::Near, Detail::Middle, Detail::Far, Detail::Distant]
                .map(|d| Timber::of(&model.mesh(d)))
        });
        let mut coats = vec![];
        let mut branches = false;
        let levels: Vec<_> = source_wood
            .iter()
            .zip([Detail::Near, Detail::Middle, Detail::Far, Detail::Distant])
            .map(|(tree, detail)| {
                branches |= tree.has_branches(span);
                let parts = tree.section(span, ends, grain);
                let (mut verts, mut faces) = corners(&parts, &mut coats, None);
                for v in &mut verts {
                    v.core = true;
                }
                if ends[0] == Edge::Grown
                    && let Some(base) = parts.first()
                {
                    skirt(&mut verts, &mut faces, 0, base);
                }
                // One set of opaque triangles even during a change of level.
                torn::whole(verts, faces, class.until(detail))
            })
            .collect();
        let model = Model::new(&levels, gpu.rays).along(crowd, source);
        let shape = if let Some(old) = old {
            crowd.replace(gpu, old.shape, model, &coats);
            old.shape
        } else {
            crowd.add(gpu, model, &coats)
        };
        let section = Section {
            key,
            shape,
            branches,
        };
        self.slots.insert(slot, section);
        Some(section)
    }
}
