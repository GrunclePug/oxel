#![cfg(test)]

//! Exercises the same generator used by the demo build script.
#[expect(
    dead_code,
    reason = "build script entry points are unused in this harness"
)]
#[path = "../../build.rs"]
mod build;
#[test]
fn two_rigs_share_motion_but_keep_their_own_geometry() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let (sources, binaries) = oxel_asset::build::read_assets(&root).unwrap();
    let text: Vec<_> = sources
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let bins: Vec<_> = binaries
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let mut set = oxel_asset::AssetSet::build_with(&text, &bins).unwrap();
    let template = set
        .bodies
        .iter()
        .find(|b| b.name == "woman")
        .unwrap()
        .clone();
    let skeleton = set.skeletons[usize::try_from(template.skeleton.0).unwrap()].clone();
    let clips: Vec<_> = set
        .anims
        .iter()
        .filter(|a| a.skeleton == template.skeleton)
        .cloned()
        .collect();
    let names = ["small", "tall"];
    for (i, name) in names.iter().enumerate() {
        let scale = [0.7, 1.2][i];
        let id = oxel_asset::SkeletonId(u32::try_from(set.skeletons.len()).unwrap());
        let mut rig = skeleton.clone();
        rig.name = (*name).to_string();
        for bone in &mut rig.bones {
            bone.rest.pos = bone.rest.pos.map(|v| v * scale);
        }
        set.skeletons.push(rig);
        let mut body = template.clone();
        body.name = (*name).to_string();
        body.skeleton = id;
        set.bodies.push(body);
        for clip in &clips {
            let mut clip = clip.clone();
            clip.skeleton = id;
            for track in &mut clip.tracks {
                for key in &mut track.pos {
                    key.value = key.value.map(|v| v * scale);
                }
            }
            set.anims.push(clip);
        }
    }
    let output = build::generate_tracks(&set, &names).unwrap();
    assert_eq!(output.matches("pub static STAIR_MOTION:").count(), 1);
    let mut geometry = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let single = build::generate_tracks(&set, &[*name]).unwrap();
        let payload = &single[single.find("pub static SOLES:").unwrap()..];
        assert!(output.contains(&format!(
            "pub mod body_{i} {{ use super::{{LegReach, STAIR_MOTION}};\n{payload}}}"
        )));
        let body = set.bodies.iter().find(|b| b.name == *name).unwrap();
        let soles = oxel_anim::bake_sole_tracks(&set, body).unwrap();
        assert!(payload.contains(&soles));
        geometry.push(soles);
    }
    assert_ne!(geometry[0], geometry[1]);
}
