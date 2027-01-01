//! Portable coat state between ticks and across saves.
//!
//! Every field of [`Coat`] and [`Tile`] is accounted for explicitly: matter by
//! material, paste packing, thermal sear marks and pending airborne doses are
//! saved bit-for-bit; derived thickness, sleep caches and ground-dip masks are
//! rebuilt from the surface on load.
use super::*;
use oxel_systems::state::{self, invalid};
use serde::{Deserialize, Serialize};
use std::io;

const VERSION: u16 = 1;

#[derive(Serialize, Deserialize)]
struct SavedTile {
    place: u32,
    /// Sparse `(stuff, texel, packed_u32)` for every non-zero heap entry.
    heaps: Vec<(u8, u8, u32)>,
    /// Sparse `(texel, paste_share_u8)` for every non-zero paste share.
    set: Vec<(u8, u8)>,
    /// Sparse `(texel, sear_f32)` for every non-zero thermal mark.
    sear: Vec<(u8, f32)>,
    loose: u64,
    celsius: f32,
    since: f32,
    waits: f32,
    idle: f32,
    pace: f32,
    sunk: f32,
    revision: u64,
}

#[derive(Serialize, Deserialize)]
struct SavedCoat {
    tiles: Vec<SavedTile>,
    /// Sparse `(group_index, dose)` for groups with pending airborne doses.
    doses: Vec<(u32, Dose)>,
    lays: usize,
    tick: u32,
    celsius: f32,
    dried: u64,
    revision: u64,
    turns: u32,
    slept: f32,
}

fn capture_tile(tile: &Tile) -> SavedTile {
    // Exhaustive on purpose: every Tile field is either saved exact or rebuilt on decode.
    let Tile {
        place,
        heaps,
        set,
        sear,
        celsius,
        since,
        waits,
        idle,
        pace,
        sunk,
        loose,
        revision,
        // Derived from heaps/set/celsius and rebuilt by Coat::refresh on decode.
        states: _,
        load: _,
        stale: _,
        warmer: _,
        weighed: _,
        mobile: _,
        running: _,
        drops: _,
        detachable: _,
        spun: _,
        beaded: _,
        occupied: _,
        deepest: _,
        washable: _,
        ice: _,
        seared: _,
        clods: _,
        lighter: _,
        since_revision: _,
        changed: _,
        prev_since_revision: _,
        prev_changed: _,
        emptier: _,
        // Sleep cache and post-sleep dirty mask; rebuilt on next step.
        still: _,
        doubts: _,
    } = tile;
    let mut sparse_heaps = Vec::new();
    for (k, row) in heaps.iter().enumerate() {
        for (i, &h) in row.iter().enumerate() {
            if h != 0 {
                sparse_heaps.push((k as u8, i as u8, h));
            }
        }
    }
    let sparse_set = set
        .iter()
        .enumerate()
        .filter_map(|(i, &s)| (s != 0).then_some((i as u8, s)))
        .collect();
    let sparse_sear = sear
        .iter()
        .enumerate()
        .filter_map(|(i, &s)| (s > 0.).then_some((i as u8, s)))
        .collect();
    SavedTile {
        place: *place,
        heaps: sparse_heaps,
        set: sparse_set,
        sear: sparse_sear,
        loose: *loose,
        celsius: *celsius,
        since: *since,
        waits: *waits,
        idle: *idle,
        pace: *pace,
        sunk: *sunk,
        revision: *revision,
    }
}

fn capture(coat: &Coat) -> SavedCoat {
    let settled;
    let coat = if coat.slept > 0. && coat.calm.is_some() {
        let mut copy = coat.clone();
        copy.wake_calm();
        settled = copy;
        &settled
    } else {
        coat
    };
    // Exhaustive on purpose: every Coat field is either saved exact or rebuilt on decode.
    let Coat {
        tiles,
        doses,
        lays,
        tick,
        celsius,
        dried,
        revision,
        turns,
        slept,
        // Supplied by the owning shape/cut and tuned by the world on load.
        surface: _,
        base: _,
        habits: _,
        heater: _,
        shelter: _,
        rolling: _,
        // Derived from tiles and rebuilt immediately by Coat::refresh on decode.
        of: _,
        relief: _,
        // Contact, dip cache, sleep cache and per-tick scratch; rebuilt on next dip/step.
        swept_revision: _,
        dips: _,
        floor: _,
        dipped: _,
        dipped_at: _,
        dipped_drift: _,
        dipped_age: _,
        any_ground: _,
        any_water: _,
        submerged: _,
        splat_buf: _,
        cached_load: _,
        rests: _,
        moves: _,
        departures: _,
        last_motion: _,
        // Without it the first step looks at every side anew.
        lit: _,
        calm: _,
        going: _,
        stats: _,
    } = coat;
    let saved_tiles: Vec<SavedTile> = tiles.iter().map(capture_tile).collect();
    let saved_doses = doses
        .iter()
        .enumerate()
        .filter(|(_, d)| d.steps.iter().any(|&s| s > 0))
        .map(|(g, &d)| (g as u32, d))
        .collect();
    SavedCoat {
        tiles: saved_tiles,
        doses: saved_doses,
        lays: *lays,
        tick: *tick,
        celsius: *celsius,
        dried: *dried,
        revision: *revision,
        turns: *turns,
        slept: *slept,
    }
}

/// Encode a coat's matter, wetness, soot, thermal sear marks and pending doses.
pub fn encode(coat: &Coat) -> io::Result<Vec<u8>> {
    state::encode(*b"COAT", VERSION, &capture(coat))
}

/// Decode a saved coat onto `surface` and `base`, rebuilding derived thickness and states.
pub fn decode(bytes: &[u8], surface: Arc<Surface>, base: Base) -> io::Result<Coat> {
    let saved: SavedCoat = state::decode(*b"COAT", VERSION, bytes)?;
    if !saved.celsius.is_finite() || !saved.slept.is_finite() || saved.slept < 0. {
        return Err(invalid("non-finite coat state"));
    }
    let tile_count = surface.tiles();
    let mut coat = Coat::new(surface, base);
    coat.tick = saved.tick;
    coat.celsius = saved.celsius;
    coat.dried = saved.dried;
    coat.revision = saved.revision;
    coat.turns = saved.turns;
    coat.slept = saved.slept;
    coat.lays = saved.lays;
    let mut tile_revs = Vec::with_capacity(saved.tiles.len());
    for st in saved.tiles {
        let place = st.place as usize;
        if place >= tile_count || coat.of[place] != NONE {
            return Err(invalid("invalid or duplicate coat tile"));
        }
        if !st.celsius.is_finite()
            || !st.since.is_finite()
            || st.since < 0.
            || !(st.waits.is_finite() || (st.waits.is_infinite() && st.waits.is_sign_positive()))
            || st.waits < 0.
            || !st.idle.is_finite()
            || st.idle < 0.
            || !st.pace.is_finite()
            || !st.sunk.is_finite()
        {
            return Err(invalid("non-finite coat tile state"));
        }
        let mut tile = Tile::new(st.place, st.celsius);
        for (k, i, h) in st.heaps {
            if usize::from(k) >= STUFFS || usize::from(i) >= TEXELS {
                return Err(invalid("invalid coat heap index"));
            }
            tile.heaps[usize::from(k)][usize::from(i)] = h;
            if weight(h) > 0 {
                if usize::from(k) == Stuff::Ice as usize {
                    tile.ice |= 1 << i;
                } else if matches!(k, 0..=4 | 7) {
                    tile.washable |= 1 << i;
                }
            }
        }
        for (i, s) in st.set {
            if usize::from(i) >= TEXELS {
                return Err(invalid("invalid coat paste index"));
            }
            tile.set[usize::from(i)] = s;
        }
        for (i, s) in st.sear {
            if usize::from(i) >= TEXELS || !s.is_finite() || !(0. ..=1.).contains(&s) {
                return Err(invalid("invalid coat sear entry"));
            }
            tile.sear[usize::from(i)] = s;
            if s > 0. {
                tile.seared |= 1 << i;
            }
        }
        tile.loose = st.loose;
        tile.since = st.since;
        tile.waits = st.waits;
        tile.idle = st.idle;
        tile.pace = st.pace;
        tile.sunk = st.sunk;
        tile_revs.push(st.revision);
        tile.stale = u64::MAX;
        tile.warmer = true;
        tile.lighter = u64::MAX;
        tile.emptier = false;
        let idx = coat.tiles.len() as u32;
        coat.of[place] = idx;
        coat.tiles.push(tile);
        coat.relief.push(Relief::default());
    }
    if !saved.doses.is_empty() {
        let groups = coat.surface.groups.len();
        coat.doses = vec![Dose::default(); groups];
        for (g, dose) in saved.doses {
            if g as usize >= groups {
                return Err(invalid("invalid coat dose group"));
            }
            coat.doses[g as usize] = dose;
        }
        coat.lays = saved.lays % groups.max(1);
    }
    coat.refresh();
    // Preserve exact saved revisions rather than advancing them during cache rebuild.
    coat.revision = saved.revision;
    for (tile, rev) in coat.tiles.iter_mut().zip(tile_revs) {
        tile.revision = rev;
    }
    Ok(coat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Puff, settle, shapes::Mesh};

    #[test]
    fn coat_save_preserves_matter_wetness_soot_sear_and_doses_exactly() -> io::Result<()> {
        let mesh = Mesh::drum(0.44, 0.34, 0.05);
        let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.04));
        let mut coat = Coat::new(surface.clone(), Base::RUBBER);
        coat.spread(Stuff::Mud, 4.2, 0.6, |p| p[1] > 0.);
        coat.spread(Stuff::Water, 1.4, 1., |p| p[1] > 0.);
        coat.spread(Stuff::Snow, 2.0, 0.4, |p| p[1] < 0.);
        coat.spread(Stuff::Soot, 0.08, 0.5, |p| p[0] > 0.);
        coat.sear(|p, _| if p[2] > 0. { 1500. } else { 0. }, 120.);
        let mut kg = [0.; STUFFS];
        kg[Stuff::Dirt as usize] = 0.01;
        settle(
            &mut coat,
            &Motion::default(),
            &Puff {
                at: [0., 0.5, 0.],
                sigma: 1.,
                wind: [0.; 3],
                kg,
            },
            [0.2, 0.2, 0.2],
        );

        let before_by_stuff = coat.by_stuff();
        let before_load = coat.load();
        let before_sear: Vec<f32> = (0..surface.spots.len())
            .map(|i| coat.sear_at(i as u32))
            .collect();
        let bytes = encode(&coat)?;
        let mut restored = decode(&bytes, surface.clone(), Base::RUBBER)?;
        assert_eq!(restored.by_stuff(), before_by_stuff);
        assert_eq!(restored.load(), before_load);
        let after_sear: Vec<f32> = (0..surface.spots.len())
            .map(|i| restored.sear_at(i as u32))
            .collect();
        assert_eq!(after_sear, before_sear);
        assert_eq!(encode(&restored)?, bytes);

        // Corrupt tile index must be rejected cleanly.
        let mut bad = capture(&coat);
        bad.tiles[0].place = surface.tiles() as u32 + 5;
        let bad_bytes = state::encode(*b"COAT", VERSION, &bad)?;
        assert!(decode(&bad_bytes, surface, Base::RUBBER).is_err());
        Ok(())
    }
}
