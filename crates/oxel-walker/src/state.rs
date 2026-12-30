//! Restore only with the same ordered deck identities as the saved world.
use crate::Person;
use oxel_systems::state::{self, invalid};
use std::io;

const VERSION: u16 = 6;

fn check(p: &Person) -> io::Result<()> {
    if !p.hip.into_iter().chain(p.velocity).all(f64::is_finite)
        || !p.mass().is_finite()
        || p.mass() <= 0.
        || !p.prep.valid()
        || p.mount.is_some_and(|m| !m.valid(p.decks.len()))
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
    // Keep the ordinary WALK row readable on its own. A fall also needs the previous
    // water opening so a restart neither repeats nor cuts off the splash.
    if let Some(fall) = p.fall {
        return state::encode(*b"FALL", 1, &(p, fall.released, p.body_entry.next()));
    }
    state::encode(*b"WALK", VERSION, &(p, p.mount, p.prep, p.prep.swing))
}

pub fn decode(bytes: &[u8]) -> io::Result<Person> {
    let p = if bytes.starts_with(b"FALL") {
        let (mut p, released, entry): (Person, bool, crate::swim::Breaks) =
            state::decode(*b"FALL", 1, bytes)?;
        p.fall
            .as_mut()
            .ok_or_else(|| invalid("missing fall"))?
            .released = released;
        p.body_entry = entry;
        p
    } else if let Ok((mut p, mount, prep, swing)) = state::decode::<(
        Person,
        Option<crate::climb::Mount>,
        crate::step::Preparation,
        f64,
    )>(*b"WALK", VERSION, bytes)
    {
        p.mount = mount;
        p.prep = crate::step::Preparation { swing, ..prep };
        p
    } else if let Ok((mut p, mount, prep)) = state::decode::<(
        Person,
        Option<crate::climb::Mount>,
        crate::step::Preparation,
    )>(*b"WALK", 5, bytes)
    {
        p.mount = mount;
        p.prep = prep;
        p
    } else if let Ok((mut p, mount)) =
        state::decode::<(Person, Option<crate::climb::Mount>)>(*b"WALK", 4, bytes)
    {
        p.mount = mount;
        p
    } else {
        state::decode(*b"WALK", 3, bytes)?
    };
    check(&p)?;
    Ok(p)
}

#[test]
fn a_foot_cannot_point_past_the_last_deck() -> io::Result<()> {
    let mut p = Person::new(oxel_ground::Location::ZERO, -0.);
    let previous = state::encode(*b"WALK", 3, &p)?;
    assert_eq!(decode(&previous)?.at(), p.at());
    let bytes = encode(&p)?;
    assert_eq!(encode(&decode(&bytes)?)?, bytes);
    p.decks.push(crate::Deck::default());
    p.mount = Some(crate::climb::Mount {
        deck: 0,
        hand: 1,
        palm: [0.2, 0.95, 0.3],
        life: 0.25,
    });
    let v5 = state::encode(*b"WALK", 5, &(&p, p.mount, p.prep))?;
    assert_eq!(decode(&v5)?.at(), p.at());
    let v4 = state::encode(*b"WALK", 4, &(&p, p.mount))?;
    assert_eq!(decode(&v4)?.at(), p.at());
    let mounted = encode(&p)?;
    assert_eq!(encode(&decode(&mounted)?)?, mounted);
    for bad in [
        crate::climb::Mount {
            deck: 1,
            hand: 1,
            palm: [0.; 3],
            life: 0.2,
        },
        crate::climb::Mount {
            deck: 0,
            hand: 2,
            palm: [0.; 3],
            life: 0.2,
        },
        crate::climb::Mount {
            deck: 0,
            hand: 0,
            palm: [f64::NAN, 0., 0.],
            life: 0.2,
        },
        crate::climb::Mount {
            deck: 0,
            hand: 0,
            palm: [0.; 3],
            life: 1.5,
        },
    ] {
        assert!(
            decode(&state::encode(
                *b"WALK",
                VERSION,
                &(&p, Some(bad), p.prep, 0.)
            )?)
            .is_err()
        );
    }
    let mut bad_prep = p.prep;
    bad_prep.pivot = 2.;
    assert!(
        decode(&state::encode(
            *b"WALK",
            VERSION,
            &(&p, p.mount, bad_prep, 0.)
        )?)
        .is_err()
    );
    let mut bad_foot = p.prep;
    bad_foot.first = Some(crate::step::Start {
        foot: 2,
        phase: 0.5,
    });
    assert!(
        decode(&state::encode(
            *b"WALK",
            VERSION,
            &(&p, p.mount, bad_foot, 0.)
        )?)
        .is_err()
    );
    let mut bad_nan = p.prep;
    bad_nan.push[0] = f64::NAN;
    assert!(
        decode(&state::encode(
            *b"WALK",
            VERSION,
            &(&p, p.mount, bad_nan, 0.)
        )?)
        .is_err()
    );
    let mut bad_launch = p.prep;
    bad_launch.launch = 1.5;
    assert!(
        decode(&state::encode(
            *b"WALK",
            VERSION,
            &(&p, p.mount, bad_launch, 0.)
        )?)
        .is_err()
    );
    // The same layout with what is allowed has to open, or none of these says anything.
    let row = |swing: f64| state::encode(*b"WALK", VERSION, &(&p, p.mount, p.prep, swing));
    assert!(decode(&row(0.)?).is_ok());
    assert!(decode(&row(f64::NAN)?).is_err());
    p.mount = None;
    p.decks.clear();
    p.feet[0].deck = Some((0, [0.; 3]));
    assert!(
        decode(&state::encode(
            *b"WALK",
            VERSION,
            &(&p, p.mount, p.prep, 0.)
        )?)
        .is_err()
    );
    Ok(())
}
