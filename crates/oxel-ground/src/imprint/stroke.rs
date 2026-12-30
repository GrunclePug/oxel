//! The latest place where a moving contact met the surface. A connection
//! samples the ends at its own cadence. Only a guest's temporary picture
//! joins them. The real marks come from every contact of the solver.
use super::pattern::Mould;
use super::*;
use crate::{GroundCell, checkpoint::invalid};
use oxel_vehicle::build::Tyre;
use std::io;

// One casting per supported moving contact. A peer can send new sizes
// indefinitely, so evict old castings even if all contacts are in use.
const CASTINGS: usize = TRACKS;

// Preserve the centre to half a millimetre even on distant maps. The
// phase wraps after 16 turns, so a quick wheel can pass a whole turn
// between two observations without starting to roll backwards.
const PHASE: f64 = (1 << 12) as f64 / TAU;
const YAW: f64 = i16::MAX as f64 / PI;
// Wire units shared by the two directions. The full byte represents a
// strength of one, or an index into the subdivisions of a cell.
const FULL: f64 = u8::MAX as f64;
const SUBDIVISIONS: f64 = FULL + 1.;
const HALF_EXTENT: f64 = 1000. / 2.; // two millimetres per step
const RELIEF: f64 = 1000. / 0.25; // quarter millimetres
const SLIDE: f64 = (1 << 2) as f64; // two fractional bits
const SOFT: f64 = (1 << 4) as f64; // four fractional bits

oxel_systems::params! {
    /// Which contacts can be joined in a temporary picture.
    struct Replay {
        /// Slower contacts can go straight to their exact samples.
        speed: f64 = 0.05, "minimum speed" [0.0..=1.0, "m/s", 0.01];
        /// Start a fresh stroke after a gap this long.
        gap: f64 = 0.2, "time between samples" [0.01..=1.0, "s", 0.01];
        /// Ignore smaller changes of direction if the centre has not moved a millimetre.
        turn: f64 = 0.002, "minimum turn" [0.0..=0.1, "rad", 0.001];
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct ContactEnd {
    id: usize,
    at: f64,
    cell: Key,
    local: [u8; 2],
    yaw: i16,
    half: [u8; 2],
    amp: u8,
    radius: u16,
    phase: u16,
    width: u16,
    offset: i16,
    slide: [i16; 2],
    soft: [u8; 2],
    mark: u8,
    lip: u8,
    lug: u8,
    snow: bool,
    mould: Option<Mould>,
}

impl Imprints {
    /// A stationary or very short contact can go straight to exact texels.
    /// The choice depends on movement and patch size, never the actor.
    pub fn contact_ends(&self) -> impl Iterator<Item = ContactEnd> + '_ {
        Self::ends(&self.tracks)
    }

    pub(crate) fn observe(&mut self) {
        self.set_enabled(false);
        self.observing = Some(BTreeMap::new());
    }

    pub(crate) fn local_ends(&self) -> impl Iterator<Item = ContactEnd> + '_ {
        self.observing.iter().flat_map(Self::ends)
    }

    fn ends(tracks: &BTreeMap<usize, Track>) -> impl Iterator<Item = ContactEnd> + '_ {
        let limits = Replay::default();
        tracks.iter().filter_map(move |(&id, track)| {
            let t = track.way.last()?;
            if !t.shows()
                || t.speed < limits.speed
                || t.radius < 0.001
                || t.wide < 0.001
                || t.patch
                    .half
                    .iter()
                    .any(|h| !(0.001..(FULL + 0.5) / HALF_EXTENT).contains(h))
            {
                return None;
            }
            let centre = t.patch.centre;
            let [x, z] = t.patch.forward;
            Some(ContactEnd {
                id,
                at: t.at,
                cell: centre.cell,
                local: [0, 2].map(|i| (centre.local[i] * SUBDIVISIONS / CELL) as u8),
                yaw: (x.atan2(z) * YAW).round() as i16,
                half: t.patch.half.map(|m| (m * HALF_EXTENT).round() as u8),
                amp: (t.amp * FULL).round() as u8,
                radius: (t.radius * 1000.).round() as u16,
                phase: (t.angle * PHASE).round() as i64 as u16,
                width: (t.wide * 1000.).round() as u16,
                offset: (t.offset * 1000.).round() as i16,
                slide: t.slide.map(|n| (n * SLIDE).round() as i16),
                soft: t.soft.map(|n| (n * SOFT).round() as u8),
                mark: (t.mark * FULL).round() as u8,
                lip: (t.lip * RELIEF).round() as u8,
                lug: (t.lug * RELIEF).round() as u8,
                snow: t.snow,
                mould: track.pattern.as_ref().and_then(|p| p.source),
            })
        })
    }
}

impl ContactEnd {
    pub fn tile(self) -> Key {
        tile(self.cell)
    }

    pub fn time(self) -> f64 {
        self.at
    }

    fn touch(self) -> io::Result<Touch> {
        if !self.at.is_finite()
            || self.half.contains(&0)
            || self.radius == 0
            || self.width == 0
            || self.mould.is_some_and(|m| m.size_mm.contains(&0))
            || self
                .cell
                .iter()
                .any(|x| x.unsigned_abs() > i128::MAX as u128 / 2)
        {
            return Err(invalid("invalid contact endpoint"));
        }
        let [x, z] = self
            .local
            .map(|v| (f64::from(v) + 0.5) * CELL / SUBDIVISIONS);
        let (sin, cos) = (f64::from(self.yaw) / YAW).sin_cos();
        let centre = Location {
            cell: self.cell,
            local: [x, 0., z],
            ..Location::ZERO
        };
        Ok(Touch {
            at: self.at,
            speed: 0.,
            patch: Rect {
                centre,
                forward: [sin, cos],
                half: self.half.map(|n| f64::from(n) / HALF_EXTENT),
            },
            amp: f64::from(self.amp) / FULL,
            radius: f64::from(self.radius) * 0.001,
            angle: f64::from(self.phase) / PHASE,
            wide: f64::from(self.width) * 0.001,
            offset: f64::from(self.offset) * 0.001,
            slide: self.slide.map(|n| f64::from(n) / SLIDE),
            soft: self.soft.map(|n| f64::from(n) / SOFT),
            mark: f64::from(self.mark) / FULL,
            lip: f64::from(self.lip) / RELIEF,
            lug: f64::from(self.lug) / RELIEF,
            snow: self.snow,
        })
    }
}

#[derive(Default)]
struct Castings(Vec<Pattern>);

impl Castings {
    fn get(&mut self, key: Mould) -> &Pattern {
        if let Some(i) = self.0.iter().position(|p| p.source == Some(key)) {
            return &self.0[i];
        }
        if self.0.len() == CASTINGS {
            self.0.remove(0);
        }
        let (design, kind, mirror) = key.source;
        let [radius, width] = key.size_mm.map(|v| f64::from(v) * 0.001);
        let size = Tyre {
            design,
            radius,
            width,
            ..Default::default()
        };
        self.0
            .push(Pattern::new(&Tread::from_asset(kind, mirror, &size)));
        self.0.last().expect("a mounted casting")
    }
}

/// One short history per moving contact. Castings are shared between
/// contacts, and never sent as an image of a tyre.
#[derive(Default)]
pub struct Strokes {
    last: BTreeMap<usize, ContactEnd>,
    patterns: Castings,
    paint: Painting,
}

impl Strokes {
    /// Start at the received picture. A contact already visible there
    /// must not paint over the host's last sample.
    pub(super) fn start(&mut self, ends: &[ContactEnd]) {
        self.last.clear();
        self.last.extend(ends.iter().map(|&e| (e.id, e)));
    }

    pub fn replay(
        &mut self,
        reader: &mut PrintReader,
        ends: &[ContactEnd],
        pending: impl Fn(Key) -> bool,
    ) -> io::Result<()> {
        if ends.len() > TRACKS {
            return Err(invalid("too many contact endpoints"));
        }
        let limits = Replay::default();
        let mut current = BTreeMap::new();
        for &end in ends {
            let mut new = end.touch()?;
            if current.insert(end.id, end).is_some() {
                return Err(invalid("duplicate contact"));
            }
            let Some(previous) = self.last.get(&end.id).filter(|p| p.mould == end.mould) else {
                continue;
            };
            let old = previous.touch()?;
            let elapsed = new.at - old.at;
            let [distance, turn] = new.way_from(&old);
            if !(0. < elapsed && elapsed <= limits.gap)
                || turn >= 1.
                || distance > (0.1 + 100. * elapsed).min(REACH)
                || distance < 0.001 && turn < limits.turn
            {
                continue;
            }
            new.angle =
                old.angle + f64::from(end.phase.wrapping_sub(previous.phase) as i16) / PHASE;
            let rubber = end.mould.map(|key| self.patterns.get(key));
            roll(&mut self.paint, &[old, new], 0, false, rubber, false);
            let im = reader.edit();
            let next = im.revision + 1;
            im.paint_on(
                &self.paint,
                new.at,
                next,
                |key| {
                    if !pending(tile(key)) {
                        return None;
                    }
                    // Only the host material selects the displayed layer.
                    let mut cell = GroundCell::default();
                    if new.snow {
                        cell.env.snow_depth = 0.1;
                    }
                    Some(cell)
                },
                tread_on,
            );
            im.revision = im.revision.max(im.store.last);
        }
        self.last = current;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_vehicle::{TyreKind, build::TreadDesign};

    #[test]
    fn fitted_sizes_have_distinct_bounded_castings() {
        let mut cache = Castings::default();
        let key = |radius, width| Mould {
            source: (TreadDesign::Pickup, TyreKind::OffRoad, false),
            size_mm: [radius, width],
        };
        for k in [key(420, 300), key(410, 300), key(410, 303), key(420, 300)] {
            assert_eq!(cache.get(k).source, Some(k));
        }
        assert_eq!(cache.0.len(), 3);
        for i in 0..2 * CASTINGS {
            let k = key(450 + i as u16, 325);
            assert_eq!(cache.get(k).source, Some(k));
            assert!(cache.0.len() <= CASTINGS);
        }
        let first = key(420, 300);
        assert_eq!(cache.get(first).source, Some(first));
        assert_eq!(cache.0.len(), CASTINGS);
    }
}
