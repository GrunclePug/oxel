//! The single-seat traffic run with and without the chassis collector.
use super::*;
use oxel_chunks::{Digest, digest};

fn drive(registered: bool) -> Result<(Vec<Digest>, oxel_ground::Inventory)> {
    let dir = tempfile::tempdir()?;
    let mut game = Game::open(&dir.path().join("lone"), 5, Scene::GROUNDS)?;
    if !registered {
        // Start with the same map and body solver but no collector in the graph.
        game.domain = (Scene::GROUNDS.create)();
        game.guests = Roster::new(Map::Grounds, &mut game.domain);
    }
    let mut start = Location::ZERO;
    let mut states = Vec::new();
    for (name, count) in traffic::PHASES {
        for k in 0..count {
            game.apply(0, traffic::command(name, 0, k))?;
            for _ in 0..3 {
                if registered {
                    game.step();
                } else {
                    let focus = game.guests.plan();
                    let guest = game.guests.entries[0].actor.guest().expect("pickup");
                    game.domain
                        .step_among(DT, Default::default(), focus, &mut [guest]);
                    game.guests.coats(&mut game.domain);
                    game.finish_step();
                }
                let Actor::Rig(rig) = &mut game.guests.entries[0].actor else {
                    unreachable!()
                };
                assert!(
                    rig.pushes.is_empty(),
                    "unexpected stand-in push at tick {}: {:?}",
                    game.tick,
                    rig.pushes
                );
                states.push(digest(&rig.encode()?));
            }
            if name == "drive" && k == 0 {
                start = game.focus(0);
            }
        }
    }
    let travel = game.focus(0).relative_to(start)[2];
    assert_eq!(game.dug[0], 20);
    assert!(travel > 0.5);
    assert_eq!(
        game.guests.collisions.slots(0).count(),
        usize::from(registered)
    );
    game.saves.finish()?;
    Ok((states, game.domain.inventory()))
}

#[test]
fn lone_pickup_matches_every_tick() -> Result<()> {
    let (bare, before) = drive(false)?;
    let (wrapped, after) = drive(true)?;
    assert_eq!(before, after);
    assert_eq!(bare.len(), wrapped.len());
    for (i, (a, b)) in bare.iter().zip(&wrapped).enumerate() {
        assert_eq!(a, b, "different vehicle, wheels or coats at tick {}", i + 1);
    }
    Ok(())
}
