//! Exercise detail selection through the real road, including the moment a
//! player returns and the first frame after a stop.
use super::*;
use oxel_vehicle::Detail::{Far, Full};

fn pickup(g: &mut Game, owner: u8, at: Location) -> usize {
    let n = g.guests.entries.len();
    let truck = Rig::on_map(owner.into(), at, first(n), oxel_vehicle::fleet::pickup());
    g.guests.add(
        Tag {
            kind: Kind::Pickup,
            owner: Some(owner),
        },
        Actor::Rig(Box::new(truck)),
    )
}

fn rig(game: &mut Game, id: usize) -> &mut Rig {
    let Actor::Rig(v) = &mut game.guests.entries[id].actor else {
        panic!("missing pickup")
    };
    v
}

#[test]
fn a_far_pickup_rolls_on_coarse_soil_then_the_driver_returns() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("distant");
    let mut g = Game::open(&path, 5, Scene::GROUNDS)?;
    g.apply(0, Input::default())?;
    let a = pickup(&mut g, 1, mud(0., 105.));
    let b = pickup(&mut g, 2, mud(0., 120.));
    let c = pickup(&mut g, 3, mud(0., 135.));
    g.step();
    // Two free full-detail slots, nearest first.
    assert_eq!(rig(&mut g, a).body.detail(), Full);
    assert_eq!(rig(&mut g, b).body.detail(), Full);
    assert_eq!(rig(&mut g, c).body.detail(), Far);
    let before = rig(&mut g, c).at();
    rig(&mut g, c).body.velocity[2] = 5.;
    for _ in 0..5 {
        g.step();
    }
    assert_eq!(rig(&mut g, c).body.detail(), Far);
    assert!(rig(&mut g, c).at().relative_to(before)[2] > 0.1);
    let mut pins = 0;
    rig(&mut g, c).supports(&mut |_| pins += 1);
    assert_eq!(pins, 0);
    let cells = rig(&mut g, c).picture().hubs;
    let (key, passes) = cells
        .iter()
        .map(|(hub, _)| (hub.cell, g.domain.physics_cell(hub.cell).layer.passes))
        .find(|(_, n)| *n > 0.)
        .context("no coarse track at the axle")?;
    g.save(true)?;
    g.saves.finish()?;
    let mut back = Game::open(&path, 5, Scene::GROUNDS)?;
    assert_eq!(rig(&mut back, c).body.detail(), Far);
    assert_eq!(back.domain.physics_cell(key).layer.passes, passes);
    back.apply(0, Input::default())?;
    back.apply(3, Input::default())?;
    back.step();
    for id in [0, a, b, c] {
        assert_eq!(rig(&mut back, id).body.detail(), Full);
    }
    let mut pins = 0;
    rig(&mut back, c).supports(&mut |_| pins += 1);
    assert_eq!(pins, 4);
    assert!(back.domain.physics_cell(key).layer.passes >= passes);
    back.saves.finish()?;
    Ok(())
}
