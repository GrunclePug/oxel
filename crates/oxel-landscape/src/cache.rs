//! The global grid's cache file: a header, then every field as little-endian
//! arrays. Written to a temporary file and renamed into place.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::road::{Bridge, Road, RoadKind};
use crate::settlement::Site;
use crate::surface::Fnv;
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

fn encode_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&crate::flow::u(s.len()).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn encode_bridge(out: &mut Vec<u8>, b: &Bridge) {
    out.extend_from_slice(&b.from.0.to_le_bytes());
    out.extend_from_slice(&b.from.1.to_le_bytes());
    out.extend_from_slice(&b.to.0.to_le_bytes());
    out.extend_from_slice(&b.to.1.to_le_bytes());
    out.extend_from_slice(&b.deck_height.to_le_bytes());
    out.extend_from_slice(&b.length_m.to_le_bytes());
    out.extend_from_slice(&b.width_m.to_le_bytes());
    out.extend_from_slice(&b.road.to_le_bytes());
    out.extend_from_slice(&b.first.to_le_bytes());
    out.extend_from_slice(&b.last.to_le_bytes());
}

/// Appends the world's fields (not the header) to `out`.
pub(crate) fn encode(w: &World, out: &mut Vec<u8>) {
    out.extend_from_slice(&crate::flow::u(w.nx).to_le_bytes());
    out.extend_from_slice(&crate::flow::u(w.nz).to_le_bytes());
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

    // Sites:
    out.extend_from_slice(&crate::flow::u(w.sites.len()).to_le_bytes());
    for s in &w.sites {
        encode_str(out, &s.name);
        encode_str(out, &s.kind);
        out.extend_from_slice(&s.centre.0.to_le_bytes());
        out.extend_from_slice(&s.centre.1.to_le_bytes());
        out.extend_from_slice(&s.platform_height.to_le_bytes());
        out.extend_from_slice(&s.platform_gradient.0.to_le_bytes());
        out.extend_from_slice(&s.platform_gradient.1.to_le_bytes());
        out.extend_from_slice(&s.radius_m.to_le_bytes());
        out.extend_from_slice(&s.blend_m.to_le_bytes());
        out.extend_from_slice(&s.tier.to_le_bytes());
        out.extend_from_slice(&s.max_slope.to_le_bytes());
        out.extend_from_slice(&crate::flow::u(s.footprint.len()).to_le_bytes());
        for p in &s.footprint {
            out.extend_from_slice(&p.0.to_le_bytes());
            out.extend_from_slice(&p.1.to_le_bytes());
        }
    }

    // Roads:
    out.extend_from_slice(&crate::flow::u(w.roads.len()).to_le_bytes());
    for rd in &w.roads {
        out.push(rd.kind as u8);
        out.extend_from_slice(&rd.width_m.to_le_bytes());
        out.extend_from_slice(&rd.verge_m.to_le_bytes());
        out.extend_from_slice(&crate::flow::u(rd.points.len()).to_le_bytes());
        for pt in &rd.points {
            out.extend_from_slice(&pt[0].to_le_bytes());
            out.extend_from_slice(&pt[1].to_le_bytes());
            out.extend_from_slice(&pt[2].to_le_bytes());
        }
        out.extend_from_slice(&crate::flow::u(rd.bridges.len()).to_le_bytes());
        for b in &rd.bridges {
            encode_bridge(out, b);
        }
    }

    // Bridges:
    out.extend_from_slice(&crate::flow::u(w.bridges.len()).to_le_bytes());
    for b in &w.bridges {
        encode_bridge(out, b);
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn temp_path(path: &Path) -> PathBuf {
    let pid = std::process::id();
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("cache");
    let tmp_name = format!(".{file_name}.{pid}.{n}.tmp");
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    }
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
    let tmp = temp_path(path);
    if let Err(source) = std::fs::write(&tmp, &out) {
        let _ = std::fs::remove_file(&tmp);
        return Err(io(source));
    }
    if let Err(source) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(io(source));
    }
    Ok(())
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
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn f64(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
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
    fn string(&mut self) -> Option<String> {
        let len = self.u32()? as usize;
        std::str::from_utf8(self.take(len)?)
            .ok()
            .map(|s| s.to_string())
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
        Ocean, Lake, Beach, Grassland, Steppe, Forest, Wetland, Alpine, Snow, Volcanic, Desert,
        Badlands,
    ]
    .get(usize::from(b))
    .copied()
}

fn road_kind(b: u8) -> Option<RoadKind> {
    match b {
        0 => Some(RoadKind::Main),
        1 => Some(RoadKind::Path),
        _ => None,
    }
}

fn decode_bridge(rd: &mut Reader) -> Option<Bridge> {
    Some(Bridge {
        from: (rd.f64()?, rd.f64()?),
        to: (rd.f64()?, rd.f64()?),
        deck_height: rd.f64()?,
        length_m: rd.f64()?,
        width_m: rd.f64()?,
        road: rd.u32()?,
        first: rd.u32()?,
        last: rd.u32()?,
    })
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
    let nx = rd.u32()? as usize;
    let nz = rd.u32()? as usize;
    if nx != r.cells_x() || nz != r.cells_z() {
        return None;
    }
    let len = nx * nz;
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

    // Sites:
    let num_sites = rd.u32()? as usize;
    let mut sites = Vec::with_capacity(num_sites);
    for _ in 0..num_sites {
        let name = rd.string()?;
        let kind = rd.string()?;
        let centre = (rd.f64()?, rd.f64()?);
        let platform_height = rd.f64()?;
        let platform_gradient = (rd.f64()?, rd.f64()?);
        let radius_m = rd.f64()?;
        let blend_m = rd.f64()?;
        let tier = rd.u32()?;
        let max_slope = rd.f64()?;
        let num_poly = rd.u32()? as usize;
        let mut footprint = Vec::with_capacity(num_poly);
        for _ in 0..num_poly {
            footprint.push((rd.f64()?, rd.f64()?));
        }
        sites.push(Site {
            name,
            kind,
            centre,
            footprint,
            platform_height,
            platform_gradient,
            radius_m,
            blend_m,
            tier,
            max_slope,
        });
    }

    // Roads:
    let num_roads = rd.u32()? as usize;
    let mut roads = Vec::with_capacity(num_roads);
    for _ in 0..num_roads {
        let kind = road_kind(rd.u8()?)?;
        let width_m = rd.f64()?;
        let verge_m = rd.f64()?;
        let num_pts = rd.u32()? as usize;
        let mut points = Vec::with_capacity(num_pts);
        for _ in 0..num_pts {
            points.push([rd.f64()?, rd.f64()?, rd.f64()?]);
        }
        let num_br = rd.u32()? as usize;
        let mut bridges = Vec::with_capacity(num_br);
        for _ in 0..num_br {
            bridges.push(decode_bridge(&mut rd)?);
        }
        roads.push(Road {
            kind,
            width_m,
            verge_m,
            points,
            bridges,
        });
    }

    // Bridges:
    let num_bridges = rd.u32()? as usize;
    let mut bridges = Vec::with_capacity(num_bridges);
    for _ in 0..num_bridges {
        bridges.push(decode_bridge(&mut rd)?);
    }

    if !rd.b.is_empty()
        || receiver.iter().any(|&v| v as usize >= len)
        || lake.iter().any(|&v| v as usize > lakes.len())
    {
        return None;
    }
    Some(World {
        recipe: r.clone(),
        nx,
        nz,
        cell: r.cell_m,
        half_x: r.size_x() / 2.0,
        half_z: r.size_z() / 2.0,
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
        sites,
        roads,
        bridges,
        derived: crate::surface::Derived::default(),
    })
}
