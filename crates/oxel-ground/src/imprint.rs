//! Fine, display-only record of what touched the ground: tread relief,
//! slip smears and body scrapes at 16 × 16 texels per cell. Nothing here
//! feeds back into forces, mass or cell heights. Heights are relative to
//! the smooth surface of the cell they lie in.
//!
//! A print belongs to the material it was pressed into, at its height there.
//! What comes on top buries it, digging brings it back, and whatever takes
//! the material away takes the print along. [`held`] has those laws, [`stamp`]
//! draws shapes that press, [`Imprints::roll`] what rolls, and [`store`] keeps
//! it all.
//!
//! A wheel draws its print with the edge of its patch. Each point keeps what the
//! tread did in the moment in which it left it, which [`way`] finds, so a print
//! does not know the steps of the world.
mod held;
mod pattern;
mod stamp;
mod store;
pub(crate) use store::MovingPrints;
#[cfg(feature = "store")]
pub use store::display::{LocalTracks, PrintReader, PrintTile};
#[cfg(feature = "store")]
mod stroke;
#[cfg(feature = "store")]
pub(crate) use store::packed::Saved;
#[cfg(feature = "store")]
pub use stroke::{ContactEnd, Strokes};
mod way;
use crate::{
    CELL, Location,
    atlas::{Atlas, Key, SIDE, tile},
    site::smooth,
};
use oxel_systems::ground::{Contact, Underside};
use oxel_vehicle::{self as rig, Rolling, Tread};
use pattern::Pattern;
use stamp::{Area, Levels, Places, Press, Pressed};
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};
use store::{CAPACITY, Store};
pub use store::{IMPRINT_TEXELS, ImprintPatch, Texel};
use way::{Over, Rect, Way};

const TEXEL: f64 = CELL / IMPRINT_TEXELS as f64;
/// Longest side of one print, metres. Keeps a mistaken contact from
/// painting the whole window.
const REACH: f64 = 8.;
/// Contacts of one tick.
const NOTES: usize = 2048;
/// Wheels remembered while off the ground.
const TRACKS: usize = 64;
/// Wheels of the pickup. Those of guests beside it count on from here.
const TRUCK: usize = 4;
/// Width of the squeezed-up lip beside a tyre, metres.
const LIP: f64 = 0.035;

#[derive(Clone)]
struct Note {
    contact: Contact,
    wheel: Rolling,
    centre: Location,
    /// Seconds since the tick began.
    at: f64,
    /// Hub to contact distance: the radius the rigid wheel rolls on.
    radius: f64,
    /// What presses, unless it is a wheel, and whether it has just come.
    shape: Option<(Underside, bool)>,
}

/// What a tyre does to the ground at one moment. On the way to the next one
/// all of it changes evenly.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
struct Touch {
    patch: Rect,
    /// Seconds of the world.
    at: f64,
    speed: f64,
    /// Share of the tread's relief that the ground takes.
    amp: f64,
    /// Radius that it rolls on and height of its lugs in metres, and the angle of
    /// the tread under its middle.
    radius: f64,
    lug: f64,
    angle: f64,
    /// Width of the tyre, over which its tread runs.
    wide: f64,
    /// Loaded part of the tread, from the centre towards +X on the axle.
    offset: f64,
    /// How far the tread slides over a point while it lies on it, across and
    /// along, and how soft the ground makes an edge. In cells of the tread.
    slide: [f64; 2],
    soft: [f64; 2],
    mark: f64,
    /// Height of the lip beside the tyre, metres.
    lip: f64,
    snow: bool,
}

impl Touch {
    /// Whether it leaves anything. A tyre that rolls over rock does not.
    fn shows(&self) -> bool {
        self.amp > 0. || self.lip > 0. || Texel::new(0., self.mark as f32) != Texel::default()
    }
    /// On the way to the next one, of which this is the share `u`.
    fn towards(&self, to: &Self, u: f64) -> Self {
        let mix = |a: f64, b: f64| a + u * (b - a);
        let both = |a: [f64; 2], b: [f64; 2]| [mix(a[0], b[0]), mix(a[1], b[1])];
        let near = if u < 0.5 { self } else { to };
        Self {
            patch: Rect {
                half: both(self.patch.half, to.patch.half),
                ..near.patch
            },
            at: mix(self.at, to.at),
            speed: mix(self.speed, to.speed),
            amp: mix(self.amp, to.amp),
            radius: mix(self.radius, to.radius),
            wide: near.wide,
            offset: mix(self.offset, to.offset),
            lug: near.lug,
            angle: mix(self.angle, to.angle),
            slide: both(self.slide, to.slide),
            soft: both(self.soft, to.soft),
            mark: mix(self.mark, to.mark),
            lip: mix(self.lip, to.lip),
            snow: near.snow,
        }
    }
    /// How far the wheel has gone since, in metres, and turned.
    fn way_from(&self, old: &Self) -> [f64; 2] {
        let [x, _, z] = self.patch.centre.relative_to(old.patch.centre);
        let ([a, b], [c, d]) = (self.patch.forward, old.patch.forward);
        [x.hypot(z), (a * d - b * c).atan2(a * c + b * d).abs()]
    }
    /// It is the same wheel, still on the ground, if nobody picked it up. Two
    /// contacts of one that stays are at most `longest` seconds apart.
    fn follows(&self, old: &Self, longest: f64, leap: f64) -> bool {
        let ([way, turn], seconds) = (self.way_from(old), self.at - old.at);
        seconds < longest && turn < 1. && way < leap + 2. * self.speed.max(old.speed) * seconds
    }
    /// Go on from there: the tread turns on, and does not jump back by a turn.
    fn roll_on(&mut self, old: &Self, tread_speed: f64) {
        let ahead = -tread_speed * (self.at - old.at) / self.radius;
        let off = self.angle - old.angle - ahead;
        self.angle = old.angle + ahead + off - TAU * (off / TAU).round();
    }
}

/// One wheel between flushes.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Track {
    /// Index in the notes of this tick before dropping old ones.
    last: Option<usize>,
    /// In time order after separating the shapes.
    notes: Vec<usize>,
    /// The last bit of its way, as long as its patch, until it lifts off. What lies
    /// under the end of it is not printed yet, unless it is `shown`.
    way: Vec<Touch>,
    shown: bool,
    /// The last mounted tread. A wheel with no tread prints smooth.
    pattern: Option<Pattern>,
    /// Room for what it prints in a tick, one way after the other, and how many there are.
    #[serde(skip)]
    prints: Vec<Painting>,
    #[serde(skip)]
    count: usize,
}

/// What a patch did to the cells on its way, before any of it lies in the store.
#[derive(Default)]
struct Painting {
    cells: Vec<Key>,
    news: Vec<Vec<(usize, Print)>>,
}

/// How the ground under a contact takes a print.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Response {
    /// Fraction of the tyre relief that remains in the ground.
    plastic: f64,
    /// How deep the lugs go at most, metres.
    deep: f64,
    /// Rounding of print edges, metres.
    soft: f64,
    /// Slope at which the wall of a hole stands, rise over run.
    wall: f64,
    /// Height of the rim around a hole that has room for all that was pressed
    /// aside, over the depth of the hole.
    rim: f64,
    /// It is snow that takes the print.
    snow: bool,
}

impl Response {
    fn of(s: &crate::TerrainSample) -> Self {
        if s.snow > 0.004 {
            let packed = ((s.snow_density - 150.) / 200.).clamp(0., 1.);
            // Snow does not spring back, and a wall of a centimetre weighs a
            // hundredth of what the weakest snow under a load bears. So it keeps a
            // tread to the grain. Bonded snow gives 17 mm at 300 and 7 mm at 450
            // kg/m³ before it breaks (Abele 1970, fig. 27), and lugs go no deeper.
            let deep = 0.017 * (300. / s.snow_density.max(50.)).powf(2.2);
            return Self {
                plastic: 1.,
                deep,
                soft: 0.002,
                wall: 4. + 4. * packed,
                rim: 0.1,
                snow: true,
            };
        }
        if s.asphalt > 0.5 || s.overburden < 0.002 {
            return Self {
                plastic: 0.,
                deep: 0.,
                soft: 0.,
                wall: 1.,
                rim: 0.,
                snow: false,
            };
        }
        let wet = (s.moisture / 0.2).clamp(0., 1.);
        let f = s.material;
        let plastic = f[0] * (0.05 + 0.05 * wet)
            + f[1] * (0.25 + 0.55 * wet)
            + f[2] * (0.7 + 0.3 * wet)
            + f[3];
        let soft = f[0] * 0.012 + f[1] * (0.014 * (1. - wet) + 0.003) + f[2] * 0.003 + f[3] * 0.002;
        // A thin veneer over rock cannot hold a full lug.
        let veneer = (s.overburden / 0.03).clamp(0., 1.);
        // Dry sand lies at its angle of repose, 33 degrees. A few percent of
        // water hold it upright, as every sand castle shows.
        let damp = (s.moisture / 0.04).clamp(0., 1.);
        let wall = f[0] * 0.8 + f[1] * (0.65 + 3.35 * damp) + f[2] * (1. + 4. * damp) + f[3] * 4.;
        Self {
            plastic: plastic * veneer,
            deep: f64::INFINITY,
            soft,
            wall: wall.max(0.5),
            rim: 0.35,
            snow: false,
        }
    }
}

/// What a patch leaves on a texel: of its tread the height, the mark and the share of the
/// texel that it covers, and of the ground beside it the height and the mark. Of a part of
/// the hull only the share.
type Print = ([f64; 3], [f64; 2]);

/// Everything that is printed into the ground of a world, and how it shows.
/// The tile `[x, z]` covers cells 16x..16x+15 by 16z..16z+15.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Imprints {
    /// Tells the prints of two worlds apart.
    #[serde(skip, default = "fresh_owner")]
    owner: u64,
    enabled: bool,
    paused: bool,
    /// The contacts come from a vehicle of the project, not the pickup.
    pub(crate) guest: bool,
    revision: u64,
    capacity: usize,
    store: Store,
    #[serde(skip)]
    notes: Vec<Note>,
    // Strongest unnumbered skid of the current and completed tick. A sole
    // or tyre reports its own motion. This does not affect stored prints.
    #[serde(skip)]
    skid: Option<(Location, Contact)>,
    #[serde(skip)]
    slid: Option<(Location, Contact)>,
    tracks: BTreeMap<usize, Track>,
    // A joined player observes just the ends of local contacts. These are
    // never stored in a checkpoint or used to change a cell in this bed.
    #[serde(skip)]
    observing: Option<BTreeMap<usize, Track>>,
    /// Which notes of a shape are where, counted from the first one of the tick, and how
    /// many of all notes of the tick are gone.
    #[serde(skip)]
    noted: Places,
    #[serde(skip)]
    dropped: usize,
    /// Shapes that touch the ground, and where. All of them are some between two ticks.
    pressed: Vec<Option<Pressed>>,
    stood: Places,
    /// The cells around them.
    levels: Levels,
    /// Room for the shapes of a tick, for the shapes around each cell, for what
    /// presses near each tile, and for some heights.
    #[serde(skip)]
    shapes: Vec<Note>,
    #[serde(skip)]
    presses: Vec<Press>,
    #[serde(skip)]
    areas: Places,
    #[serde(skip)]
    guarded: Places,
    #[serde(skip)]
    heights: Vec<f64>,
    /// Room for what the box of a hull leaves.
    #[serde(skip)]
    box_print: Painting,
    #[cfg(test)]
    #[serde(skip)]
    spent: std::time::Duration,
    #[cfg(test)]
    wheel_reads: usize,
}

fn fresh_owner() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl crate::Domain {
    /// The unnumbered contact with the greatest load times sliding speed
    /// in the last tick. Always local, even when remote prints are shown.
    pub fn sliding_contact(&self) -> Option<(Location, &Contact)> {
        self.bed.map.imprints.slid.as_ref().map(|(at, c)| (*at, c))
    }
}

impl Default for Imprints {
    fn default() -> Self {
        Self {
            owner: fresh_owner(),
            enabled: true,
            paused: false,
            guest: false,
            revision: 0,
            capacity: CAPACITY,
            store: Store::default(),
            notes: Vec::new(),
            skid: None,
            slid: None,
            tracks: BTreeMap::new(),
            observing: None,
            noted: Places::default(),
            dropped: 0,
            pressed: Vec::new(),
            stood: Places::default(),
            levels: Levels::default(),
            shapes: Vec::new(),
            presses: Vec::new(),
            areas: Places::default(),
            guarded: Places::default(),
            heights: Vec::new(),
            box_print: Painting::default(),
            #[cfg(test)]
            spent: Default::default(),
            #[cfg(test)]
            wheel_reads: 0,
        }
    }
}

impl Imprints {
    /// Snow on a print in the ground smears it out too. This, times its depth
    /// in metres, is the square of that width in metres.
    pub const BLUR_BY_SNOW: f32 = 8. * held::EVEN_M as f32;
    /// Differs between worlds, and stays the same when one is reset. A
    /// renderer that sees another owner has to read every tile again.
    pub fn owner(&self) -> u64 {
        self.owner
    }
    /// Whether the print of a shape lies in a cell, which holds against the cells
    /// of 0.14 m and not against finer ones.
    pub(crate) fn is_shaped(&self, cell: Key) -> bool {
        self.store.is_shaped(cell)
    }
    /// Increases whenever any tile changes, appears or disappears.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Tiles that changed, appeared or were removed after `revision`.
    pub fn changed_since(&self, revision: u64) -> impl Iterator<Item = Key> + '_ {
        self.store.changed_since(revision)
    }
    /// Revision of the tile's last change in shape or in what lies on it.
    /// None when it holds no marks.
    pub fn stamp(&self, tile: Key) -> Option<u64> {
        self.store.tiles.get(&tile).map(|t| t.stamp)
    }
    /// Copy 256 × 256 texels, row-major with x fastest. This is the shape as it
    /// was pressed, so draw it through its [`Self::veil`].
    /// Returns false and blanks `out` when the tile holds no marks.
    pub fn read(&self, tile: Key, out: &mut [Texel]) -> bool {
        self.store.read(tile, out)
    }
    /// The cells of a tile with another shape than at `revision`, as
    /// `[x0, z0, x1, z1]` without the last ones. None when only veils changed.
    pub fn reshaped(&self, tile: Key, revision: u64) -> Option<[usize; 4]> {
        self.store.reshaped(tile, revision)
    }
    /// How the print in each of the 16 × 16 cells shows today, row-major, as
    /// `[relief, blur, mark, snow]`:
    ///
    /// - relief: share of its height that its layer has kept, 255 for all
    /// - blur: how wide more of its own material on it smears it out, in half
    ///   millimetres. A renderer adds the snow on the ground, see
    ///   [`Self::BLUR_BY_SNOW`]
    /// - mark: share of its darker face that shows
    /// - snow: 255 where it lies in the snow, 0 in the ground below
    ///
    /// They change smoothly from cell to cell, so blend between them. A cell
    /// beside a print has the values of its neighbours, in every tile that
    /// touches one with prints.
    pub fn veil(&self, tile: Key, out: &mut [[u8; 4]]) {
        self.store.veil(tile, out)
    }
    /// How far below and above the smooth surface the prints go in each cell of
    /// a tile and in those beside it, in steps of [`Self::SPAN`] metres.
    pub fn span(&self, tile: Key, out: &mut [[u8; 2]]) {
        self.store.span(tile, out)
    }
    pub const SPAN: f32 = store::SPAN_M;
    /// Height in metres of the print as it shows at a place, against the
    /// smooth surface there. For instruments. A renderer blurs with the mips
    /// of its texture.
    pub fn relief(&self, at: Location) -> f64 {
        const N: i128 = IMPRINT_TEXELS as i128;
        let mut veil = [[0; 4]; SIDE * SIDE];
        self.veil(crate::atlas::tile(at.cell), &mut veil);
        let [relief, ..] = veil[crate::atlas::local(at.cell)];
        let sigma = self.store.sigma(at.cell);
        let reach = (3. * sigma / TEXEL).ceil() as i128 + 1;
        let [cx, cz] = [0, 1].map(|a| at.cell[a] * N + (at.local[2 * a] / TEXEL) as i128);
        let (mut sum, mut weights) = (0., 0.);
        for z in cz - reach..=cz + reach {
            for x in cx - reach..=cx + reach {
                let [dx, _, dz] =
                    Location::at_cell(x.div_euclid(N), z.div_euclid(N)).relative_to(at);
                let [dx, dz] =
                    [(dx, x), (dz, z)].map(|(d, t)| d + (t.rem_euclid(N) as f64 + 0.5) * TEXEL);
                // The tent of a texture filter, or the blur where it is wider.
                let w = if sigma < 0.5 * TEXEL {
                    (1. - dx.abs() / TEXEL).max(0.) * (1. - dz.abs() / TEXEL).max(0.)
                } else {
                    (-0.5 * (dx * dx + dz * dz) / (sigma * sigma)).exp()
                };
                sum += w * f64::from(self.store.texel([x, z]).height());
                weights += w;
            }
        }
        sum / weights * f64::from(relief) / 255.
    }
    #[cfg(test)]
    pub(crate) fn has_track(&self, wheel: usize) -> bool {
        self.tracks.contains_key(&wheel)
    }
    /// Tiles with prints.
    pub fn len(&self) -> usize {
        self.store.tiles.len()
    }
    pub fn is_empty(&self) -> bool {
        self.store.tiles.is_empty()
    }
    /// Memory that the shapes take, in bytes.
    pub fn bytes(&self) -> usize {
        self.store.bytes()
    }
    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.observing = None;
        self.forget_contacts();
    }
    fn forget_contacts(&mut self) {
        self.skid = None;
        self.slid = None;
        self.notes.clear();
        self.noted.clear();
        self.dropped = 0;
        self.tracks.clear();
        if let Some(tracks) = &mut self.observing {
            tracks.clear();
        }
        self.pressed.clear();
        self.stood.clear();
        self.levels.clear();
    }
    /// Most cells with prints that are kept.
    #[cfg(test)]
    pub(crate) fn set_capacity(&mut self, cells: usize) {
        self.capacity = cells;
    }
    /// Remove every tile, reporting each as changed.
    pub(crate) fn clear(&mut self) {
        self.forget_contacts();
        if self.store.tiles.is_empty() {
            return;
        }
        self.revision += 1;
        self.store.clear(self.revision);
    }
    /// Called for every bed contact, `at` seconds after the tick began. A guest
    /// steps as it likes within the tick and only tells how long each lasts.
    pub(crate) fn note(
        &mut self,
        mut contact: Contact,
        wheel: Rolling,
        centre: Location,
        at: f64,
        tread: Option<&Tread>,
    ) {
        // The outline path has already recorded its print when paused.
        // The bearing load and relative speed still arrive here exactly once.
        if contact.wheel.is_none() && contact.normal[1] > 0.5 {
            let speed_sq =
                |c: &Contact| c.slip_speed * c.slip_speed + c.lateral_speed * c.lateral_speed;
            let power_sq = |c: &Contact| c.normal_load * c.normal_load * speed_sq(c);
            if speed_sq(&contact) > 0.15 * 0.15
                && self
                    .skid
                    .as_ref()
                    .is_none_or(|(_, c)| power_sq(&contact) > power_sq(c))
            {
                self.skid = Some((centre, contact));
            }
        }
        if self.paused {
            return;
        }
        let tracks = if self.enabled {
            &mut self.tracks
        } else if let Some(tracks) = &mut self.observing
            && contact.wheel.is_some()
        {
            tracks
        } else {
            return;
        };
        contact.width = contact.width.clamp(0., REACH);
        contact.length = contact.length.clamp(0., REACH);
        let mut at = at;
        // A vehicle that drives like the pickup keeps time as it does.
        let rolls = wheel.axle != [0.; 3] && at > 0.;
        if let Some(w) = contact.wheel.filter(|&w| self.guest || w >= TRUCK) {
            // The pickup hands out its treads at the end of a tick. A guest's
            // is only here now.
            let track = tracks.entry(w).or_default();
            let slot = &mut track.pattern;
            match tread {
                Some(t) => Pattern::keep(slot, t),
                None => *slot = None,
            }
            let last = track.last.replace(self.dropped + self.notes.len());
            if !rolls {
                let last = last
                    .and_then(|i| i.checked_sub(self.dropped))
                    .map(|i| &self.notes[i]);
                at = last.map_or(contact.dt, |n| {
                    if is_beside(&wheel, contact.dt, n) {
                        n.at
                    } else {
                        n.at + contact.dt
                    }
                });
            }
        }
        self.keep(Note {
            contact,
            wheel,
            centre,
            at,
            radius: wheel.size.radius,
            shape: None,
        });
    }
    /// The same for a shape, before its load reaches the cells of `map`.
    /// True if the ordinary load should skip the rolling contact path.
    pub(crate) fn note_shape(
        map: &mut Atlas,
        mut contact: Contact,
        centre: Location,
        shape: &Underside,
    ) -> bool {
        let mine = &map.imprints;
        if mine.observing.is_some() {
            // A numbered sole or block is still a shape. The host sends
            // its exact print. Do not also join its points as a wheel.
            return true;
        }
        let sound = centre
            .local
            .iter()
            .chain(&contact.normal)
            .chain(&contact.forward)
            .all(|v| v.is_finite());
        if !mine.enabled || !sound || contact.normal_load <= 0. || shape.reach() > 0.5 * REACH {
            return false;
        }
        contact.wheel = contact.wheel.filter(|&w| mine.guest || w >= TRUCK);
        let same = |n: &Note| {
            n.contact.wheel == contact.wheel && n.shape.is_some() && {
                let [x, _, z] = n.centre.relative_to(centre);
                x.hypot(z) < 0.05
            }
        };
        let known = mine.noted.around(centre, 0.05);
        // Some were dropped since.
        let known = known.filter_map(|i| i.checked_sub(mine.dropped));
        if let Some(i) = known.filter(|&i| same(&mine.notes[i])).min() {
            let mine = &mut map.imprints;
            let n = &mut mine.notes[i];
            let was = std::mem::replace(&mut n.centre, centre);
            n.contact = contact;
            if tile(was.cell) != tile(centre.cell) {
                mine.noted.add([centre.cell; 2], mine.dropped + i);
            }
            if let Some((old, _)) = &mut n.shape {
                *old = shape.clone();
            }
            return true;
        }
        let mut note = Note {
            contact,
            wheel: Rolling::default(),
            centre,
            at: 0.,
            radius: 0.,
            shape: None,
        };
        let mut near = mine.stood.around(centre, Pressed::LEAP);
        let is_it = |i: usize| {
            mine.pressed[i]
                .as_ref()
                .is_some_and(|p| p.way_to(&note).is_some())
        };
        let fresh = !near.any(is_it);
        drop(near);
        if fresh {
            let mut levels = std::mem::take(&mut map.imprints.levels);
            Area::around(centre, shape.reach()).look(map, &mut levels);
            map.imprints.levels = levels;
        }
        note.shape = Some((shape.clone(), fresh));
        let mine = &mut map.imprints;
        mine.keep(note);
        mine.noted
            .add([centre.cell; 2], mine.dropped + mine.notes.len() - 1);
        true
    }
    /// Whether to leave out contacts whose shape is noted already.
    pub(crate) fn pause(&mut self, paused: bool) {
        self.paused = paused;
    }
    fn keep(&mut self, note: Note) {
        // Bound the buffer for callers that apply contacts without ticking.
        if self.notes.len() >= NOTES {
            self.notes.remove(0);
            self.dropped += 1;
        }
        self.notes.push(note);
    }

    /// `dt` seconds that end at `time`. `rain` is in metres.
    fn update<'t>(
        &mut self,
        map: &Atlas,
        tread: impl Fn(usize) -> Option<&'t Tread>,
        respond: impl Fn(Location) -> Response + Sync,
        [time, dt]: [f64; 2],
        rain: f64,
    ) {
        let next = self.revision + 1;
        let mut notes = std::mem::take(&mut self.notes);
        let mut shapes = std::mem::take(&mut self.shapes);
        shapes.extend(notes.extract_if(.., |n| n.shape.is_some()));
        self.noted.clear();
        self.dropped = 0;
        // A wheel only looks at its own contacts, including when several
        // vehicles give their loads in the same tick.
        let observing = self.observing.is_some();
        let mut tracks = self
            .observing
            .take()
            .unwrap_or_else(|| std::mem::take(&mut self.tracks));
        for (i, note) in notes.iter().enumerate() {
            if let Some(w) = note.contact.wheel {
                tracks.entry(w).or_default().notes.push(i);
            }
        }
        let mut guards = Vec::with_capacity(notes.len());
        // Wheels of different vehicles can find and paint their tracks
        // together. Even where two tracks cross, only the last step below
        // sees the other's marks, always in wheel order.
        let mut jobs: Vec<_> = tracks
            .iter_mut()
            .map(|(&w, track)| {
                let rubber = (!track.notes.is_empty()).then(|| tread(w)).flatten();
                (w, track, rubber, None)
            })
            .collect();
        #[cfg(test)]
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let guest = self.guest;
        crate::workers::each(&mut jobs, 1, |_, (w, track, rubber, guard)| {
            track.last = None;
            let mine = track.notes.iter().map(|&i| &notes[i]);
            let own = !guest && *w < TRUCK || mine.clone().any(|n| n.wheel.axle != [0.; 3]);
            #[cfg(test)]
            let mine = mine.inspect(|_| {
                reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            });
            let moments = moments(mine, own, dt);
            track.notes.clear();
            if let Some(t) = *rubber {
                Pattern::keep(&mut track.pattern, t);
            }
            let touches = moments.iter().map(|n| {
                let mut t = touch(n, track.pattern.as_ref(), respond(n.centre));
                t.at += time - dt;
                t
            });
            if observing {
                // Keep the same merged patch and angular phase as the
                // host, without painting into this bed.
                let mut old = track.way.pop();
                for (mut t, n) in touches.zip(&moments) {
                    if let Some(last) = &old {
                        t.roll_on(last, n.wheel.tread_speed);
                    }
                    old = Some(t);
                }
                if !moments.is_empty() {
                    track.way.extend(old);
                }
                return;
            }
            let touches: Vec<_> = touches.collect();
            if let Some(end) = touches.last() {
                let was = track
                    .way
                    .last()
                    .into_iter()
                    .chain(&touches)
                    .filter(|t| t.way_from(end)[0] < REACH);
                let reach = was
                    .map(|t| (t.patch.half[0] + LIP).hypot(t.patch.half[1]) + t.way_from(end)[0])
                    .fold(0., f64::max);
                *guard = Some((end.patch.centre, reach + CELL));
            }
            track.count = 0;
            let (pattern, prints, count) =
                (track.pattern.as_ref(), &mut track.prints, &mut track.count);
            let mut roll = |path: &[Touch], first: usize, shown: bool, gone: bool| {
                if prints.len() == *count {
                    prints.push(Painting::default());
                }
                roll(&mut prints[*count], path, first, shown, pattern, gone);
                *count += 1;
            };
            // A print is final once the tyre has left it. What lies under the wheel
            // at the end is for the next tick.
            let mut path = std::mem::take(&mut track.way);
            let mut first = path.len().saturating_sub(1);
            let mut shown = std::mem::take(&mut track.shown);
            let mut landed = false;
            for (n, &(mut t)) in moments.iter().zip(&touches) {
                // The pickup touches the ground in each of its steps or has lifted off. A
                // guest may leave out the speed, and has until the end of the next tick.
                let (longest, leap) = if own {
                    (1.5 * n.contact.dt, 0.02)
                } else {
                    (1.5 * dt, 1.)
                };
                match path.last_mut() {
                    Some(old) if t.follows(old, longest, leap) => {
                        t.roll_on(old, n.wheel.tread_speed);
                        let [way, turn] = t.way_from(old);
                        // It stands, but what it does there may still change.
                        if way < 1e-3 && turn < 2e-3 {
                            t.patch = Rect {
                                half: t.patch.half,
                                ..old.patch
                            };
                            *old = t;
                            shown = false;
                            continue;
                        }
                    }
                    Some(_) => {
                        roll(&path, first, shown, true);
                        path.clear();
                        (first, shown, landed) = (0, false, true);
                    }
                    None => landed = true,
                }
                path.push(t);
            }
            let lifted = moments.is_empty();
            if path.len() > first + 1 || landed || lifted && !path.is_empty() {
                roll(&path, first, shown, lifted || landed);
            }
            if !lifted {
                forget(&mut path);
                (track.way, track.shown) = (path, landed);
            }
        });
        #[cfg(test)]
        {
            self.wheel_reads += reads.into_inner();
        }
        if observing {
            tracks.retain(|_, t| !t.way.is_empty());
            self.observing = Some(tracks);
            notes.clear();
            self.notes = notes;
            return;
        }
        guards.extend(jobs.into_iter().filter_map(|(_, _, _, guard)| guard));
        for n in notes.iter().filter(|n| n.contact.wheel.is_none()) {
            guards.push((n.centre, hull_reach(&n.contact) + CELL));
        }
        for n in &shapes {
            let reach = n.shape.as_ref().map_or(0., |s| s.0.reach());
            guards.push((n.centre, reach + 3. * CELL));
        }
        self.guarded.clear();
        for (i, &(at, reach)) in guards.iter().enumerate() {
            let ends = [-reach, reach].map(|r| at.translated([r, 0., r]).cell);
            self.guarded.add(ends, i);
        }
        self.store
            .follow(map, time, rain, &guards, &self.guarded, next);
        let sheet = Sheet { map, time, next };
        for track in tracks.values() {
            for print in &track.prints[..track.count] {
                self.press(&sheet, print, tread_on);
            }
        }
        if tracks.len() > TRACKS {
            tracks.retain(|_, t| !t.way.is_empty());
        }
        self.tracks = tracks;
        for n in notes.iter().filter(|n| n.contact.wheel.is_none()) {
            let response = respond(n.centre);
            self.hull(&sheet, n, response);
        }
        // What is no longer in contact has left its print.
        let mut before = std::mem::take(&mut self.pressed);
        let mut presses = std::mem::take(&mut self.presses);
        self.areas.clear();
        // Whether something came, left or went on to other cells.
        let mut turned = false;
        for (note, n) in shapes.iter().enumerate() {
            let Some((shape, comes)) = &n.shape else {
                continue;
            };
            turned |= comes;
            let near = self.stood.around(n.centre, Pressed::LEAP);
            let was = near
                .filter_map(|i| Some((before[i].as_ref()?.way_to(n)?, i)))
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                .and_then(|(_, i)| before[i].take());
            let fresh = was.is_none();
            let Some(mut was) = was.or_else(|| comes.then(|| Pressed::new(n, shape))) else {
                continue;
            };
            // It has not slid from the middle of one side to that of another.
            if !was.shape.is_like(shape) {
                was.fall_on(n);
            }
            was.shape = shape.clone();
            let area = Area::around(n.centre, shape.reach());
            let goes_on = area != was.area;
            turned |= goes_on;
            self.areas.add(area.ends(), presses.len());
            presses.push(Press {
                note,
                centre: n.centre,
                was,
                due: fresh || goes_on,
                response: respond(n.centre),
                area,
                far: 0.,
            });
        }
        turned |= before.iter().any(Option::is_some);
        let (levels, areas) = (&mut self.levels, &self.areas);
        if turned {
            levels.keep(|cell| areas.at(cell).any(|i| presses[i].area.has(cell)));
        }
        let room = &mut self.heights;
        stamp::settle(&mut self.store, &sheet, levels, &mut presses, areas, room);
        before.clear();
        self.stood.clear();
        for p in presses.drain(..) {
            let now = stamp::draw(&mut self.store, &sheet, levels, &shapes[p.note], p);
            self.stood.add([now.cell(); 2], before.len());
            before.push(Some(now));
        }
        self.pressed = before;
        shapes.clear();
        (self.shapes, self.presses) = (shapes, presses);
        self.store.evict(self.capacity, next, map);
        self.revision = self.revision.max(self.store.last);
        notes.clear();
        self.notes = notes;
    }

    /// A place where a hull touches the ground. Whoever knows the outline of what presses
    /// gives a shape. This is only the middle of a load, on a part of a larger sheet whose
    /// ends nobody has told, so its print has no edge either.
    fn hull(&mut self, sheet: &Sheet<'_>, n: &Note, r: Response) {
        let c = &n.contact;
        let (half, fade) = hull_patch(c);
        let depth = -r.plastic * (c.normal_load / 3000.).clamp(0., 1.) * 0.008;
        let mark = 0.3 + 0.4 * r.plastic.min(1.);
        // It scrapes along while the contact lasts.
        let forward = horizontal(c.forward);
        let to = Rect {
            centre: n.centre,
            forward,
            half,
        };
        let gone = scraped(c);
        let from = n.centre.translated([
            -gone[0] * forward[0] - gone[1] * forward[1],
            0.,
            gone[1] * forward[0] - gone[0] * forward[1],
        ]);
        let mut print = std::mem::take(&mut self.box_print);
        let wide = Rect {
            half: half.map(|v| v + fade),
            ..to
        };
        print.paint(
            &Way::new(
                &[
                    Rect {
                        centre: from,
                        ..wide
                    },
                    wide,
                ],
                0,
                0.,
            ),
            true,
            |way, texel| {
                let inside = swept(way.at_end(texel), half, [gone[1], gone[0]]);
                let share = smooth(-fade, fade, inside);
                (share > 0.).then_some(([share, 0., 0.], [0.; 2]))
            },
        );
        self.press(sheet, &print, |old, ([share, ..], _)| {
            [
                f64::from(old.height()).min(share * depth),
                f64::from(old.mark()).max(share * mark),
            ]
        });
        self.box_print = print;
    }

    /// Lay a print into the ground: `join` what the patch did to a texel with the height and
    /// the mark that are there.
    fn press(
        &mut self,
        sheet: &Sheet<'_>,
        print: &Painting,
        join: impl Fn(Texel, Print) -> [f64; 2],
    ) {
        self.paint_on(
            print,
            sheet.time,
            sheet.next,
            |cell| Some(sheet.map.full(cell)),
            join,
        );
    }

    fn paint_on(
        &mut self,
        print: &Painting,
        time: f64,
        next: u64,
        surface: impl Fn(Key) -> Option<crate::GroundCell>,
        join: impl Fn(Texel, Print) -> [f64; 2],
    ) {
        for (&cell, new) in print.cells.iter().zip(&print.news) {
            if new.is_empty() {
                continue;
            }
            let Some(ground) = surface(cell) else {
                continue;
            };
            self.store.press(cell, &ground, time, next, |held| {
                let mut touched = false;
                for &(texel, new) in new {
                    let t = &mut held.texels[texel];
                    let [h, mark] = join(*t, new);
                    let new = Texel::new(h as f32, mark as f32);
                    touched |= new != *t;
                    *t = new;
                }
                touched
            });
        }
    }

    /// Everything that changed after `owner` and `revision` of a copy, or all
    /// marks when the copy holds those of another world.
    pub fn patch_since(&self, owner: u64, revision: u64) -> ImprintPatch {
        self.store.patch(
            self.owner,
            self.revision,
            if owner == self.owner { revision } else { 0 },
        )
    }
    /// Bring a copy up to date. It starts as `Imprints::default()`, needs
    /// every patch in order, and then reads the same as the original.
    pub fn apply(&mut self, patch: ImprintPatch) {
        if self.owner != patch.owner {
            self.store = Store::default();
            self.owner = patch.owner;
        }
        self.revision = patch.revision;
        self.store.apply(patch);
    }
}

/// Print what a wheel left behind on its way since its `first` place, where all may
/// be `shown` already, and where it was at the end only if it is `gone` from there.
fn roll(
    out: &mut Painting,
    path: &[Touch],
    first: usize,
    shown: bool,
    p: Option<&Pattern>,
    gone: bool,
) {
    out.cells.clear();
    if shown && path.len() == first + 1 || !path[first..].iter().any(Touch::shows) {
        return;
    }
    let way = Way::new(
        &path.iter().map(|t| t.patch).collect::<Vec<_>>(),
        first,
        LIP,
    );
    let fresh = |m: &way::Moment| {
        if m.stays {
            gone
        } else {
            m.place > first || m.place == first && (m.share > 0. || !shown)
        }
    };
    let state = |m: &way::Moment| {
        let from = &path[m.place];
        from.towards(path.get(m.place + 1).unwrap_or(from), m.share)
    };
    let across = p.map_or(1, |p| p.across) as f64;
    let around = p.map_or(256, |p| p.around) as f64;
    let print = |way: &Over<'_>, texel: usize| {
        let end = way.last(texel, LIP)?;
        let t = state(&end);
        let side = end.at[0].abs() - t.patch.half[0];
        let lip = (side > 0. && fresh(&end)).then(|| {
            let out = side.min(LIP);
            [
                t.lip * (PI * out / LIP).sin(),
                0.6 * t.mark * ((LIP - out) / TEXEL).min(1.),
            ]
        });
        // Rubber that slid over the texel sideways has left it earlier. It is done with it
        // when it has left all of it.
        let tread = if side > 0. {
            way.before(texel, 0.5 * TEXEL, &end).map(|m| (m, state(&m)))
        } else {
            Some((end, t))
        };
        let tread = tread.filter(|(m, _)| fresh(m)).map(|(m, t)| {
            let [a, b] = m.at;
            // Only on the rim is a texel covered in part.
            let share = if t.patch.half[0] - a.abs() > 0.5 * TEXEL {
                1.
            } else {
                way.share(texel)
            };
            // Snow of 260 kg/m³ holds together with 4 kPa, 79.7 times its density over
            // that of ice to the power of 2.39 (Jamieson and Johnston 1990, table III).
            // The tread holds it with less than 0.3. So what stuck between the lugs
            // stays on the snow below as the ridges of the print.
            let Some(relief) = p.filter(|_| t.lug > 0.).map(|p| &p.full) else {
                return [0., t.mark, share];
            };
            let u = (0.5 + (a + t.offset) / t.wide) * across - 0.5;
            let v = (t.angle - b / t.radius) * around / TAU - 0.5;
            let g = relief.envelope(u, v, t.slide[0], t.slide[1], t.soft);
            let crest = 1. - (g / t.lug).min(1.);
            [
                t.amp * (g - relief.mean),
                t.mark * (0.75 + 0.25 * crest),
                share,
            ]
        });
        // The ground beside it is worked too, in what is left of a texel on the rim.
        let rim = tread
            .is_some_and(|[.., share]| share < 1.)
            .then_some([f64::NEG_INFINITY, 0.6 * t.mark]);
        let beside = lip.or(rim).unwrap_or([f64::NEG_INFINITY, 0.]);
        (lip.is_some() || tread.is_some()).then_some((tread.unwrap_or_default(), beside))
    };
    out.paint(&way, gone, print);
}

/// How far a rectangle had a point inside at most while it came by `way` to where it is
/// now, metres, or below zero how far beside it. The point is seen from its middle there,
/// across and along as the rest.
fn swept([a, b]: [f64; 2], [half, long]: [f64; 2], [across, along]: [f64; 2]) -> f64 {
    // The distances from its four sides change evenly. The least of them is greatest at
    // an end of the way or where two of them are the same.
    let turns = [
        0.,
        1.,
        -a / across,
        -b / along,
        (half - a - long + b) / (across - along),
        (half - a - long - b) / (across + along),
        (long - b - half - a) / (across + along),
        (long + b - half - a) / (across - along),
    ];
    turns
        .into_iter()
        .filter(|back| (0. ..=1.).contains(back))
        .map(|back| (half - (a + back * across).abs()).min(long - (b + back * along).abs()))
        .fold(f64::NEG_INFINITY, f64::max)
}

/// What a wheel makes of a texel: how high it is then, and how much it is marked.
fn tread_on(old: Texel, ([h, mark, share], [lip, beside]): Print) -> [f64; 2] {
    let old = [f64::from(old.height()), f64::from(old.mark())];
    [
        (old[0] + share * (h - old[0])).max(lip),
        (old[1] + share * (mark - old[1]).max(0.)).max(beside),
    ]
}

impl Painting {
    /// Ask `print` about every texel that a patch may have gone over, but not about those
    /// that it still covers unless it is `gone`.
    fn paint(
        &mut self,
        way: &Way,
        gone: bool,
        print: impl Fn(&Over<'_>, usize) -> Option<Print> + Sync,
    ) {
        // What the patch did to a cell depends on its way alone, so that can be found for
        // many at once. So many cells go to one thread at least.
        const PART: usize = 4;
        self.cells = way.cells();
        let Self { cells, news } = self;
        news.resize_with(news.len().max(cells.len()), Vec::new);
        let mut parts: Vec<_> = cells.chunks(PART).zip(news.chunks_mut(PART)).collect();
        crate::workers::each(&mut parts, 1, |_, (cells, news)| {
            let mut over = way.over();
            for (&cell, new) in cells.iter().zip(&mut **news) {
                new.clear();
                over.go(cell);
                if over.is_empty() {
                    continue;
                }
                for z in 0..IMPRINT_TEXELS {
                    for x in over.row(z, gone) {
                        if let Some(print) = print(&over, x) {
                            new.push((z * IMPRINT_TEXELS + x, print));
                        }
                    }
                }
            }
        });
    }
}

/// The ground that is printed on, at one moment.
struct Sheet<'a> {
    map: &'a Atlas,
    time: f64,
    /// Revision that the changes get.
    next: u64,
}

/// Whether a contact of a wheel comes at the moment of another one, such as those on
/// both sides of a rut.
fn is_beside(wheel: &Rolling, dt: f64, other: &Note) -> bool {
    let o = &other.wheel;
    wheel.axle != [0.; 3] && (wheel.hub, wheel.axle, dt) == (o.hub, o.axle, other.contact.dt)
}

/// Keep only as much of a way as reaches under the patch at its end.
fn forget(path: &mut Vec<Touch>) {
    /// Metres and radians between two places that are worth keeping, and how many.
    const APART: [f64; 2] = [0.05, 0.1];
    const MOST: usize = 16;
    let Some(end) = path.last().copied() else {
        return;
    };
    let long = 2. * (end.patch.half[0] + LIP).hypot(end.patch.half[1]);
    let far = path
        .iter()
        .rposition(|t| end.way_from(t)[0] > long)
        .unwrap_or(0);
    let mut kept: Vec<Touch> = Vec::with_capacity(path.len() - far);
    for t in &path[far..path.len() - 1] {
        let near = kept.last().is_some_and(|k| {
            let [way, turn] = t.way_from(k);
            way < APART[0] && turn < APART[1]
        });
        if !near {
            kept.push(*t);
        }
    }
    kept.push(end);
    kept.drain(..kept.len().saturating_sub(MOST));
    *path = kept;
}

/// The contacts of a wheel in a tick of `dt` seconds, one for each moment.
fn moments<'a>(notes: impl Iterator<Item = &'a Note>, own: bool, dt: f64) -> Vec<Note> {
    let mut mine = notes.peekable();
    let mut all = Vec::new();
    while let Some(first) = mine.next() {
        let mut same = vec![first];
        while let Some(n) = mine.next_if(|n| n.at == first.at) {
            same.push(n);
        }
        all.push(merge(&same, own));
    }
    // A guest may also give several loads for the same time. It stands on the last
    // of them with all its weight.
    if !own && all.last().is_some_and(|n| n.at > 1.01 * dt) {
        let impulse: f64 = all
            .iter()
            .map(|n| n.contact.normal_load * n.contact.dt)
            .sum();
        all.drain(..all.len() - 1);
        (all[0].at, all[0].contact.normal_load) = (dt, impulse / dt);
    }
    all
}

/// A wheel can bear on two strips on the sides of a rut. Keep their span
/// and the total load. Anchor fore and aft under the hub, carrying the
/// contact angle along the arc. Across, keep the strip where it touched:
/// a leaning motorcycle runs well to one side of the hub.
fn merge(same: &[&Note], own: bool) -> Note {
    let most = same
        .iter()
        .max_by(|a, b| a.contact.normal_load.total_cmp(&b.contact.normal_load));
    let mut n = Note::clone(most.expect("a moment has a contact"));
    n.contact.normal_load = same.iter().map(|m| m.contact.normal_load).sum();
    let (c, wheel) = (&mut n.contact, &mut n.wheel);
    if own && wheel.axle != [0.; 3] {
        let [fx, fz] = horizontal(c.forward);
        let d: [f64; 3] = std::array::from_fn(|k| c.point[k] - wheel.hub[k]);
        let b = d[0] * fx + d[2] * fz;
        let r = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2] - wheel.across * wheel.across)
            .max(0.)
            .sqrt();
        n.radius = r.clamp(0.5 * wheel.size.radius, wheel.size.radius);
        let half = wheel.size.width * 0.5;
        let mut lo = half;
        let mut hi = -half;
        for m in same {
            lo = lo.min(m.wheel.across - m.contact.width * 0.5);
            hi = hi.max(m.wheel.across + m.contact.width * 0.5);
        }
        let (lo, hi) = (lo.max(-half), hi.min(half));
        c.width = hi - lo;
        let middle = (lo + hi) * 0.5;
        let lateral = wheel.axle[0] * fz - wheel.axle[2] * fx;
        let a = (middle - wheel.across) / lateral.max(0.1);
        wheel.across = middle;
        n.centre = n.centre.translated([a * fz - b * fx, 0., -a * fx - b * fz]);
        wheel.patch_angle += b / n.radius;
    }
    n
}

/// Half of the patch of a hull, across and along, and how far beside it the print fades out,
/// metres. The load goes over into the ground there, as far as the patch is wide.
fn hull_patch(c: &Contact) -> ([f64; 2], f64) {
    let half = [c.width, c.length].map(|v| 0.5 * v.max(TEXEL));
    (half, half[0].min(half[1]))
}
/// How far a hull slides while it touches the ground, along and across, metres.
fn scraped(c: &Contact) -> [f64; 2] {
    [c.hub_speed, c.lateral_speed].map(|v| (v * c.dt).clamp(-1., 1.))
}
/// How far from the middle of its patch a hull leaves something in the ground, metres.
fn hull_reach(c: &Contact) -> f64 {
    let ([across, along], fade) = hull_patch(c);
    let [ahead, aside] = scraped(c);
    (across + fade).hypot(along + fade) + ahead.hypot(aside)
}

/// What a contact does to ground that answers like this. `at` stays as it was
/// noted.
fn touch(n: &Note, p: Option<&Pattern>, r: Response) -> Touch {
    let c = &n.contact;
    let h = if p.is_some() {
        n.wheel.size.tread(n.wheel.tyre).0
    } else {
        0.
    };
    let amp = (c.normal_load / 1500.).clamp(0., 1.)
        * r.plastic
        * if h > r.deep { r.deep / h } else { 1. };
    let row = TAU * n.radius / p.map_or(256, |p| p.around) as f64;
    let col = n.wheel.size.width / p.map_or(1, |p| p.across) as f64;
    // A ground point stays under the patch for length / hub speed. The
    // tread slides over it by the slip velocity during that time.
    let dwell = c.length / c.hub_speed.abs().max(0.3);
    let slide = [c.lateral_speed * dwell / col, c.slip_speed * dwell / row];
    // Snow packs down where soil goes aside. Beside a rut it stayed level within 5 mm
    // (Richmond 1995, fig. B3), and the lip of soil comes to 31 mm.
    let aside = if r.snow { 0.16 } else { 1. };
    let pitch = p.map_or(c.length.max(TEXEL) / row, |p| p.full.pitch);
    let open = 1. - n.wheel.coverage.clamp(0., 1.);
    let worn = (slide[1].abs() / pitch)
        .max(slide[0].abs() * col / c.width.max(TEXEL))
        .min(1.);
    Touch {
        patch: Rect {
            centre: n.centre,
            forward: horizontal(c.forward),
            half: [0.5 * c.width, 0.5 * c.length],
        },
        at: n.at,
        speed: c.hub_speed.hypot(c.lateral_speed),
        amp: amp * open,
        radius: n.radius,
        wide: n.wheel.size.width,
        offset: n.wheel.across,
        lug: if open > 0. { h } else { 0. },
        angle: n.wheel.patch_angle,
        slide,
        soft: if r.soft > TEXEL * 0.5 {
            [r.soft / col, r.soft / row]
        } else {
            [0.; 2]
        },
        // Rubber stays on rock and asphalt where it slides, and not where the tyre rolls.
        mark: if r.plastic <= 0. {
            0.25 * (1.25 * worn - 0.25).max(0.)
        } else {
            0.3 + 0.4 * r.plastic.min(1.) + 0.3 * worn
        },
        lip: amp * aside * (0.4 * h + 0.3 * c.sinkage.clamp(0., 0.08)),
        snow: r.snow,
    }
}

fn horizontal(f: [f64; 3]) -> [f64; 2] {
    let d = f[0].hypot(f[2]);
    if d > 1e-12 {
        [f[0] / d, f[2] / d]
    } else {
        [0., 1.]
    }
}

/// Let the prints follow the ground, then add those of this tick's contacts.
/// The pickup prints its tread below its hubs. A guest prints below its
/// contacts, smooth bands unless it gave them a tread. `rain` is in m/s.
pub(crate) fn flush(map: &mut Atlas, pickup: Option<&rig::Vehicle>, time: f64, dt: f64, rain: f64) {
    map.imprints.slid = map.imprints.skid.take();
    if !map.imprints.enabled && map.imprints.observing.is_none() {
        return;
    }
    let mut imprints = std::mem::take(&mut map.imprints);
    #[cfg(test)]
    let start = std::time::Instant::now();
    imprints.update(
        map,
        |i| pickup.filter(|_| i < TRUCK).map(|truck| truck.tread(i)),
        |p| Response::of(&map.sample(p)),
        [time, dt],
        rain.max(0.) * dt,
    );
    #[cfg(test)]
    {
        imprints.spent += start.elapsed();
    }
    if imprints.observing.is_some() {
        map.imprints = imprints;
        return;
    }
    // A picture looks again where a shape came to lie or went away.
    let turned = imprints.store.reshape(imprints.revision);
    map.imprints = imprints;
    for (key, cells) in turned {
        let serial = map.serial;
        if let Some(&t) = map.ids.get(&key) {
            map.patches[t].look_again(serial, cells);
        }
    }
}

#[cfg(test)]
mod tests;
