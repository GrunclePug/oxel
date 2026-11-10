//! The global grid's cache file: a header, then every field as little-endian
//! arrays. Written to a temporary file and renamed into place.

use std::path::Path;

use crate::chunk::Fnv;
use crate::{Biome, CellKind, GENERATOR_VERSION, Lake, Recipe, TerrainError, World};

const MAGIC: &[u8; 8] = b"OXTERRA\0";

/// Cache key: the canonical recipe text and the generator version.
pub(crate) fn key(r: &Recipe) -> u64 {
    let mut h = Fnv::new();
    h.bytes(&GENERATOR_VERSION.to_le_bytes());
    h.bytes(r.canonical().as_bytes());
    h.0
}

fn u32s(out: &mut Vec<u8>, v: &[u32]) {
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
}

fn f32s(out: &mut Vec<u8>, v: &[f32]) {
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
}

/// Appends the world's fields (not the header) to `out`.
pub(crate) fn encode(w: &World, out: &mut Vec<u8>) {
    out.extend_from_slice(&crate::flow::u(w.n).to_le_bytes());
    out.extend_from_slice(&crate::flow::u(w.lakes.len()).to_le_bytes());
    for l in &w.lakes {
        out.extend_from_slice(&l.level.to_le_bytes());
        out.extend_from_slice(&l.outlet.to_le_bytes());
        out.extend_from_slice(&l.cells.to_le_bytes());
    }
    f32s(out, &w.height);
    out.extend(w.kind.iter().map(|&k| k as u8));
    u32s(out, &w.lake);
    u32s(out, &w.receiver);
    f32s(out, &w.flow_km2);
    f32s(out, &w.river_width);
    f32s(out, &w.river_depth);
    f32s(out, &w.temperature);
    f32s(out, &w.moisture);
    out.extend(w.biome.iter().map(|&b| b as u8));
    f32s(out, &w.lava);
}

pub(crate) fn save(w: &World, path: &Path) -> Result<(), TerrainError> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&key(&w.recipe).to_le_bytes());
    encode(w, &mut out);
    let io = |source| TerrainError::Io {
        path: path.to_path_buf(),
        source,
    };
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &out).map_err(io)?;
    std::fs::rename(&tmp, path).map_err(io)
}

struct Reader<'a> {
    b: &'a [u8],
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        if self.b.len() < n {
            return None;
        }
        let (a, rest) = self.b.split_at(n);
        self.b = rest;
        Some(a)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u32s(&mut self, n: usize) -> Option<Vec<u32>> {
        (0..n).map(|_| self.u32()).collect()
    }
    fn f32s(&mut self, n: usize) -> Option<Vec<f32>> {
        (0..n).map(|_| self.f32()).collect()
    }
    fn bytes(&mut self, n: usize) -> Option<Vec<u8>> {
        Some(self.take(n)?.to_vec())
    }
}

fn kind(b: u8) -> Option<CellKind> {
    Some(match b {
        0 => CellKind::Land,
        1 => CellKind::Ocean,
        2 => CellKind::Lake,
        _ => return None,
    })
}

fn biome(b: u8) -> Option<Biome> {
    use Biome::*;
    [
        Ocean, Lake, Beach, Grassland, Steppe, Forest, Wetland, Alpine, Snow, Volcanic,
    ]
    .get(usize::from(b))
    .copied()
}

pub(crate) fn load(path: &Path, r: &Recipe, threads: usize) -> Result<World, TerrainError> {
    let data = std::fs::read(path).map_err(|source| TerrainError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    decode(&data, r)
        .map(|mut w| {
            w.derive(threads);
            w
        })
        .ok_or_else(|| TerrainError::BadCache(path.to_path_buf()))
}

fn decode(data: &[u8], r: &Recipe) -> Option<World> {
    let mut rd = Reader { b: data };
    if rd.take(8)? != MAGIC || u64::from_le_bytes(rd.take(8)?.try_into().ok()?) != key(r) {
        return None;
    }
    let n = rd.u32()? as usize;
    if n != r.cells() {
        return None;
    }
    let len = n * n;
    let lakes = (0..rd.u32()?)
        .map(|_| {
            Some(Lake {
                level: rd.f32()?,
                outlet: rd.u32()?,
                cells: rd.u32()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let height = rd.f32s(len)?;
    let kinds = rd
        .bytes(len)?
        .into_iter()
        .map(kind)
        .collect::<Option<Vec<_>>>()?;
    let lake = rd.u32s(len)?;
    let receiver = rd.u32s(len)?;
    let flow_km2 = rd.f32s(len)?;
    let river_width = rd.f32s(len)?;
    let river_depth = rd.f32s(len)?;
    let temperature = rd.f32s(len)?;
    let moisture = rd.f32s(len)?;
    let biomes = rd
        .bytes(len)?
        .into_iter()
        .map(biome)
        .collect::<Option<Vec<_>>>()?;
    let lava = rd.f32s(len)?;
    if !rd.b.is_empty()
        || receiver.iter().any(|&v| v as usize >= len)
        || lake.iter().any(|&v| v as usize > lakes.len())
    {
        return None;
    }
    Some(World {
        recipe: r.clone(),
        n,
        cell: r.cell_m,
        half: r.size_m / 2.0,
        height,
        kind: kinds,
        lake,
        lakes,
        receiver,
        flow_km2,
        river_width,
        river_depth,
        temperature,
        moisture,
        biome: biomes,
        lava,
        derived: crate::chunk::Derived::default(),
    })
}
