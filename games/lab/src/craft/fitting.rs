//! Actual fitting poses for the asset builder, with the same driver targets as the game.
use super::{Domain, FLEET, Helm, Location, boat};
use oxel_ground::Column;

#[test]
#[ignore = "writes the pose file for the walker fitting test"]
fn clothes_fitting_poses() {
    let mut frames = vec![];
    let dry = |_: [f64; 2]| Column {
        hardness: 1.,
        ..Column::default()
    };
    let mut ground = Domain::new_with_pickup(dry);
    let helm = Helm::default();
    let step = 1. / 60.;
    for card in FLEET {
        if !card.is_pickup()
            && *card != boat::SKIFF
            && !oxel_scene_render::vehicle::kinds().any(|kind| kind.key == card.key)
        {
            continue;
        }
        let mut craft = (card.build)();
        craft.place(&mut ground, Location::ZERO, 0.);
        craft.steer(Some(&helm), step);
        let shown = craft.show(&ground);
        assert!(!shown.seated.is_empty(), "no driver for {}", card.key);
        for pose in shown.seated {
            frames.push(serde_json::json!([card.key, pose.joints.as_slice()]));
        }
    }
    let path = std::env::var_os("OXEL_FITTING").expect("a file for the fitting poses");
    std::fs::write(path, serde_json::to_vec(&frames).unwrap()).unwrap();
}
