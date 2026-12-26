//! How a body and a medium find the impulses between them.
//!
//! Sand holds with one force at any speed, so whoever asks for the force first
//! and moves the body afterwards throws it back out of the sand. Here both are
//! solved together: the impulses fit the velocities that the body has once it
//! got them. Every round takes the last answer of a face as a [`Brake`] that grows
//! with the speed (Kačanov's method for yielding solids), so whatever comes out
//! takes energy from the body, also when it stops too early.
use super::{Face, Medium, Skin};
use crate::{
    Body, Location, Push, Quat, dot,
    math::{Vec3, add, cross, dot as along, norm, scale, sub},
    turned,
};
use std::ops::Range;

/// A face slower than this stands still, m/s.
const CREEP: f64 = 1e-4;
const ROUNDS: usize = 24;
/// How far the forces that hold something still may be from what the medium bears.
const FAIR: f64 = 0.03;
/// Most looks at the faces in one call.
const LOOKS: f64 = 16.;

/// The turn by a small angle `by`, after `turn`.
fn spun(turn: Quat, by: Vec3) -> Quat {
    let angle = norm(by);
    let (s, w) = (0.5 * angle).sin_cos();
    let [x, y, z] = scale(by, if angle > 1e-12 { s / angle } else { 0.5 });
    let [a, b, c, d] = turn;
    let q = [
        w * a + x * d + y * c - z * b,
        w * b - x * c + y * d + z * a,
        w * c + x * b - y * a + z * d,
        w * d - x * a - y * b - z * c,
    ];
    let size = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    q.map(|v| v / size)
}

/// Where a part is, and which of the unknown velocities move it.
#[derive(Clone, Copy)]
struct Place {
    /// m from the place that all faces count from.
    at: Vec3,
    turn: Quat,
    /// The first of its six velocities, or of those of the part that carries it.
    six: usize,
    /// Its own axis and the velocity of its turn about it.
    axis: Option<(Vec3, usize)>,
    /// From the centre of mass of what carries it, m.
    arm: Vec3,
}
impl Place {
    fn motion(&self, u: &[f64]) -> [Vec3; 2] {
        let six = &u[self.six..self.six + 6];
        let spin = [six[3], six[4], six[5]];
        let v = add([six[0], six[1], six[2]], cross(spin, self.arm));
        match self.axis {
            None => [v, spin],
            Some((axis, own)) => [v, add(spin, scale(axis, u[own] - along(axis, spin)))],
        }
    }
    /// What a force at `arm` from the centre of mass does to each velocity.
    fn pull(&self, arm: Vec3, force: Vec3, row: &mut [f64]) {
        row.fill(0.);
        let mut couple = cross(arm, force);
        if let Some((axis, own)) = self.axis {
            row[own] = along(axis, couple);
            couple = sub(couple, scale(axis, row[own]));
        }
        let couple = add(couple, cross(self.arm, force));
        row[self.six..self.six + 3].copy_from_slice(&force);
        row[self.six + 3..self.six + 6].copy_from_slice(&couple);
    }
}

/// A drag as it would be if it grew with the speed. What stands against the front of
/// a face grows with how fast the face comes on, and what rubs along it with how fast
/// it slides. The two are apart because a body that is hard to press down may still
/// be easy to push along.
#[derive(Clone, Copy, Default)]
struct Brake {
    still: Vec3,
    /// Out of the face.
    out: Vec3,
    /// N s/m against the front, and against sliding.
    front: f64,
    slide: f64,
    /// What else the front does along the face, N s/m.
    aside: Vec3,
}
impl Brake {
    /// The one that gives `drag` at the velocity `v` to a face that looks along `out`.
    fn new(still: Vec3, drag: Vec3, v: Vec3, out: Vec3) -> Self {
        let speed = norm(v);
        if drag == [0.; 3] || speed == 0. {
            return Self {
                still,
                out,
                ..Self::default()
            };
        }
        // What stands still is held by as much as it takes.
        let drag = scale(drag, (speed / CREEP).min(1.));
        let (into, against) = (along(v, out), -along(drag, out));
        let (slip, rubs) = (
            sub(v, scale(out, into)),
            scale(add(drag, scale(out, against)), -1.),
        );
        // What would push a face on that leaves already does not depend on its speed.
        let least = 1e-5 * speed;
        let grows = against * into > 0.;
        let front = if grows {
            against
                / if into > 0. {
                    into.max(least)
                } else {
                    into.min(-least)
                }
        } else {
            0.
        };
        let slide = along(rubs, slip).max(0.) / norm(slip).max(least).powi(2);
        let aside = if into > least {
            scale(sub(rubs, scale(slip, slide)), 1. / into)
        } else {
            [0.; 3]
        };
        let still = if grows {
            still
        } else {
            sub(still, scale(out, against))
        };
        Self {
            still,
            out,
            front,
            slide,
            aside,
        }
    }
    fn force(&self, v: Vec3) -> Vec3 {
        add(self.still, self.drag(v))
    }
    fn drag(&self, v: Vec3) -> Vec3 {
        let into = along(v, self.out);
        let slip = sub(v, scale(self.out, into));
        scale(
            add(
                add(scale(self.out, self.front * into), scale(slip, self.slide)),
                scale(self.aside, into),
            ),
            -1.,
        )
    }
}

/// Let a medium push a body for `dt` seconds, from the state that its owner shows
/// at the start of them. `due` is what others have given to each part since, as
/// in [`Giving::due`](crate::Giving::due). A body without mobility goes on at its
/// speed whatever pushes it, which is how a rig drives a plate.
///
/// `from` is a place nearby from which the medium counts metres. The answer is a
/// push on each part about its centre of mass.
///
/// # Panics
/// If the skin has more parts than there are bodies.
pub fn meet<M: Medium>(
    medium: &mut M,
    skin: &Skin,
    bodies: &[Body],
    due: &[Push],
    from: Location,
    dt: f64,
) -> Vec<Push> {
    let axes = from.chart;
    let mut pushes = vec![Push { axes, six: [0.; 6] }; skin.parts.len()];
    let Some((mut places, n)) = places(skin, bodies, from) else {
        return pushes;
    };
    if dt <= 0. {
        return pushes;
    }
    let ease = ease(&places, bodies, n);
    // Velocities now, and what they gain in all by what is known already.
    let (mut u, mut gain) = (vec![0.; n], vec![0.; n]);
    let mut given = vec![0.; n];
    for (k, (place, body)) in places.iter().zip(bodies).enumerate() {
        let due = due.get(k).map_or([0.; 6], |d| d.six);
        let mut row = vec![0.; n];
        place.pull([0.; 3], [due[0], due[1], due[2]], &mut row);
        let mut couple = [due[3], due[4], due[5]];
        if let Some((axis, own)) = place.axis {
            u[own] = along(axis, [body.twist[3], body.twist[4], body.twist[5]]);
            gain[own] = along(axis, [body.free[3], body.free[4], body.free[5]]);
            row[own] += along(axis, couple);
            couple = sub(couple, scale(axis, along(axis, couple)));
        } else {
            u[place.six..place.six + 6].copy_from_slice(&body.twist);
            gain[place.six..place.six + 6].copy_from_slice(&body.free);
        }
        for i in 0..3 {
            row[place.six + 3 + i] += couple[i];
        }
        given.iter_mut().zip(&row).for_each(|(sum, v)| *sum += v);
    }
    for (i, g) in gain.iter_mut().enumerate() {
        *g += (0..n).map(|j| ease[i * n + j] * given[j]).sum::<f64>();
    }

    let mut parts: Vec<Range<usize>> = Vec::with_capacity(places.len());
    for part in &skin.parts {
        let first = parts.last().map_or(0, |p| p.end);
        parts.push(first..first + part.form.faces.len());
    }
    let reach: Vec<f64> = skin.parts.iter().map(|p| p.form.reach()).collect();
    // A coarse skin says nothing about what lies closer together than its faces.
    let coarse = skin.parts.iter().map(|p| {
        (p.form.faces.iter().map(|f| f.area).sum::<f64>() / p.form.faces.len().max(1) as f64).sqrt()
    });
    let stride = M::STRIDE.max(0.25 * coarse.fold(f64::INFINITY, f64::min));
    let mut faces = vec![Face::default(); parts.last().map_or(0, |p| p.end)];
    let mut inside = Vec::new();
    let mut left = dt;
    while left > 1e-9 * dt {
        // No face goes farther than a stride between two looks.
        let fast = places
            .iter()
            .map(|p| p.motion(&u))
            .zip(&reach)
            .map(|([v, w], r)| norm(v) + norm(w) * r);
        let fast = fast.fold(0., f64::max) + gain.iter().take(3).map(|g| g.abs()).sum::<f64>();
        let h = left.min((stride / fast.max(1e-9)).max(dt / LOOKS));
        let next: Vec<f64> = u.iter().zip(&gain).map(|(u, g)| u + g * h / dt).collect();
        // In the middle of the way, so that a long step sees what short ones do.
        let halfway: Vec<Place> = places
            .iter()
            .map(|place| {
                let [v, w] = place.motion(&u);
                Place {
                    at: add(place.at, scale(v, 0.5 * h)),
                    turn: spun(place.turn, scale(w, 0.5 * h)),
                    ..*place
                }
            })
            .collect();
        for ((place, part), range) in halfway.iter().zip(&skin.parts).zip(&parts) {
            let [v, w] = place.motion(&next);
            for (face, own) in faces[range.clone()].iter_mut().zip(&part.form.faces) {
                let arm = turned(place.turn, own.at);
                let velocity = add(add(v, cross(w, arm)), turned(place.turn, own.velocity));
                *face = Face {
                    at: add(place.at, arm),
                    out: turned(place.turn, own.out),
                    area: own.area,
                    velocity,
                };
            }
        }
        inside.clear();
        medium.look(&faces, &parts, &mut inside);
        let end = if inside.is_empty() {
            next
        } else {
            settle(
                medium,
                &halfway,
                &parts,
                &mut faces,
                &inside,
                &ease,
                [&u, &next],
                h,
                &mut pushes,
            )
        };
        let mean: Vec<f64> = u.iter().zip(&end).map(|(a, b)| 0.5 * (a + b)).collect();
        u = end;
        for place in &mut places {
            let [v, w] = place.motion(&mean);
            place.at = add(place.at, scale(v, h));
            place.turn = spun(place.turn, scale(w, h));
        }
        let first = places[0].at;
        for (place, part) in places.iter_mut().zip(&skin.parts) {
            if let (Some((axis, _)), Some(own)) = (&mut place.axis, part.axis) {
                (*axis, place.arm) = (turned(place.turn, own), sub(place.at, first));
            }
        }
        left -= h;
    }
    // What the medium holds would still creep, because the brakes grow with the
    // speed. The last of it goes here, so a body at rest is at rest.
    for (k, place) in places.iter().enumerate() {
        let [v, w] = place.motion(&u);
        let Some(&face) = inside.iter().find(|i| parts[k].contains(i)) else {
            continue;
        };
        if norm(v) + norm(w) * reach[k] > 2. * CREEP {
            continue;
        }
        let rows = match place.axis {
            Some((_, own)) => own..own + 1,
            None => place.six..place.six + 6,
        };
        let rows: Vec<usize> = rows.filter(|i| ease[i * n + i] > 0.).collect();
        let mut left: Vec<f64> = (0..rows.len().pow(2))
            .map(|e| ease[rows[e / rows.len()] * n + rows[e % rows.len()]])
            .collect();
        let mut stop: Vec<f64> = rows.iter().map(|i| -u[*i]).collect();
        solve(&mut left, &mut stop, rows.len());
        let mut six = [0.; 6];
        match place.axis {
            Some((axis, _)) => stop
                .iter()
                .for_each(|j| (0..3).for_each(|i| six[3 + i] = axis[i] * j)),
            None => rows
                .iter()
                .zip(&stop)
                .for_each(|(i, j)| six[i - place.six] = *j),
        }
        if six.iter().all(|j| j.is_finite()) {
            medium.book(face, &faces[face], [six[0], six[1], six[2]], 0.);
            pushes[k]
                .six
                .iter_mut()
                .zip(six)
                .for_each(|(sum, j)| *sum += j);
        }
    }
    pushes
}

fn places(skin: &Skin, bodies: &[Body], from: Location) -> Option<(Vec<Place>, usize)> {
    assert!(
        bodies.len() >= skin.parts.len(),
        "{} parts and {} bodies",
        skin.parts.len(),
        bodies.len()
    );
    let at = |k: usize| bodies[k].at.relative_to(from);
    let mut n = 0;
    let places = skin.parts.iter().enumerate().map(|(k, part)| {
        let axis = part
            .axis
            .filter(|_| k > 0)
            .map(|a| (turned(bodies[k].turn, a), n));
        let place = Place {
            at: at(k),
            turn: bodies[k].turn,
            six: if axis.is_some() { 0 } else { n },
            axis,
            arm: if axis.is_some() {
                sub(at(k), at(0))
            } else {
                [0.; 3]
            },
        };
        n += if axis.is_some() { 1 } else { 6 };
        place
    });
    let places: Vec<Place> = places.collect();
    (!places.is_empty()).then_some((places, n))
}
/// What each velocity gains by each unit of impulse, row by row.
fn ease(places: &[Place], bodies: &[Body], n: usize) -> Vec<f64> {
    let mut ease = vec![0.; n * n];
    for (place, body) in places.iter().zip(bodies) {
        if let Some((axis, own)) = place.axis {
            let six = [0., 0., 0., axis[0], axis[1], axis[2]];
            ease[own * n + own] = dot(&six, &body.mobility.map(|row| dot(&row, &six)));
        } else {
            for (i, row) in body.mobility.iter().enumerate() {
                let start = (place.six + i) * n + place.six;
                ease[start..start + 6].copy_from_slice(row);
            }
        }
    }
    ease
}

/// The velocity to ask for next where a face bears `bears` N and the medium would press
/// it with `press` N at its own. How hard a medium presses on what slides over it
/// depends on every degree of the way it goes, but the load is known at once. So this
/// leans the way towards the one with that load, by half of what it takes where the
/// pressure goes with the root of the share that goes into the medium. Then the error
/// of the way and that of the load both halve from round to round.
fn leaned(face: &Face, press: f64, bears: f64) -> Option<Vec3> {
    let speed = norm(face.velocity);
    let into = along(face.velocity, face.out);
    let slip = sub(face.velocity, scale(face.out, into));
    let slides = norm(slip);
    if into <= 0. || press <= 0. || bears <= 0. || slides < 1e-6 * speed {
        return None;
    }
    let share = (into / speed * bears / press).min(1.);
    Some(scale(
        add(
            scale(face.out, share),
            scale(slip, (1. - share * share).sqrt() / slides),
        ),
        speed,
    ))
}

/// The velocities after `h` seconds in the medium, from those before and those
/// that they would have without it.
#[expect(
    clippy::too_many_arguments,
    reason = "each one is a different part of the world, and they are lent apart"
)]
fn settle<M: Medium>(
    medium: &mut M,
    places: &[Place],
    parts: &[Range<usize>],
    faces: &mut [Face],
    inside: &[usize],
    ease: &[f64],
    [before, next]: [&[f64]; 2],
    h: f64,
    pushes: &mut [Push],
) -> Vec<f64> {
    let n = next.len();
    let own: Vec<usize> = inside
        .iter()
        .map(|i| parts.partition_point(|p| p.end <= *i))
        .collect();
    // What does not come from the motion of its part.
    let motion = |u: &[f64]| places.iter().map(|p| p.motion(u)).collect::<Vec<_>>();
    let speed =
        |m: &[Vec3; 2], place: &Place, face: &Face| add(m[0], cross(m[1], sub(face.at, place.at)));
    let (last, first) = (motion(before), motion(next));
    let belt: Vec<Vec3> = inside
        .iter()
        .zip(&own)
        .map(|(&i, &k)| sub(faces[i].velocity, speed(&first[k], &places[k], &faces[i])))
        .collect();
    // A body that the medium held keeps the brakes that held it. Otherwise it
    // would begin to sink anew in every step.
    let slow: Vec<f64> = inside
        .iter()
        .zip(&own)
        .zip(&belt)
        .map(|((&i, &k), belt)| {
            norm(add(speed(&last[k], &places[k], &faces[i]), *belt)).max(CREEP)
                / norm(faces[i].velocity).max(CREEP)
        })
        .map(|s| s.min(1.))
        .collect();
    let alone: Vec<Vec3> = inside.iter().map(|i| faces[*i].velocity).collect();
    let free = alone.iter().map(|v| norm(*v)).fold(0., f64::max);
    let mut guess = alone
        .iter()
        .zip(&slow)
        .map(|(v, s)| s * norm(*v))
        .fold(0., f64::max);
    let mut u = next.to_vec();
    let mut brakes = vec![Brake::default(); inside.len()];
    let (mut row, mut rows) = (vec![0.; n], vec![0.; 3 * n]);
    let (mut held, mut span) = (false, [0., f64::INFINITY]);
    // N on the front of each face in the last round.
    let mut bears = vec![0.; inside.len()];
    for round in 0..ROUNDS {
        // What holds and what pushes every velocity.
        let (mut hold, mut push) = (vec![0.; n * n], vec![0.; n]);
        let now: Vec<Brake> = inside
            .iter()
            .enumerate()
            .map(|(face, &i)| {
                let mut one = faces[i];
                let mut answer = medium.answer(i, &one);
                if round == 0 {
                    one.velocity = scale(one.velocity, slow[face]);
                } else if let Some(way) = leaned(&one, -along(answer.drag, one.out), bears[face]) {
                    one.velocity = way;
                    answer = medium.answer(i, &one);
                }
                Brake::new(answer.still, answer.drag, one.velocity, one.out)
            })
            .collect();
        if held {
            let (mut off, mut all) = (0., 0.);
            for ((&i, was), now) in inside.iter().zip(&brakes).zip(&now) {
                let [was, now] = [was, now].map(|b| b.force(faces[i].velocity));
                off += norm(sub(was, now));
                all += norm(now);
            }
            if off <= FAIR * all {
                let moves = motion(&u);
                for ((&i, &k), belt) in inside.iter().zip(&own).zip(&belt) {
                    faces[i].velocity = add(speed(&moves[k], &places[k], &faces[i]), *belt);
                }
                break;
            }
        }
        brakes = now;
        for (((&i, &k), brake), belt) in inside.iter().zip(&own).zip(&brakes).zip(&belt) {
            let arm = sub(faces[i].at, places[k].at);
            let pull = |way: Vec3, row: &mut [f64]| places[k].pull(arm, way, row);
            let force = brake.force(*belt);
            if force != [0.; 3] {
                pull(force, &mut row);
                push.iter_mut().zip(&row).for_each(|(sum, v)| *sum += h * v);
            }
            // Three ways to move the face, and what each of them meets.
            for axis in 0..3 {
                pull(
                    std::array::from_fn(|i| f64::from(i == axis)),
                    &mut rows[axis * n..][..n],
                );
            }
            for axis in 0..3 {
                let against = scale(
                    brake.drag(std::array::from_fn(|i| f64::from(i == axis))),
                    -h,
                );
                let felt = &rows[axis * n..][..n];
                for a in 0..n {
                    let force: f64 = (0..3).map(|k| against[k] * rows[k * n + a]).sum();
                    if force != 0. {
                        hold[a * n..][..n]
                            .iter_mut()
                            .zip(felt)
                            .for_each(|(sum, v)| *sum += force * v);
                    }
                }
            }
        }
        // (1 + ease hold) u = next + ease push
        let mut left = vec![0.; n * n];
        let mut right = next.to_vec();
        for a in 0..n {
            for c in 0..n {
                let e = ease[a * n + c];
                if e != 0. {
                    right[a] += e * push[c];
                    (0..n).for_each(|b| left[a * n + b] += e * hold[c * n + b]);
                }
            }
            left[a * n + a] += 1.;
        }
        solve(&mut left, &mut right, n);
        u = right;
        let moves = motion(&u);
        let (mut change, mut effect, mut fastest) = (0_f64, 0_f64, 0_f64);
        for (((((&i, &k), belt), free), brake), bears) in inside
            .iter()
            .zip(&own)
            .zip(&belt)
            .zip(&alone)
            .zip(&brakes)
            .zip(&mut bears)
        {
            let v = add(speed(&moves[k], &places[k], &faces[i]), *belt);
            *bears = brake.front * along(v, brake.out);
            change = change.max(norm(sub(v, faces[i].velocity)));
            effect = effect.max(norm(sub(v, *free)));
            fastest = fastest.max(norm(v));
            faces[i].velocity = v;
        }
        // Nothing pulls on what does not move at all, so there is no way to ask along.
        let idle = fastest < 1e-9 * CREEP;
        if idle || change <= 0.02 * effect.min(fastest) && fastest >= CREEP || round + 1 == ROUNDS {
            break;
        }
        // Nothing moves, so the speeds do not tell whether the medium bears that much
        // this way. The next answer does.
        held = fastest < CREEP;
        // One body under one force that does not know its speed would lose this much
        // of it. The next round begins at what is left.
        let lost = guess * (free / fastest - 1.);
        let left = (free - lost).max(CREEP);
        // It lies above each guess that came out faster, and below the others.
        span[usize::from(fastest < guess)] = guess;
        let [low, high] = span;
        guess = if low < left && left < high || low == 0. && left <= CREEP {
            left
        } else if 1.05 * low < high {
            (low.max(0.01 * CREEP) * high.min(free.max(guess)))
                .sqrt()
                .max(CREEP)
        } else {
            // The way has changed since, and with it what holds.
            span = [0., f64::INFINITY];
            left
        };
        let share = guess / fastest;
        let moves = motion(&u.iter().map(|v| v * share).collect::<Vec<_>>());
        for ((&i, &k), belt) in inside.iter().zip(&own).zip(&belt) {
            faces[i].velocity = add(speed(&moves[k], &places[k], &faces[i]), scale(*belt, share));
        }
    }
    for ((&i, &k), brake) in inside.iter().zip(&own).zip(&brakes) {
        let impulse = scale(brake.force(faces[i].velocity), h);
        if impulse == [0.; 3] {
            continue;
        }
        let arm = sub(faces[i].at, places[k].at);
        let more = [impulse, cross(arm, impulse)].concat();
        pushes[k]
            .six
            .iter_mut()
            .zip(more)
            .for_each(|(sum, v)| *sum += v);
        medium.book(i, &faces[i], impulse, h);
    }
    u
}

/// Gauss with the largest pivot. The matrix is never singular here.
fn solve(a: &mut [f64], b: &mut [f64], n: usize) {
    for c in 0..n {
        let best = (c..n)
            .max_by(|i, j| a[i * n + c].abs().total_cmp(&a[j * n + c].abs()))
            .expect("c is below n");
        if best != c {
            (0..n).for_each(|k| a.swap(c * n + k, best * n + k));
            b.swap(c, best);
        }
        for r in c + 1..n {
            let f = a[r * n + c] / a[c * n + c];
            if f != 0. {
                (c..n).for_each(|k| a[r * n + k] -= f * a[c * n + k]);
                b[r] -= f * b[c];
            }
        }
    }
    for c in (0..n).rev() {
        let sum: f64 = (c + 1..n).map(|k| a[c * n + k] * b[k]).sum();
        b[c] = (b[c] - sum) / a[c * n + c];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::{Answer, Form};

    /// Sand of a kind: each face that goes ahead feels a stress that grows with its
    /// depth, half against its way and half against its normal.
    struct Sand {
        stiff: f64,
        taken: Vec3,
        lost: f64,
    }
    impl Sand {
        fn new(stiff: f64) -> Self {
            Self {
                stiff,
                taken: [0.; 3],
                lost: 0.,
            }
        }
    }
    impl Medium for Sand {
        const STRIDE: f64 = 0.02;
        fn look(&mut self, faces: &[Face], _: &[Range<usize>], inside: &mut Vec<usize>) {
            inside.extend((0..faces.len()).filter(|i| faces[*i].at[1] < 0.));
        }
        fn answer(&self, _: usize, face: &Face) -> Answer {
            let speed = norm(face.velocity);
            if along(face.velocity, face.out) <= 0. {
                return Answer::default();
            }
            let size =
                0.5 * self.stiff * -face.at[1] * face.area * along(face.velocity, face.out) / speed;
            Answer {
                drag: std::array::from_fn(|k| -size * (face.out[k] + face.velocity[k] / speed)),
                ..Answer::default()
            }
        }
        fn book(&mut self, _: usize, face: &Face, impulse: Vec3, _: f64) {
            self.taken = sub(self.taken, impulse);
            self.lost -= along(impulse, face.velocity);
        }
    }
    const TICK: f64 = 1. / 60.;
    fn body(mass: f64, inertia: f64, y: f64) -> Body {
        let mobility = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                if i == j {
                    1. / if i < 3 { mass } else { inertia }
                } else {
                    0.
                }
            })
        });
        Body {
            at: Location::default().translated([0., y, 0.]),
            mobility,
            free: [0., -9.81 * TICK, 0., 0., 0., 0.],
            ..Body::default()
        }
    }
    fn run(sand: &mut impl Medium, skin: &Skin, body: &mut Body) {
        let push = meet(sand, skin, &[*body], &[], Location::default(), TICK)[0].six;
        let was = body.twist;
        body.twist = std::array::from_fn(|i| was[i] + body.free[i] + dot(&body.mobility[i], &push));
        let [x, y, z, a, b, c]: [f64; 6] =
            std::array::from_fn(|i| 0.5 * (was[i] + body.twist[i]) * TICK);
        body.at = body.at.translated([x, y, z]);
        body.turn = spun(body.turn, [a, b, c]);
    }

    #[test]
    fn a_block_sinks_until_the_sand_carries_it_and_stays_there() {
        let skin = Skin::of(Form::block([0.2, 0.1, 0.2], 0.05));
        let mut sand = Sand::new(1e6);
        let mut one = body(40., 0.2, 0.06);
        (0..120).for_each(|_| run(&mut sand, &skin, &mut one));
        // It falls 1 cm. The sand under 0.04 m² takes its energy: 392 N (0.01 m + d)
        // is 1e6 Pa/m 0.04 m² d² / 2.
        let sunk = 0.05 - one.at.local[1];
        assert!((sunk / 0.0269 - 1.).abs() < 0.03, "{sunk} m");
        let was = one.at;
        (0..600).for_each(|_| run(&mut sand, &skin, &mut one));
        assert!(
            norm(one.at.relative_to(was)) < 1e-9 && one.twist.iter().all(|v| v.abs() < 1e-12),
            "it crept {:?} {:?}",
            one.at.relative_to(was),
            one.twist
        );
    }
    #[test]
    fn a_block_that_nothing_pulls_on_stays() {
        let skin = Skin::of(Form::block([0.2, 0.1, 0.2], 0.05));
        let mut one = Body {
            free: [0.; 6],
            ..body(40., 0.2, 0.03)
        };
        let was = one.at;
        run(&mut Sand::new(1e6), &skin, &mut one);
        assert_eq!((one.twist, one.at.relative_to(was)), ([0.; 6], [0.; 3]));
    }
    /// Pressed on by its weight a block slides once somebody pulls with more than the
    /// friction, however much the ground could bear from above.
    #[test]
    fn a_block_slides_on_ground_that_is_hard_to_press_down() {
        /// Bears any load, more the steeper something comes down, and rubs with 0.4 of it.
        struct Board;
        impl Medium for Board {
            const STRIDE: f64 = 0.02;
            fn look(&mut self, faces: &[Face], _: &[Range<usize>], inside: &mut Vec<usize>) {
                inside.extend((0..faces.len()).filter(|i| faces[*i].out[1] < -0.5));
            }
            fn answer(&self, _: usize, face: &Face) -> Answer {
                let (v, into) = (face.velocity, along(face.velocity, face.out));
                let press = 1e5 * face.area * (into / norm(v)).max(0.).sqrt();
                let slip = sub(v, scale(face.out, into));
                let push = add(face.out, scale(slip, 0.4 / norm(slip).max(1e-9)));
                Answer {
                    drag: scale(push, -press),
                    ..Answer::default()
                }
            }
            fn book(&mut self, _: usize, _: &Face, _: Vec3, _: f64) {}
        }
        let skin = Skin::of(Form::block([0.4, 0.02, 0.4], 0.05));
        for (pull, gains) in [(0.3, 0.), (0.5, 0.1), (3., 2.6)] {
            let mut one = body(40., 1., 0.);
            one.free[0] = pull * 9.81 * TICK;
            (0..60).for_each(|_| run(&mut Board, &skin, &mut one));
            let speed = one.twist[0] / 9.81;
            assert!(
                (speed - gains).abs() < 0.03,
                "{speed} s of gravity with {pull}, not {gains}"
            );
        }
    }
    #[test]
    fn both_sides_book_the_same_and_energy_only_falls() {
        let skin = Skin::of(Form::block([0.2, 0.1, 0.3], 0.05));
        let mut sand = Sand::new(1e6);
        let mut one = body(20., 0.1, 0.02);
        one.free = [0.; 6];
        one.twist = [3., -1., 0.5, 2., -1., 4.];
        let energy = |b: &Body| {
            0.5 * (20. * b.twist[..3].iter().map(|v| v * v).sum::<f64>()
                + 0.1 * b.twist[3..].iter().map(|v| v * v).sum::<f64>())
        };
        let mut last = energy(&one);
        for _ in 0..60 {
            run(&mut sand, &skin, &mut one);
            assert!(energy(&one) <= last + 1e-12);
            last = energy(&one);
        }
        for k in 0..3 {
            assert!((sand.taken[k] - 20. * ([3., -1., 0.5][k] - one.twist[k])).abs() < 1e-9);
        }
        // The rest goes to steps of finite length.
        let share = sand.lost / (103.55 - last);
        assert!(
            share > 0.85 && share <= 1. && last < 20.,
            "{last} J left, {share} of the others in the sand"
        );
    }
    #[test]
    fn any_step_leads_to_the_same_place() {
        let skin = Skin::of(Form::block([0.2, 0.1, 0.2], 0.05));
        let end = |steps: usize| {
            let dt = 0.4 / steps as f64;
            let mut sand = Sand::new(1e6);
            let mut one = body(40., 0.2, 0.04);
            one.twist = [2., -1., 0., 0., 0., 0.];
            for _ in 0..steps {
                one.free = [0., -9.81 * dt, 0., 0., 0., 0.];
                let push = meet(&mut sand, &skin, &[one], &[], Location::default(), dt)[0].six;
                let next: [f64; 6] = std::array::from_fn(|i| {
                    one.twist[i] + one.free[i] + dot(&one.mobility[i], &push)
                });
                // The way of a body that slows down in the sand lies between both.
                let way = |i: usize| 0.5 * (one.twist[i] + next[i]) * dt;
                one.at = one.at.translated([way(0), way(1), way(2)]);
                one.turn = spun(one.turn, [way(3), way(4), way(5)]);
                one.twist = next;
            }
            one.at.relative_to(Location::default())
        };
        let fine = end(384);
        for (steps, near) in [(96, 0.003), (24, 0.008), (12, 0.02)] {
            let far = norm(sub(end(steps), fine));
            assert!(far < near, "{steps} steps end {far} m from {fine:?}");
        }
    }
    #[test]
    fn a_motor_turns_a_paddle_until_the_sand_holds_it() {
        // Two blades on a shaft in a heavy block that is out of the sand.
        let paddle = Form::block([0.3, 0.1, 0.01], 0.05);
        let skin = Skin::of(Form::block([0.1; 3], 0.1)).with(paddle, [0., 1., 0.]);
        let turns = |torque: f64| {
            let mut sand = Sand::new(1e6);
            let mut hull = body(500., 50., 0.3);
            let mut shaft = body(500., 50., -0.05);
            (hull.free, shaft.free) = ([0.; 6], [0.; 6]);
            shaft.mobility[4][4] = 1. / 0.05;
            for _ in 0..30 {
                shaft.free[4] = torque * TICK / 0.05;
                let push = meet(
                    &mut sand,
                    &skin,
                    &[hull, shaft],
                    &[],
                    Location::default(),
                    TICK,
                );
                shaft.twist[4] += shaft.free[4] + push[1].six[4] / 0.05;
                shaft.turn = spun(shaft.turn, [0., shaft.twist[4] * TICK, 0.]);
            }
            shaft.twist[4]
        };
        // Both blades push 0.015 m² at half their span: stress 50 kPa, arm 7.5 cm.
        // On a face that comes head on both halves of the law are the same.
        let holds = 1e6 * 0.05 * 0.03 * 0.075;
        assert!(turns(0.8 * holds).abs() < 0.01, "{}", turns(0.8 * holds));
        let free = 30. * TICK * 0.3 * holds / 0.05;
        assert!(
            (turns(1.3 * holds) / free - 1.).abs() < 0.1,
            "{} and not {free}",
            turns(1.3 * holds)
        );
    }
    #[test]
    fn whoever_drives_it_decides_the_speed_of_what_has_no_mobility() {
        let skin = Skin::of(Form::block([0.1, 0.1, 0.01], 0.05));
        let mut sand = Sand::new(1e6);
        let plate = Body {
            at: Location::default().translated([0., -0.1, 0.]),
            twist: [0., 0., 0.05, 0., 0., 0.],
            ..Body::default()
        };
        let push = meet(&mut sand, &skin, &[plate], &[], Location::default(), 1.)[0].six;
        // Ten centimetres down on 100 cm², and the rims slide along for nothing.
        assert!((push[2] / -1000. - 1.).abs() < 0.01, "{push:?}");
    }
}
