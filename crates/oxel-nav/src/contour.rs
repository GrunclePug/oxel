//! Region outlines traced on the compact heightfield and simplified.

use crate::Config;
use crate::compact::{BORDER_REG, Compact, DX, DZ};

const REG_MASK: i32 = 0xffff;
const AREA_BORDER: i32 = 0x2_0000;

/// One region's simplified outline; vertices are `(x, y, z, r)` in cells,
/// relative to the tile corner, where `r` holds the region across the
/// edge starting at the vertex (0 for a wall) and `AREA_BORDER`.
pub(crate) struct Contour {
    pub verts: Vec<[i32; 4]>,
    pub reg: u16,
    pub area: u8,
}

pub(crate) fn build(chf: &Compact, cfg: &Config) -> Vec<Contour> {
    let max_error = cfg.edge_max_error;
    let max_len = (cfg.edge_max_len / cfg.cell_size) as i32;
    let mut flags = vec![0u8; chf.spans.len()];
    for z in 0..chf.depth {
        for x in 0..chf.width {
            let (first, count) = chf.cells[(x + z * chf.width) as usize];
            let span = first as usize..(first + count) as usize;
            for (i, r) in span.clone().zip(chf.regs[span].iter().copied()) {
                if r == 0 || r & BORDER_REG != 0 {
                    continue;
                }
                let mut same = 0u8;
                for dir in 0..4 {
                    let o = chf.nb(x, z, i, dir).map_or(0, |a| chf.regs[a]);
                    if o == r {
                        same |= 1 << dir;
                    }
                }
                flags[i] = same ^ 0xf;
            }
        }
    }
    let mut out = Vec::new();
    for z in 0..chf.depth {
        for x in 0..chf.width {
            let (first, count) = chf.cells[(x + z * chf.width) as usize];
            for i in first as usize..(first + count) as usize {
                if flags[i] == 0 || flags[i] == 0xf {
                    flags[i] = 0;
                    continue;
                }
                let reg = chf.regs[i];
                if reg == 0 || reg & BORDER_REG != 0 {
                    continue;
                }
                let raw = walk(x, z, i, chf, &mut flags);
                let mut verts = simplify(&raw, max_error, max_len);
                remove_degenerate(&mut verts);
                if verts.len() >= 3 {
                    for v in &mut verts {
                        v[0] -= chf.border;
                        v[2] -= chf.border;
                    }
                    out.push(Contour {
                        verts,
                        reg,
                        area: chf.areas[i],
                    });
                }
            }
        }
    }
    out
}

fn walk(mut x: i32, mut z: i32, mut i: usize, chf: &Compact, flags: &mut [u8]) -> Vec<[i32; 4]> {
    let mut dir = 0;
    while flags[i] & (1 << dir) == 0 {
        dir += 1;
    }
    let (start_dir, start_i) = (dir, i);
    let area = chf.areas[i];
    let mut out = Vec::new();
    for _ in 0..100_000 {
        if flags[i] & (1 << dir) != 0 {
            let py = corner_height(x, z, i, dir, chf);
            let (mut px, mut pz) = (x, z);
            match dir {
                0 => pz += 1,
                1 => {
                    px += 1;
                    pz += 1;
                }
                2 => px += 1,
                _ => {}
            }
            let mut r = 0;
            if let Some(a) = chf.nb(x, z, i, dir) {
                r = i32::from(chf.regs[a]);
                if chf.areas[a] != area {
                    r |= AREA_BORDER;
                }
            }
            out.push([px, py, pz, r]);
            flags[i] &= !(1 << dir);
            dir = (dir + 1) & 3;
        } else {
            let Some(ni) = chf.nb(x, z, i, dir) else {
                break;
            };
            x += DX[dir];
            z += DZ[dir];
            i = ni;
            dir = (dir + 3) & 3;
        }
        if i == start_i && dir == start_dir {
            break;
        }
    }
    out
}

/// Height of the corner at the start of edge `dir`: the highest of the
/// up to four spans around it.
fn corner_height(x: i32, z: i32, i: usize, dir: usize, chf: &Compact) -> i32 {
    let mut ch = i32::from(chf.spans[i].y);
    let dirp = (dir + 1) & 3;
    if let Some(a) = chf.nb(x, z, i, dir) {
        ch = ch.max(i32::from(chf.spans[a].y));
        if let Some(b) = chf.nb(x + DX[dir], z + DZ[dir], a, dirp) {
            ch = ch.max(i32::from(chf.spans[b].y));
        }
    }
    if let Some(a) = chf.nb(x, z, i, dirp) {
        ch = ch.max(i32::from(chf.spans[a].y));
        if let Some(b) = chf.nb(x + DX[dirp], z + DZ[dirp], a, dir) {
            ch = ch.max(i32::from(chf.spans[b].y));
        }
    }
    ch
}

fn lex_after(ax: i32, az: i32, bx: i32, bz: i32) -> bool {
    bx > ax || (bx == ax && bz > az)
}

/// Douglas-Peucker on wall and area edges, keeping every vertex where the
/// neighbouring region changes, then splitting long wall edges.
fn simplify(raw: &[[i32; 4]], max_error: f32, max_len: i32) -> Vec<[i32; 4]> {
    let pn = raw.len();
    if pn == 0 {
        return Vec::new();
    }
    let mut s: Vec<[i32; 4]> = Vec::new();
    if raw.iter().any(|p| p[3] & REG_MASK != 0) {
        for i in 0..pn {
            let ii = (i + 1) % pn;
            let diff_reg = raw[i][3] & REG_MASK != raw[ii][3] & REG_MASK;
            let area_border = raw[i][3] & AREA_BORDER != raw[ii][3] & AREA_BORDER;
            if diff_reg || area_border {
                s.push([raw[i][0], raw[i][1], raw[i][2], i as i32]);
            }
        }
    }
    if s.is_empty() {
        let (mut ll, mut ur) = (0, 0);
        for i in 0..pn {
            let (x, z) = (raw[i][0], raw[i][2]);
            if x < raw[ll][0] || (x == raw[ll][0] && z < raw[ll][2]) {
                ll = i;
            }
            if x > raw[ur][0] || (x == raw[ur][0] && z > raw[ur][2]) {
                ur = i;
            }
        }
        s.push([raw[ll][0], raw[ll][1], raw[ll][2], ll as i32]);
        s.push([raw[ur][0], raw[ur][1], raw[ur][2], ur as i32]);
    }
    let pni = pn as i32;
    let mut i = 0;
    while i < s.len() {
        let ii = (i + 1) % s.len();
        let (mut ax, mut az, ai) = (s[i][0], s[i][2], s[i][3]);
        let (mut bx, mut bz, bi) = (s[ii][0], s[ii][2], s[ii][3]);
        let mut maxd = 0.0f32;
        let mut maxi = -1;
        let (cinc, mut ci, endi) = if lex_after(ax, az, bx, bz) {
            (1, (ai + 1) % pni, bi)
        } else {
            std::mem::swap(&mut ax, &mut bx);
            std::mem::swap(&mut az, &mut bz);
            (pni - 1, (bi + pni - 1) % pni, ai)
        };
        let r = raw[ci as usize][3];
        if r & REG_MASK == 0 || r & AREA_BORDER != 0 {
            while ci != endi {
                let p = raw[ci as usize];
                let d = dist_pt_seg2(p[0], p[2], ax, az, bx, bz);
                if d > maxd {
                    maxd = d;
                    maxi = ci;
                }
                ci = (ci + cinc) % pni;
            }
        }
        if maxi != -1 && maxd > max_error * max_error {
            let p = raw[maxi as usize];
            s.insert(i + 1, [p[0], p[1], p[2], maxi]);
        } else {
            i += 1;
        }
    }
    if max_len > 0 {
        let mut i = 0;
        while i < s.len() {
            let ii = (i + 1) % s.len();
            let (ax, az, ai) = (s[i][0], s[i][2], s[i][3]);
            let (bx, bz, bi) = (s[ii][0], s[ii][2], s[ii][3]);
            let mut maxi = -1;
            let r = raw[((ai + 1) % pni) as usize][3];
            if r & REG_MASK == 0 || r & AREA_BORDER != 0 {
                let (dx, dz) = (bx - ax, bz - az);
                if dx * dx + dz * dz > max_len * max_len {
                    let n = if bi < ai { bi + pni - ai } else { bi - ai };
                    if n > 1 {
                        maxi = if lex_after(ax, az, bx, bz) {
                            (ai + n / 2) % pni
                        } else {
                            (ai + (n + 1) / 2) % pni
                        };
                    }
                }
            }
            if maxi != -1 {
                let p = raw[maxi as usize];
                s.insert(i + 1, [p[0], p[1], p[2], maxi]);
            } else {
                i += 1;
            }
        }
    }
    for p in &mut s {
        let ai = ((p[3] + 1) % pni) as usize;
        p[3] = raw[ai][3] & (REG_MASK | AREA_BORDER);
    }
    s
}

fn dist_pt_seg2(x: i32, z: i32, px: i32, pz: i32, qx: i32, qz: i32) -> f32 {
    let (pqx, pqz) = ((qx - px) as f32, (qz - pz) as f32);
    let (dx, dz) = ((x - px) as f32, (z - pz) as f32);
    let d = pqx * pqx + pqz * pqz;
    let mut t = pqx * dx + pqz * dz;
    if d > 0.0 {
        t /= d;
    }
    let t = t.clamp(0.0, 1.0);
    let ex = px as f32 + t * pqx - x as f32;
    let ez = pz as f32 + t * pqz - z as f32;
    ex * ex + ez * ez
}

fn remove_degenerate(s: &mut Vec<[i32; 4]>) {
    let mut i = 0;
    while i < s.len() && s.len() > 1 {
        let ni = (i + 1) % s.len();
        if s[i][0] == s[ni][0] && s[i][2] == s[ni][2] {
            s.remove(i);
        } else {
            i += 1;
        }
    }
}
