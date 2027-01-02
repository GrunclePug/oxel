//! Read only the embedded, attributed KHR_mesh_quantization pickup. This is
//! intentionally a fixed asset format, not an importer for user-provided GLBs.
use super::tyre;
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use image::{Rgba, Rgba32FImage, RgbaImage, imageops};
use serde_json::Value;
use std::{
    iter,
    num::NonZero,
    ops::Range,
    panic::resume_unwind,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

const PICKUP: &[u8] = include_bytes!("../../../assets/vehicle/desert-pickup.glb");
pub const CREDIT: &str = include_str!("../../../assets/vehicle/ATTRIBUTION.md");

#[derive(Copy, Clone, Pod, Zeroable, Debug)]
#[repr(C)]
pub struct Point {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    pub finish: [f32; 4], // roughness, metal, normal gain, part ID
    /// Shares of the way up and down and of the turn of the nearest wheel.
    pub rides: [f32; 2],
}

/// What of the body belongs to the carrier of a wheel or hangs between the two. The
/// model has all of it in one piece with the cab.
fn rides([x, y, z]: [f32; 3], part: usize) -> [f32; 2] {
    let (out, along) = (x.abs(), z.abs());
    if out < 0.45 || y > 0.15 || !(1.1..1.6).contains(&along) {
        return [0.; 2];
    }
    let steered = f32::from(u8::from(z > 0.));
    match part {
        // The brake with its bolts, and the upright that holds it.
        12 | 13 | 44 | 45 => [1., steered],
        11 if out > 0.8 => [1., steered],
        // Arms, rods and shafts, from their joint on the frame to the one on the carrier.
        11 | 15 => {
            let share = ((out - 0.5) / 0.22).clamp(0., 1.);
            [share, share * steered]
        }
        // Spring and damper stand on the arm and hold up the frame.
        16 | 17 | 47 => {
            let up = ((y + 0.3) / 0.42).clamp(0., 1.);
            [1. - up * up * (3. - 2. * up), 0.]
        }
        _ => [0.; 2],
    }
}

/// The model has its steering wheel as low as the hips of whoever sits there, where they
/// cannot see it over the bonnet. It goes up and a little ahead, and its column with it.
fn raised(at: [f32; 3], part: usize) -> [f32; 3] {
    let [x, y, z] = at;
    let wheel = (0.2..0.67).contains(&x) && (0.18..0.59).contains(&y) && (0.25..0.41).contains(&z);
    if wheel && matches!(part, 9 | 32) {
        [x, y + 0.12, z + 0.03]
    } else {
        at
    }
}

/// Materials of the model that need their own treatment.
const GRILLE: usize = 54;
pub(super) const SHELL: usize = 59;
/// This material also occurs on the spare in the bed.
pub(super) const TYRE: usize = 19;

pub struct Piece {
    pub arcs: Option<Box<tyre::Arcs>>,
    pub indices: Range<u32>,
    pub original: Range<u32>,
    pub wheel: bool,
    pub clear: bool,
    /// Its texture cuts holes.
    pub holes: bool,
    pub coating: [Option<usize>; 2],
}

#[derive(Default)]
pub struct Pickup {
    pub wheel: tyre::Wheel,
    pub points: Vec<Point>,
    pub indices: Vec<u32>,
    pub pieces: Vec<Piece>,
    pub images: Vec<RgbaImage>,
}

struct Field<'a> {
    bytes: &'a [u8],
    stride: usize,
    count: usize,
}
impl Field<'_> {
    fn item(&self, i: usize) -> &[u8] {
        &self.bytes[i * self.stride..]
    }
}

fn number(v: &Value) -> usize {
    v.as_u64().expect("embedded asset index") as usize
}
fn float(v: &Value, default: f32) -> f32 {
    v.as_f64().map_or(default, |x| x as f32)
}
fn word(b: &[u8]) -> usize {
    u32::from_le_bytes(b[..4].try_into().expect("four bytes")) as usize
}

/// Does the same with all of them at once, as far as there are processors, and has the
/// results in their order.
pub fn each<T: Sync, R: Send>(all: &[T], make: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let hands = thread::available_parallelism().map_or(1, NonZero::get);
    let next = AtomicUsize::new(0);
    let work = || {
        let mine = || {
            let i = next.fetch_add(1, Ordering::Relaxed);
            Some((i, make(all.get(i)?)))
        };
        iter::from_fn(mine).collect::<Vec<_>>()
    };
    let mut done = thread::scope(|s| {
        let threads: Vec<_> = (0..hands.min(all.len())).map(|_| s.spawn(work)).collect();
        let done = threads
            .into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|panic| resume_unwind(panic)));
        done.collect::<Vec<_>>()
    });
    done.sort_unstable_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

impl Pickup {
    pub fn load() -> Result<Self> {
        ensure!(
            &PICKUP[..4] == b"glTF"
                && word(&PICKUP[4..]) == 2
                && word(&PICKUP[8..]) == PICKUP.len(),
            "invalid embedded pickup"
        );
        let end = 20 + word(&PICKUP[12..]);
        let json: Value = serde_json::from_slice(&PICKUP[20..end])?;
        let bin = &PICKUP[end + 8..];
        let view = |index: &Value| {
            let v = &json["bufferViews"][number(index)];
            let start = v["byteOffset"].as_u64().unwrap_or(0) as usize;
            (&bin[start..start + number(&v["byteLength"])], v)
        };
        let field = |idx: &Value, format: usize, n: usize| -> Result<Field<'_>> {
            let a = &json["accessors"][number(idx)];
            let (bytes, v) = view(&a["bufferView"]);
            ensure!(
                number(&a["componentType"]) == format,
                "unexpected pickup vertex format"
            );
            let count = number(&a["count"]);
            let stride = v["byteStride"].as_u64().map_or(n, |x| x as usize);
            let bytes = &bytes[a["byteOffset"].as_u64().unwrap_or(0) as usize..];
            ensure!(
                count > 0 && stride >= n && (count - 1) * stride + n <= bytes.len(),
                "bad pickup stride"
            );
            Ok(Field {
                bytes,
                count,
                stride,
            })
        };
        let images = json["images"].as_array().context("pickup images")?;
        let images = each(images, |im| {
            image::load_from_memory(view(&im["bufferView"]).0).map(|img| img.to_rgba8())
        });
        let images = images.into_iter().collect::<Result<_, _>>()?;
        let mut out = Self {
            wheel: tyre::Wheel::default(),
            points: vec![],
            indices: vec![],
            pieces: vec![],
            images,
        };
        for node in json["nodes"].as_array().context("pickup nodes")? {
            let wheel = node["name"] == "Wheel";
            ensure!(wheel || node["name"] == "Body");
            let mesh = &json["meshes"][number(&node["mesh"])];
            for prim in mesh["primitives"].as_array().context("pickup primitives")? {
                let id = number(&prim["material"]);
                let mat = &json["materials"][id];
                let pbr = &mat["pbrMetallicRoughness"];
                let color = std::array::from_fn(|i| float(&pbr["baseColorFactor"][i], 1.));
                let finish = [
                    float(&pbr["roughnessFactor"], 1.),
                    float(&pbr["metallicFactor"], 1.),
                    float(&mat["normalTexture"]["scale"], 1.),
                    id as f32,
                ];
                let coating = [&pbr["baseColorTexture"], &mat["normalTexture"]].map(|t| {
                    t["index"]
                        .as_u64()
                        .map(|i| number(&json["textures"][i as usize]["source"]))
                });
                let attr = &prim["attributes"];
                let pos = field(&attr["POSITION"], 5122, 6)?;
                let normals = field(&attr["NORMAL"], 5120, 3)?;
                let uv = attr
                    .get("TEXCOORD_0")
                    .map(|t| field(t, 5126, 8))
                    .transpose()?;
                ensure!(
                    normals.count == pos.count && uv.as_ref().is_none_or(|u| u.count == pos.count)
                );
                let base = out.points.len() as u32;
                for i in 0..pos.count {
                    let p = pos.item(i);
                    let position = std::array::from_fn(|j| {
                        i16::from_le_bytes([p[2 * j], p[2 * j + 1]]) as f32
                            * float(&node["scale"][j], 1.)
                    });
                    let position = if wheel {
                        position
                    } else {
                        raised(position, id)
                    };
                    let normal =
                        std::array::from_fn(|j| (normals.item(i)[j] as i8 as f32 / 127.).max(-1.));
                    let uv = uv.as_ref().map_or([0.; 2], |u| {
                        std::array::from_fn(|j| {
                            f32::from_le_bytes(
                                u.item(i)[4 * j..4 * j + 4].try_into().expect("four bytes"),
                            )
                        })
                    });
                    out.points.push(Point {
                        position,
                        normal,
                        uv,
                        color,
                        finish,
                        rides: if wheel { [0.; 2] } else { rides(position, id) },
                    });
                }
                let start = out.indices.len() as u32;
                let clear = mat["alphaMode"] == "BLEND";
                let indices = field(&prim["indices"], 5123, 2)?;
                ensure!(indices.count % 3 == 0);
                for i in 0..indices.count {
                    let idx =
                        u16::from_le_bytes(indices.item(i)[..2].try_into().expect("two bytes"))
                            as usize;
                    ensure!(idx < pos.count);
                    out.indices.push(base + idx as u32);
                }
                if !wheel && !clear {
                    out.close_cracks(start as usize);
                }
                out.pieces.push(Piece {
                    arcs: None,
                    indices: start..out.indices.len() as u32,
                    original: start..out.indices.len() as u32,
                    wheel,
                    clear,
                    holes: id == GRILLE,
                    coating,
                });
            }
        }
        out.refine_rubber();
        // The painted shell hides most of the rest, so it goes first.
        let shell = |p: &Piece| {
            out.points[out.indices[p.original.start as usize] as usize].finish[3] == SHELL as f32
        };
        out.pieces
            .sort_by_key(|p| (p.clear, !shell(p), p.wheel, p.coating));
        Ok(out)
    }
}

impl Pickup {
    /// The simplified panels meet at T-junctions, which leaves hairline gaps
    /// along the bed rails and the roof. Hang a 6 mm lip behind every open
    /// edge so the gap shows paint instead of the dark interior.
    fn close_cracks(&mut self, start: usize) {
        let key = |i: u32| self.points[i as usize].position.map(f32::to_bits);
        let mut open = std::collections::BTreeMap::new();
        for tri in self.indices[start..].as_chunks::<3>().0 {
            for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                let (u, v) = (key(a), key(b));
                let edge = open.entry((u.min(v), u.max(v))).or_insert((a, b, 0));
                edge.2 += 1;
            }
        }
        for (a, b, uses) in open.into_values() {
            if uses != 1 {
                continue;
            }
            let base = self.points.len() as u32;
            for i in [a, b] {
                let mut p = self.points[i as usize];
                for (x, n) in p.position.iter_mut().zip(p.normal) {
                    *x -= 0.006 * n;
                }
                self.points.push(p);
            }
            self.indices.extend([a, b, base, b, base + 1, base]);
        }
    }
}

pub(super) fn linear(v: u8) -> f32 {
    let f = v as f32 / 255.;
    if f <= 0.04045 {
        f / 12.92
    } else {
        ((f + 0.055) / 1.055).powf(2.4)
    }
}
fn encode(f: f32) -> u8 {
    let c = if f <= 0.0031308 {
        f * 12.92
    } else {
        1.055 * f.powf(1. / 2.4) - 0.055
    };
    (c * 255.).round() as u8
}

/// Build the smaller levels in premultiplied linear light. Limit Lanczos ringing
/// to local source extrema. Normals are signed vectors and renormalized.
pub fn levels(source: &RgbaImage, normal: bool) -> Vec<RgbaImage> {
    let mut mip = Rgba32FImage::from_fn(source.width(), source.height(), |x, y| {
        let [r, g, b, a] = source.get_pixel(x, y).0;
        let alpha = a as f32 / 255.;
        let [r, g, b] = [r, g, b].map(|c| {
            if normal {
                c as f32 / 255.
            } else {
                linear(c) * alpha
            }
        });
        Rgba([r, g, b, alpha])
    });
    let mut result = vec![source.clone()];
    while mip.width().max(mip.height()) > 1 {
        let (w, h) = ((mip.width() / 2).max(1), (mip.height() / 2).max(1));
        let mut next = imageops::resize(&mip, w, h, imageops::FilterType::Lanczos3);
        let image = RgbaImage::from_fn(w, h, |x, y| {
            let mut low = [1f32; 4];
            let mut high = [0f32; 4];
            for u in 2 * x..(2 * x + 2).min(mip.width()) {
                for v in 2 * y..(2 * y + 2).min(mip.height()) {
                    for (i, c) in mip.get_pixel(u, v).0.into_iter().enumerate() {
                        low[i] = low[i].min(c);
                        high[i] = high[i].max(c);
                    }
                }
            }
            let pixel = &mut next.get_pixel_mut(x, y).0;
            for i in 0..4 {
                pixel[i] = pixel[i].clamp(low[i], high[i]);
            }
            if normal {
                let n = glam::Vec3::from_slice(pixel) * 2. - 1.;
                let n = n.normalize_or(glam::Vec3::Z) * 0.5 + 0.5;
                pixel[..3].copy_from_slice(&n.to_array());
                Rgba(pixel.map(|f| (f * 255.).round() as u8))
            } else {
                let [r, g, b, a] = *pixel;
                let [r, g, b] = [r, g, b].map(|f| encode(f / a.max(1e-7)));
                Rgba([r, g, b, (a * 255.).round() as u8])
            }
        });
        result.push(image);
        mip = next;
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn results_of_many_threads_keep_their_order() {
        let all: Vec<u32> = (0..500).collect();
        assert_eq!(
            each(&all, |i| i * i),
            all.iter().map(|i| i * i).collect::<Vec<_>>()
        );
        assert!(each(&[0; 0], |i: &i32| *i).is_empty());
    }
    #[test]
    fn body_roof_and_tyre_contact_alignment() {
        let model = Pickup::load().unwrap();
        assert!(CREDIT.contains("vinish.dev"));
        assert_eq!(model.images.len(), 20);
        let mut top = 0f32;
        let mut radius = 0f32;
        let mut half_width = 0f32;
        for piece in &model.pieces {
            for i in piece.indices.clone() {
                let [x, y, z] = model.points[model.indices[i as usize] as usize].position;
                if piece.wheel {
                    radius = radius.max(y.hypot(z));
                    half_width = half_width.max(x.abs());
                } else {
                    top = top.max(y);
                }
            }
        }
        assert!((top - 1.515).abs() < 0.001);
        assert!((radius - 0.44).abs() < 0.002, "{radius}");
        assert!((2. * half_width - 0.34).abs() < 0.001);
    }
    use glam::{DQuat, DVec3, Vec3};
    use oxel_vehicle::rigid::{
        HALF_TRACK, HALF_WHEELBASE, MAX_TRAVEL, MIN_TRAVEL, RADIUS, STATIC_TRAVEL, WIDTH,
    };
    /// How far the front wheels turn, rad.
    const LOCK: f64 = 0.56;

    fn hub(side: f64, end: f64, travel: f64) -> DVec3 {
        DVec3::new(side * HALF_TRACK, -travel, end * HALF_WHEELBASE)
    }
    /// Where a point of the body is at this travel and turn, as `model_point` has it.
    fn carried(p: DVec3, rides: [f64; 2], travel: f64, turn: f64) -> DVec3 {
        let at = hub(p.x.signum(), p.z.signum(), 0.);
        let up = DVec3::Y * (STATIC_TRAVEL - travel) * rides[0];
        at + up + DQuat::from_rotation_y(turn * rides[1]) * (p - at)
    }
    fn every_place_of_a_wheel(end: f64) -> impl Iterator<Item = (f64, f64)> {
        let turns = if end > 0. { -4..=4 } else { 0..=0 };
        turns.flat_map(|k| {
            (0..=10).map(move |step| {
                (
                    MIN_TRAVEL + (MAX_TRAVEL - MIN_TRAVEL) * f64::from(step) / 10.,
                    LOCK * f64::from(k) / 4.,
                )
            })
        })
    }

    /// A strip of the underbody once ran through all four wheels, among the spokes, and
    /// the tyres went up into the edges of the wings.
    #[test]
    fn nothing_of_the_body_stands_in_a_wheel() {
        let model = Pickup::load().unwrap();
        for (side, end) in [(1., 1.), (-1., 1.), (1., -1.), (-1., -1.)] {
            // Points 1 cm apart on every triangle that comes near this wheel.
            let mut near = vec![];
            for piece in model.pieces.iter().filter(|p| !p.wheel) {
                let own = &model.indices[piece.indices.start as usize..piece.indices.end as usize];
                for corners in own.as_chunks::<3>().0 {
                    let [a, b, c] =
                        corners.map(|i| Vec3::from(model.points[i as usize].position).as_dvec3());
                    let all = |is: &dyn Fn(DVec3) -> bool| is(a) && is(b) && is(c);
                    if all(&|p| p.x * side < 0.5)
                        || all(&|p| p.z * end < 0.7)
                        || all(&|p| p.y > 0.45)
                    {
                        continue;
                    }
                    let [i, j, k] = corners.map(|i| model.points[i as usize].rides.map(f64::from));
                    let longest = (a - b).length().max((b - c).length()).max((c - a).length());
                    let n = (longest / 0.01).ceil().max(1.) as u32;
                    for (u, v) in (0..=n).flat_map(|u| (0..=n - u).map(move |v| (u, v))) {
                        let [u, v] = [u, v].map(|m| f64::from(m) / f64::from(n));
                        near.push((
                            a + (b - a) * u + (c - a) * v,
                            [0, 1].map(|m| i[m] + (j[m] - i[m]) * u + (k[m] - i[m]) * v),
                        ));
                    }
                }
            }
            assert!(near.len() > 1000);
            for (travel, turn) in every_place_of_a_wheel(end) {
                let back = DQuat::from_rotation_y(-turn);
                for &(p, rides) in &near {
                    let d = back * (carried(p, rides, travel, turn) - hub(side, end, travel));
                    // Its outer part, with the spokes. The shoulders of the tyre are round.
                    let out = d.x * side;
                    let reach = RADIUS - 0.005 - 0.5 * (out - 0.13).max(0.);
                    let inside =
                        (0.04..0.5 * WIDTH - 0.005).contains(&out) && d.y.hypot(d.z) < reach;
                    assert!(
                        !inside,
                        "{p} stands in a wheel at {travel} m, turned by {turn}"
                    );
                }
            }
        }
    }
    #[test]
    fn the_brakes_stay_on_their_discs() {
        let model = Pickup::load().unwrap();
        let of = |part: usize| {
            model
                .points
                .iter()
                .filter(move |p| p.finish[3] == part as f32)
        };
        for (part, most) in [(44, 0.25), (45, 0.27), (13, 0.2)] {
            assert!(of(part).count() > 20);
            for point in of(part) {
                let p = Vec3::from(point.position).as_dvec3();
                let (side, end) = (p.x.signum(), p.z.signum());
                let rest = p - hub(side, end, STATIC_TRAVEL);
                assert!(
                    rest.length() < most,
                    "part {part} has {p}, far from its wheel"
                );
                for (travel, turn) in every_place_of_a_wheel(end) {
                    let d = carried(p, point.rides.map(f64::from), travel, turn)
                        - hub(side, end, travel);
                    let d = DQuat::from_rotation_y(-turn) * d;
                    assert!(
                        d.distance(rest) < 1e-6,
                        "{p} leaves the wheel at {travel} m, turned by {turn}"
                    );
                }
            }
        }
        // The hooks on the bumpers are of the same red as some calipers are.
        assert!(of(46).all(|p| p.rides == [0.; 2]));
    }
    #[test]
    fn no_dark_edges_on_grille_or_gamma_bias_on_paint() {
        let mut source = RgbaImage::new(2, 2);
        source.put_pixel(0, 0, Rgba([255, 255, 255, 255]));
        let m = levels(&source, false);
        assert_eq!(m[1].get_pixel(0, 0).0, [255, 255, 255, 64]);
        source.pixels_mut().for_each(|p| p[3] = 255);
        let c = levels(&source, false)[1].get_pixel(0, 0)[0];
        assert!((136..=138).contains(&c));
    }
}
