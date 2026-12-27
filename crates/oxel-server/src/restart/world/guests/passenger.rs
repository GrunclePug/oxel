//! A place belongs to one person. The hull has the resulting loads but
//! never a second list of people. Guest ids survive changes of solver slots.
use super::*;

pub(super) type Place = (usize, u8);

pub(super) fn encode(person: &Person, place: Option<Place>) -> Result<Vec<u8>> {
    let walker = oxel_walker::state::encode(person)?;
    match place {
        None => Ok(walker),
        Some(place) => Ok(state::encode(*b"PASS", 1, &(place, walker))?),
    }
}

pub(super) fn decode(bytes: &[u8]) -> Result<(Person, Option<Place>)> {
    if bytes.starts_with(b"PASS") {
        let (place, walker): (Place, Vec<u8>) = state::decode(*b"PASS", 1, bytes)?;
        Ok((oxel_walker::state::decode(&walker)?, Some(place)))
    } else {
        Ok((oxel_walker::state::decode(bytes)?, None))
    }
}

impl Roster {
    // A person may precede their boat in the list. Check references
    // after restoring all guests, before accepting any controls.
    pub(super) fn check_places(&self) -> Result<()> {
        let mut taken = std::collections::BTreeSet::new();
        for e in &self.entries {
            let Some((id, place)) = e.aboard else {
                continue;
            };
            let Some(Actor::Boat(b)) = self.entries.get(id).map(|row| &row.actor) else {
                anyhow::bail!("missing passenger boat");
            };
            ensure!(
                matches!(e.actor, Actor::Feet(_))
                    && b.skiff()
                        .is_some_and(|s| usize::from(place) < s.seats().len())
                    && taken.insert((id, place)),
                "invalid or occupied skiff seat"
            );
        }
        Ok(())
    }
}

#[test]
fn two_people_find_their_places_after_their_boat_reopens() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("passengers");
    let scene = Scene {
        map: Map::Lake,
        fittings: Vec::new,
        create: || Domain::new_empty(|_: [f64; 2]| oxel_ground::Column::default()),
    };
    let mut game = Game::open(&path, 5, scene)?;
    let mut skiff = oxel_boat::skiff::Design::example().launch(Location::ZERO, 0.);
    let mut kg = [0.; 2];
    let mut positions = vec![];
    for (id, mass) in kg.iter_mut().enumerate() {
        let mut person = Person::new(Location::new(0., 1., id as f64), 0.);
        person.prints = first(id);
        *mass = person.mass();
        positions.push(person.at());
        game.guests.add(
            Tag {
                kind: Kind::Person,
                owner: Some(id as u8),
            },
            Actor::Feet(Box::new(person)),
        );
    }
    skiff.load_crew(Some(oxel_boat::skiff::Loads {
        rower: kg[0],
        passengers: [kg[1], 0.],
        swimmer: 0.,
    }))?;
    let boat = game.guests.add(
        Tag {
            kind: Kind::Skiff,
            owner: Some(0),
        },
        Actor::Boat(Box::new(skiff)),
    );
    for (i, e) in game.guests.entries[..2].iter_mut().enumerate() {
        e.aboard = Some((boat, i as u8));
    }
    game.save(true)?;
    game.saves.finish()?;
    let mut back = Game::open(&path, 5, scene)?;
    for (i, at) in positions.into_iter().enumerate() {
        back.apply(
            i,
            Input {
                craft: Some(if i == 0 { Kind::Skiff } else { Kind::Person }),
                map: Map::Lake,
                ..Default::default()
            },
        )?;
        let row = &back.guests.entries[i];
        assert_eq!(row.aboard, Some((boat, i as u8)));
        let Actor::Feet(person) = &row.actor else {
            unreachable!()
        };
        assert_eq!(person.at(), at);
        assert_eq!(person.mass(), kg[i]);
    }
    for invalid in [(boat, 0), (boat, u8::MAX), (1, 1)] {
        back.guests.entries[1].aboard = Some(invalid);
        assert!(back.guests.check_places().is_err());
    }
    back.saves.finish()?;
    Ok(())
}
