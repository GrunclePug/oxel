//! Open water trials through the same Guest, save rows and helm as a game.
use oxel_boat::{
    Boat,
    skiff::{Design, Orders},
    state::{decode, decode_vessel, encode, encode_vessel},
};
use oxel_ground::{Ground, Guest, Location, systems::ground::Surface};

struct Lake;
impl Ground for Lake {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            height: -8.,
            water_depth: 8.,
            ..Default::default()
        }
    }
}
fn run(b: &mut Boat, ticks: usize) {
    for _ in 0..ticks {
        b.meet(&mut Lake, Location::ZERO, 1. / 60.);
    }
}
#[test]
fn another_plan_survives_relocation_and_saves() -> std::io::Result<()> {
    let mut plan: serde_json::Value = serde_json::from_str(include_str!("../data/skiff.json"))?;
    plan["lines"]["length"] = 4.37.into();
    plan["mass"] = 112.into();
    plan["engine"]["watts"] = 5500.into();
    plan["seats"][1][0] = 2.16.into();
    plan["oars"]["lock"][2] = 1.84.into();
    let mut b = Design::parse(&plan.to_string())?.launch(Location::ZERO, 0.);
    b.place(Location::new(3., 0., -5.), 0.2);
    b.observe(&[], false);
    assert!(!b.can_cruise());
    assert_eq!(b.vessel.mass(), 220.);
    assert_eq!(b.tuning().engine.total, 5500.);
    assert_eq!(b.skiff().unwrap().hip().z, 2.16);
    assert_eq!(b.skiff().unwrap().oar(1.).0.z, 1.84);
    assert!((b.vessel.hull.length() - 4.37).abs() < 1e-12);
    b.crew(Orders {
        row: [true, false],
        ..Orders::default()
    });
    run(&mut b, 34);
    assert!(!b.is_distant());
    let row = encode(&b)?;
    let mut saved = decode(&row)?;
    assert!(encode(&saved)? == row);
    let mut rollback = Boat::restore(&b.checkpoint());
    let raw = encode_vessel(&b.vessel)?;
    let mut standalone = decode_vessel(&raw)?;
    let mut live = b.vessel.clone();
    for v in [&mut standalone, &mut live] {
        v.step(&oxel_boat::body::Sea::default(), 1. / 120.);
    }
    assert!(encode_vessel(&standalone)? == encode_vessel(&live)?);
    for boat in [&mut b, &mut saved, &mut rollback] {
        run(boat, 55);
    }
    // New wake pictures each get a unique stamp. Compare the solvers.
    let after = encode_vessel(&b.vessel)?;
    assert!(encode_vessel(&saved.vessel)? == after);
    assert!(encode_vessel(&rollback.vessel)? == after);
    Ok(())
}

#[test]
fn reject_bad_dimensions_and_missing_or_misspelled_fields() {
    let plan: serde_json::Value = serde_json::from_str(include_str!("../data/skiff.json")).unwrap();
    for (path, value) in [
        ("/lines/length", 0.into()),
        ("/lines/forefoot", 1.into()),
        ("/oars/blade/0", 2.into()),
        ("/seats", serde_json::json!([])),
        ("/rowing_seat", 7.into()),
        ("/engine/ratio", 0.into()),
    ] {
        let mut bad = plan.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(Design::parse(&bad.to_string()).is_err(), "{path}");
    }
    let mut bad = plan;
    bad["engine"]["power"] = 45.into();
    assert!(Design::parse(&bad.to_string()).is_err());
    bad.as_object_mut().unwrap().remove("engine");
    assert!(Design::parse(&bad.to_string()).is_err());
}

#[test]
fn a_plan_must_displace_its_weight() {
    let mut plan: serde_json::Value =
        serde_json::from_str(include_str!("../data/skiff.json")).unwrap();
    plan["lines"] = serde_json::json!({"length":2.5,"beam":0.9,"stern":1.0,"shoulder":0.4,"full":1.0,
        "deadrise":[40,40,40],"forefoot":0.5,"stem":0,"depth":0.35,"flare":0});
    plan["seats"] = serde_json::json!([[1.25, 0.35]]);
    plan["rowing_seat"] = 0.into();
    plan["centre"] = serde_json::json!([0.2, 1.4]);
    plan["oars"]["lock"] = serde_json::json!([0.45, 0.39, 1.2]);
    plan["oars"]["inboard"] = 0.4.into();
    assert!(Design::parse(&plan.to_string()).is_ok());
    plan["mass"] = 400.into();
    assert!(Design::parse(&plan.to_string()).is_err());
}
