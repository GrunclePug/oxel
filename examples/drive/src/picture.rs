use super::{Drive, SIZE};
use anyhow::Result;
use glam::Vec3;
use oxel_coat::shapes::Mesh as Shape;
use oxel_ground::{Mesh, TruckPose};
use oxel_ground_render::{
    Actors, Day, Gpu, Part, Renderer, Scene, Settings, Skylight, SolidVertex, Solids, Style, Sun,
};
use wgpu::{Texture, TextureFormat};

pub struct Picture {
    pub gpu: Gpu,
    renderer: Renderer,
    mesh: Mesh,
    solids: Solids,
    body: usize,
    wheel: usize,
}

// A few coloured solids in the pickup's own axes. The wheels turn with the axles.
fn shape(
    gpu: &Gpu,
    solids: &mut Solids,
    pieces: impl IntoIterator<Item = (Shape, [f32; 3], [f32; 3])>,
) -> usize {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for (mesh, offset, colour) in pieces {
        let first = vertices.len() as u32;
        indices.extend(mesh.triangles.into_iter().flatten().map(|i| i + first));
        for (point, normal) in mesh.corners.into_iter().zip(mesh.normals) {
            let position = (Vec3::from(point) + Vec3::from(offset)).to_array();
            vertices.push(SolidVertex {
                position,
                normal,
                colour,
                rough: 0.54,
                ..SolidVertex::default()
            });
        }
    }
    solids.shape(gpu, &vertices, &indices)
}

impl Picture {
    pub fn new(gpu: Gpu, format: TextureFormat) -> Result<Self> {
        let renderer = Renderer::new(&gpu, SIZE, format, Style::natural(), Sun::default(), None)?;
        let mut solids = Solids::default();
        solids.restyle(&renderer.kit(&gpu))?;
        let block = |size| Shape::block(size, 5.);
        let paint = [0.82, 0.16, 0.035];
        let dark = [0.026, 0.036, 0.046];
        let mut panels = vec![
            (block([1.92, 0.51, 4.7]), [0., 0.12, -0.09], paint),
            (block([1.83, 0.23, 2.85]), [0., 0.48, 0.79], paint),
            (
                block([1.71, 0.64, 1.35]),
                [0., 0.89, -0.04],
                [0.038, 0.085, 0.12],
            ),
            (block([1.81, 0.09, 1.5]), [0., 1.25, -0.04], paint),
            (block([1.69, 0.07, 1.5]), [0., 0.39, -1.61], dark),
            (block([1.9, 0.25, 0.12]), [0., 0.48, -2.38], paint),
            (block([1.96, 0.14, 0.18]), [0., -0.12, -2.4], dark),
            (
                block([0.5, 0.14, 0.02]),
                [0., 0.08, -2.45],
                [0.87, 0.76, 0.43],
            ),
        ];
        for side in [-1., 1.] {
            panels.extend([
                (block([0.12, 0.23, 1.69]), [side * 0.89, 0.48, -1.58], paint),
                (block([0.17, 0.69, 0.13]), [side * 0.8, 0.89, -0.68], paint),
                (
                    block([0.18, 0.32, 0.08]),
                    [side * 0.82, 0.24, -2.45],
                    [0.65, 0.007, 0.003],
                ),
                (block([0.22, 0.16, 0.09]), [side * 1.01, 0.79, 0.51], dark),
            ]);
        }
        let body = shape(&gpu, &mut solids, panels);
        let wheel = shape(
            &gpu,
            &mut solids,
            [
                (Shape::drum(0.44, 0.34, 0.09), [0.; 3], [0.016; 3]),
                (Shape::drum(0.26, 0.35, 0.08), [0.; 3], [0.38; 3]),
                (block([0.36, 0.08, 0.4]), [0.; 3], dark),
            ],
        );
        Ok(Self {
            gpu,
            renderer,
            mesh: Mesh::default(),
            solids,
            body,
            wheel,
        })
    }

    fn place(&mut self, pose: TruckPose) {
        let body = Part {
            key: 1,
            shape: self.body,
            at: pose.position,
            turn: pose.orientation,
        };
        let wheels = pose.wheels.iter().enumerate().map(|(i, w)| Part {
            key: 2 + i as u64,
            shape: self.wheel,
            at: w.position,
            turn: w.orientation,
        });
        self.solids.show(std::iter::once(body).chain(wheels));
    }

    pub fn draw(&mut self, Drive { world, camera }: &Drive, target: &Texture) {
        self.place(world.pose());
        world.mesh(camera.target, 1200., 2, &mut self.mesh);
        let floor = camera.floor(|at| world.sample(at).height);
        let lens = camera.lens(self.mesh.anchor, [target.width(), target.height()], floor);
        let eye = camera.eye();
        let time = world.graph().now().seconds();
        let sky = world.sky().map(|now| Skylight {
            day: Some(Day {
                veil: now.veil,
                sun: oxel_ground::sky::Site::default().axes(now.light.sun),
            }),
            clouds: world.clouds(),
            pace: 1.,
            blows: Vec::new(),
            changes: None,
            habit: Default::default(),
            look: Default::default(),
            snow: world.white(eye),
            shroud: None,
            eye,
            time,
        });
        self.renderer.follow(&self.gpu, sky.as_ref(), true);
        let scene = Scene {
            mesh: &self.mesh,
            particles: world.particles(),
            imprints: Some(world.imprints()),
            foam: &[],
            swell: None,
            wakes: &[],
            churns: &[],
            flames: &[],
            globe: None,
            lens: &lens,
            settings: Settings {
                time,
                falling: world.falling(),
                ..Settings::default()
            },
        };
        let view = target.create_view(&Default::default());
        let mut cmd = self.gpu.device.create_command_encoder(&Default::default());
        self.renderer
            .draw(&self.gpu, &mut cmd, &view, scene, &mut self.solids);
        self.gpu.queue.submit([cmd.finish()]);
    }
}
