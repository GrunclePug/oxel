//! Restore only with the same ordered deck identities as the saved world.
use crate::Person;
use oxel_systems::state::{self, invalid};
use std::io;

const VERSION: u16 = 7;

#[derive(serde::Serialize, serde::Deserialize)]
struct Pace {
    height: f64,
    exertion: crate::effort::Exertion,
}

impl Pace {
    fn of(p: &Person) -> Self {
        Self {
            height: p.stature.height,
            exertion: p.exertion,
        }
    }
    fn restore(self, p: &mut Person) {
        p.stature.height = self.height;
        p.exertion = self.exertion;
    }
}

fn check(p: &Person) -> io::Result<()> {
    if !p.hip.into_iter().chain(p.velocity).all(f64::is_finite)
        || !p.mass().is_finite()
        || p.mass() <= 0.
        || !p.prep.valid()
        || !p.exertion.valid(p.idle)
        || !(1.5..=2.05).contains(&p.stature.height)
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
        return state::encode(
            *b"FALL",
            2,
            &(p, fall.released, p.body_entry.next(), Pace::of(p)),
        );
    }
    state::encode(
        *b"WALK",
        VERSION,
        &(p, p.mount, p.prep, p.prep.swing, Pace::of(p)),
    )
}

/// Old rows saved even untouched speed limits. Move those two defaults
/// along with a new walker, without discarding a player's tuning.
fn previous(mut p: Person) -> Person {
    let e = crate::effort::Effort::default();
    if p.effort.lasting == 13. {
        p.effort.lasting = e.lasting;
    }
    if p.effort.reserve == 720. {
        p.effort.reserve = e.reserve;
    }
    if p.intent.run {
        p.run_button(true, false);
        p.intent.go = p.running_input(p.intent.go);
    }
    p
}

pub fn decode(bytes: &[u8]) -> io::Result<Person> {
    let p = if bytes.starts_with(b"FALL") {
        let (mut p, released, entry) = if let Ok((mut p, released, entry, pace)) =
            state::decode::<(Person, bool, crate::swim::Breaks, Pace)>(*b"FALL", 2, bytes)
        {
            pace.restore(&mut p);
            (p, released, entry)
        } else {
            let (p, released, entry) = state::decode(*b"FALL", 1, bytes)?;
            (previous(p), released, entry)
        };
        p.fall
            .as_mut()
            .ok_or_else(|| invalid("missing fall"))?
            .released = released;
        p.body_entry = entry;
        p
    } else if let Ok((mut p, mount, prep, swing, pace)) = state::decode::<(
        Person,
        Option<crate::climb::Mount>,
        crate::step::Preparation,
        f64,
        Pace,
    )>(*b"WALK", VERSION, bytes)
    {
        pace.restore(&mut p);
        p.mount = mount;
        p.prep = crate::step::Preparation { swing, ..prep };
        p
    } else if let Ok((mut p, mount, prep, swing)) = state::decode::<(
        Person,
        Option<crate::climb::Mount>,
        crate::step::Preparation,
        f64,
    )>(*b"WALK", 6, bytes)
    {
        p.mount = mount;
        p.prep = crate::step::Preparation { swing, ..prep };
        previous(p)
    } else if let Ok((mut p, mount, prep)) = state::decode::<(
        Person,
        Option<crate::climb::Mount>,
        crate::step::Preparation,
    )>(*b"WALK", 5, bytes)
    {
        p.mount = mount;
        p.prep = prep;
        previous(p)
    } else if let Ok((mut p, mount)) =
        state::decode::<(Person, Option<crate::climb::Mount>)>(*b"WALK", 4, bytes)
    {
        p.mount = mount;
        previous(p)
    } else {
        previous(state::decode(*b"WALK", 3, bytes)?)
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
        assert!(decode(&state::encode(*b"WALK", 6, &(&p, Some(bad), p.prep, 0.))?).is_err());
    }
    let mut bad_prep = p.prep;
    bad_prep.pivot = 2.;
    assert!(decode(&state::encode(*b"WALK", 6, &(&p, p.mount, bad_prep, 0.))?).is_err());
    let mut bad_foot = p.prep;
    bad_foot.first = Some(crate::step::Start {
        foot: 2,
        phase: 0.5,
    });
    assert!(decode(&state::encode(*b"WALK", 6, &(&p, p.mount, bad_foot, 0.))?).is_err());
    let mut bad_nan = p.prep;
    bad_nan.push[0] = f64::NAN;
    assert!(decode(&state::encode(*b"WALK", 6, &(&p, p.mount, bad_nan, 0.))?).is_err());
    let mut bad_launch = p.prep;
    bad_launch.launch = 1.5;
    assert!(decode(&state::encode(*b"WALK", 6, &(&p, p.mount, bad_launch, 0.))?).is_err());
    // The same layout with what is allowed has to open, or none of these says anything.
    let row = |swing: f64| state::encode(*b"WALK", 6, &(&p, p.mount, p.prep, swing));
    assert!(decode(&row(0.)?).is_ok());
    assert!(decode(&row(f64::NAN)?).is_err());
    p.mount = None;
    p.decks.clear();
    p.feet[0].deck = Some((0, [0.; 3]));
    assert!(decode(&state::encode(*b"WALK", 6, &(&p, p.mount, p.prep, 0.))?).is_err());
    Ok(())
}

#[test]
fn a_restart_keeps_pace_and_the_second_press() -> io::Result<()> {
    let mut p = Person::new(oxel_ground::Location::ZERO, 0.);
    p.stature.height = 1.92;
    p.run_button(true, false);
    p.run_button(false, false);
    p.idle += 0.24;
    p.exertion.advance(p.wind_left, &p.effort, 0.24);
    let saved = encode(&p)?;
    let mut q = decode(&saved)?;
    assert_eq!(p.exertion, q.exertion);
    assert_eq!(p.stature.height, q.stature.height);
    q.run_button(true, false);
    assert_eq!(q.running_input([0., 1.]), [0., 1.]);
    Ok(())
}

#[test]
fn an_old_run_uses_the_new_default_pace_but_keeps_tuning() -> io::Result<()> {
    let mut p = Person::new(oxel_ground::Location::ZERO, 0.);
    p.intent.run = true;
    p.intent.go = [0., 1.];
    p.effort.lasting = 13.;
    p.effort.reserve = 720.;
    let read = |p: &Person| {
        decode(&state::encode(
            *b"WALK",
            6,
            &(p, p.mount, p.prep, p.prep.swing),
        )?)
    };
    let mut q = read(&p)?;
    assert_eq!(q.effort, crate::effort::Effort::default());
    q.run_button(true, false);
    let go = q.running_input([0., 1.]);
    assert_eq!(q.intent.go, go);
    assert!((go[1] * q.build.run - 2.82).abs() < 1e-8);
    // The released sample between two presses can be lost on the wire.
    q.idle += 0.2;
    q.run_button(true, true);
    assert_eq!(q.running_input([0., 1.]), [0., 1.]);
    p.effort.lasting = 16.;
    p.effort.reserve = 900.;
    assert_eq!(read(&p)?.effort, p.effort);
    Ok(())
}
