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
    /// How far they wanted it the last time, m, and how near it could come.
    was: f64,
    least: f64,
}
impl Sight {
    /// The view as it is shown.
    pub fn seen(&self, camera: &Orbit) -> Orbit {
        Orbit {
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
        let line = Line {
            from: camera.target,
            way: way / range.max(1e-9),
            range,
        };
        let others = all.iter().filter(|o| !o.own);
        let free = others.fold(range, |free, o| free.min(line.enters(o, like, free)));
        // Never into the craft itself, however near something stands.
        let own = all.iter().filter(|o| o.own);
        let skin = own.map(|o| line.leaves(&along.moves(o))).reduce(f64::max);
        let least = skin.map_or(0., |skin| skin + like.room);
        let free = free.max(least);

        let wants = range - free;
        let nearer = wants > self.cut;
        let rate = if nearer { like.nears } else { like.backs };
        self.cut += (wants - self.cut) * (1. - (-rate * dt).exp());
        if nearer && !gliding {
            // Half of the room is for being late, and none of what is behind it.
            self.cut = self.cut.max(wants - 0.5 * like.room);
        }
        self.cut = self.cut.min(range - least);
        (self.was, self.least) = (range, least);
    }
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
    /// How far one can go on it until something of this is closer than the room for the eye.
    fn enters(&self, o: &Obstacle, like: &Clear, most: f64) -> f64 {
        // A whole post or pole hides nothing for long, but thin panels (wings, bed walls,
        // bumpers) of a wider body such as a vehicle still stop the camera.
        if obstacle_slim(o) < like.slim {
            return most;
        }
        let mut free = most;
        for (piece, from, way) in self.near(o, like.room) {
            // Whoever is inside of it sees it from there.
            if away(&piece.shape, from) <= 0. {
                continue;
            }
            let mut t = 0.;
            while t < free {
                // One who stands against a wall may look along it.
                let room = like.room.min(0.35 * t);
                let gap = away(&piece.shape, from + way * t) - room;
                if gap < 1e-3 {
                    free = t;
                    break;
                }
                // The room grows on the way.
                t += (gap / 1.35).max(1e-3);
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
            ..Orbit::chase(TruckPose::default())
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
}
