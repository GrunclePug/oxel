//! Restore only with the same ordered deck identities as the saved world.
use crate::Person;
use oxel_systems::state::{self, invalid};
use std::io;

const VERSION: u16 = 8;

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
    fn restore(self, p: &mut Person, scaled: bool) {
        p.stature.height = self.height;
        p.exertion = self.exertion;
        // WALK 7 and FALL 2 saved the distance pace in the length of
        // the stick, except when the player was wading or swimming.
        if scaled
            && p.intent.run
            && !p.intent.crouch
            && !p.wades
            && !p.floating
            && p.run_mode() == crate::effort::Run::Distance
        {
            let pace = ((p.effort.critical() + 0.07) / p.build.run).min(1.);
            let length = p.intent.go[0].hypot(p.intent.go[1]);
            // A longer stick is necessarily raw, e.g. the first
            // tick out of deep ground. For shorter sticks the old
            // rows only retained the ground after the step.
            if pace > 0. && length <= pace + 1e-12 {
                p.intent.go = p.intent.go.map(|v| v / pace.max(length));
            }
        }
    }
}

// The previous row has the same layout and a different stick scale.
fn paced<T: serde::de::DeserializeOwned>(
    kind: [u8; 4],
    version: u16,
    bytes: &[u8],
) -> io::Result<(T, bool)> {
    state::decode(kind, version, bytes)
        .map(|row| (row, false))
        .or_else(|_| state::decode(kind, version - 1, bytes).map(|row| (row, true)))
}

fn check(p: &Person) -> io::Result<()> {
    if !p.hip.into_iter().chain(p.velocity).all(f64::is_finite)
        || !p.mass().is_finite()
        || p.mass() <= 0.
        || p.fall.as_ref().is_some_and(|f| !f.valid())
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
    if let Some(fall) = &p.fall {
        return state::encode(*b"FALL", 4, &(p, fall, p.body_entry.next(), Pace::of(p)));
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
    }
    p
}

pub fn decode(bytes: &[u8]) -> io::Result<Person> {
    let p = if bytes.starts_with(b"FALL") {
        let (mut p, entry) = if let Ok((mut p, fall, entry, pace)) =
            state::decode::<(Person, Box<crate::fall::Fall>, crate::swim::Breaks, Pace)>(
                *b"FALL", 4, bytes,
            ) {
            pace.restore(&mut p, false);
            p.fall = Some(fall);
            (p, entry)
        } else if let Ok(((mut p, _, entry, pace), scaled)) =
            paced::<(Person, bool, crate::swim::Breaks, Pace)>(*b"FALL", 3, bytes)
        {
            pace.restore(&mut p, scaled);
            (p, entry)
        } else {
            let (p, _, entry): (Person, bool, crate::swim::Breaks) =
                state::decode(*b"FALL", 1, bytes)?;
            (previous(p), entry)
        };
        if p.fall.is_none() {
            return Err(invalid("missing fall"));
        }
        p.body_entry = entry;
        p
    } else if let Ok(((mut p, mount, prep, swing, pace), scaled)) = paced::<(
        Person,
        Option<crate::climb::Mount>,
        crate::step::Preparation,
        f64,
        Pace,
    )>(*b"WALK", VERSION, bytes)
    {
        pace.restore(&mut p, scaled);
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
    assert_eq!(q.run_mode(), crate::effort::Run::Sprint);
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
    assert_eq!(q.run_mode(), crate::effort::Run::Distance);
    assert_eq!(q.intent.go, [0., 1.]);
    // The released sample between two presses can be lost on the wire.
    q.idle += 0.2;
    q.run_button(true, true);
    assert_eq!(q.run_mode(), crate::effort::Run::Sprint);
    p.effort.lasting = 16.;
    p.effort.reserve = 900.;
    assert_eq!(read(&p)?.effort, p.effort);
    Ok(())
}

#[test]
fn a_saved_distance_run_needs_only_one_speed_limit() -> io::Result<()> {
    let mut p = Person::new(oxel_ground::Location::ZERO, 0.);
    p.run_button(true, true);
    p.intent.run = true;
    let stick = [0.3, 0.4];
    let pace = (p.effort.critical() + 0.07) / p.build.run;
    p.intent.go = stick.map(|x| x * pace);
    let row = state::encode(
        *b"WALK",
        7,
        &(&p, p.mount, p.prep, p.prep.swing, Pace::of(&p)),
    )?;
    let q = decode(&row)?;
    for (asked, saved) in stick.into_iter().zip(q.intent.go) {
        assert!(
            (asked - saved).abs() < 1e-12,
            "asked {asked}, saved {saved}"
        );
    }
    assert_eq!(q.run_mode(), crate::effort::Run::Distance);
    let saved = encode(&q)?;
    assert_eq!(decode(&saved)?.intent.go, q.intent.go);
    let at = oxel_ground::Location::new(0., 2., 0.);
    let mut rider = Person::new(at, 0.);
    rider.release(at, 0., [0., -1., 2.], [0., 0., 0., 1.], [0., 0.3, 0.]);
    rider.run_button(true, true);
    rider.intent = p.intent;
    let falling = state::encode(
        *b"FALL",
        2,
        &(&rider, true, rider.body_entry.next(), Pace::of(&rider)),
    )?;
    let resumed = decode(&falling)?;
    assert_eq!(resumed.intent.go, q.intent.go);
    assert_eq!(resumed.body_entry, rider.body_entry.next());
    assert!(resumed.lies());
    let loaded = decode(&encode(&resumed)?)?;
    assert_eq!(loaded.intent.go, q.intent.go);
    assert_eq!(loaded.body_entry, resumed.body_entry);
    assert!(loaded.lies());
    // The old host received a speed fraction and no gesture. A short
    // sprint stick and a distance run could be identical. Preserve
    // the fraction as a direct movement request until new input.
    let mut remote = Person::new(oxel_ground::Location::ZERO, 0.);
    remote.intent = p.intent;
    let raw = state::encode(
        *b"WALK",
        7,
        &(
            &remote,
            remote.mount,
            remote.prep,
            remote.prep.swing,
            Pace::of(&remote),
        ),
    )?;
    let host = decode(&raw)?;
    assert_eq!(host.intent, remote.intent);
    assert_eq!(host.run_mode(), crate::effort::Run::Walk);
    p.intent.go = [0., 0.75];
    let leaving = state::encode(
        *b"WALK",
        7,
        &(&p, p.mount, p.prep, p.prep.swing, Pace::of(&p)),
    )?;
    assert_eq!(decode(&leaving)?.intent.go, p.intent.go);
    p.wades = true;
    p.intent.go = stick;
    let row = state::encode(
        *b"WALK",
        7,
        &(&p, p.mount, p.prep, p.prep.swing, Pace::of(&p)),
    )?;
    assert_eq!(decode(&row)?.intent.go, stick);
    Ok(())
}
