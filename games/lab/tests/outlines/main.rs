//! Check what actually appears at a change of detail. No graphics driver needed.
mod project;
mod trees;
use glam::Vec3;
use oxel_ground_render::crowd::Picture;
use oxel_plants::{
    floor::{self, Kind, Models, VERTEX},
    shape::pictures::FLOOR,
};
use project::{Model, Point, Report, page, read};

#[test]
fn every_rock_and_prop_keeps_its_profile() {
    let mut report = Report::default();
    for kind in oxel_bodies::props::kinds::all() {
        let mesh = oxel_bodies::props::model::mesh(kind.glb).expect("embedded model");
        let mut base = oxel_scene_render::props::finish::finish(kind.glb)
            .expect("embedded surface")
            .base
            .remove(0);
        for pixel in base.pixels_mut() {
            pixel.0[3] = 255;
        }
        let model = |level: &oxel_bodies::props::model::Level| {
            let range = |r: &std::ops::Range<u32>| r.start as usize..r.end as usize;
            let points = mesh.corners[range(&level.corners)]
                .iter()
                .map(|c| {
                    let [r, g, b, a] = c.colour.map(|v| f32::from(v) / 255.);
                    Point {
                        at: c.position.into(),
                        uv: c.uv.into(),
                        tint: Vec3::new(r, g, b),
                        texture: (a > 0.5).then_some(0),
                    }
                })
                .collect();
            Model {
                solid: true,
                points,
                indices: mesh.indices[range(&level.indices)].to_vec(),
            }
        };
        let rest: Vec<_> = mesh
            .levels
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, level)| {
                let pixels = oxel_scene_render::props::detail_pixels(mesh.levels.len(), i);
                (model(level), 2. * mesh.ball.1 / pixels)
            })
            .collect();
        report.compare(kind.name, &model(&mesh.levels[0]), &rest, &[base]);
    }
    report.check();
}

fn plant(cut: floor::Cut, kind: Kind, pieces: f32) -> Model {
    let atlas = Models::get();
    let look = atlas.look(kind);
    let solid = look.stands == floor::Stands::Solid;
    let first = cut.first as usize;
    let indices: Vec<_> = atlas.indices[first..first + cut.count as usize]
        .iter()
        .copied()
        .map(u32::from)
        .collect();
    let top = indices.iter().copied().max().expect("some triangles") as usize + 1;
    let base = cut.base as usize * VERTEX;
    let points = atlas.corners[base..base + VERTEX * top]
        .as_chunks::<VERTEX>()
        .0
        .iter()
        .map(|raw| {
            let word = |i: usize| i16::from_le_bytes([raw[2 * i], raw[2 * i + 1]]);
            let mut at = Vec3::from([0, 1, 2].map(|i| f32::from(word(i)) / 8192.));
            // A flexible level is a prefix of the same leaves. At the
            // boundary the shader has already closed the ones it omits.
            // Apply the vertex transform to the original mesh too, or
            // we would compare leaf counts at two different distances.
            let rank = f32::from(word(3)) / 32767.;
            let soft = (pieces * 0.2).max(1e-4);
            let left = if rank < 0.005 {
                1.
            } else {
                ((pieces + soft - rank) / soft).clamp(0., 1.)
            };
            if look.stands == floor::Stands::Plant {
                let foot = Vec3::new(f32::from(word(4)), 0., f32::from(word(5))) / 8192.;
                let mut arm = at - foot;
                if raw[23] & 127 == 127 {
                    let edge = |i| f32::from(word(i) as u16) - 32768.;
                    let width = (1. / (0.16 + 0.84 * pieces))
                        .clamp(1., (0.068 / 0.009 * look.high).max(1.));
                    arm += Vec3::new(edge(6), 0., edge(7)) * ((width - 1.) / 1048576.);
                } else {
                    arm *= Vec3::new(1.15 - 0.15 * pieces, 1., 1.15 - 0.15 * pieces);
                }
                at = foot + arm * left;
            } else if !solid && rank > 0. {
                if left <= 0. {
                    at = Vec3::ZERO;
                } else {
                    at.y *= left;
                }
            }
            let uv = [6, 7].map(|i| f32::from(word(i) as u16) / 65535.);
            let page = raw[23] & 127;
            let tint = if page == 127 && raw[22] >= 252 {
                Vec3::from(
                    [
                        [0.36, 0.28, 0.095],
                        [0.085, 0.035, 0.009],
                        [0.70, 0.69, 0.53],
                        [0.32, 0.18, 0.065],
                    ][(raw[22] - 252) as usize],
                )
            } else if page == 127 {
                Vec3::from(atlas.look(kind).colour) * (0.78 + 0.47 * f32::from(raw[22]) / 255.)
            } else {
                Vec3::ONE
            };
            Point {
                at,
                uv: uv.into(),
                tint,
                texture: (page != 127).then_some(
                    usize::from(page)
                        + if raw[23] & 128 == 0 {
                            FLOOR.len() + 1
                        } else {
                            0
                        },
                ),
            }
        })
        .collect();
    Model {
        solid,
        points,
        indices,
    }
}

#[test]
fn every_floor_shape_keeps_its_profile() {
    let mut report = Report::default();
    let mut pages: Vec<_> = FLOOR
        .iter()
        .map(|(p, _)| {
            page(Picture {
                colour: read(p.colour),
                relief: read(p.relief),
            })
        })
        .collect();
    let side = pages[0].width();
    let (bracken_col, bracken_rel) = oxel_plants::floor::bracken::bake_page(side, |v| {
        let v = v.clamp(0., 1.);
        let s = if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        };
        (255. * s).round() as u8
    });
    pages.push(page(Picture {
        colour: image::RgbImage::from_raw(side, side, bracken_col).expect("bracken colour"),
        relief: image::RgbImage::from_raw(side, side, bracken_rel).expect("bracken relief"),
    }));
    // Relief blue on a solid measures height, not coverage.
    let cutout_count = pages.len();
    for i in 0..cutout_count {
        let mut solid = pages[i].clone();
        for p in solid.pixels_mut() {
            p.0[3] = 255;
        }
        pages.push(solid);
    }
    for &kind in Kind::ALL {
        let look = Models::get().look(kind);
        let bed = matches!(kind, Kind::Needles | Kind::LitterBirch | Kind::LitterOak);
        if look.stands == floor::Stands::Solid || bed {
            if bed {
                assert!(look.cuts.last().unwrap().count <= 10 * 3, "{}", look.name);
            }
            if matches!(
                kind,
                Kind::Cone | Kind::StoneA | Kind::StoneB | Kind::StoneC
            ) {
                let limit = if kind == Kind::Cone { 24 } else { 12 };
                assert!(
                    look.cuts.last().unwrap().count <= limit * 3,
                    "{}",
                    look.name
                );
            }
            let near = plant(look.cuts[0], kind, 1.);
            let rest: Vec<_> = look
                .cuts
                .windows(2)
                .map(|c| (plant(c[1], kind, 1.), c[0].until))
                .collect();
            report.compare(look.name, &near, &rest, &pages);
        } else {
            for (i, &cut) in look.cuts.iter().enumerate().skip(1) {
                let pieces = cut.until / 1.2;
                let near = plant(look.cuts[0], kind, pieces);
                let prefix = plant(cut, kind, pieces);
                report.compare(
                    &format!("{} cut {i}", look.name),
                    &near,
                    &[(prefix, 0.001)],
                    &pages,
                );
            }
        }
    }
    report.check();
}
