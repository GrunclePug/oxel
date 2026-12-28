//! One image of the upper hemisphere for every shiny surface. Draw it from
//! the eye, independently of which way the camera points.
use crate::{
    gpu::{FLOAT, sampler_entry, texture_entry},
    meter::Meter,
    targets::{Filtered, pass},
};
use glam::{DVec3, Vec3, Vec4};
use oxel_ground::Location;
use wgpu::*;

const SIDE: u32 = 1024;
const LEVELS: u32 = 9;
/// A turn through the image in seconds. Motion of the observer and
/// wind are continuous even on rows that have not yet turned over.
const PERIOD: f64 = 0.1;

#[derive(Clone, Copy)]
pub(crate) struct Sweep {
    pub origin: Vec4,
    row: u32,
    rows: u32,
}

#[derive(Clone, Copy)]
struct View {
    eye: Location,
    seconds: f64,
    offset: Vec3,
}

fn strip(since: f64, now: f64) -> (u32, u32) {
    let row = |t: f64| (t * (f64::from(SIDE) / PERIOD)).floor() as i64;
    let first = row(since);
    let side = i64::from(SIDE);
    (
        first.rem_euclid(side) as u32,
        (row(now) - first).clamp(0, side) as u32,
    )
}

pub(crate) fn layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Sky filter"),
        entries: &[
            texture_entry(0, FLOAT, TextureViewDimension::D2),
            sampler_entry(1, SamplerBindingType::Filtering),
        ],
    })
}

pub(crate) struct Mirror {
    pub image: Filtered,
    /// The same scene group as for land, without the image being drawn.
    pub source: BindGroup,
    previous: Option<View>,
}

impl Mirror {
    pub fn new(device: &Device, layout: &BindGroupLayout, source: BindGroup) -> Self {
        Self {
            image: Filtered::new(device, layout, [SIDE; 2], LEVELS, "Sky in mirrors"),
            source,
            previous: None,
        }
    }

    /// Move the sky with the wind and put the eye in that moving
    /// frame. Fresh views, jumps of light or weather and an eye in the
    /// layer need all directions at once. Re-centre before stretching
    /// the texels by more than a few percent.
    pub fn advance(
        &mut self,
        eye: Location,
        seconds: f64,
        height: f32,
        step: &super::reproject::Step,
    ) -> Sweep {
        let mut offset = Vec3::ZERO;
        let mut row = 0;
        let mut rows = SIDE;
        if let Some(last) = self.previous
            && step.use_history
            && step.uniform.state.z < 0.12
            && height > 200.
            && seconds >= last.seconds
            && seconds - last.seconds < PERIOD
        {
            let travel = DVec3::from_array(eye.relative_to(last.eye)).as_vec3();
            let moved = last.offset + travel - step.uniform.drift_and_over.truncate();
            if moved.length() < 0.04 * height {
                offset = moved;
                (row, rows) = strip(last.seconds, seconds);
            }
        }
        self.previous = Some(View {
            eye,
            seconds,
            offset,
        });
        Sweep {
            origin: offset.extend(height),
            row,
            rows,
        }
    }

    pub fn draw(
        &self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        cells: &BindGroup,
        look: &crate::Pipelines,
        sweep: Sweep,
    ) {
        if sweep.rows == 0 {
            return;
        }
        {
            let mut p = pass(
                cmd,
                meter,
                "Sky in mirrors",
                Some(self.image.level(0)),
                None,
                sweep.rows == SIDE,
            );
            p.set_pipeline(&look.cloud_mirror);
            p.set_bind_group(0, &self.source, &[]);
            p.set_bind_group(3, cells, &[]);
            let first = sweep.rows.min(SIDE - sweep.row);
            p.set_scissor_rect(0, sweep.row, SIDE, first);
            p.draw(0..3, 0..1);
            if sweep.rows > first {
                p.set_scissor_rect(0, 0, SIDE, sweep.rows - first);
                p.draw(0..3, 0..1);
            }
        }
        self.image
            .filter_from(0, cmd, meter, &look.cloud_filter, "Sky filter");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sky_turns_over_by_time() {
        for fps in [30, 60, 144] {
            let mut turns = vec![0; SIDE as usize];
            for i in 0..fps {
                let (row, rows) = strip(
                    f64::from(i) / f64::from(fps),
                    f64::from(i + 1) / f64::from(fps),
                );
                for j in 0..rows {
                    turns[((row + j) % SIDE) as usize] += 1;
                }
            }
            assert!(turns.iter().all(|&passes| passes == 10));
        }
    }
}
