//! The files. Little endian: "TREE", limbs and clusters (u16 each), height
//! (m), foot of the crown and crown radius (heights) as f32, then 18 bytes a limb and 12 a
//! cluster. `crates/terrain-plants/src/shape/file.rs` reads them.
use crate::{V3, wood::Shape};

/// Positions run from -4 to 4 crown radii or heights.
fn place(out: &mut Vec<u8>, p: V3) {
    for v in p {
        out.extend(((v.clamp(-3.99, 3.99) * 8192.).round() as i16).to_le_bytes())
    }
}
pub fn pack(s: &Shape) -> Vec<u8> {
    let mut out = b"TREE".to_vec();
    out.extend((s.limbs.len() as u16).to_le_bytes());
    out.extend((s.clusters.len() as u16).to_le_bytes());
    out.extend((s.height as f32).to_le_bytes());
    out.extend((s.base as f32).to_le_bytes());
    out.extend(((s.radius / s.height) as f32).to_le_bytes());
    for l in &s.limbs {
        out.extend((l.parent as u16).to_le_bytes());
        out.push(l.order);
        // Square roots, so that thin wood keeps its digits.
        for r in l.radius {
            out.push((r.clamp(0., 1.).sqrt() * 255.).round() as u8)
        }
        out.push(0);
        place(&mut out, l.from);
        place(&mut out, l.to);
    }
    for c in &s.clusters {
        out.extend((c.limb as u16).to_le_bytes());
        place(&mut out, c.at);
        out.extend(c.out.map(|v| (v * 127.).round() as i8 as u8));
        out.push((c.size.clamp(0., 2.) * 127.5).round() as u8);
    }
    out
}
