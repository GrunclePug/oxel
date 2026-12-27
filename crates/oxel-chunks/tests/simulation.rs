use oxel_chunks::*;
use std::{
    sync::{
        Arc, Barrier,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

// One signed quantity, four columns or eight voxels. The lower voxel in
// each column receives the steady source. Only unusual upper voxels need storage.
#[derive(Default, Debug, PartialEq, Eq)]
struct Columns([i128; 4]);
#[derive(Default, Debug, PartialEq, Eq)]
struct Volume([i128; 8]);
#[derive(Default)]
struct Difference {
    mask: u8,
    upper: Vec<i128>,
}
struct TestLaw;
impl Formats for TestLaw {
    type Coarse = Columns;
    type Fine = Volume;
    type Detail = Difference;
    type Amounts = i128;
    fn down(&self, v: &Volume, c: &mut Columns, d: &mut Difference) {
        d.mask = 0;
        d.upper.clear();
        for i in 0..4 {
            c.0[i] = v.0[i] + v.0[4 + i];
            if v.0[4 + i] != 0 {
                d.mask |= 1 << i;
                d.upper.push(v.0[4 + i]);
            }
        }
    }
    fn up(&self, c: &Columns, d: &Difference, v: &mut Volume) {
        let mut upper = d.upper.iter();
        for i in 0..4 {
            let b = if d.mask & (1 << i) == 0 {
                0
            } else {
                *upper.next().expect("one entry per bit")
            };
            v.0[i + 4] = b;
            v.0[i] = c.0[i] - b;
        }
    }
    fn coarse_amounts(&self, c: &Columns, _: &Difference) -> i128 {
        c.0.iter().sum()
    }
    fn fine_amounts(&self, v: &Volume) -> i128 {
        v.0.iter().sum()
    }
}

fn sample() -> Volume {
    Volume([50, 7, 8, 10, 0, 0, 9, 0])
}
fn pair() -> Pair<TestLaw> {
    Pair::register(
        TestLaw,
        &sample(),
        &mut Columns::default(),
        &mut Difference::default(),
        &mut Volume::default(),
    )
    .expect("preserves amounts and overhang")
}

#[test]
fn four_fine_faces_book_one_coarse_flux() {
    let law = pair();
    let (mut c, mut d) = (Columns::default(), Difference::default());
    law.down(&sample(), &mut c, &mut d);
    assert_eq!(d.upper, [9]);
    let mut fine = sample();
    let mut left = [0; 2];
    for face in [0, 1, 4, 5] {
        let mut right = [0; 2];
        let border = Border {
            over: Span {
                from: Time(0),
                to: Time(9),
            },
            both: false,
        };
        let flux = [i128::from(border.over.to.0 - border.over.from.0), -3];
        assert!(exchange(&mut left, &mut right, flux));
        fine.0[face] += right[0];
        assert_eq!(right[1], -3);
    }
    c.0[0] += left[0];
    assert_eq!(left, [-36, 12]);
    let mut back = Volume::default();
    law.up(&c, &d, &mut back);
    assert_eq!(back.0[6], 9);
    assert_eq!(
        TestLaw.fine_amounts(&back) + TestLaw.fine_amounts(&fine),
        168
    );
    let mut full = [0, i128::MAX];
    assert!(!exchange(&mut left, &mut full, [1, 1]));
    assert_eq!((left, full), ([-36, 12], [0, i128::MAX]));
}

#[test]
fn sleep_late_load_and_uneven_steps_agree_exactly() {
    let start = Snapshot {
        address: Address::flat(5, [3, -4, 1]),
        version: 2,
        at: Time(0),
    };
    let mut current = start;
    let (mut c, mut d) = (Columns::default(), Difference::default());
    let law = pair();
    law.down(&sample(), &mut c, &mut d);
    let gate = Arc::new(Barrier::new(2));
    let stop = gate.clone();
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let mut loader = Loader::new(1, 1, Volume::default, move |_: &Snapshot, v| {
        calls.fetch_add(1, Ordering::Relaxed);
        stop.wait();
        law.up(&Columns([50, 7, 17, 10]), &d, v);
    })
    .unwrap();
    for _ in 0..100 {
        assert!(loader.poll().is_none());
    }
    assert_eq!(count.load(Ordering::Relaxed), 0);
    let cost = Budget {
        bytes: size_of::<Volume>(),
        work: Duration::from_micros(1),
    };
    let mut left = Budget::default();
    assert_eq!(loader.try_schedule(start, &mut left, cost), Err(start));
    left = cost;
    loader.try_schedule(start, &mut left, cost).unwrap();
    assert_eq!(left, Budget::default());
    left = cost;
    assert_eq!(loader.try_schedule(start, &mut left, cost), Err(start));
    assert_eq!(left, cost);
    let mut reference = sample();
    for ticks in [1, 4, 2, 8, 16, 3] {
        current.at = Time(current.at.0 + ticks);
        c.0[0] += i128::from(ticks);
        reference.0[0] += i128::from(ticks);
        assert!(loader.poll().is_none());
        assert_eq!(
            answer::<_, Volume>(&c, None, true),
            Answer::Coarse {
                value: &c,
                late: true
            }
        );
    }
    gate.wait();
    let mut job = loop {
        if let Some(j) = loader.poll() {
            break j;
        }
        thread::yield_now();
    };
    assert!(
        job.request
            .catch_up(Snapshot {
                version: 3,
                ..current
            })
            .is_none()
    );
    assert!(current.catch_up(start).is_none());
    let span = job.request.catch_up(current).unwrap();
    job.page.0[0] += i128::from(span.to.0 - span.from.0);
    assert_eq!(answer(&c, Some(&*job.page), true), Answer::Fine(&reference));
    assert_eq!(count.load(Ordering::Relaxed), 1);
}

#[test]
fn contact_preload_hysteresis_and_limits() {
    let tier = |r, step| Tier {
        radius: r,
        step,
        limit: Budget {
            bytes: 4096,
            work: Duration::from_micros(50),
        },
    };
    let tiers = [
        tier([f64::INFINITY; 3], [16; 3]),
        tier([30., 30., 8.], [4, 4, 2]),
        tier([7., 7., 3.], [1; 3]),
    ];
    let special = [tiers[0], tier([100.; 3], [1, 1, 2])];
    let places = [Place {
        minimum: 1,
        min: [10.; 3],
        max: [20.; 3],
        tiers: &special,
    }];
    let game = Settings {
        tiers: &tiers,
        places: &places,
        ahead: Duration::from_secs(2),
        margin: 2.,
    };
    let off = Settings {
        tiers: &tiers[..1],
        ..game
    };
    let scene = Settings::resolve(game, Some(off), Some(game));
    let observer = Observer {
        position: [0.; 3],
        velocity: [40., 0., 0.],
    };
    let others = [
        observer,
        Observer {
            position: [-90., 0., 0.],
            ..observer
        },
    ];
    assert_eq!(
        scene.demand([70., 0., 0.], &others, 0, 0),
        Demand {
            active: 0,
            preload: 2
        }
    );
    assert_eq!(scene.demand([-90., 0., 0.], &others, 0, 0).active, 2);
    assert_eq!(scene.demand([-70., 0., 0.], &[observer], 0, 0).preload, 0);
    assert_eq!(scene.demand([0., 0., 9.], &others, 1, 0).active, 1);
    assert_eq!(scene.demand([0., 0., 9.], &others, 0, 0).active, 0);
    assert_eq!(scene.demand([0.; 3], &[], 0, 2).active, 2);
    assert_eq!(scene.demand([12.; 3], &[], 0, 0).active, 1);
    assert_eq!(scene.table([10.; 3])[1].step, [1, 1, 2]);
    assert_eq!(scene.table([20.; 3])[1].step, [4, 4, 2]);
    assert_eq!(
        Settings::resolve(game, Some(off), None).demand([0.; 3], &others, 0, 2),
        Demand::default()
    );
    assert_eq!(off.demand([12.; 3], &others, 2, 2), Demand::default());
    let mut available = tiers[1].limit;
    for cost in [
        Budget {
            bytes: 4097,
            work: Duration::ZERO,
        },
        Budget {
            bytes: 1,
            work: Duration::from_micros(51),
        },
    ] {
        assert!(!available.claim(cost));
        assert_eq!(available, tiers[1].limit);
    }
    assert!(available.claim(tiers[1].limit));
    assert_eq!(available, Budget::default());
}

#[test]
fn preserving_only_the_sum_cannot_register_a_format() {
    struct Flatten;
    impl Formats for Flatten {
        type Coarse = i32;
        type Fine = [i32; 2];
        type Detail = ();
        type Amounts = i32;
        fn down(&self, pair: &[i32; 2], sum: &mut i32, _: &mut ()) {
            *sum = pair.iter().sum();
        }
        fn up(&self, sum: &i32, _: &(), pair: &mut [i32; 2]) {
            *pair = [*sum, 0];
        }
        fn coarse_amounts(&self, sum: &i32, _: &()) -> i32 {
            *sum
        }
        fn fine_amounts(&self, pair: &[i32; 2]) -> i32 {
            pair.iter().sum()
        }
    }
    assert!(matches!(
        Pair::register(Flatten, &[3, 4], &mut 0, &mut (), &mut [0, 0]),
        Err(Loss::Detail)
    ));
}
