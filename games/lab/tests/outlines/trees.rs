use super::project::{Model, Point, Report, page};
use glam::{Vec2, Vec3};
use oxel_ground_render::crowd::{Coat, Level, Skin};
use oxel_plants::{
    Tree,
    species::{BIRCH, HAZEL, OAK, PALM, PINE, SITKA, SPRUCE},
};
use oxel_scene_render::plants::class::{self, Class, Levels};

fn tree(level: &Level, coats: &[Coat], bark: usize) -> Model {
    let points = level
        .corners
        .iter()
        .map(|c| {
            let coat = coats[usize::from(c.coat)];
            let (texture, uv) = match coat.skin {
                Some(Skin::Page(n)) => (Some(usize::from(n)), Vec2::from(c.uv)),
                Some(Skin::Bark { tiles, .. }) => (
                    Some(bark + usize::from(tiles[0].number)),
                    Vec2::from(c.uv) / tiles[0].wide,
                ),
                Some(Skin::Once(tile)) => (Some(bark + usize::from(tile.number)), Vec2::from(c.uv)),
                Some(Skin::Pigment) | None => (None, Vec2::ZERO),
            };
            let [a, b] = coat.colours.map(Vec3::from);
            Point {
                at: c.position.into(),
                uv,
                tint: a.lerp(b, c.tone),
                texture,
            }
        })
        .collect();
    Model {
        solid: false,
        points,
        indices: level.indices.clone(),
    }
}

#[test]
fn every_species_keeps_its_crown_in_the_distance() {
    check_crowns(&[
        (3., 1., 0, false, 0.),
        (12., 0.6, 2, false, 0.),
        (40., 1., 3, false, 0.),
        (20., 0., 1, false, 0.),
        (50., 0., 0, false, 0.),
    ]);
}

#[test]
fn every_species_keeps_its_winter_crown_in_the_distance() {
    check_crowns(&[
        (12., 0.6, 2, true, 0.),
        (40., 1., 3, true, 0.),
        (50., 0., 0, true, 0.),
        (40., 1., 0, false, 3.),
        (50., 0., 0, false, 14.),
    ]);
}

fn check_crowns(conditions: &[(f64, f64, u32, bool, f64)]) {
    let (bark, pages) = class::read_pictures().expect("tree pictures");
    let first = pages.len();
    let mut maps: Vec<_> = pages.into_iter().map(page).collect();
    maps.extend(bark.into_iter().map(|p| {
        let mut bark = page(p);
        for p in bark.pixels_mut() {
            p.0[3] = 255
        }
        bark
    }));
    let mut report = Report::default();
    for species in [&SPRUCE, &SITKA, &PINE, &BIRCH, &OAK, &PALM, &HAZEL] {
        for &(age, light, look, winter, dead) in conditions {
            let stem = Tree::lit(species, age, light).died(dead);
            let class = Class::of(&stem, look, winter);
            let when = if winter {
                "winter"
            } else if dead > 0. {
                "dead"
            } else {
                "green"
            };
            let near = class.draw(Levels::Finest);
            let other = class.draw(Levels::Most);
            let mut previous = &near.levels[0];
            let mut rest = vec![];
            for level in &other.levels {
                rest.push((tree(level, &other.coats, first), previous.until));
                previous = level;
            }
            report.compare_at(
                &format!("{} {age} {when}", species.name),
                &tree(&near.levels[0], &near.coats, first),
                &rest,
                &maps,
                Some(near.levels[0].until),
            );
        }
    }
    report.check();
}
