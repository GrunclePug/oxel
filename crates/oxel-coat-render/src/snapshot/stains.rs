//! A distant coat stays on its own moving part. Sample in the part's axes,
//! independent of atlas layout. No mass is deposited back in the world.
use super::{CHUNK, Chunk, EMPTY, Snapshot, TEXELS, Tile, Tiles, put};
use oxel_coat::Surface;
use std::sync::Arc;

fn cell(surface: &Surface, at: [f32; 3], bins: [usize; 3]) -> usize {
    let mut index = 0;
    for (axis, n) in bins.into_iter().enumerate() {
        let span = (surface.high[axis] - surface.low[axis]).max(f32::EPSILON);
        let x = (at[axis] - surface.low[axis]) / span;
        index = index * n + ((x * n as f32) as usize).min(n - 1);
    }
    index
}

const LEVELS: u8 = 15;
const WET: usize = 4;
const SNOW: usize = 8;
const WATER: usize = 9;
const SOOT: usize = 10;
const ICE: usize = 11;

impl Snapshot {
    /// One byte per box. High nibble gives the dominant visible material
    /// and low nibble its mean coverage, weighted by actual surface area.
    pub fn stains(&self, surface: &Surface, bins: [usize; 3], out: &mut [u8]) {
        assert_eq!(bins.iter().product::<usize>(), out.len());
        out.fill(0);
        if self.0.chunks.is_empty() {
            return;
        }
        let mut sums = vec![([0_f32; ICE + 1], 0_f32); out.len()];
        for (i, spot) in surface.spots.iter().enumerate() {
            if spot.area <= 0. {
                continue;
            }
            let (colours, area) = &mut sums[cell(surface, spot.at, bins)];
            *area += spot.area;
            let Some(tile) = self.0.get(i / TEXELS) else {
                continue;
            };
            let [a, b, c] = tile
                .pixel(i % TEXELS)
                .map(|pixel| pixel.map(half::f16::to_f32));
            let start = if a[2] > 0.5 { WET } else { 0 };
            for (i, x) in b.into_iter().enumerate() {
                colours[start + i] += x * spot.area;
            }
            colours[SNOW] += a[3] * spot.area;
            colours[WATER] += a[1].min(1.) * spot.area;
            colours[SOOT] += c[2].max(c[3]) * spot.area;
            colours[ICE] += c[0].min(1.) * spot.area;
        }
        for (v, (colours, area)) in out.iter_mut().zip(sums) {
            if area <= 0. {
                continue;
            }
            let (kind, amount) = colours
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .expect("nonempty palette");
            let level = (amount / area * f32::from(LEVELS)).round() as u8;
            if level > 0 {
                *v = (kind as u8) << 4 | level.min(LEVELS);
            }
        }
    }

    /// Rebuild only the tiles with a visible mark. Unknown pigments are clear.
    pub fn from_stains(surface: &Surface, bins: [usize; 3], data: &[u8]) -> Self {
        assert_eq!(bins.iter().product::<usize>(), data.len());
        let mut tiles = Tiles::default();
        for (i, spot) in surface.spots.iter().enumerate() {
            if spot.area <= 0. {
                continue;
            }
            let n = data[cell(surface, spot.at, bins)];
            let level = n & LEVELS;
            if level == 0 {
                continue;
            }
            let kind = usize::from(n >> 4);
            let x = f32::from(level) / f32::from(LEVELS);
            let mut pixel = [[0_f32; 4]; 3];
            match kind {
                0..SNOW => {
                    pixel[0][0] = x * 1e-3;
                    pixel[0][2] = if kind >= WET { 1. } else { 0. };
                    pixel[1][kind % WET] = x;
                    pixel[2][1] = x;
                }
                SNOW => {
                    pixel[0][3] = x;
                    pixel[0][0] = x * 1e-2;
                }
                WATER => pixel[0][1] = x,
                SOOT => pixel[2][2] = x,
                ICE => pixel[2][0] = x,
                _ => continue,
            }
            if tiles.chunks.is_empty() {
                tiles
                    .chunks
                    .resize_with(surface.tiles().div_ceil(CHUNK), || None);
            }
            let place = i / TEXELS;
            let chunk = Arc::get_mut(
                tiles.chunks[place / CHUNK].get_or_insert_with(|| Arc::new(Chunk::default())),
            )
            .expect("unpublished chunk");
            let tile =
                chunk.tiles[place % CHUNK].get_or_insert_with(|| Arc::new(Tile::new(EMPTY.planes)));
            let tile = Arc::get_mut(tile).expect("unpublished tile");
            let pixel = pixel.map(|p| p.map(half::f16::from_f32));
            tile.lift = tile.lift.max(pixel[0][0].to_f32());
            chunk.lift = chunk.lift.max(tile.lift);
            tile.short &= kind == WATER;
            put(&mut tile.planes, i % TEXELS, pixel);
        }
        tiles.finish()
    }
}

#[test]
fn mud_stays_on_its_side_and_washes_off() {
    use oxel_coat::{Base, Coat, Stuff, shapes::Mesh};
    let mesh = Mesh::block([0.3; 3], 0.1);
    let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.03));
    let mut coat = Coat::new(surface.clone(), Base::PAINT);
    coat.spread(Stuff::Dirt, 8., 0.5, |s| s[0] < 0.);
    let mut stains = [0; 2];
    Snapshot::default()
        .next(&coat)
        .stains(&surface, [2, 1, 1], &mut stains);
    assert_ne!(stains[0], 0);
    assert_eq!(stains[1], 0);
    let other = Snapshot::from_stains(&surface, [2, 1, 1], &stains);
    let mut back = [0; 2];
    other.stains(&surface, [2, 1, 1], &mut back);
    assert_eq!(back, stains);
    assert!(
        Snapshot::from_stains(&surface, [2, 1, 1], &[0; 2])
            .0
            .chunks
            .is_empty()
    );
}
