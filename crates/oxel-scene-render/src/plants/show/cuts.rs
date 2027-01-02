//! A tree which has parted changes picture all at once. Until both new
//! sections arrive the last picture of the parent is still the right one.
use super::{
    Class, Coat, Crowd, Drawn, Gpu, Grown, Hands, HashMap, Model, Moment, Name, Plot, Seen, Shape,
    torn,
};
use crate::plants::class::{corners, skirt};
use oxel_plants::{
    forest::{Bow, Edge},
    shape::{Detail, EndGrain, Timber},
};
use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    sync::{Arc, OnceLock, Weak},
};

const DETAIL: [Detail; 4] = [Detail::Near, Detail::Middle, Detail::Far, Detail::Distant];
type Wood = OnceLock<(Bow, [Timber; 4])>;

pub(super) fn tree_id(name: Name) -> u64 {
    let mut id = std::hash::DefaultHasher::new();
    name.hash(&mut id);
    id.finish()
}

fn cut(p: &Drawn) -> bool {
    p.ends != [Edge::Grown; 2] || p.sawing()
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    slot: u32,
    class: Class,
    span: [f32; 2],
    ends: [Edge; 2],
    grain: EndGrain,
    saw: Option<u64>,
}
impl Key {
    fn new(p: &Drawn, class: Class, grain: EndGrain) -> Self {
        let up = class.stretch(&p.tree)[1];
        Self {
            slot: p.slot.index(),
            class,
            span: p.span().map(|z| z as f32 / up),
            ends: p.ends,
            grain,
            saw: p.sawing().then(|| p.saw_form()),
        }
    }
    /// A different cut through a log may put one slot on a new piece.
    fn same_piece(&self, other: &Self) -> bool {
        self.slot == other.slot
            && self.class == other.class
            && self.ends == other.ends
            && self.span == other.span
    }
}

pub(super) struct Work {
    name: Name,
    ticket: u64,
    changed: Vec<(Key, usize)>,
    /// Workers share the snapshot that supplied the slot numbers. No
    /// links, roots or branches are copied for a change of the saw.
    image: Arc<[Drawn]>,
    wood: Arc<Wood>,
}

struct Mesh {
    key: Key,
    model: Model,
    coats: Vec<Coat>,
    branches: bool,
}

pub(super) struct Done {
    name: Name,
    ticket: u64,
    pieces: Vec<Mesh>,
}

impl Work {
    /// The first saw through this kind of tree makes the stock. Other
    /// cuts reuse its actual triangles, including the roots and fork.
    pub(super) fn make(self, rays: bool) -> Done {
        let class = self.changed[0].0.class;
        let (bow, source) = self.wood.get_or_init(|| {
            let model = class.model(&class.tree());
            (
                Bow::new(&class.tree(), class.looks()),
                DETAIL.map(|d| Timber::of(&model.mesh(d))),
            )
        });
        let pieces = self
            .changed
            .into_iter()
            .map(|(key, index)| {
                let piece = &self.image[index];
                let mut coats = vec![];
                let mut branches = false;
                let levels: Vec<_> = source
                    .iter()
                    .zip(DETAIL)
                    .map(|(tree, detail)| {
                        branches |= tree.has_branches(key.span);
                        let parts = if key.saw.is_some() {
                            tree.cut(piece, bow, class.stretch(&piece.tree), detail, key.grain)
                        } else {
                            tree.section(key.span, key.ends, key.grain)
                        };
                        let (mut verts, mut faces) = corners(&parts, &mut coats, None);
                        for v in &mut verts {
                            v.core = true;
                        }
                        if key.ends[0] == Edge::Grown
                            && let Some(base) = parts.first()
                        {
                            skirt(&mut verts, &mut faces, 0, base);
                        }
                        // One set of opaque triangles even during a change of level.
                        torn::whole(verts, faces, class.until(detail))
                    })
                    .collect();
                Mesh {
                    key,
                    model: Model::new(&levels, rays),
                    coats,
                    branches,
                }
            })
            .collect();
        Done {
            name: self.name,
            ticket: self.ticket,
            pieces,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Section {
    pub shape: usize,
    pub branches: bool,
}

struct Tree {
    class: Class,
    stock: Arc<Wood>,
    want: Vec<(Key, usize)>,
    show: Vec<(Key, Section)>,
    ticket: Option<u64>,
    done: Option<Done>,
    before: Vec<Arc<Plot>>,
    ready: bool,
    repeated: bool,
}

#[derive(Default)]
pub(super) struct Sections {
    stock: HashMap<Class, Weak<Wood>>,
    trees: BTreeMap<Name, Tree>,
    spare: Vec<usize>,
    next: u64,
}

impl Sections {
    pub(super) fn receive(&mut self, done: Done) {
        // The eye may have gone to another wood while a section was made.
        if let Some(t) = self.trees.get_mut(&done.name)
            && t.ticket == Some(done.ticket)
        {
            t.ticket = None;
            t.done = Some(done);
        }
    }
    pub(super) fn clear(&mut self, crowd: &mut Crowd) {
        for tree in self.trees.values_mut() {
            for (_, s) in tree.show.drain(..) {
                crowd.retire(s.shape);
                self.spare.push(s.shape);
            }
        }
        self.trees.clear();
        self.stock.clear();
    }

    /// Drop old requests that no hand has picked up yet. Turning back
    /// through several woods should not keep all their trees waiting.
    pub(super) fn cancel_old(&self, hands: &Hands) {
        let mut open = hands.table.open();
        let before = open.cuts.len();
        open.cuts.retain(|w| {
            self.trees
                .get(&w.name)
                .is_some_and(|t| t.ticket == Some(w.ticket))
        });
        let removed = before - open.cuts.len();
        open.left[1] -= removed;
        hands.table.turn.notify_all();
    }

    /// Reconsider just the latest cut after a worker finishes. A bar may
    /// move every frame but it cannot build up a queue of old positions.
    fn prepare(
        &mut self,
        gpu: &Gpu,
        grown: &mut Grown,
        hands: &Hands,
        seen: &Seen,
        moment: &Moment,
    ) -> bool {
        for tree in self.trees.values_mut() {
            tree.want.clear();
        }
        for (index, p) in seen.pieces.iter().enumerate().filter(|(_, p)| cut(p)) {
            if !near(p, moment) {
                continue;
            }
            let class = Class::of(&p.tree, p.looks, moment.winter);
            let mut get_stock = || {
                let weak = self.stock.entry(class).or_default();
                weak.upgrade().unwrap_or_else(|| {
                    let wood = Arc::new(Wood::new());
                    *weak = Arc::downgrade(&wood);
                    wood
                })
            };
            let tree = self.trees.entry(p.name).or_insert_with(|| Tree {
                class,
                stock: get_stock(),
                want: vec![],
                show: vec![],
                ticket: None,
                done: None,
                before: vec![],
                ready: false,
                repeated: false,
            });
            if tree.class != class {
                tree.stock = get_stock();
                tree.class = class;
            }
            tree.want.push((Key::new(p, class, seen.grain), index));
        }
        let crowd = &mut grown.crowd;
        let mut cancelled = false;
        self.trees.retain(|_, tree| {
            if !tree.want.is_empty() {
                return true;
            }
            cancelled |= tree.ticket.is_some();
            for (_, s) in tree.show.drain(..) {
                crowd.retire(s.shape);
                self.spare.push(s.shape);
            }
            false
        });
        if cancelled {
            self.cancel_old(hands);
        }
        self.stock.retain(|_, s| s.strong_count() > 0);
        let mut waiting = false;
        for (&name, t) in &mut self.trees {
            let Some(shape) = grown.shapes.get(&t.class) else {
                continue;
            };
            if let Some(made) = t.done.take() {
                t.upload(gpu, crowd, shape, &mut self.spare, made);
            }
            if t.ticket.is_none() {
                let changed: Vec<_> = t
                    .want
                    .iter()
                    .filter(|(key, _)| !t.show.iter().any(|(old, _)| old == key))
                    .copied()
                    .collect();
                if !changed.is_empty() {
                    let ticket = self.next;
                    self.next += 1;
                    t.ticket = Some(ticket);
                    hands.cut(Work {
                        name,
                        ticket,
                        changed,
                        image: seen.pieces.clone(),
                        wood: t.stock.clone(),
                    });
                }
            }
            waiting |= t.ticket.is_some();
            t.ready = t
                .want
                .iter()
                .all(|(k, _)| t.show.iter().any(|(s, _)| s.same_piece(k)));
            t.repeated = false;
            if t.ready {
                t.before.clear();
                t.show.retain(|(key, s)| {
                    if t.want.iter().any(|(k, _)| k.same_piece(key)) {
                        return true;
                    }
                    crowd.retire(s.shape);
                    self.spare.push(s.shape);
                    false
                });
            }
        }
        waiting
    }
}

impl Tree {
    fn upload(
        &mut self,
        gpu: &Gpu,
        crowd: &mut Crowd,
        shape: &Shape,
        spare: &mut Vec<usize>,
        made: Done,
    ) {
        // If it split again, none of its pieces can change until *all*
        // the pieces needed for that new picture have been cut.
        if !self.want.iter().all(|(want, _)| {
            self.show.iter().any(|(k, _)| k.same_piece(want))
                || made.pieces.iter().any(|p| p.key.same_piece(want))
        }) {
            return;
        }
        for mesh in made.pieces {
            if !self.want.iter().any(|(k, _)| k.same_piece(&mesh.key)) {
                continue;
            }
            let model = mesh.model.along(crowd, shape.number);
            let old = self
                .show
                .iter()
                .position(|(k, _)| k.slot == mesh.key.slot)
                .map(|i| self.show.swap_remove(i).1.shape);
            let number = if let Some(old) = old.or_else(|| spare.pop()) {
                crowd.replace(gpu, old, model, &mesh.coats);
                old
            } else {
                crowd.add(gpu, model, &mesh.coats)
            };
            self.show.push((
                mesh.key,
                Section {
                    shape: number,
                    branches: mesh.branches,
                },
            ));
        }
    }
}

/// Keep even the crown of a fallen tree until it is beyond distant wood.
fn near(p: &Drawn, moment: &Moment) -> bool {
    let [x, _, z] = p
        .origin
        .translated(p.links[0].at.to_array())
        .relative_to(moment.eye);
    let woods = &moment.picture.woods;
    x.hypot(z) <= woods.far.max(woods.horizon) + p.tree.height + p.tree.crown_width()
}

impl Grown {
    pub(super) fn pieces(
        &mut self,
        gpu: &Gpu,
        seen: &Seen,
        moment: &Moment,
        plots: &mut Vec<Arc<Plot>>,
    ) {
        if self.cuts.trees.is_empty() && !seen.pieces.iter().any(cut) {
            plots.extend(
                seen.pieces
                    .iter()
                    .filter_map(|p| self.piece(gpu, seen, moment, p, None)),
            );
            return;
        }
        let mut cuts = std::mem::take(&mut self.cuts);
        let hands = self
            .hands
            .take()
            .expect("a wood has workers before it is placed");
        while cuts.prepare(gpu, self, &hands, seen, moment) && moment.wait {
            // Only a still or a measurement asks to wait for every shape.
            loop {
                let (done, more) = hands.wait(None);
                for d in done {
                    if let super::Done::Cut(c) = d {
                        cuts.receive(*c);
                    } else {
                        self.take(gpu, d);
                    }
                }
                if !more {
                    break;
                }
            }
        }
        self.hands = Some(hands);
        for p in &*seen.pieces {
            if !cut(p) {
                plots.extend(self.piece(gpu, seen, moment, p, None));
                continue;
            }
            let Some(t) = cuts.trees.get_mut(&p.name) else {
                continue;
            };
            if !near(p, moment) {
                continue;
            }
            if !t.ready {
                if !t.repeated {
                    // Hold the exact previous moving pose if there was
                    // one. A tree which just left a tile instead has its
                    // last standing copy. Never grow a whole tree over
                    // an old stump on returning to a wood.
                    if t.before.is_empty() && p.ends[0] == Edge::Grown {
                        let id = tree_id(p.name);
                        if let Some(last) = self.crowd.plots.iter().find(|old| old.whole_tree(id)) {
                            t.before.push(last.clone());
                        } else if let Some((foot, mut copy)) = self.stood.get(&p.name).cloned()
                            && let Some(shape) = self.shapes.get(&t.class)
                        {
                            copy.at = [0.; 3];
                            copy.shape = shape.number;
                            let whole = Plot::new(foot, vec![copy], vec![]).on_tree(
                                id,
                                shape.number,
                                [0., p.tree.height as f32],
                                Some(foot),
                            );
                            t.before.push(Arc::new(whole));
                        }
                    }
                    if t.before.is_empty() && p.ends == [Edge::Grown; 2] {
                        t.before.extend(self.piece(gpu, seen, moment, p, None));
                    }
                    plots.extend(t.before.iter().cloned());
                    t.repeated = !t.before.is_empty();
                }
                continue;
            }
            let s = t.show.iter().find(|(k, _)| k.slot == p.slot.index());
            if let Some((_, section)) = s
                && let Some(plot) = self.piece(gpu, seen, moment, p, Some(*section))
            {
                t.before.push(plot.clone());
                plots.push(plot);
            }
        }
        self.cuts = cuts;
    }
}
