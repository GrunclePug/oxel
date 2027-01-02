//! Keep the list tied to the actual draw entry points. A new fragment must
//! either have a motion writer and a picture test, or explain its other job.
use std::{collections::BTreeSet, fs, path::Path};

fn fragments(dir: &Path, names: &mut BTreeSet<String>) {
    for file in fs::read_dir(dir).expect("shader directory") {
        let path = file.expect("shader file").path();
        if path.is_dir() {
            fragments(&path, names);
        } else if path.extension().is_some_and(|e| e == "wgsl") {
            let source = fs::read_to_string(path).expect("shader source");
            for entry in source.split("@fragment").skip(1) {
                let name = entry
                    .split_whitespace()
                    .nth(1)
                    .expect("fragment function")
                    .split('(')
                    .next()
                    .expect("fragment name");
                names.insert(name.to_owned());
            }
        }
    }
}

#[test]
fn every_surface_has_motion_and_a_picture_test() {
    let lab = Path::new(env!("CARGO_MANIFEST_DIR"));
    let crates = lab.join("../../crates");
    let mut names = BTreeSet::new();
    // Every crate that draws for this game, so that one which moves out of it stays seen.
    // The engine's own renderer draws another.
    let mut dirs = vec![lab.join("shaders"), crates.join("oxel-walker/src")];
    for entry in fs::read_dir(&crates).expect("the crates") {
        let path = entry.expect("a crate").path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.ends_with("-render") && name != "oxel-render" {
            dirs.extend(["shaders", "src"].map(|d| path.join(d)));
        }
    }
    for dir in dirs.iter().filter(|d| d.is_dir()) {
        fragments(dir, &mut names);
    }
    let draw = include_str!("../../../crates/oxel-ground-render/tests/draw.rs");
    let stage = include_str!("../src/stage.rs");
    let floor = include_str!("../../../crates/oxel-ground-render/tests/floor.rs");
    let trees = include_str!("../../../crates/oxel-ground-render/tests/crowd.rs");
    let coat = include_str!("../../../crates/oxel-scene-render/tests/coat/motion.rs");
    for (colour, writers, tests, probe) in [
        (
            "land land_printed wet",
            "land_gbuf land_printed_gbuf wet_motion",
            draw,
            "drawn_ruts_and_waves",
        ),
        ("floor", "floor_gbuf", floor, "floor_motion_follows"),
        (
            "crowd_edge",
            "crowd_edge_gbuf crowd_solid_gbuf",
            include_str!("../../../crates/oxel-ground-render/tests/crowd/foliage.rs"),
            "thin_needles_move_together",
        ),
        (
            "crowd crowd_cut",
            "crowd_gbuf crowd_cut_gbuf",
            trees,
            "leaves_follow_the_previous",
        ),
        (
            "model model_glass figure figure_hair",
            "model_gbuf model_motion figure_gbuf figure_hair_gbuf",
            stage,
            "truck_moving_at_10",
        ),
        (
            "thing thing_part",
            "thing_gbuf",
            stage,
            "a_broken_sign_plate",
        ),
        (
            "coat coat_glass",
            "coat_gbuffer coat_film coat_motion",
            coat,
            "snow_reprojects",
        ),
        (
            "solid solid_glass",
            "solid_gbuf solid_motion",
            draw,
            "moving_solid_and_deforming",
        ),
        (
            "crumb grain flame",
            "crumb_gbuf grain_motion flame_motion",
            draw,
            "airborne_motion_returns",
        ),
        (
            "sky billows_over",
            "sky_gbuf billows_motion",
            draw,
            "cloud_reprojection_matches_fresh",
        ),
        (
            "globe globe_cut",
            "globe_gbuf globe_cut_gbuf",
            draw,
            "land_beside_a_narrow_inlet",
        ),
    ] {
        for name in colour.split_whitespace().chain(writers.split_whitespace()) {
            assert!(
                names.remove(&format!("{name}_fs")),
                "missing {name} in {colour}"
            );
        }
        assert!(
            tests.contains(&format!("fn {probe}")),
            "missing picture test for {colour}"
        );
    }
    // Shadow, depth, masking, cloud integration, what DLSS asks for, and final compositing.
    for name in "billows_full_fs billows_march_fs chart_fs crowd_cover_fs crowd_cover_gbuf_fs crowd_solid_fs
        crowd_shade_fs debug_gamma_fs debug_linear_fs deep_fs depth_msaa_fs depth_single_fs dodge_across_fs
        dodge_down_fs dodge_gather_fs dodge_solve_fs figure_hair_hole figure_shade_fs floor_cover_fs floor_cover_gbuf_fs floor_shadow_fs floor_solid_shadow_fs
        floor_under_fs ground_print_shadow_fs guides levels_fs gamma_fs gamma_lens_fs globe_over_depth_fs globe_over_fs linear_fs linear_lens_fs
        murk_above_fs murk_below_fs murk_chart_fs murk_lay_fs murk_lit_above_fs murk_lit_below_fs murk_pool_fs
        murk_shafts_fs net_fs resolve_fs roof_fs shelter_fs shelter_resolve_fs shelter_soft_1 shelter_soft_2
        shelter_soft_4 swash_fs track_fs
        bubble_fs cloud_brush_fs fall_fs haze_fs thrown_fs veil_fs veil_over_fs".split_whitespace(){
        names.remove(name);
    }
    // Pictures of the sky, shore and nearby grass that only mirrors read. They have no
    // pixels of the scene. Distant trees blend sheets thinner than a pixel
    // over the sky and keep its motion.
    for name in "bank_fs floor_reflected_fs mirror_filter_fs mirror_sky_fs crowd_distant_fs
        wet_half_depth_fs wet_half_fs"
        .split_whitespace()
    {
        names.remove(name);
    }
    assert!(names.is_empty(), "unregistered fragments {names:?}");
}
