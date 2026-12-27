//! Restore only with the same ordered deck identities as the saved world.
use crate::Person;
use oxel_systems::state::{self, invalid};
use std::io;

const VERSION: u16 = 2;

fn check(p: &Person) -> io::Result<()> {
    if !p.hip.into_iter().chain(p.velocity).all(f64::is_finite)
        || !p.mass().is_finite()
        || p.mass() <= 0.
        || p.feet
            .iter()
            .any(|f| f.deck.is_some_and(|(i, _)| i >= p.decks.len()))
    {
        return Err(invalid("invalid person or missing deck"));
    }
    Ok(())
}

pub fn encode(p: &Person) -> io::Result<Vec<u8>> {
    check(p)?;
    state::encode(*b"WALK", VERSION, p)
}

pub fn decode(bytes: &[u8]) -> io::Result<Person> {
    let p = state::decode(*b"WALK", VERSION, bytes)?;
    check(&p)?;
    Ok(p)
}

#[test]
fn a_foot_cannot_point_past_the_last_deck() -> io::Result<()> {
    let mut p = Person::new(oxel_ground::Location::ZERO, -0.);
    let bytes = encode(&p)?;
    assert_eq!(encode(&decode(&bytes)?)?, bytes);
    p.feet[0].deck = Some((0, [0.; 3]));
    assert!(decode(&state::encode(*b"WALK", VERSION, &p)?).is_err());
    Ok(())
}
