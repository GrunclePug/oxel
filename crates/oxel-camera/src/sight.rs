//! Keeps the view behind a craft out of whatever is solid: other crafts, crates, walls. The
//! world has all of these in one list, so none has a line of its own here. Trees are not in
//! it, nor is the ground, see `Orbit::floor`.
use crate::{Clear, Orbit};
use glam::{DQuat, DVec3};
use oxel_systems::{
    Location,
    pieces::{Piece, Pieces, Shape},
};

/// Something solid near the player, and where it is.
#[derive(Clone, Debug)]
pub struct Obstacle {
    pub at: Location,
    pub turn: [f64; 4],
    pub pieces: Pieces,
    /// It is the craft that the player is in, or lies on it.
    pub own: bool,
}

/// Where the craft was in the tick of the obstacles, and where it is drawn now. Between two
/// ticks a fast one goes metres, and what is on it goes along.
#[derive(Clone, Copy, Debug)]
pub struct Along {
    pub from: (Location, DQuat),
    pub to: (Location, DQuat),
}
impl Along {
    fn moves(&self, o: &Obstacle) -> Obstacle {
        let turn = self.to.1 * self.from.1.inverse();
        let arm = turn * DVec3::from_array(o.at.relative_to(self.from.0));
        Obstacle {
            at: self.to.0.translated(arm.to_array()),
            turn: (turn * DQuat::from_array(o.turn)).to_array(),
            ..o.clone()
        }
    }
}

/// By how much the eye is nearer now than the player wants it, m. Below 0 where they want
/// it inside their own craft.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sight {
    cut: f64,
    /// Over-the-shoulder offset of the orbit target when an obstacle presses against the
    /// subject's own skin, m.
    shift: [f64; 3],
    /// How far they wanted it the last time, m, and how near it could come.
    was: f64,
    least: f64,
}
impl Sight {
    /// The view as it is shown.
    pub fn seen(&self, camera: &Orbit) -> Orbit {
        Orbit {
            target: camera.target.translated(self.shift),
            range: camera.range - self.cut,
            ..camera.clone()
        }
    }
    /// Looks what is in the way. `dt` is in seconds of the player. While the view is on its
    /// way from one craft to the next it is `gliding`, and may pass through something.
    pub fn keep(
        &mut self,
        camera: &mut Orbit,
        all: &[Obstacle],
        along: &Along,
        like: &Clear,
        dt: f64,
        gliding: bool,
    ) {
        if camera.range < self.was {
            // The wheel ends at the craft, so that it turns back from there at once.
            camera.range = camera.range.max(self.least.min(self.was));
        }
        // Whatever they want, the eye goes on from where it is.
        if self.cut > 0. {
            self.cut = (self.cut + camera.range - self.was).max(0.);
        }
        let way = DVec3::from_array(camera.eye().relative_to(camera.target));
        let range = way.length();
        let way = way / range.max(1e-9);
        let own_moved: Vec<Obstacle> = all
            .iter()
            .filter(|o| o.own)
            .map(|o| along.moves(o))
            .collect();
        let own_line = Line {
            from: camera.target,
            way,
            range,
        };
        let skin = own_moved
            .iter()
            .map(|o| own_line.leaves(o))
            .reduce(f64::max);
        let least = skin.map_or(0., |skin| skin + like.room);
        let skin = skin.unwrap_or(0.);
        let reach = range.max(least);
        let (free, raw_hit) = occluded(camera.target, way, reach, all, like);

        let margin = 1e-2;
        let min_sep = 1e-3;
        let has_own = !own_moved.is_empty();
        let ext_pad = (0.25 * like.room).max(margin);
        let own_pad = if has_own { 0.5 * like.room } else { 0. };
        let eye_at = |shift: DVec3, r: f64| camera.target.translated((shift + way * r).to_array());
        let clear_eye = |p: Location, ext: f64, own: f64| {
            min_clearance(p, all, like) >= ext && (!has_own || own_clearance(p, &own_moved) >= own)
        };
        let (want_range, want_shift, hit_limit, pad_used) = if !has_own
            && min_clearance(eye_at(DVec3::ZERO, free.max(min_sep)), all, like) >= margin
        {
            (free.max(min_sep), DVec3::ZERO, raw_hit, (margin, 0.))
        } else if has_own
            && free >= least.max(min_sep)
            && min_clearance(eye_at(DVec3::ZERO, free), all, like) >= ext_pad
        {
            (free, DVec3::ZERO, raw_hit, (ext_pad, own_pad))
        } else {
            let (full, fallback) = escape_shift(
                camera.target,
                way,
                (range.max(min_sep), least.min(range).max(min_sep)),
                all,
                &own_moved,
                like,
                (ext_pad, own_pad),
            );
            if let Some((r, shift, limit)) = full {
                (r, shift, limit, (ext_pad, own_pad))
            } else if has_own && raw_hit > skin + 2. * margin && {
                let r = (0.5 * (skin + raw_hit)).max(min_sep);
                clear_eye(eye_at(DVec3::ZERO, r), margin, margin)
            } {
                (
                    (0.5 * (skin + raw_hit)).max(min_sep),
                    DVec3::ZERO,
                    raw_hit,
                    (margin, margin),
                )
            } else {
                let (r, shift, limit) = fallback;
                (r.max(min_sep), shift, limit, (margin, margin))
            }
        };

        let wants = range - want_range;
        let nearer = wants > self.cut;
        let rate = if nearer { like.nears } else { like.backs };
        self.cut += (wants - self.cut) * (1. - (-rate * dt).exp());
        if nearer && !gliding {
            // Half of the room is for being late, and none of what is behind the obstacle.
            let slack = (hit_limit - want_range - pad_used.0).clamp(0., 0.5 * like.room);
            self.cut = self.cut.max(wants - slack);
        }
        let cur_shift = DVec3::from_array(self.shift);
        let shift_rate = if want_shift.length_squared() > cur_shift.length_squared() {
            like.nears
        } else {
            like.backs
        };
        let next_shift = cur_shift + (want_shift - cur_shift) * (1. - (-shift_rate * dt).exp());
        self.shift = next_shift.to_array();
        self.cut = self.cut.min(range - want_range.min(least).max(min_sep));

        // Never leave the eye inside a closed obstacle or the subject's own shell, and keep
        // positive eye-to-focus separation so the view matrix stays well-conditioned.
        if !gliding {
            let cur_r = (range - self.cut).max(min_sep);
            self.cut = range - cur_r;
            if !clear_eye(
                eye_at(DVec3::from_array(self.shift), cur_r),
                pad_used.0,
                pad_used.1,
            ) {
                self.shift = want_shift.to_array();
                self.cut = range - want_range.max(min_sep);
                let safe_r = (range - self.cut).max(min_sep);
                let step_y = (0.5 * like.room).max(0.15);
                for _ in 0..64 {
                    let eye = eye_at(DVec3::from_array(self.shift), safe_r);
                    if clear_eye(eye, pad_used.0, pad_used.1) {
                        break;
                    }
                    self.shift[1] += step_y;
                }
            }
        }
        (self.was, self.least) = (range, least);
    }
}

/// Half-width and half-height of the ray bundle across the subject, m.
/// A narrow bar or post crosses at most one row or column, while a wall,
/// roof or vehicle body blocks at least half of the rays.
const BUNDLE_W: f64 = 0.28;
const BUNDLE_H: f64 = 0.36;

/// Measure how far the view along `way` is clear before at least half of a
/// 3x3 ray bundle across the subject is blocked by solid obstacles.
/// Returns `(free, raw_hit)` along the centre ray, ignoring narrow foreground
/// obstacles that block fewer than half of the bundle.
fn occluded(from: Location, way: DVec3, reach: f64, all: &[Obstacle], like: &Clear) -> (f64, f64) {
    let right = DVec3::Y.cross(way).normalize_or(DVec3::X);
    let up = way.cross(right).normalize_or(DVec3::Y);
    let w = BUNDLE_W.min(0.25 * reach);
    let h = BUNDLE_H.min(0.30 * reach);
    let mut starts = [from; 9];
    let mut i = 0;
    for iy in [-1., 0., 1.] {
        for ix in [-1., 0., 1.] {
            let offset = right * (ix * w) + up * (iy * h);
            if offset.length_squared() > 0. {
                let len = offset.length();
                let probe = Line {
                    from,
                    way: offset / len,
                    range: len,
                };
                let s = all
                    .iter()
                    .filter(|o| !o.own)
                    .fold(len, |best, o| best.min(probe.march(o, like, best, false)));
                let step = if s < len { (s - 1e-2).max(0.) } else { len };
                starts[i] = from.translated((offset * (step / len)).to_array());
            }
            i += 1;
        }
    }
    let probe_reach = reach + like.room;
    let mut combined = [probe_reach; 9];
    let mut per_obstacle = Vec::new();
    for (idx, o) in all.iter().enumerate() {
        if o.own || obstacle_slim(o) < like.slim {
            continue;
        }
        let mut count = 0usize;
        let mut furthest = 0_f64;
        for (k, &start) in starts.iter().enumerate() {
            let ray = Line {
                from: start,
                way,
                range: probe_reach,
            };
            let hit = ray.march(o, like, probe_reach, false);
            if hit < probe_reach {
                count += 1;
                furthest = furthest.max(hit);
                combined[k] = combined[k].min(hit);
            }
        }
        if count > 0 {
            per_obstacle.push((idx, count, furthest));
        }
    }
    combined.sort_by(f64::total_cmp);
    let med = combined[4];
    if med >= probe_reach {
        return (reach, reach);
    }
    let line = Line {
        from,
        way,
        range: reach,
    };
    let mut free = reach;
    let mut raw_hit = reach;
    for (idx, count, furthest) in per_obstacle {
        // Ignore a narrow foreground bar or post when a wall or roof behind it
        // is what blocks half of the view.
        if count < 5 && furthest + 0.1 < med {
            continue;
        }
        let o = &all[idx];
        free = free.min(line.march(o, like, free, true));
        raw_hit = raw_hit.min(line.march(o, like, raw_hit, false));
    }
    (free, raw_hit)
}

/// Signed distance from `p` to the union of all pieces of `o`, negative inside.
fn signed_distance(p: Location, o: &Obstacle) -> f64 {
    let back = DQuat::from_array(o.turn).inverse();
    let local = back * DVec3::from_array(p.relative_to(o.at));
    o.pieces
        .iter()
        .map(|piece| {
            let q = DQuat::from_array(piece.turn).inverse() * (local - DVec3::from_array(piece.at));
            away(&piece.shape, q)
        })
        .fold(f64::INFINITY, f64::min)
}

/// Minimum signed distance from `p` to any non-slim external obstacle.
fn min_clearance(p: Location, all: &[Obstacle], like: &Clear) -> f64 {
    all.iter()
        .filter(|o| !o.own && obstacle_slim(o) >= like.slim)
        .map(|o| signed_distance(p, o))
        .fold(f64::INFINITY, f64::min)
}

/// Minimum signed distance from `p` to the subject's own pieces.
fn own_clearance(p: Location, own: &[Obstacle]) -> f64 {
    own.iter()
        .map(|o| signed_distance(p, o))
        .fold(f64::INFINITY, f64::min)
}

/// Shifted camera placement `(range, target_shift, raw_hit_limit)`.
type Shift = (f64, DVec3, f64);

/// Find the smallest over-the-shoulder or outward target shift that keeps the eye strictly
/// outside every closed external obstacle and outside the subject's own coat/body.
/// Returns `(full_view, fallback)` where `full_view` achieves at least `min_range`.
fn escape_shift(
    target: Location,
    way: DVec3,
    (range, min_range): (f64, f64),
    all: &[Obstacle],
    own_moved: &[Obstacle],
    like: &Clear,
    (ext_pad, own_pad): (f64, f64),
) -> (Option<Shift>, Shift) {
    let min_sep = 0.05;
    let margin = 1e-2;
    let right = DVec3::Y.cross(way).normalize_or(DVec3::X);
    let step = 1e-2;
    let grad = |axis: DVec3| {
        min_clearance(target.translated((axis * step).to_array()), all, like)
            - min_clearance(target.translated((-axis * step).to_array()), all, like)
    };
    let away_dir =
        DVec3::new(grad(DVec3::X), grad(DVec3::Y).max(0.), grad(DVec3::Z)).normalize_or(DVec3::Y);
    let horiz_away = DVec3::new(away_dir.x, 0., away_dir.z).normalize_or(right);
    let dirs = [
        DVec3::Y,
        (right + DVec3::Y * 0.5).normalize(),
        (-right + DVec3::Y * 0.5).normalize(),
        (horiz_away + DVec3::Y * 0.5).normalize(),
        away_dir,
        horiz_away,
    ];
    // When an own subject is pressed against a shell, prefer an uncrowded view over the
    // roof/shoulder instead of stopping early in a tight pocket against the subject's coat.
    let wide_goal = if own_moved.is_empty() {
        min_range
    } else {
        (0.65 * range).max(min_range).min(range)
    };
    let step_dist = (0.5 * like.room).max(0.15);
    let mut near_full: Option<Shift> = None;
    let mut fallback: Option<Shift> = None;
    for k in 1..=14 {
        let dist = f64::from(k) * step_dist;
        let mut best_wide: Option<Shift> = None;
        for dir in dirs {
            let cand = dir * dist;
            let t_pos = target.translated(cand.to_array());
            if min_clearance(t_pos, all, like) < ext_pad {
                continue;
            }
            let s_line = Line {
                from: t_pos,
                way,
                range,
            };
            let s_free = all
                .iter()
                .filter(|o| !o.own)
                .fold(range, |f, o| f.min(s_line.march(o, like, f, true)));
            let s_hit = all
                .iter()
                .filter(|o| !o.own)
                .fold(range, |f, o| f.min(s_line.march(o, like, f, false)));
            let s_skin = own_moved
                .iter()
                .map(|o| s_line.leaves(o))
                .reduce(f64::max)
                .unwrap_or(0.);
            let r = s_free.max(s_skin + own_pad).min(s_hit - ext_pad);
            if r < min_sep {
                continue;
            }
            let eye = t_pos.translated((way * r).to_array());
            if min_clearance(eye, all, like) < ext_pad || own_clearance(eye, own_moved) < own_pad {
                continue;
            }
            let min_ok = min_range.max((s_skin + like.room).min(range));
            if r >= wide_goal.max(min_ok) {
                // On the same shift ring, prefer straight-up over lateral offsets when both see clearly.
                if best_wide.is_none_or(|b| r > b.0 + 0.1) {
                    best_wide = Some((r, cand, s_hit));
                }
            } else if r >= min_ok {
                if near_full.is_none_or(|b| r > b.0) {
                    near_full = Some((r, cand, s_hit));
                }
            } else if fallback.is_none_or(|b| r > b.0) {
                fallback = Some((r, cand, s_hit));
            }
        }
        if let Some(found) = best_wide {
            return (Some(found), found);
        }
    }
    if let Some(found) = near_full {
        return (Some(found), found);
    }
    if let Some(found) = fallback {
        return (None, found);
    }
    // Last resort (e.g. tight zoom where range < ext_pad, or tall enclosing structure):
    // rise straight up keeping positive separation until the eye clears all obstacles and subject.
    let safe_r = range.max(min_sep);
    let mut ceiling = 0.0_f64;
    for o in all {
        for p in o.pieces.iter() {
            let [_, hi] = p.shape.bounds();
            let top = o.at.relative_to(target)[1] + p.at[1] + hi[1].abs() + p.shape.reach();
            ceiling = ceiling.max(top);
        }
    }
    let max_k = (((ceiling + ext_pad + own_pad) / step_dist).ceil() as i32).clamp(16, 256);
    for k in 1..=max_k {
        let cand = DVec3::Y * (f64::from(k) * step_dist);
        let eye = target.translated((cand + way * safe_r).to_array());
        if min_clearance(eye, all, like) >= margin
            && (own_moved.is_empty() || own_clearance(eye, own_moved) >= margin)
        {
            return (None, (safe_r, cand, safe_r + margin));
        }
    }
    let high = DVec3::Y * (ceiling + safe_r + ext_pad + own_pad);
    (None, (safe_r, high, safe_r + margin))
}

/// From what the camera looks at to the eye.
struct Line {
    from: Location,
    way: DVec3,
    range: f64,
}
impl Line {
    /// The pieces of something near the line, each with the line in its own axes.
    fn near<'a>(
        &'a self,
        o: &'a Obstacle,
        room: f64,
    ) -> impl Iterator<Item = (&'a Piece, DVec3, DVec3)> {
        let back = DQuat::from_array(o.turn).inverse();
        let from = back * DVec3::from_array(self.from.relative_to(o.at));
        let way = back * self.way;
        o.pieces.iter().filter_map(move |piece| {
            let to = DVec3::from_array(piece.at) - from;
            let beside = to - way * to.dot(way).clamp(0., self.range);
            let hits = beside.length() < piece.shape.reach() + room;
            let own = DQuat::from_array(piece.turn).inverse();
            hits.then(|| (piece, own * -to, own * way))
        })
    }
    /// How far one can go on it until something of this is closer than the room for the eye
    /// (`padded`) or hits its surface (`!padded`).
    fn march(&self, o: &Obstacle, like: &Clear, most: f64, padded: bool) -> f64 {
        // A whole post or pole hides nothing for long, but thin panels (wings, bed walls,
        // bumpers) of a wider body such as a vehicle still stop the camera.
        if obstacle_slim(o) < like.slim {
            return most;
        }
        let pad = if padded { like.room } else { 0. };
        let mut free = most;
        for (piece, from, way) in self.near(o, pad) {
            let d0 = away(&piece.shape, from);
            let mut t = 0.;
            if d0 <= 0. {
                // Only skip a grazed boundary the ray leaves immediately into open air;
                // if the ray goes deeper into or stays inside the piece, it is blocked at 0.
                let step = 1e-2;
                if away(&piece.shape, from + way * step) <= d0 {
                    free = 0.;
                    break;
                }
                while t < free && away(&piece.shape, from + way * t) <= 0. {
                    t += step;
                }
                if t >= free {
                    free = 0.;
                    break;
                }
                continue;
            }
            while t < free {
                // One who stands against a wall may look along it.
                let room = if padded { like.room.min(0.35 * t) } else { 0. };
                let gap = away(&piece.shape, from + way * t) - room;
                if gap < 1e-3 {
                    free = t;
                    break;
                }
                // The room grows on the way.
                t += (gap / if padded { 1.35 } else { 1. }).max(1e-3);
            }
        }
        free
    }
    /// How far it goes until all of this lies behind.
    fn leaves(&self, o: &Obstacle) -> f64 {
        let mut skin = 0_f64;
        for (piece, from, way) in self.near(o, 0.) {
            let mut t = from.length() + piece.shape.reach();
            while t > skin {
                let gap = away(&piece.shape, from + way * t);
                if gap < 1e-3 {
                    skin = t;
                }
                t -= gap.max(1e-3);
            }
        }
        skin
    }
}
/// Metres from a point to the surface of a shape in its own axes, below 0 inside. Less than
/// the true distance for a hull, which counts as the box around it.
fn away(shape: &Shape, p: DVec3) -> f64 {
    let boxed = |half: DVec3, p: DVec3| {
        let q = p.abs() - half;
        q.max(DVec3::ZERO).length() + q.max_element().min(0.)
    };
    match shape {
        Shape::Ball { radius } => p.length() - radius,
        Shape::Cuboid { half } => boxed(DVec3::from_array(*half), p),
        Shape::Cylinder { radius, half } => {
            let (side, end) = (p.x.hypot(p.z) - radius, p.y.abs() - half);
            side.max(0.).hypot(end.max(0.)) + side.max(end).min(0.)
        }
        Shape::Capsule { radius, half } => {
            (p - DVec3::Y * p.y.clamp(-half, *half)).length() - radius
        }
        Shape::Hull { .. } => {
            let [low, high] = shape.bounds().map(DVec3::from_array);
            boxed(0.5 * (high - low), p - 0.5 * (low + high))
        }
    }
}
/// Half of the width that a shape hides at least, seen from where it hides least of all
/// but its end.
fn slim(shape: &Shape) -> f64 {
    match shape {
        Shape::Ball { radius } | Shape::Capsule { radius, .. } => *radius,
        Shape::Cylinder { radius, half } => radius.min(half.max(0.5 * radius)),
        Shape::Cuboid { .. } | Shape::Hull { .. } => {
            let [low, high] = shape.bounds().map(DVec3::from_array);
            let mut half = (0.5 * (high - low)).to_array();
            half.sort_by(f64::total_cmp);
            half[1]
        }
    }
}

/// Half of the width that a whole obstacle hides at least across all its pieces.
fn obstacle_slim(o: &Obstacle) -> f64 {
    let mut it = o.pieces.iter();
    let Some(first) = it.next() else {
        return 0.;
    };
    if it.next().is_none() {
        return slim(&first.shape);
    }
    let (mut lo, mut hi) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
    for piece in o.pieces.iter() {
        let [a, b] = piece.shape.bounds().map(DVec3::from_array);
        let at = DVec3::from_array(piece.at);
        let turn = DQuat::from_array(piece.turn);
        let mid = 0.5 * (a + b);
        let half = 0.5 * (b - a);
        for sx in [-1., 1.] {
            for sy in [-1., 1.] {
                for sz in [-1., 1.] {
                    let corner = at + turn * (mid + half * DVec3::new(sx, sy, sz));
                    lo = lo.min(corner);
                    hi = hi.max(corner);
                }
            }
        }
    }
    let mut half = (0.5 * (hi - lo)).to_array();
    half.sort_by(f64::total_cmp);
    half[1]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(z: f64) -> Obstacle {
        Obstacle {
            at: Location::new(0., 1., z),
            turn: [0., 0., 0., 1.],
            pieces: Pieces::new([Piece::new(Shape::cuboid([3., 3., 0.1]))]),
            own: false,
        }
    }
    /// Looks along +Z from 8 m behind the origin.
    fn view() -> Orbit {
        Orbit {
            target: Location::new(0., 1., 0.),
            yaw: 0.,
            pitch: 0.,
            range: 8.,
            ..Orbit::default()
        }
    }
    const STILL: Along = Along {
        from: (Location::ZERO, DQuat::IDENTITY),
        to: (Location::ZERO, DQuat::IDENTITY),
    };
    fn look(sight: &mut Sight, camera: &Orbit, all: &[Obstacle], dt: f64) -> Orbit {
        let mut camera = camera.clone();
        sight.keep(&mut camera, all, &STILL, &Clear::default(), dt, false);
        sight.seen(&camera)
    }
    fn behind(camera: &Orbit) -> f64 {
        -camera.eye().relative_to(camera.target)[2]
    }

    #[test]
    fn the_eye_is_never_in_a_wall_and_comes_back_softly() {
        let like = Clear::default();
        for rate in [30., 60., 240.] {
            let mut sight = Sight::default();
            let free = look(&mut sight, &view(), &[wall(-12.)], 1. / rate);
            assert_eq!(behind(&free), 8.);
            // Another craft drives up from behind at 10 m/s, and stops at 5 m.
            let mut last = 8.;
            for step in 0..(2. * rate) as usize {
                let at = 12_f64 - 10. * step as f64 / rate;
                let at = at.max(5.);
                let now = behind(&look(&mut sight, &view(), &[wall(-at)], 1. / rate));
                assert!(now < at - 0.1, "in the wall: {now} of {at} at {rate} Hz");
                assert!(now <= last + 1e-9);
                last = now;
            }
            assert!((last - (4.9 - like.room)).abs() < 0.02, "{last}");
            // It goes away at once. The view takes its time.
            let mut after = |frames: f64| {
                (0..frames as usize).fold(0., |_, _| {
                    behind(&look(&mut sight, &view(), &[], 1. / rate))
                })
            };
            let first = after(1.);
            assert!(first < last + 0.4, "a leap to {first} at {rate} Hz");
            assert!(after(3. * rate) > 7.9);
        }
    }
    #[test]
    fn one_who_leans_on_a_wall_can_look_along_it_and_a_post_is_no_wall() {
        let mut side = wall(0.);
        // Beside the target, 5 cm from it.
        side.at = Location::new(0.15, 1., -4.);
        side.pieces = Pieces::new([Piece::new(Shape::cuboid([0.1, 3., 6.]))]);
        let mut camera = view();
        camera.yaw = 0.45;
        let seen = look(&mut Sight::default(), &camera, &[side.clone()], 10.);
        assert_eq!(seen.range, 8., "away from it nothing is in the way");
        camera.yaw = -0.45;
        let seen = look(&mut Sight::default(), &camera, &[side], 10.);
        assert!(seen.range < 0.5, "it looks through the wall");

        let mut post = wall(-4.);
        post.pieces = Pieces::new([Piece::new(Shape::Cylinder {
            radius: 0.15,
            half: 4.,
        })]);
        let seen = look(&mut Sight::default(), &view(), &[post], 10.);
        assert_eq!(seen.range, 8.);
    }
    #[test]
    fn nobody_zooms_into_the_craft_they_are_in() {
        let mut own = wall(0.);
        (own.own, own.pieces) = (
            true,
            Pieces::new([Piece::new(Shape::cuboid([1., 0.8, 2.6]))]),
        );
        let like = Clear::default();
        let mut camera = view();
        camera.range = 0.5;
        let seen = look(&mut Sight::default(), &camera, &[own.clone()], 10.);
        assert!(
            (behind(&seen) - 2.6 - like.room).abs() < 0.01,
            "{}",
            behind(&seen)
        );
        // Not even when something stands right behind it.
        camera.range = 8.;
        let seen = look(&mut Sight::default(), &camera, &[own, wall(-2.8)], 10.);
        assert!(behind(&seen) > 2.6);
    }
    /// A view that was pushed out comes back in, and the wheel does no more than it says.
    #[test]
    fn the_distance_that_the_player_chose_stays_theirs() {
        let mut own = wall(0.);
        (own.own, own.pieces) = (
            true,
            Pieces::new([Piece::new(Shape::cuboid([1., 0.8, 4.]))]),
        );
        let (own, like) = ([own], Clear::default());
        let (mut sight, mut camera) = (Sight::default(), view());
        camera.yaw = std::f64::consts::FRAC_PI_2;
        for range in [8., 2.5] {
            camera.range = range;
            sight.keep(&mut camera, &own, &STILL, &like, 1. / 60., false);
        }
        for yaw in [0., std::f64::consts::FRAC_PI_2] {
            camera.yaw = yaw;
            for _ in 0..60 {
                sight.keep(&mut camera, &own, &STILL, &like, 1. / 60., false);
            }
            let wanted = if yaw == 0. { 4.35 } else { 2.5 };
            let range = sight.seen(&camera).range;
            assert!((range - wanted).abs() < 0.01, "{range} m");
            assert_eq!(camera.range, 2.5);
        }
        // The wheel ends at the craft.
        camera.range = 0.3;
        sight.keep(&mut camera, &own, &STILL, &like, 1. / 60., false);
        assert!((camera.range - 1.35).abs() < 0.01, "{}", camera.range);

        // Held at 3 m by a wall, and then the wheel goes from 8 m to 4 m.
        let (mut sight, mut camera) = (Sight::default(), view());
        let there = [wall(-3.45)];
        for range in [8., 4.] {
            camera.range = range;
            for _ in 0..200 {
                sight.keep(&mut camera, &there, &STILL, &like, 1. / 60., false);
                let range = sight.seen(&camera).range;
                assert!(camera.range > 4. || (range - 3.).abs() < 0.05, "{range} m");
            }
        }
    }
    /// Its body is of the last tick, and the picture of a moment before.
    #[test]
    fn the_own_craft_is_where_it_is_drawn() {
        let mut own = wall(0.);
        (own.own, own.at) = (true, Location::new(2., 1., 1.5));
        own.pieces = Pieces::new([Piece::new(Shape::cuboid([1., 0.8, 2.6]))]);
        let quarter = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        own.turn = quarter.to_array();
        let along = Along {
            from: (own.at, quarter),
            to: (Location::new(0., 1., 0.), DQuat::IDENTITY),
        };
        let (mut sight, mut camera, like) = (Sight::default(), view(), Clear::default());
        camera.range = 1.;
        sight.keep(&mut camera, &[own], &along, &like, 1. / 60., false);
        let out = behind(&sight.seen(&camera));
        assert!((out - 2.6 - like.room).abs() < 0.01, "{out}");
    }
    #[test]
    fn a_shape_is_where_its_distance_is_none() {
        let hull = Shape::Hull {
            points: vec![[1., 0., 0.], [2., 0., 0.], [1., 2., 0.], [1., 0., 0.5]],
        };
        assert!(away(&hull, DVec3::new(1.3, 0.3, 0.1)) < 0.);
        assert!((away(&hull, DVec3::new(-1., 1., 0.2)) - 2.).abs() < 1e-9);
        let drum = Shape::Cylinder {
            radius: 0.4,
            half: 1.2,
        };
        assert!(away(&drum, DVec3::Y * 1.1) < 0. && away(&drum, DVec3::X * 0.5) > 0.);
        assert!((away(&Shape::ball(0.7), DVec3::X) - 0.3).abs() < 1e-9);
        let bar = Shape::cuboid([0.3, 1., 2.]);
        assert!(away(&bar, DVec3::Z * 1.9) < 0. && away(&bar, DVec3::X * 0.4) > 0.);
    }
    /// The distance is what the march goes by, so it may never be too long.
    #[test]
    fn no_shape_is_nearer_than_its_distance_says() {
        let hull = Shape::Hull {
            points: vec![[0., 0., 0.], [1., 0., 0.], [0., 2., 0.], [0., 0., 0.5]],
        };
        for shape in [
            Shape::ball(0.7),
            Shape::cuboid([0.3, 1., 2.]),
            Shape::Cylinder {
                radius: 0.4,
                half: 1.2,
            },
            Shape::Capsule {
                radius: 0.4,
                half: 0.8,
            },
            hull,
        ] {
            for k in 0..400 {
                let a = f64::from(k);
                let p = DVec3::new((a * 1.7).sin(), (a * 2.3).cos(), (a * 0.9).sin()) * 3.;
                let step = DVec3::new((a * 3.1).cos(), (a * 0.7).sin(), (a * 1.3).cos());
                let change = away(&shape, p + 0.1 * step) - away(&shape, p);
                assert!(change.abs() <= 0.1 * step.length() + 1e-9, "{shape:?}");
            }
            assert!(away(&shape, DVec3::X * 9.) > 7. && slim(&shape) < 1.1);
        }
    }
    /// Thin panels of a vehicle (such as the pickup's rear wing and bed side) still stop
    /// the camera in front of it, pulling in quickly and drifting back out slowly once clear.
    #[test]
    fn a_pickup_wing_stops_the_camera_fast_and_releases_slowly() {
        let pickup = Obstacle {
            at: Location::new(0., 0.8, -1.6),
            turn: [0., 0., 0., 1.],
            pieces: oxel_vehicle::rigid::pieces(),
            own: false,
        };
        assert!(
            obstacle_slim(&pickup) > Clear::default().slim,
            "whole pickup should not be treated as a slim post"
        );
        // Aim through the pickup's rear wing (x = 0.92, z ≈ -2.0 in pickup axes).
        let mut camera = Orbit {
            target: Location::new(0.92, 1.05, 0.),
            yaw: 0.,
            pitch: 0.,
            range: 4.5,
            ..view()
        };
        let like = Clear::default();
        let mut sight = Sight::default();
        sight.keep(
            &mut camera,
            std::slice::from_ref(&pickup),
            &STILL,
            &like,
            1. / 60.,
            false,
        );
        let blocked = sight.seen(&camera).range;
        assert!(
            blocked < 2.8,
            "camera should stop in front of the pickup wing, got range {blocked:.2} m"
        );
        // Once the vehicle clears the line of sight, the camera backs out slowly, not in one tick.
        sight.keep(&mut camera, &[], &STILL, &like, 1. / 60., false);
        let after_one = sight.seen(&camera).range;
        assert!(
            after_one > blocked && after_one < blocked + 0.25,
            "camera should back out slowly: {blocked:.2} -> {after_one:.2} m"
        );
        for _ in 0..180 {
            sight.keep(&mut camera, &[], &STILL, &like, 1. / 60., false);
        }
        assert!(
            sight.seen(&camera).range > 4.4,
            "camera should return to full range once clear"
        );
    }

    /// Standing with the chest pressed right against the door of any vehicle, across all
    /// yaws in 15-degree steps and ranges 1.5 to 6 m (including the mud-boots framing
    /// range 2.2 m, yaw 0.9, pitch 0.55), the camera eye never ends inside the vehicle shell.
    #[test]
    fn person_against_vehicle_door_never_puts_camera_inside_any_vehicle() {
        let like = Clear::default();
        let vehicles = oxel_vehicle::fleet::all();
        assert_eq!(vehicles.len(), 6);
        for build in &vehicles {
            let pieces = build.pieces();
            // Outer side of the vehicle shell around the cab/door (|z| <= 0.8 m).
            let door_x = build
                .body
                .shell
                .iter()
                .filter(|b| b[0][2] <= 0.8 && b[1][2] >= -0.8)
                .map(|b| b[1][0])
                .fold(0.0_f64, f64::max);
            let vehicle = Obstacle {
                at: Location::new(0., 0.8, 0.),
                turn: [0., 0., 0., 1.],
                pieces,
                own: false,
            };
            // Person stands with chest pressed against the door (also test grazing flush).
            for chest_gap in [0.02, 0.20] {
                let target = Location::new(door_x + chest_gap, 1.35, 0.);
                let person = Obstacle {
                    at: Location::new(door_x + chest_gap, 0.95, 0.),
                    turn: [0., 0., 0., 1.],
                    pieces: Pieces::new([Piece::new(Shape::Capsule {
                        radius: 0.22,
                        half: 0.55,
                    })]),
                    own: true,
                };
                let all = [vehicle.clone(), person];
                // Exact framing from person-boots.json (range 2.2, yaw 0.9, pitch 0.55).
                for &(yaw, pitch, range) in &[(0.9, 0.55, 2.2), (-0.9, 0.55, 2.2)] {
                    let mut sight = Sight::default();
                    let mut camera = Orbit {
                        target,
                        yaw,
                        pitch,
                        range,
                        ..view()
                    };
                    for tick in 0..60 {
                        sight.keep(&mut camera, &all, &STILL, &like, 1. / 60., false);
                        let seen = sight.seen(&camera);
                        let eye = seen.eye();
                        let d = signed_distance(eye, &vehicle);
                        let own_d = signed_distance(eye, &all[1]);
                        assert!(
                            d >= 0.05 && own_d >= 0.15,
                            "{:?} chest_gap={chest_gap} tick={tick} yaw={yaw} pitch={pitch} range={range}: eye inside vehicle or body (d={d:.4}, own={own_d:.4})",
                            build.name
                        );
                        if tick == 59 {
                            assert!(
                                seen.range >= 1.2,
                                "{:?} chest_gap={chest_gap} yaw={yaw}: settled camera too cramped ({:.2} m)",
                                build.name,
                                seen.range
                            );
                        }
                    }
                }
                // Tight zoom with wide room (range < ext_pad) must keep positive separation and finite lens.
                let wide = Clear { room: 0.7, ..like };
                let mut tight_sight = Sight::default();
                let mut tight_cam = Orbit {
                    target,
                    yaw: 0.9,
                    pitch: 0.55,
                    range: 0.16,
                    ..view()
                };
                tight_sight.keep(&mut tight_cam, &all, &STILL, &wide, 1. / 60., false);
                let tight_seen = tight_sight.seen(&tight_cam);
                assert!(
                    tight_seen.range >= 0.05,
                    "degenerate range {}",
                    tight_seen.range
                );
                assert!(signed_distance(tight_seen.eye(), &vehicle) > 0.);
                let lens = tight_seen.lens(target, [960, 600], 0.);
                assert!(
                    lens.view_proj.to_cols_array().iter().all(|v| v.is_finite())
                        && lens.inverse.to_cols_array().iter().all(|v| v.is_finite()),
                    "degenerate view or inverse matrix at tight zoom"
                );
                // Full sweep: all yaws in 15-degree steps, ranges 1.5 to 6 m.
                for step in 0..24 {
                    let yaw = (f64::from(step) * 15.).to_radians();
                    for range in [1.5, 2.2, 3.0, 4.5, 6.0] {
                        for pitch in [0.0, 0.35, 0.55] {
                            let mut sight = Sight::default();
                            let mut camera = Orbit {
                                target,
                                yaw,
                                pitch,
                                range,
                                ..view()
                            };
                            for tick in [0, 1, 10] {
                                sight.keep(&mut camera, &all, &STILL, &like, 1. / 60., false);
                                let eye = sight.seen(&camera).eye();
                                let d = signed_distance(eye, &vehicle);
                                let own_d = signed_distance(eye, &all[1]);
                                assert!(
                                    d >= 0.05 && own_d >= 0.15,
                                    "{:?} chest_gap={chest_gap} tick={tick} yaw_deg={} pitch={pitch} range={range}: eye inside vehicle or body (d={d:.4}, own={own_d:.4})",
                                    build.name,
                                    step * 15
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn frame_fixture(z: f64, height: f64, width: f64, depth: f64, thick: f64) -> Obstacle {
        let mut left = Piece::new(Shape::cuboid([0.5 * thick, 0.5 * height, 0.5 * depth]));
        left.at = [-(0.5 * width + 0.5 * thick), 0.5 * height, 0.];
        let mut right = Piece::new(Shape::cuboid([0.5 * thick, 0.5 * height, 0.5 * depth]));
        right.at = [0.5 * width + 0.5 * thick, 0.5 * height, 0.];
        let mut top = Piece::new(Shape::cuboid([
            0.5 * width + thick,
            0.5 * thick,
            0.5 * depth,
        ]));
        top.at = [0., height + 0.5 * thick, 0.];
        Obstacle {
            at: Location::new(0., 0., z),
            turn: [0., 0., 0., 1.],
            pieces: Pieces::new([left, right, top]),
            own: false,
        }
    }

    /// A narrow overhead bar crosses only part of the view and leaves chase distance
    /// steady for both a walker and a vehicle, while a wall or tunnel roof still pulls
    /// the camera in and eases by elapsed time at 30, 60 and 144 Hz.
    #[test]
    fn a_thin_overhead_bar_does_not_pull_in_the_camera_while_walls_and_roofs_do() {
        let like = Clear::default();
        let bar = frame_fixture(4., 2.03, 1.8, 0.12, 0.12);
        let roof = frame_fixture(4., 2.03, 1.8, 2.4, 0.12);
        let gate = frame_fixture(8., 3.2, 4.0, 0.16, 0.16);
        let mut wall_out_half = Vec::new();
        let mut roof_mins = Vec::new();
        for rate in [30., 60., 144.] {
            let dt = 1. / rate;
            // 1. Person walking under the 2.03 m bar: range stays steady.
            let mut sight = Sight::default();
            let mut min_bar = f64::INFINITY;
            for step in 0..(5. * rate) as usize {
                let z = 1.8 * step as f64 * dt;
                let person = Obstacle {
                    at: Location::new(0., 0.95, z),
                    turn: [0., 0., 0., 1.],
                    pieces: Pieces::new([Piece::new(Shape::Capsule {
                        radius: 0.22,
                        half: 0.55,
                    })]),
                    own: true,
                };
                let mut camera = Orbit {
                    target: Location::new(0., 1.25, z),
                    yaw: 0.,
                    pitch: 0.32,
                    range: 3.6,
                    ..view()
                };
                sight.keep(
                    &mut camera,
                    &[bar.clone(), person],
                    &STILL,
                    &like,
                    dt,
                    false,
                );
                min_bar = min_bar.min(sight.seen(&camera).range);
            }
            assert!(
                min_bar >= 3.55,
                "thin bar pulled camera to {min_bar:.2} m at {rate} Hz"
            );

            // 2. Wall behind the player: stays on player's side and eases out by elapsed time.
            let mut sight = Sight::default();
            let behind_wall = wall(0.);
            let mut camera = Orbit {
                target: Location::new(0., 1.25, 4.5),
                yaw: 0.,
                pitch: 0.2,
                range: 3.6,
                ..view()
            };
            // Back towards the wall (wall front face at z = 0.1), then walk away.
            for step in 0..(1.5 * rate) as usize {
                let z = 4.5 - 2.0 * step as f64 * dt;
                camera.target = Location::new(0., 1.25, z);
                sight.keep(
                    &mut camera,
                    std::slice::from_ref(&behind_wall),
                    &STILL,
                    &like,
                    dt,
                    false,
                );
                let eye_z = sight.seen(&camera).eye().relative_to(Location::ZERO)[2];
                assert!(
                    eye_z > 0.15,
                    "eye crossed wall at z={eye_z:.3} (target z={z:.2}) at {rate} Hz"
                );
            }
            let pressed = sight.seen(&camera).range;
            assert!(pressed < 1.6, "wall did not pull camera in: {pressed:.2} m");
            let mut at_half = 0.;
            for step in 0..(2. * rate) as usize {
                sight.keep(&mut camera, &[], &STILL, &like, dt, false);
                let r = sight.seen(&camera).range;
                if step + 1 == (0.5 * rate).round() as usize {
                    at_half = r;
                }
            }
            assert!(
                at_half > pressed + 0.5 && at_half < 3.4,
                "wall release did not ease by time: {pressed:.2} -> {at_half:.2} at {rate} Hz"
            );
            assert!(sight.seen(&camera).range > 3.55);
            wall_out_half.push(at_half);

            // 3. Walking under a tunnel roof: camera pulls in under the roof and returns once clear.
            let mut sight = Sight::default();
            let mut min_roof = f64::INFINITY;
            for step in 0..(6. * rate) as usize {
                let z = 1.8 * step as f64 * dt;
                let person = Obstacle {
                    at: Location::new(0., 0.95, z),
                    turn: [0., 0., 0., 1.],
                    pieces: Pieces::new([Piece::new(Shape::Capsule {
                        radius: 0.22,
                        half: 0.55,
                    })]),
                    own: true,
                };
                let mut camera = Orbit {
                    target: Location::new(0., 1.25, z),
                    yaw: 0.,
                    pitch: 0.32,
                    range: 3.6,
                    ..view()
                };
                sight.keep(
                    &mut camera,
                    &[roof.clone(), person],
                    &STILL,
                    &like,
                    dt,
                    false,
                );
                let seen = sight.seen(&camera);
                assert!(
                    signed_distance(seen.eye(), &roof) >= 0.05,
                    "eye entered roof at z={z:.2} at {rate} Hz"
                );
                min_roof = min_roof.min(seen.range);
            }
            assert!(
                min_roof < 2.5,
                "roof did not pull camera in: min {min_roof:.2} m at {rate} Hz"
            );
            roof_mins.push(min_roof);

            // 4. Vehicle driving under a thin overhead gate: camera distance stays steady.
            let mut sight = Sight::default();
            let mut min_gate = f64::INFINITY;
            for step in 0..(3. * rate) as usize {
                let z = 8. * step as f64 * dt;
                let pickup = Obstacle {
                    at: Location::new(0., 0.8, z),
                    turn: [0., 0., 0., 1.],
                    pieces: oxel_vehicle::rigid::pieces(),
                    own: true,
                };
                let mut camera = Orbit {
                    target: Location::new(0., 1.18, z),
                    yaw: 0.,
                    pitch: 0.32,
                    range: 8.4,
                    ..view()
                };
                sight.keep(
                    &mut camera,
                    &[gate.clone(), pickup],
                    &STILL,
                    &like,
                    dt,
                    false,
                );
                min_gate = min_gate.min(sight.seen(&camera).range);
            }
            assert!(
                min_gate >= 8.35,
                "thin vehicle gate pulled camera to {min_gate:.2} m at {rate} Hz"
            );
        }
        assert!(
            (wall_out_half[0] - wall_out_half[2]).abs() < 0.12
                && (wall_out_half[1] - wall_out_half[2]).abs() < 0.08,
            "wall release varied across rates: {wall_out_half:?}"
        );
        assert!(
            (roof_mins[0] - roof_mins[2]).abs() < 0.15
                && (roof_mins[1] - roof_mins[2]).abs() < 0.10,
            "roof pull-in varied across rates: {roof_mins:?}"
        );

        // 5. Thin roof slab with tight room stays strictly underneath, never on top of the slab.
        let tight = Clear { room: 0.20, ..like };
        let mut sight = Sight::default();
        let mut camera = Orbit {
            target: Location::new(0., 1.85, 5.5),
            yaw: 0.,
            pitch: 0.35,
            range: 3.6,
            ..view()
        };
        sight.keep(
            &mut camera,
            std::slice::from_ref(&roof),
            &STILL,
            &tight,
            1. / 60.,
            false,
        );
        let eye_y = sight.seen(&camera).eye().relative_to(Location::ZERO)[1];
        assert!(
            eye_y < 2.03,
            "eye ended above the thin roof slab at y={eye_y:.3} m"
        );
    }
}
