use oxel_asset::{AssetSet, format::RigKind};
use std::path::Path;

#[test]
fn demo_creature_builds_under_its_own_profile() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let (sources, bins) = oxel_asset::build::read_body(&root, "yard_wolf").unwrap();
    let binaries: Vec<_> = bins
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let build = |sources: &Vec<(String, String)>| {
        let text: Vec<_> = sources
            .iter()
            .map(|(p, s)| (p.as_str(), s.as_str()))
            .collect();
        AssetSet::build_with(&text, &binaries)
    };
    let set = build(&sources).unwrap();
    let body = &set.bodies[0];
    assert_eq!(body.rig, RigKind::Quadruped);
    assert!((0.74..0.76).contains(&body.shoulder_height.unwrap()));
    assert!((1.8..2.2).contains(&body.body_length.unwrap()));
    assert_eq!(set.skeletons[0].bones.len(), 26);
    for (mesh, budget) in body.levels.iter().zip([6000usize, 3000, 1500]) {
        // Eye parts also draw, so the total is slightly above the body budget.
        assert!(mesh.triangles.len() >= budget);
    }
    let mut human = sources.clone();
    for (p, text) in &mut human {
        if p == "body/yard_wolf.ron" {
            *text = text.replace("Quadruped", "Humanoid");
        }
    }
    let err = build(&human).err().unwrap().to_string();
    assert!(
        err.contains("body/yard_wolf.ron") && err.contains("about 12000"),
        "{err}"
    );
}

#[test]
fn a_creature_outside_its_shoulder_range_names_the_file() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let (sources, mut bins) = oxel_asset::build::read_body(&root, "yard_wolf").unwrap();
    let (_, bytes) = bins.iter_mut().find(|(p, _)| p.ends_with(".glb")).unwrap();
    let json_size = usize::try_from(u32::from_le_bytes(bytes[12..16].try_into().unwrap())).unwrap();
    let text = std::str::from_utf8(&bytes[20..20 + json_size]).unwrap();
    // Keep the mesh fixed while shrinking the rig around its pelvis. It
    // remains within the mesh bounds but its shoulder height must fail.
    let changed = text.replace(
        "\"name\":\"pelvis\"",
        "\"name\":\"pelvis\",\"scale\":[0.5,0.5,0.5]",
    );
    assert_ne!(text, changed, "fixture must modify the pelvis node");
    let mut json = changed.into_bytes();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut glb = bytes[..12].to_vec();
    glb.extend_from_slice(&u32::try_from(json.len()).unwrap().to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json);
    glb.extend_from_slice(&bytes[20 + json_size..]);
    let len = u32::try_from(glb.len()).unwrap();
    glb[8..12].copy_from_slice(&len.to_le_bytes());
    *bytes = glb;
    let text: Vec<_> = sources
        .iter()
        .map(|(p, s)| (p.as_str(), s.as_str()))
        .collect();
    let binaries: Vec<_> = bins
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let err = AssetSet::build_with(&text, &binaries)
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("body/yard_wolf.ron") && err.contains("shoulder height"),
        "{err}"
    );
}
