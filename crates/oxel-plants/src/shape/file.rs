//! The baked files, read once.
use super::{Cluster, Limb, Shape};
use crate::species::Tree;
use std::sync::OnceLock;

macro_rules! baked {
    ($($name:literal)*) => {
        [$(($name, [
            include_bytes!(concat!("../../shapes/", $name, "-young-0.bin")),
            include_bytes!(concat!("../../shapes/", $name, "-young-1.bin")),
            include_bytes!(concat!("../../shapes/", $name, "-middle-0.bin")),
            include_bytes!(concat!("../../shapes/", $name, "-middle-1.bin")),
            include_bytes!(concat!("../../shapes/", $name, "-old-0.bin")),
            include_bytes!(concat!("../../shapes/", $name, "-old-1.bin")),
        ])),*]
    };
}
/// Three ages of two variants each.
static BAKED: [(&str, [&[u8]; 6]); 6] = baked!("spruce" "pine" "birch" "oak" "palm" "hazel");

/// Takes numbers off the front of a file.
struct Bytes(&'static [u8]);
impl Bytes {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (head, rest) = self.0.split_first_chunk().expect("a whole file");
        self.0 = rest;
        *head
    }
    fn count(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }
    fn number(&mut self) -> f32 {
        f32::from_le_bytes(self.take())
    }
    fn place(&mut self) -> [f32; 3] {
        [(); 3].map(|()| i16::from_le_bytes(self.take()) as f32 / 8192.)
    }
}
/// The layout is written down in `bake/src/pack.rs`.
fn read(file: &'static [u8]) -> Shape {
    let mut file = Bytes(file);
    assert_eq!(&file.take(), b"TREE");
    let (limbs, clusters) = (file.count(), file.count());
    let (height, base, wide) = (file.number(), file.number(), file.number());
    Shape {
        height,
        base,
        wide,
        limbs: (0..limbs)
            .map(|_| {
                let parent = file.count();
                let [order, a, b, _] = file.take();
                Limb {
                    parent,
                    order,
                    from: file.place(),
                    to: file.place(),
                    radius: [a, b].map(|r| (r as f32 / 255.).powi(2)),
                }
            })
            .collect(),
        clusters: (0..clusters)
            .map(|_| {
                let limb = file.count();
                let at = file.place();
                let out = file.take::<3>().map(|v| v as i8 as f32);
                let long = out.iter().map(|v| v * v).sum::<f32>().sqrt();
                Cluster {
                    limb,
                    at,
                    out: out.map(|v| v / long),
                    size: file.take::<1>()[0] as f32 / 127.5,
                }
            })
            .collect(),
    }
}

impl Shape {
    /// The stored shape for a tree: of its species, of the age whose height is
    /// nearest, and one of two by the seed.
    pub fn of(tree: &Tree, seed: u32) -> &'static Shape {
        static READ: OnceLock<Vec<[Shape; 6]>> = OnceLock::new();
        let all = READ.get_or_init(|| BAKED.iter().map(|b| b.1.map(read)).collect());
        let kind = BAKED
            .iter()
            .position(|b| b.0 == tree.kind.shape)
            .unwrap_or_else(|| panic!("no shape is called {}", tree.kind.shape));
        let of_kind = &all[kind];
        let off = |age: &usize| (of_kind[2 * age].height / tree.height as f32).ln().abs();
        let age = (0..3)
            .min_by(|a, b| off(a).total_cmp(&off(b)))
            .expect("three ages");
        &of_kind[2 * age + (super::stand::dice(seed, 0) * 2.) as usize]
    }
}
