//! The first view runs the same simulation, camera and controls. A second
//! renderer takes its place only after the driver has drawn a whole frame.
use super::{Picture, Wood};
use crate::{
    drive::Desk,
    first::First,
    making::{Making, Steps},
    options::Options,
    stage::Stage,
};
use anyhow::Result;
use oxel_ground::{Imprints, Mesh};
use oxel_ground_render::{Gpu, Scene, texture};
use oxel_scene_render::plants::{Ahead, Nursery};
use std::{panic::resume_unwind, sync::Arc};
use wgpu::{CommandEncoder, TextureFormat, TextureUsages, TextureView};

pub(super) enum Drawing {
    Near(Box<Near>),
    Full(Box<Stage>),
}

pub(super) struct Near {
    first: First,
    format: TextureFormat,
    start: Option<(Nursery, Wood)>,
    prepared: Option<Box<dyn FnOnce() -> Result<Box<Stage>> + Send>>,
    /// Compiles full-detail shaders while the opening view stays live.
    opening: Option<Making<Result<Box<Stage>>>>,
    /// Draws one offscreen frame of the current live scene (including coats,
    /// props, woods and refined terrain) so the handover frame does not hitch.
    warming: Option<Making<Result<Box<Stage>>>>,
    // If the player has already travelled, replace the wood brought from
    // the first world, even when the new world has no trees.
    wood: Option<Option<Ahead>>,
    stop: Arc<Steps>,
}

impl Drop for Near {
    fn drop(&mut self) {
        self.stop.give_up();
    }
}

impl Drawing {
    pub fn new(first: First, format: TextureFormat, nursery: Nursery, wood: Wood) -> Self {
        Self::Near(Box::new(Near {
            first,
            format,
            start: Some((nursery, wood)),
            prepared: None,
            opening: None,
            warming: None,
            wood: None,
            stop: Arc::default(),
        }))
    }

    pub fn meter(&mut self) -> &mut oxel_ground_render::Meter {
        match self {
            Self::Near(near) => &mut near.first.meter,
            Self::Full(stage) => &mut stage.renderer.meter,
        }
    }

    pub fn rest(&mut self) {
        match self {
            Self::Full(stage) => stage.rest(),
            Self::Near(near) => {
                near.stop.give_up();
                near.prepared = None;
                for job in [near.opening.take(), near.warming.take()]
                    .into_iter()
                    .flatten()
                {
                    if let Ok(Ok(mut stage)) = job.take() {
                        stage.rest();
                    }
                }
            }
        }
    }

    /// Only the small pipeline and the controls get driver time until the
    /// player sees the world. A window closed during startup does no extra work.
    pub fn presented(&mut self) {
        if let Self::Near(near) = self
            && let Some(start) = near.prepared.take()
        {
            near.opening = Some(Making::start("lab-detail", start));
        }
    }

    /// Poll once before laying out the HUD. Never join unfinished work from a frame.
    pub fn advance(&mut self, gpu: &Gpu) -> Result<()> {
        if let Self::Near(near) = self
            && let Some(ready) = near.warming.take_if(|job| job.is_there())
        {
            let mut stage = ready.take().unwrap_or_else(|panic| resume_unwind(panic))?;
            if let Some(wood) = near.wood.take() {
                stage.sow(gpu, wood);
            }
            stage.renderer.meter = std::mem::take(&mut near.first.meter);
            if Gpu::logging_pipelines() {
                eprintln!("pipeline[main] --- loading complete ---");
            }
            *self = Self::Full(stage);
        }
        Ok(())
    }

    pub fn travel(&mut self, gpu: &Gpu, wood: Option<Option<Ahead>>) -> bool {
        match self {
            Self::Near(near) => {
                if wood.is_some() {
                    near.wood = wood;
                }
                true
            }
            Self::Full(stage) => {
                if let Some(wood) = wood {
                    stage.sow(gpu, wood);
                }
                stage.tend(gpu)
            }
        }
    }

    pub fn detail(&self, gpu: &Gpu) -> Option<(u32, u32)> {
        matches!(self, Self::Near(_)).then(|| {
            let (done, asked, _) = gpu.compiling.now();
            (done, asked)
        })
    }

    pub fn draw(
        &mut self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        options: &Options,
        desk: &Desk,
        picture: Picture<'_>,
    ) -> Result<()> {
        if let Self::Near(near) = self {
            if let Some((nursery, wood)) = near.start.take() {
                let (size, format) = (picture.scene.lens.size, near.format);
                let place = (desk.look, picture.report.map, false);
                let (gpu, stop) = (gpu.clone(), near.stop.clone());
                near.prepared = Some(Box::new(move || {
                    Ok(Box::new(Stage::open(
                        &gpu,
                        size,
                        format,
                        place,
                        (nursery, &wood),
                        &stop,
                    )?))
                }));
            }
            if let Some(ready) = near.opening.take_if(|job| job.is_there()) {
                let mut stage = ready.take().unwrap_or_else(|panic| resume_unwind(panic))?;
                if let Some(wood) = near.wood.take() {
                    stage.sow(gpu, wood);
                }
                let warm = prepare(&picture, options, desk, near.format);
                let (gpu, stop) = (gpu.clone(), near.stop.clone());
                near.warming = Some(Making::start("lab-warmup", move || {
                    warm(stage, &gpu, &stop)
                }));
            }
            return near
                .first
                .draw(gpu, encoder, target, picture.scene.lens.size, picture);
        }
        if let Self::Full(stage) = self {
            stage.draw(gpu, encoder, target, desk, picture)?;
            stage.renderer.meter.end_cpu("finish");
        }
        Ok(())
    }
}

/// Snapshot the current live scene so the offscreen warmup frame builds coat
/// shapes, coat layers, props, woods and refined terrain off the main thread.
fn prepare(
    picture: &Picture<'_>,
    options: &Options,
    desk: &Desk,
    format: TextureFormat,
) -> impl FnOnce(Box<Stage>, &Gpu, &Steps) -> Result<Box<Stage>> + use<> {
    let report = picture.report.clone();
    let crafts = picture.crafts.to_vec();
    let woods = picture.woods.cloned();
    let tree_coats = picture.tree_coats.to_vec();
    let things = picture.things.cloned();
    let mut view = Desk::new(options, desk.site, &report.crafts[report.helm]);
    view.camera = desk.camera.clone();
    view.look = desk.look;
    view.picture = desk.picture.clone();
    view.eye = desk.eye;
    let scene = &picture.scene;
    let lens = scene.lens.clone();
    let mut mesh = Mesh::default();
    mesh.anchor = scene.mesh.anchor;
    mesh.pieces.clone_from(&scene.mesh.pieces);
    mesh.vertices.clone_from(&scene.mesh.vertices);
    let settings = scene.settings;
    let marks = scene.imprints.map(|prints| prints.patch_since(0, 0));
    let (foam, swell) = (scene.foam.to_vec(), scene.swell.cloned());
    let (pose, sky, lately) = (picture.pose, picture.sky.clone(), picture.lately.clone());
    let (sea, flow) = (picture.sea.0.clone(), picture.sea.1);
    move |mut stage, gpu, steps| {
        anyhow::ensure!(!steps.are_over(), "the window has closed");
        let size = lens.size;
        let prints = marks.map(|patch| {
            let mut prints = Imprints::default();
            prints.apply(patch);
            prints
        });
        let picture = Picture {
            report: &report,
            crafts: &crafts,
            woods: woods.as_ref(),
            tree_coats: &tree_coats,
            things: things.as_ref(),
            pose,
            scene: Scene {
                mesh: &mesh,
                lens: &lens,
                settings,
                particles: &[],
                imprints: prints.as_ref(),
                foam: &foam,
                swell: swell.as_ref(),
                wakes: &[],
                churns: &[],
                flames: &[],
                globe: None,
            },
            sky,
            lately: &lately,
            sea: (&sea, flow),
        };
        let target = texture(
            &gpu.device,
            "Detail",
            size,
            format,
            TextureUsages::RENDER_ATTACHMENT,
        );
        let mut commands = gpu.device.create_command_encoder(&Default::default());
        stage.warm_props(gpu, picture.report.map, picture.things);
        stage.draw(
            gpu,
            &mut commands,
            &target.create_view(&Default::default()),
            &view,
            picture,
        )?;
        gpu.queue.submit([commands.finish()]);
        gpu.wait()?;
        Ok(stage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc::channel, time::Duration};
    use wgpu::{BackendOptions, Backends, Instance, InstanceDescriptor, NoopBackendOptions};

    #[test]
    fn the_first_frame_owns_the_driver_and_subsequent_frames_never_join_a_busy_worker() {
        let instance = Instance::new(InstanceDescriptor {
            backends: Backends::NOOP,
            backend_options: BackendOptions {
                noop: NoopBackendOptions::enabled(),
                ..Default::default()
            },
            ..InstanceDescriptor::new_without_display_handle()
        });
        let gpu = Gpu::new(&instance, None).expect("noop adapter");
        let format = TextureFormat::Rgba8Unorm;
        let first = First::new(&gpu, format).expect("the one opening pipeline");
        let (_, wood) = channel();
        let mut drawing = Drawing::new(first, format, Nursery::default(), wood);
        let (started, start) = channel();
        let (release, hold) = channel();
        let Drawing::Near(near) = &mut drawing else {
            panic!("the full renderer cannot be ready");
        };
        near.prepared = Some(Box::new(move || {
            started.send(()).expect("the window");
            hold.recv_timeout(Duration::from_secs(5))
                .expect("render thread still answers");
            anyhow::bail!("interactive window closed")
        }));
        assert!(start.try_recv().is_err());
        assert_eq!(drawing.detail(&gpu), Some((0, 0)));
        drawing.presented();
        start.recv().expect("the worker has begun");
        drawing.advance(&gpu).expect("frame stays live");
        assert!(drawing.travel(&gpu, Some(None)));
        assert!(drawing.detail(&gpu).is_some());
        let Drawing::Near(near) = &drawing else {
            panic!("premature handover")
        };
        assert!(!near.stop.are_over());
        release.send(()).expect("the worker remained busy");
        drawing.rest();
        let Drawing::Near(near) = &drawing else {
            panic!("premature handover")
        };
        assert!(near.stop.are_over());
        assert!(near.opening.is_none() && near.warming.is_none());
    }
}
