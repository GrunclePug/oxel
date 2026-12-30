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

    #[test]
    fn a_new_grid_does_not_blend_slots_from_a_different_place() {
        let world = Domain::new_empty(|p: [f64; 2]| crate::Column {
            height: p[0] + 0.25 * p[1],
            ..Default::default()
        });
        let mut mesh = Mesh::default();
        let mut shown = Mesh::default();
        let mut patch = MeshPatch::default();
        let mut moving = super::MovingPosts::default();
        for detail in [0, 1, 0, 2] {
            world.mesh(Location::ZERO, 1800., detail, &mut mesh);
            mesh.write_patch(&mut patch);
            moving.apply(&mut shown, [&patch].into_iter(), false);
            moving.sample(&mut shown, 0.5);
            assert!(shown.vertices == mesh.vertices, "detail {detail}");
        }
    }

    #[test]
    fn a_rut_and_water_follow_the_contact_between_draws() {
        use super::MovingPosts;
        use crate::{TruckPose, between, systems::TICK};
        let world = crate::divide::open(Scenario::ProvingGround, 42);
        let mut mesh = Mesh::default();
        world.mesh(world.pose().position, 10., 0, &mut mesh);
        let mut shown = Mesh::default();
        let mut moving = MovingPosts::default();
        let mut patch = MeshPatch::default();
        let i = mesh.pieces[0].slot as usize * crate::POSTS;
        mesh.vertices[i].position[1] = 0.;
        mesh.vertices[i].water = 0.;
        mesh.write_patch(&mut patch);
        moving.apply(&mut shown, [&patch].into_iter(), true);
        let a = TruckPose::default();
        let mut b = a;
        b.wheels[0].position = a.position.translated([15. * TICK, 0., 0.]);
        b.position = a.position.translated([6. * TICK, 0., 0.]);
        mesh.vertices[i].position[1] = -(15. * TICK) as f32;
        mesh.vertices[i].water = (6. * TICK) as f32;
        mesh.changed.clear();
        mesh.changed.push(i..i + 1);
        mesh.revision += 1;
        mesh.write_patch(&mut patch);
        moving.apply(&mut shown, [&patch].into_iter(), false);
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            moving.sample(&mut shown, t as f32);
            let pose = between(&a, &b, TICK, t);
            let v = shown.vertices[i];
            let wheel =
                pose.wheels[0].position.relative_to(a.position)[0] + f64::from(v.position[1]);
            let hull = pose.position.relative_to(a.position)[0] - f64::from(v.water);
            println!(
                "blend {t} wheel {:.6} cm {:.6} ms, hull {:.6} cm {:.6} ms",
                wheel * 100.,
                wheel * 1000. / 15.,
                hull * 100.,
                hull * 1000. / 6.
            );
            assert!(wheel.abs() < 1e-6 && hull.abs() < 1e-6);
        }
        // Skip a tick, then draw the same interval twice.
        let mut next = MeshPatch::default();
        mesh.vertices[i].position[1] = -0.5;
        mesh.revision += 1;
        mesh.write_patch(&mut next);
        moving.apply(&mut shown, [&patch, &next].into_iter(), false);
        moving.sample(&mut shown, 0.5);
        assert_eq!(shown.vertices[i].position[1], -0.375);
        moving.sample(&mut shown, 0.5);
        assert_eq!(shown.vertices[i].position[1], -0.375);
    }
    use crate::{Brush, Controls, Domain, Location, Mesh, MeshPatch, Tool};

    #[test]
    fn a_patched_copy_equals_the_mesh_through_driving_digging_and_jumps() {
        let mut world = crate::divide::open(Scenario::ProvingGround, 42);
        let (mut mesh, mut copy) = (Mesh::default(), Mesh::default());
        let mut waiting: Vec<MeshPatch> = Vec::new();
        for tick in 0..150_u32 {
            world.step(
                1. / 60.,
                Controls {
                    throttle: 1.,
                    ..Default::default()
                },
            );
            let here = world.pose().position;
            if tick % 7 == 0 {
                let brush = Brush {
                    tool: Tool::Excavate,
                    ..Default::default()
                };
                world.brush(here.translated([2., 0., 1.]), brush, 1. / 60.);
            }
            if tick == 90 {
                world = crate::divide::open(Scenario::SandcastleCoast, 7);
            }
            if tick == 110 {
                world.relocate(Location::at_cell(-(1 << 70), 1 << 60), 0.3);
            }
            let detail = if tick < 60 { 2 } else { 1 };
            world.mesh(world.pose().position, 1500., detail, &mut mesh);
            let mut patch = MeshPatch::default();
            mesh.write_patch(&mut patch);
            waiting.push(patch);
            // Some frames see several ticks at once, and some see none.
            if tick % 5 == 1 {
                continue;
            }
            let before = copy.revision;
            copy.apply(&waiting);
            waiting.clear();
            assert!(copy.revision - before <= 1);
            assert_eq!(copy.owner(), mesh.owner());
            assert_eq!(copy.anchor, mesh.anchor);
            assert!(
                copy.vertices == mesh.vertices,
                "vertices differ at tick {tick}"
            );
            assert!(copy.pieces == mesh.pieces, "pieces differ at tick {tick}");
            let near = world.pose().position;
            for [x, z] in [[0.3, 0.1], [-2.7, 4.4], [31., -18.], [-420., 260.]] {
                let p = near.translated([x, 0., z]);
                assert_eq!(copy.height_at(p), mesh.height_at(p));
                assert!(copy.height_at(p).is_some());
            }
            let [x, _, z] = near.relative_to(copy.anchor).map(|v| v as f32);
            assert_eq!(
                copy.max_height_xz([x, z], 0.5),
                mesh.max_height_xz([x, z], 0.5)
            );
            for reach in [5., 70., 1500.] {
                assert_eq!(copy.is_wet_around(reach), mesh.is_wet_around(reach));
            }
        }
    }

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

    #[test]
    fn heights_follow_the_drawn_triangles_at_every_level() {
        let world = crate::divide::open(Scenario::ProvingGround, 42);
        let mut mesh = Mesh::default();
        let centre = world.pose().position;
        world.mesh(centre, 1500., 2, &mut mesh);
        let mut seen = [0; 2];
        for face in mesh.triangles().iter().step_by(37) {
            let p = face.map(|v| v.position.map(f64::from));
            let mid = [0, 1, 2].map(|a| (p[0][a] + p[1][a] + p[2][a]) / 3.);
            let at = mesh.anchor.translated([mid[0], 0., mid[2]]);
            let height = mesh.height_at(at).unwrap();
            // Where two levels meet some squares are split along the other diagonal.
            let spread = p.iter().map(|q| (q[1] - mid[1]).abs()).fold(0., f64::max);
            let error = (height - mid[1]).abs();
            assert!(error <= spread + 1e-6, "{error} m off");
            seen[usize::from(error < 1e-4)] += 1;
        }
        assert!(seen[1] > 50 * seen[0], "{seen:?}");
        assert_eq!(mesh.height_at(centre.translated([90_000., 0., 0.])), None);
    }

    #[test]
    fn water_is_found_at_its_level_and_nowhere_on_dry_land() {
        let shore = |[x, _]: [f64; 2]| crate::Column {
            height: -0.05 * x,
            water_level: Some(0.25),
            ..Default::default()
        };
        let world = Domain::new_empty(shore);
        let mut mesh = Mesh::default();
        world.mesh(Location::ZERO, 1500., 2, &mut mesh);
        for x in [-300., -40., -6.] {
            assert_eq!(mesh.water_at(Location::new(x, 0., 3.)), None, "at {x} m");
        }
        for x in [-4., 0.3, 11., 97., 640.] {
            let level = mesh.water_at(Location::new(x, 0., 3.)).unwrap();
            assert!((level - 0.25).abs() < 1e-4, "{level} m at {x} m");
        }
        assert_eq!(mesh.water_at(Location::new(90_000., 0., 0.)), None);
        assert!(mesh.is_wet_around(1.));
        // The shore is 595 m away.
        world.mesh(Location::new(-600., 0., 0.), 1500., 2, &mut mesh);
        assert!(!mesh.is_wet_around(100.) && mesh.is_wet_around(700.));
    }
}
