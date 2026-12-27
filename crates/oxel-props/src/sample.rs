//! A stone as a file, for tests that need one of a known size.
use super::{
    Kind,
    kinds::{GRANITE, Hold, Matter},
};
use glam::{Vec3, vec3};
use serde_json::{Value, json};
use std::{f32::consts::PI, sync::LazyLock};

/// 1 m wide and long and 0.7 m high, and a post of 1 m that goes 0.5 m into the ground.
pub static STONE: LazyLock<Kind> = LazyLock::new(|| {
    let shape = |v: Vec3| vec3(0.5 * v.x, 0.35 + 0.35 * v.y, 0.5 * v.z);
    let glb = write(&shape, [[24, 48], [10, 20], [5, 10]]);
    Kind::new("sample stone", glb.leak(), GRANITE)
});
pub static POST: LazyLock<Kind> = LazyLock::new(|| {
    let shape = |v: Vec3| {
        let round = vec3(v.x, 0., v.z).normalize_or_zero();
        vec3(
            0.05 * round.x,
            if v.y > 0. { 1. } else { -0.5 },
            0.05 * round.z,
        )
    };
    let matter = Matter {
        density: 700.,
        friction: 0.45,
        hold: Hold::Fixed,
    };
    Kind::new(
        "sample post",
        write(&shape, [[4, 12], [4, 8], [4, 6]]).leak(),
        matter,
    )
});

/// A ball in rings and slices for each detail, pulled into a shape, and its hull.
fn write(shape: &dyn Fn(Vec3) -> Vec3, details: [[u32; 2]; 3]) -> Vec<u8> {
    let mut bin: Vec<u8> = vec![];
    let (mut views, mut accessors, mut meshes, mut nodes) = (vec![], vec![], vec![], vec![]);
    let mut put = |bytes: &[u8]| {
        let from = bin.len();
        bin.extend(bytes);
        bin.resize(bin.len().next_multiple_of(4), 0);
        views.push(json!({"buffer":0,"byteOffset":from,"byteLength":bytes.len()}));
        views.len() - 1
    };
    let ball = |[rings, slices]: [u32; 2]| -> Vec<Vec3> {
        let post = |r: u32, s: u32| {
            let (high, round) = (
                PI * r as f32 / rings as f32,
                2. * PI * s as f32 / slices as f32,
            );
            vec3(
                high.sin() * round.sin(),
                high.cos(),
                high.sin() * round.cos(),
            )
        };
        (0..=rings)
            .flat_map(|r| (0..=slices).map(move |s| post(r, s)))
            .collect()
    };
    let mut add = |name: &str, [rings, slices]: [u32; 2], hull: bool| {
        let round = ball([rings, slices]);
        let places: Vec<[f32; 3]> = (round.iter())
            .map(|v| shape(*v))
            .map(|p| {
                if hull {
                    p.max(vec3(-9., if p.y < -0.1 { p.y } else { 0. }, -9.))
                } else {
                    p
                }
            })
            .map(|p| p.to_array())
            .collect();
        let normals: Vec<[f32; 3]> = round.iter().map(|v| v.to_array()).collect();
        let uv: Vec<[f32; 2]> = (0..=rings)
            .flat_map(|r| {
                (0..=slices).map(move |s| [s as f32 / slices as f32, r as f32 / rings as f32])
            })
            .collect();
        let at = |r: u32, s: u32| r * (slices + 1) + s;
        let faces: Vec<u32> = (0..rings)
            .flat_map(|r| (0..slices).map(move |s| [r, s]))
            .flat_map(|[r, s]| {
                [
                    at(r, s),
                    at(r + 1, s),
                    at(r + 1, s + 1),
                    at(r, s),
                    at(r + 1, s + 1),
                    at(r, s + 1),
                ]
            })
            .collect();
        let mut accessor = |bytes: &[u8], count: usize, kind: &str, part: u32| {
            let view = put(bytes);
            let mut one = json!({"bufferView":view,"componentType":part,"count":count,"type":kind});
            if kind == "VEC3" {
                (one["min"], one["max"]) = (json!([-9, -9, -9]), json!([9, 9, 9]));
            }
            accessors.push(one);
            accessors.len() - 1
        };
        let count = places.len();
        let position = accessor(bytemuck::cast_slice(&places), count, "VEC3", 5126);
        let mut attributes = json!({"POSITION":position});
        let mut part = json!({});
        if !hull {
            attributes["NORMAL"] = json!(accessor(
                bytemuck::cast_slice(&normals),
                count,
                "VEC3",
                5126
            ));
            attributes["TEXCOORD_0"] =
                json!(accessor(bytemuck::cast_slice(&uv), count, "VEC2", 5126));
            part["material"] = json!(0);
        }
        part["indices"] = json!(accessor(
            bytemuck::cast_slice(&faces),
            faces.len(),
            "SCALAR",
            5125
        ));
        part["attributes"] = attributes;
        meshes.push(json!({"primitives":[part]}));
        nodes.push(json!({"name":name,"mesh":meshes.len() - 1}));
    };
    for (name, detail) in super::model::LEVELS.into_iter().zip(details) {
        add(name, detail, false);
    }
    add("hull0", [4, 6], true);
    let images: Vec<Value> = [[120, 116, 108], [128, 128, 255], [255, 210, 0]]
        .into_iter()
        .map(|colour| {
            let mut jpeg = std::io::Cursor::new(vec![]);
            image::RgbImage::from_pixel(64, 64, image::Rgb(colour))
                .write_to(&mut jpeg, image::ImageFormat::Jpeg)
                .unwrap();
            json!({"bufferView":put(jpeg.get_ref()),"mimeType":"image/jpeg"})
        })
        .collect();
    let index = |i: usize| json!({"index":i});
    let mut text = json!({
        "asset":{"version":"2.0"}, "scene":0,
        "scenes":[{"nodes":(0..nodes.len()).collect::<Vec<_>>()}],
        "nodes":nodes, "meshes":meshes, "accessors":accessors, "bufferViews":views,
        "buffers":[{"byteLength":bin.len()}], "images":images,
        "textures":[{"source":0},{"source":1},{"source":2}],
        "materials":[{"normalTexture":index(1),"pbrMetallicRoughness":
            {"baseColorTexture":index(0),"metallicRoughnessTexture":index(2)}}],
    })
    .to_string();
    while !text.len().is_multiple_of(4) {
        text.push(' ');
    }
    let word = |n: usize| (n as u32).to_le_bytes();
    let whole = 28 + text.len() + bin.len();
    [
        b"glTF".as_slice(),
        &word(2),
        &word(whole),
        &word(text.len()),
        b"JSON",
        text.as_bytes(),
        &word(bin.len()),
        b"BIN\0",
        &bin,
    ]
    .concat()
}
