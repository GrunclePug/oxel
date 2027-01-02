//! What one update changed in a mesh, so that another thread can keep an
//! equal copy without ever waiting for the world.
use super::pieces::{Piece, push_joined};
use crate::{Location, Mesh, Vertex};
use std::ops::Range;

/// Everything the latest [`Domain::mesh`](crate::Domain::mesh) call wrote to
/// its mesh. Fill it with [`Mesh::write_patch`] after each of those calls and
/// hand every one, in order, to [`Mesh::apply`] of the copy.
#[derive(Default)]
pub struct MeshPatch {
    owner: u64,
    untouched: Option<crate::Untouched>,
    anchor: Location,
    revision: u64,
    /// How many vertices the mesh has, which of them are new, and those.
    count: usize,
    spans: Vec<Range<usize>>,
    vertices: Vec<Vertex>,
    pieces: Vec<Piece>,
}

impl Mesh {
    /// Copy what the latest update changed into `out`, reusing its memory.
    pub fn write_patch(&self, out: &mut MeshPatch) {
        let MeshPatch {
            owner,
            untouched,
            anchor,
            revision,
            count,
            spans,
            vertices,
            pieces,
        } = out;
        (*owner, *anchor, *revision, *count) =
            (self.owner, self.anchor, self.revision, self.vertices.len());
        untouched.clone_from(&self.untouched);
        vertices.clear();
        for span in &self.changed {
            vertices.extend_from_slice(&self.vertices[span.clone()]);
        }
        spans.clone_from(&self.changed);
        pieces.clone_from(&self.pieces);
    }

    /// Bring a copy up to date with the patches of one or more updates.
    /// `changed` then covers all of them. The revision goes up by one, as after a single
    /// update, if any of them changed something. A copy starts as `Mesh::default()`.
    pub fn apply<'a>(&mut self, patches: impl IntoIterator<Item = &'a MeshPatch>) {
        let mut spans: Vec<Range<usize>> = Vec::new();
        let mut new = false;
        for p in patches {
            if p.owner != self.owner {
                self.invalidate();
                self.owner = p.owner;
                self.untouched.clone_from(&p.untouched);
            }
            new |= std::mem::replace(&mut self.follows, p.revision) != p.revision;
            self.anchor = p.anchor;
            self.vertices.resize(p.count, Vertex::default());
            let mut rest = p.vertices.as_slice();
            for span in &p.spans {
                let (head, tail) = rest.split_at(span.len());
                self.vertices[span.clone()].copy_from_slice(head);
                rest = tail;
            }
            spans.extend_from_slice(&p.spans);
            self.pieces.clone_from(&p.pieces);
        }
        if !new {
            return;
        }
        // A later update may have left less than an earlier one wrote.
        let end = self.vertices.len();
        spans
            .iter_mut()
            .for_each(|s| *s = s.start.min(end)..s.end.min(end));
        spans.retain(|s| !s.is_empty());
        spans.sort_unstable_by_key(|s| (s.start, s.end));
        self.changed.clear();
        spans
            .into_iter()
            .for_each(|s| push_joined(&mut self.changed, s));
        self.revision = self.revision.wrapping_add(1);
    }
}

/// Only vertices that changed on the last step, in slots that still cover the same place.
/// Keep both endpoints: drawing at another fraction must not compound the first blend.
#[derive(Default)]
pub(crate) struct MovingPosts {
    posts: Vec<(usize, [Vertex; 2])>,
    slots: Vec<Option<(Piece, bool)>>,
    touched: Vec<Range<usize>>,
    blend: f32,
    fresh: bool,
}
impl MovingPosts {
    pub fn apply<'a>(
        &mut self,
        mesh: &mut Mesh,
        patches: impl DoubleEndedIterator<Item = &'a MeshPatch>,
        jumped: bool,
    ) {
        let mut patches = patches;
        let Some(last) = patches.next_back() else {
            return;
        };
        let revision = mesh.revision;
        self.touched.clear();
        if self.blend != 1. {
            for &(i, [_, end]) in &self.posts {
                mesh.vertices[i] = end;
                push_joined(&mut self.touched, i..i + 1);
            }
        }
        self.posts.clear();
        self.fresh = true;
        self.blend = 1.;
        mesh.apply(patches);
        if revision != mesh.revision {
            self.touched.extend_from_slice(&mesh.changed);
        }
        if !jumped && mesh.owner == last.owner && !last.spans.is_empty() {
            let shift = mesh.anchor.relative_to(last.anchor).map(|x| x as f32);
            self.slots.clear();
            self.slots.resize(mesh.vertices.len() / crate::POSTS, None);
            for p in &mesh.pieces {
                // A now hidden parent can keep its slot without appearing in
                // the new list. Only blend a pair seen on both sides.
                self.slots[p.slot as usize] = Some((*p, false));
            }
            for p in &last.pieces {
                if let Some(Some((q, same))) = self.slots.get_mut(p.slot as usize) {
                    *same = q.level == p.level
                        && q.step == p.step
                        // Outside the old rim the grid only had empty vertices.
                        && q.rim == p.rim
                        && q.turns == p.turns
                        && q.corner[0] + shift[0] == p.corner[0]
                        && q.corner[1] + shift[2] == p.corner[1];
                }
            }
            for (i, &end) in last.spans.iter().cloned().flatten().zip(&last.vertices) {
                if self
                    .slots
                    .get(i / crate::POSTS)
                    .is_some_and(|slot| matches!(slot, Some((_, true))))
                {
                    let mut start = mesh.vertices[i];
                    start.position[1] += shift[1];
                    if start != end {
                        self.posts.push((i, [start, end]));
                    }
                }
            }
        }
        let was = mesh.revision;
        mesh.apply([last]);
        if self.touched.is_empty() {
            return;
        }
        if was != mesh.revision {
            self.touched.extend_from_slice(&mesh.changed);
        }
        self.touched.sort_unstable_by_key(|r| r.start);
        mesh.changed.clear();
        for r in self.touched.drain(..) {
            let end = r.end.min(mesh.vertices.len());
            if r.start < end {
                push_joined(&mut mesh.changed, r.start..end);
            }
        }
        mesh.revision = revision.wrapping_add(1);
    }
    pub fn sample(&mut self, mesh: &mut Mesh, blend: f32) {
        let fresh = std::mem::take(&mut self.fresh);
        if self.posts.is_empty() || self.blend == blend {
            return;
        }
        self.blend = blend;
        for &(i, [a, b]) in &self.posts {
            mesh.vertices[i] = between_posts(a, b, blend);
        }
        if !fresh {
            mesh.revision = mesh.revision.wrapping_add(1);
        }
    }
}
fn between_posts(a: Vertex, b: Vertex, t: f32) -> Vertex {
    if t == 0. {
        return a;
    }
    if t == 1. {
        return b;
    }
    let mix = |x: f32, y: f32| x + (y - x) * t;
    let mut v = b;
    v.position[1] = mix(a.position[1], b.position[1]);
    v.water = mix(a.water, b.water);
    v.rut = mix(a.rut, b.rut);
    v.liquid = mix(a.liquid, b.liquid);
    v.snow = mix(a.snow, b.snow);
    v.snow_swe = mix(a.snow_swe, b.snow_swe);
    v.compaction = mix(a.compaction, b.compaction);
    v.moisture = mix(a.moisture, b.moisture);
    v.overburden = mix(a.overburden, b.overburden);
    v.bedrock = mix(a.bedrock, b.bedrock);
    v.weather = mix(a.weather, b.weather);
    macro_rules! lanes {
        ($($field:ident),*) => {$(
            v.$field=std::array::from_fn(|i|mix(a.$field[i],b.$field[i]));
        )*};
    }
    lanes!(
        flow,
        transport,
        snow_transport,
        soil,
        sediment,
        material,
        normal,
        water_normal,
        substrate
    );
    v
}

#[cfg(test)]
mod tests {
    use crate::divide::Scenario;

    use crate::{Controls, Mesh, MeshPatch};

    #[test]
    fn a_batch_that_ends_with_a_smaller_mesh_changes_nothing_beyond_it() {
        // A window that lagged behind a change of detail used to upload
        // ranges past the end of the new lists.
        let mut world = crate::divide::open(Scenario::ProvingGround, 42);
        let (mut mesh, mut copy) = (Mesh::default(), Mesh::default());
        let mut waiting = Vec::new();
        let mut sizes = Vec::new();
        for detail in [3, 3, 0] {
            world.step(
                1. / 60.,
                Controls {
                    throttle: 1.,
                    ..Default::default()
                },
            );
            world.mesh(world.pose().position, 1800., detail, &mut mesh);
            let mut patch = MeshPatch::default();
            mesh.write_patch(&mut patch);
            waiting.push(patch);
            sizes.push(mesh.vertices.len());
        }
        assert!(sizes[2] < sizes[0]);
        copy.apply(&waiting);
        assert!(copy.vertices == mesh.vertices && copy.pieces == mesh.pieces);
        let covered =
            |spans: &[std::ops::Range<usize>]| (spans[0].start, spans[spans.len() - 1].end);
        assert_eq!(covered(&copy.changed), (0, copy.vertices.len()));
    }
}
