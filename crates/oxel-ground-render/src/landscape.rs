//! Draw a single ground world in a window or to a texture. More elaborate games
//! can build a [Scene] directly and add their own passes around [Renderer::draw].
use crate::{Actors, Day, Gpu, Renderer, Scene, Settings, Skylight, Style, Sun, camera::Orbit};
use anyhow::Result;
use oxel_ground::{Domain, Mesh};
use wgpu::{Texture, TextureFormat};

/// Keep one mesh and one rendering history per view. The simulation and the actors
/// belong to the game. Neither the mesh nor the camera decides what to simulate.
pub struct Landscape {
    pub gpu: Gpu,
    pub renderer: Renderer,
    /// Ground mesh radius in metres, measured from the camera target.
    pub radius: f64,
    pub detail: u8,
    /// Match the seconds of sky per simulated second passed to [Domain::set_sky].
    pub sky_pace: f64,
    pub settings: Settings,
    /// Wait for complete sky updates when recording reproducible frames.
    pub wait: bool,
    mesh: Mesh,
    foam: Vec<oxel_ground::foam::Shown>,
    swell: oxel_ground::swell::Picture,
}

impl Landscape {
    pub fn new(
        gpu: Gpu,
        size: [u32; 2],
        format: TextureFormat,
        radius: f64,
        actors: &mut dyn Actors,
    ) -> Result<Self> {
        let renderer = Renderer::new(
            &gpu,
            size,
            format,
            Style::natural(),
            Sun::default(),
            actors.access(),
        )?;
        actors.restyle(&renderer.kit(&gpu))?;
        Ok(Self {
            gpu,
            renderer,
            wait: false,
            mesh: Mesh::default(),
            foam: Vec::new(),
            swell: Default::default(),
            radius,
            detail: 2,
            sky_pace: 1.,
            settings: Settings::default(),
        })
    }

    /// Draw and submit. Without a simulated sky the fixed sun lights the scene
    /// and there is no cloud pass.
    pub fn draw(
        &mut self,
        world: &Domain,
        camera: &Orbit,
        actors: &mut dyn Actors,
        target: &Texture,
    ) {
        world.mesh(camera.target, self.radius, self.detail, &mut self.mesh);
        let floor = camera.floor(|at| world.sample(at).height);
        let lens = camera.lens(self.mesh.anchor, [target.width(), target.height()], floor);
        let eye = camera.eye();
        let clock = world.graph().now();
        let time = clock.seconds();
        let sky = world.outlook().map(|sky| {
            let now = sky.at(clock);
            Skylight {
                day: Some(Day {
                    veil: now.veil,
                    sun: sky.site().axes(now.light.sun),
                }),
                clouds: sky.clouds(clock),
                pace: self.sky_pace,
                blows: Vec::new(),
                changes: None,
                habit: Default::default(),
                look: Default::default(),
                snow: world.white(eye),
                shroud: None,
                eye,
                time,
            }
        });
        self.renderer.follow(&self.gpu, sky.as_ref(), self.wait);
        self.renderer.weather(&self.gpu, &world.lately());
        self.foam.clear();
        self.foam.extend(world.foam().shown());
        self.swell.take(world.swell());
        let scene = Scene {
            mesh: &self.mesh,
            particles: world.particles(),
            imprints: Some(world.imprints()),
            foam: &self.foam,
            swell: Some(&self.swell),
            wakes: &[],
            churns: &[],
            flames: &[],
            globe: None,
            lens: &lens,
            settings: Settings {
                time,
                falling: world.falling(),
                ..self.settings
            },
        };
        let view = target.create_view(&Default::default());
        let mut cmd = self.gpu.device.create_command_encoder(&Default::default());
        self.renderer
            .draw(&self.gpu, &mut cmd, &view, scene, actors);
        self.gpu.queue.submit([cmd.finish()]);
    }
}
