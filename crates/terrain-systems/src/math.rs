//! Vectors and turns, in the axes and metres of one place.
pub type Vec3 = [f64; 3];
/// Unit quaternion, scalar last. Rotates a local vector into the world.
pub type Quat = [f64; 4];
pub const IDENTITY: Quat = [0., 0., 0., 1.];
pub const X: Vec3 = [1., 0., 0.];
pub const Y: Vec3 = [0., 1., 0.];
pub const Z: Vec3 = [0., 0., 1.];
pub const DOWN: Vec3 = [0., -1., 0.];

#[inline]
pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline]
pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
pub fn scale(a: Vec3, b: f64) -> Vec3 {
    [a[0] * b, a[1] * b, a[2] * b]
}
#[inline]
pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
#[inline]
pub fn norm(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}
pub fn unit_or(a: Vec3, b: Vec3) -> Vec3 {
    let d = norm(a);
    if d > 1e-12 { scale(a, 1. / d) } else { b }
}
pub fn compose(a: Quat, b: Quat) -> Quat {
    let u = [a[0], a[1], a[2]];
    let v = [b[0], b[1], b[2]];
    let [x, y, z] = add(add(scale(u, b[3]), scale(v, a[3])), cross(u, v));
    [x, y, z, a[3] * b[3] - dot(u, v)]
}
pub fn normalized(q: Quat) -> Quat {
    let l = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    if l > 1e-15 {
        q.map(|x| x / l)
    } else {
        IDENTITY
    }
}
pub fn turn(axis: Vec3, radians: f64) -> Quat {
    let (s, c) = (0.5 * radians).sin_cos();
    [s * axis[0], s * axis[1], s * axis[2], c]
}
pub fn increment(w: Vec3, dt: f64) -> Quat {
    let speed = norm(w);
    if speed < 1e-14 {
        return IDENTITY;
    }
    turn(scale(w, 1. / speed), dt * speed)
}
#[inline]
pub fn rotate(q: Quat, v: Vec3) -> Vec3 {
    let u = [q[0], q[1], q[2]];
    let t = scale(cross(u, v), 2.);
    add(v, add(scale(t, q[3]), cross(u, t)))
}
#[inline]
pub fn inverse(q: Quat, v: Vec3) -> Vec3 {
    rotate([-q[0], -q[1], -q[2], q[3]], v)
}
