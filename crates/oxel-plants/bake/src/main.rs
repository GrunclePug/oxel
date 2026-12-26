//! Grows trees with telperion and keeps of each what a picture and a breaking
//! branch need: straight limbs and clusters of leaves. The same input gives
//! the same bytes.
mod pack;
mod palm;
mod wood;
use telperion_core::{
    pipeline::{self, Request},
    presets::{Family, Preset},
};

pub type V3 = [f64; 3];
pub fn add(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|k| a[k] + b[k])
}
pub fn sub(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|k| a[k] - b[k])
}
pub fn scale(a: V3, s: f64) -> V3 {
    a.map(|v| v * s)
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

const AGES: [&str; 3] = ["young", "middle", "old"];
/// Shape, preset, years of the three ages, seeds of the two variants.
const GROWN: [(&str, Preset, [f64; 3], [u32; 2]); 5] = [
    ("spruce", Preset::NorwaySpruce, [14., 34., 75.], [7, 3]),
    ("pine", Preset::ScotsPine, [14., 40., 90.], [7, 3]),
    ("birch", Preset::SilverBirch, [9., 24., 48.], [7, 3]),
    ("oak", Preset::OregonWhiteOak, [15., 45., 100.], [7, 3]),
    ("hazel", Preset::EuropeanBeech, [5., 9., 15.], [7, 3]),
];

/// The generator has no hazel. A beech that keeps sending canes from its root
/// crown and never grows tall is one.
fn hazel(f: &mut Family) {
    let form = &mut f.traits.form;
    form.height_scale = 9.;
    form.shoot_max_m = 0.62;
    form.apical_control = 0.34;
    form.branch_readiness = 3.;
    form.sympodial_abort = 0.2;
    form.crown_clear_frac = 0.;
    form.lateral_planarity = 0.15;
    form.basitony = 1.;
    form.basal_stool_spread = 1.;
}

fn main() {
    let only = std::env::args().nth(1);
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../shapes");
    std::fs::create_dir_all(&out).unwrap();
    let mut total = 0;
    let mut write = |name: String, shape: wood::Shape| {
        let bytes = pack::pack(&shape);
        total += bytes.len();
        println!(
            "{name:<16} {:>4.1} m, crown from {:.2} and {:.1} m wide, dbh {:.3}, {} limbs ({} on the stem), {} clusters, {} bytes",
            shape.height,
            shape.base,
            2. * shape.radius,
            shape.dbh,
            shape.limbs.len(),
            shape
                .limbs
                .iter()
                .filter(|l| l.order == 1 && shape.limbs[l.parent].order == 0)
                .count(),
            shape.clusters.len(),
            bytes.len()
        );
        std::fs::write(out.join(name + ".bin"), bytes).unwrap();
    };
    for (name, preset, years, seeds) in GROWN {
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
        for (age, years) in AGES.iter().zip(years) {
            for (variant, seed) in seeds.into_iter().enumerate() {
                let mut f = preset.parameters();
                f.skeleton.seed = seed;
                f.age = years;
                if name == "hazel" {
                    hazel(&mut f)
                }
                let hang = if name == "spruce" { 0.34 } else { 0. };
                let request = Request {
                    leaves: true,
                    ..Request::default()
                };
                let built = pipeline::build(&f, request).unwrap();
                let leaves = built.outputs.leaves.unwrap();
                let leaves: Vec<V3> = (0..leaves.instances.leaves.len())
                    .map(|i| {
                        let m = leaves.instances.matrix(i);
                        [m[12] as f64, m[13] as f64, m[14] as f64]
                    })
                    .collect();
                write(
                    format!("{name}-{age}-{variant}"),
                    wood::reduce(&built.skeleton.tree, &leaves, hang),
                );
            }
        }
    }
    if only.is_none_or(|o| o == "palm") {
        for (age, height) in AGES.iter().zip([3., 9., 18.]) {
            for variant in 0..2 {
                write(format!("palm-{age}-{variant}"), palm::grow(height, variant));
            }
        }
    }
    println!("{total} bytes");
}
