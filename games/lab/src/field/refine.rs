//! Keep publishing ticks at the opening resolution while the untouched land
//! farther out is being sampled. The stream carries a complete grid once when
//! the fine one takes over, then goes back to just what changed.
use crate::making::Making;
use oxel_ground::{
    Mesh, Stream, View,
    systems::clock::{Mark, Picture},
};
use std::{
    ops::Deref,
    panic::resume_unwind,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub struct Landscape(Stream);

impl Deref for Landscape {
    type Target = Stream;
    fn deref(&self) -> &Stream {
        &self.0
    }
}

pub struct Draft {
    mesh: Mesh,
    detail: Detail,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            mesh: Mesh::until(crate::desktop::CLOSING.clone()),
            detail: Detail::Opening,
        }
    }
}

#[derive(Default)]
enum Detail {
    #[default]
    Opening,
    Drawing {
        job: Making<Option<Mesh>>,
        stop: Arc<AtomicBool>,
        detail: u8,
        radius_m: f64,
    },
    Replace,
    Ready,
}

impl Drop for Draft {
    fn drop(&mut self) {
        // The old clock ends away from the window. Do not leave another
        // horizon in the queue every time somebody switches maps.
        if let Detail::Drawing { job, stop, .. } = std::mem::take(&mut self.detail) {
            stop.store(true, Ordering::Relaxed);
            let _ = job.take();
        }
    }
}

impl Draft {
    fn refine(&mut self, view: &mut View<'_>) {
        if let Detail::Drawing {
            job,
            stop,
            detail,
            radius_m,
        } = &self.detail
        {
            if !self.mesh.belongs_to(view.world)
                || view.detail != *detail
                || view.radius_m != *radius_m
                || view.world.store_enabled()
            {
                stop.store(true, Ordering::Relaxed);
            }
            if !job.is_there() {
                // Once the store opens, keep the requested grid. It has to
                // be read on the world thread even if the old job is ending.
                if !view.world.store_enabled() {
                    view.detail = 0;
                }
                return;
            }
            let Detail::Drawing { job, stop, .. } = std::mem::take(&mut self.detail) else {
                unreachable!()
            };
            let result = job.take().unwrap_or_else(|panic| resume_unwind(panic));
            // A setting may have changed after the last row was done.
            if let Some(mut fine) = result
                && !stop.load(Ordering::Relaxed)
            {
                fine.revision = self.mesh.revision.wrapping_add(1);
                self.mesh = fine;
                self.detail = Detail::Replace;
                // Stream::take catches it up with the current world and eye.
                return;
            }
        }
        if !matches!(self.detail, Detail::Opening) || view.detail == 0 {
            return;
        }
        if self.mesh.owner() == 0 || view.world.store_enabled() {
            self.detail = Detail::Ready;
            return;
        }
        let mut fine = Mesh::until(crate::desktop::CLOSING.clone());
        view.world
            .look(view.centre, view.radius_m, view.detail, &mut fine);
        let stop = Arc::<AtomicBool>::default();
        let flag = stop.clone();
        self.detail = Detail::Drawing {
            job: Making::start("lab-horizon", move || fine.draw_background(&flag)),
            stop,
            detail: view.detail,
            radius_m: view.radius_m,
        };
        view.detail = 0;
    }
}

impl Picture for Landscape {
    type View<'a> = View<'a>;
    type Patch = <Stream as Picture>::Patch;
    type Sent = <Stream as Picture>::Sent;
    type Draft = Draft;

    fn take(
        sent: &mut Self::Sent,
        draft: &mut Draft,
        mut view: View<'_>,
        patch: &mut Self::Patch,
    ) -> Mark {
        draft.refine(&mut view);
        Stream::take(sent, &mut draft.mesh, view, patch)
    }

    fn finish(draft: &mut Draft, patch: &mut Self::Patch) {
        if matches!(draft.detail, Detail::Replace) {
            let mesh = &mut draft.mesh;
            mesh.draw();
            mesh.changed.clear();
            mesh.changed.push(0..mesh.vertices.len());
            draft.detail = Detail::Ready;
        }
        Stream::finish(&mut draft.mesh, patch);
    }

    fn new(first: Self::Patch) -> Self {
        Self(Stream::new(first))
    }

    fn apply(&mut self, due: &mut [Self::Patch], jumped: bool) {
        self.0.apply(due, jumped);
    }

    fn sample(&mut self, blend: f64) {
        self.0.sample(blend);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::{Column, Domain, Location};
    use std::sync::mpsc::channel;

    #[test]
    fn an_unfinished_horizon_leaves_the_coarse_mesh_live_then_replaces_every_piece() {
        let world = Domain::new_empty(|p: [f64; 2]| Column {
            height: p[0] - p[1],
            ..Default::default()
        });
        let mut view = View {
            world: &world,
            centre: Location::ZERO,
            radius_m: 45.,
            detail: 0,
        };
        let mut draft = Draft::default();
        let mut sent = Default::default();
        let mut take = |draft: &mut Draft, view| {
            let mut patch = Default::default();
            Landscape::take(&mut sent, draft, view, &mut patch);
            Landscape::finish(draft, &mut patch);
            patch
        };
        let mut shown = Landscape::new(take(&mut draft, view));
        let coarse = shown.mesh.vertices.len();
        assert!(coarse > 0);
        view.detail = 2;
        let mut fine = Mesh::default();
        world.look(view.centre, view.radius_m, view.detail, &mut fine);
        let (go, wait) = channel();
        draft.detail = Detail::Drawing {
            job: Making::start("test", move || {
                wait.recv().unwrap();
                fine.draw_background(&AtomicBool::new(false))
            }),
            stop: Arc::default(),
            detail: view.detail,
            radius_m: view.radius_m,
        };
        // Move the observer before the fine mesh is ready.
        view.centre = Location::new(0.6, 0., 1.);
        shown.apply(&mut [take(&mut draft, view)], false);
        assert_eq!(shown.mesh.vertices.len(), coarse);
        go.send(()).unwrap();
        let Detail::Drawing { job, .. } = &draft.detail else {
            panic!()
        };
        while !job.is_there() {
            std::thread::yield_now();
        }
        shown.apply(&mut [take(&mut draft, view)], false);
        shown.sample(0.5);
        assert!(shown.mesh.vertices.len() > coarse);
        assert_eq!(shown.mesh.pieces, draft.mesh.pieces);
        assert!(shown.mesh.vertices == draft.mesh.vertices);
    }

    #[test]
    fn abandoning_a_view_stops_its_grid_without_waiting_for_the_last_row() {
        let world = Domain::new_empty(|_: [f64; 2]| Column::default());
        let other = Domain::new_empty(|_: [f64; 2]| Column::default());
        let view = View {
            world: &world,
            centre: Location::ZERO,
            radius_m: 45.,
            detail: 2,
        };
        let dir = tempfile::tempdir().unwrap();
        let mut stored = Domain::new_empty(|_: [f64; 2]| Column::default());
        stored
            .open_store(dir.path().join("terrain.redb"), 1, 2, 1)
            .unwrap();
        for mut next in [
            View {
                world: &stored,
                ..view
            },
            View { detail: 0, ..view },
            View { detail: 1, ..view },
            View {
                radius_m: 1800.,
                ..view
            },
            View {
                world: &other,
                ..view
            },
        ] {
            let mut draft = Draft::default();
            world.mesh(view.centre, view.radius_m, 0, &mut draft.mesh);
            let stop = Arc::new(AtomicBool::new(false));
            let (go, wait) = channel();
            draft.detail = Detail::Drawing {
                job: Making::start("test", move || {
                    let _ = wait.recv();
                    Some(Mesh::default())
                }),
                stop: stop.clone(),
                detail: view.detail,
                radius_m: view.radius_m,
            };
            draft.refine(&mut next);
            go.send(()).unwrap();
            assert!(stop.load(Ordering::Relaxed));
            assert_eq!(
                next.detail,
                if next.world.store_enabled() {
                    view.detail
                } else {
                    0
                }
            );
        }
    }
}
