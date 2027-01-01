//! Shared by the standalone host, its two-process proof and the lab.

mod distant;
mod marks;
mod picture;
const VERSION: u16 = 16;
use anyhow::{Result, ensure};
use oxel_ground::{Location, systems::state};
use crate::net::transport::local::Link;
use oxel_vehicle::Controls;
pub use oxel_walker::effort::Run;
use serde::{Deserialize, Serialize};
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    path::PathBuf,
};

pub const SEATS: usize = 8;
/// Minimum interval between published stains on the 60 Hz simulation clock.
pub const FINISH_TICKS: u64 = 30;
/// Half the width and thickness of a loose square-section timber.
pub const BOARD_HALF: f64 = 0.045;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Map {
    #[default]
    Grounds,
    Lake,
}

// The stable card keys are also the choice of build. The same descriptor
// drives admission, spawning, restore checks and the client's choice of mesh.
macro_rules! fleet {
    ($($name:ident: $build:ident),+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Kind { $($name,)+ Boat, Skiff, Person, Wood }
        impl Kind {
            pub(crate) const ROAD_BUILDS: usize = [$(Self::$name,)+].len();
            pub fn boat(self)->bool{matches!(self,Self::Boat|Self::Skiff)}
            pub fn key(self) -> &'static str {
                match self { $(Self::$name => stringify!($build),)+ Self::Boat => "boat", Self::Skiff => "skiff", Self::Person => "person", Self::Wood => "wood" }
            }
            pub fn craft(key: &str) -> Option<Self> {
                match key { $(stringify!($build) => Some(Self::$name),)+ "boat" => Some(Self::Boat), "skiff" => Some(Self::Skiff), "person" => Some(Self::Person), _ => None }
            }
            pub fn build(self) -> Option<std::sync::Arc<oxel_vehicle::Build>> {
                match self { $(Self::$name => Some(oxel_vehicle::fleet::$build()),)+ _ => None }
            }
        }
    };
}
fleet!(Pickup:pickup, Motorcycle:motorcycle, Buggy:buggy, Sixwheeler:sixwheeler, Rally:rally, Sedan:sedan);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Action {
    Grab,
    Cut,
    Enter,
    Exit,
    /// Bring what is lost back to where somebody can get to it.
    Rescue,
}

use crate::{Cell, Window};
use std::collections::BTreeMap;

/// A display-only sample on the axes of a guest's parts. No world addresses,
/// material quantities or authority over loads. This fits even a full PLAY.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finish(pub [[u8; 32]; 8]);
impl Finish {
    /// The remaining two rows picture the rider. A pedestrian's next
    /// own sample can use all eight again, with finer bins.
    pub const MOTORCYCLE: usize = 192;
    /// 0xff is outside the pigment palette. For the time between leaving
    /// the bike and the next coat packet, retain the four original bins
    /// per garment piece without inventing any more detail.
    const DISMOUNTED: u8 = 0xff;
    pub fn dismounted(mut self) -> Self {
        let bytes = self.0.as_flattened_mut();
        bytes[..Self::MOTORCYCLE].fill(0);
        if bytes[Self::MOTORCYCLE..].iter().any(|&b| b != 0) {
            bytes[0] = Self::DISMOUNTED;
        }
        self
    }
    pub fn rider_only(&self) -> bool {
        self.0[0][0] == Self::DISMOUNTED
    }
}

/// Brake lamps, where the driver looks, and travel and tyre squash in mm.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trim {
    pub brake: bool,
    pub gaze: i8,
    pub travel: [i16; 4],
    pub squash: [u8; 4],
}

/// A local seat preference is honored only on admission. The connection,
/// never a subsequent packet, selects the truck that a player controls.
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub struct Input {
    pub seat: Option<u8>,
    pub session: u64,
    pub ack: Option<oxel_chunks::Digest>,
    /// Ground can be unchanged while a fine print changes.
    pub view: u64,
    /// Zero in interactive play. In a film all participants submit one
    /// sample for the same tick before the host takes a step.
    pub film: u8,
    pub map: Map,
    pub craft: Option<Kind>,
    /// While changing craft this can be the last picture of the departing one.
    pub finish: Option<(Kind, Finish)>,
    pub drive: Controls,
    pub look: [f64; 2],
    pub action: Option<Action>,
    pub run: Run,
    pub crouch: bool,
    pub jump: bool,
    pub lift: i8,
    pub crew: oxel_boat::skiff::Orders,
    pub dig: Option<[f64; 2]>,
    pub leave: bool,
}

impl Input {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let input: Self = state::decode(*b"PLAY", VERSION, bytes)?;
        ensure!(
            input.seat.is_none_or(|s| usize::from(s) < SEATS)
                && usize::from(input.film) <= SEATS
                && input.look.iter().all(|x| x.is_finite())
                && (-1..=1).contains(&input.lift)
                && input.craft != Some(Kind::Wood)
                && (!input.craft.is_some_and(Kind::boat) || input.map == Map::Lake)
                && (-1.0..=1.0).contains(&input.crew.side)
                && [input.drive.steer, input.drive.throttle]
                    .into_iter()
                    .all(|x| (-1.0..=1.0).contains(&x))
                && input.dig.is_none_or(|at| at.iter().all(|x| x.is_finite())),
            "invalid controls"
        );
        Ok(input)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GuestRow {
    pub id: usize,
    pub kind: Kind,
    pub owner: Option<u8>,
    pub driver: Option<u8>,
    pub length: f64,
    pub trim: Option<Trim>,
    pub aboard: Option<crate::Aboard>,
    pub crew: Option<crate::Crew>,
    pub finish: Option<Finish>,
    #[serde(with = "picture")]
    pub pose: Pose,
}

impl GuestRow {
    pub(crate) fn shows_finish(&self, seat: u8, area: Window) -> bool {
        self.driver != Some(seat) && area.contains(crate::tile(self.pose.at.cell))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Pose {
    pub at: Location,
    pub turn: [f64; 4],
    pub velocity: [f64; 3],
    /// World positions and world turns of vehicle hubs. A nearby falling
    /// walker sends the 19 major pivots in oxel_walker::skeleton::Joint
    /// order, Pelvis through FootR. Two entries mean the left and right
    /// handholds while walking a bike. Empty when distant or walking free.
    pub hubs: Vec<(Location, [f64; 4])>,
    /// Side stand stroke. A fully deployed shoe is 255.
    pub stand: u8,
    /// How far down the hips of a walker are who lifts something, cm, and how far the back
    /// bows, in hundredths of a radian. Both 0 for everybody else.
    pub squat: [u8; 2],
    pub asleep: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Frame {
    pub tick: u64,
    pub seat: u8,
    pub guests: Vec<GuestRow>,
    pub dug: [u32; SEATS],
    pub lag_ms: u32,
    /// Why their motorcycle does not do what they want of it.
    pub says: Option<oxel_walker::motorcycle::Why>,
    /// Fully merged on the connection worker before a slow renderer can
    /// drop any intervening poses.
    #[serde(skip)]
    pub prints: Option<std::sync::Arc<oxel_ground::Imprints>>,
    #[serde(with = "crate::visible::deltas")]
    pub cells: Vec<Cell>,
    pub area: Window,
}

pub(crate) const PAGE_CELLS: usize = 8192;

#[derive(Default, Clone)]
pub(crate) struct Stream {
    sequence: u64,
    worker: std::sync::Arc<std::sync::Mutex<Feed>>,
}
impl Stream {
    pub(crate) fn accepts(&self, input: &Input, root: oxel_chunks::Digest) -> bool {
        input.ack == Some(root) && input.view == self.sequence
    }
}
#[derive(Default)]
struct Feed {
    previous: crate::visible::Previous,
    marks: marks::Sender,
}

impl Frame {
    /// Merge before the mailbox drops intermediate poses. Keep distant
    /// entries for re-entry, but only display them inside the host window.
    pub(crate) fn apply_finishes(&mut self, cache: &mut BTreeMap<usize, Finish>) {
        for row in &mut self.guests {
            if !row.shows_finish(self.seat, self.area) {
                row.finish = None;
            } else if let Some(f) = row.finish {
                cache.insert(row.id, f);
            } else {
                row.finish = cache.get(&row.id).copied();
            }
        }
    }

    pub fn mine(&self) -> Option<&GuestRow> {
        self.guests
            .iter()
            .find(|g| g.driver == Some(self.seat) && g.kind != Kind::Wood)
    }

    /// Every page belongs to this one tick. Never re-sample a moving host
    /// halfway through the first view, even on a slow connection.
    pub fn pages(self) -> impl ExactSizeIterator<Item = std::io::Result<Vec<u8>>> {
        self.pages_since(Stream::default(), true, None)
    }

    pub(crate) fn hosted(
        self,
        stream: &mut Stream,
        reset: bool,
        world: &oxel_ground::Domain,
        input_bytes: usize,
    ) -> impl ExactSizeIterator<Item = std::io::Result<Vec<u8>>> + use<> {
        stream.sequence += 1;
        let plan = marks::Plan::capture(world, self.area, input_bytes);
        self.pages_since(stream.clone(), reset, Some(plan))
    }

    fn pages_since(
        mut self,
        stream: Stream,
        reset: bool,
        mut plan: Option<marks::Plan>,
    ) -> impl ExactSizeIterator<Item = std::io::Result<Vec<u8>>> {
        self.shorten();
        let mut cells = std::mem::take(&mut self.cells).into_iter();
        let pages = cells.len().div_ceil(PAGE_CELLS).max(1);
        let mut total = 0;
        (0..pages).map(move |i| {
            self.cells.clear();
            self.cells.extend(cells.by_ref().take(PAGE_CELLS));
            let mut feed = stream.worker.lock().expect("one writer per seat");
            feed.previous
                .convert(&mut self.cells, self.area, reset && i == 0, true);
            let last = i + 1 == pages;
            let motion = plan
                .as_mut()
                .filter(|_| last)
                .map(|p| feed.marks.begin(p, self.area, stream.sequence, reset));
            // Compress the motion with the poses and cells. A fragment of
            // an already compressed print tile follows on the final page.
            let mut bytes = miniz_oxide::deflate::compress_to_vec_zlib(
                &state::encode(*b"VIEW", VERSION, &(reset, &self, &motion))?,
                6,
            );
            total += bytes.len() + 2;
            let tail = match &plan {
                Some(p) if last => feed.marks.finish(p, self.area, total)?,
                _ => Vec::new(),
            };
            bytes.extend_from_slice(&tail);
            bytes.extend((tail.len() as u16).to_le_bytes());
            Ok(bytes)
        })
    }

    fn append(
        view: &mut Option<Self>,
        bytes: &[u8],
        reader: &mut marks::Receiver,
    ) -> std::io::Result<bool> {
        let (bytes, &len) = bytes
            .split_last_chunk::<2>()
            .ok_or_else(|| state::invalid("short view"))?;
        let split = bytes
            .len()
            .checked_sub(usize::from(u16::from_le_bytes(len)))
            .ok_or_else(|| state::invalid("short print view"))?;
        let (bytes, tail) = bytes.split_at(split);
        let payload = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(bytes, 8 << 20)
            .map_err(|_| state::invalid("invalid view compression"))?;
        let (reset, page, motion): (bool, Self, Option<marks::Motion>) =
            state::decode(*b"VIEW", VERSION, &payload)?;
        if usize::from(page.seat) >= SEATS || page.cells.len() > PAGE_CELLS {
            return Err(state::invalid("invalid view page"));
        }
        if let Some(first) = view {
            if first.prints.is_some()
                || first.tick != page.tick
                || first.seat != page.seat
                || first.area != page.area
                || first.guests != page.guests
                || first.dug != page.dug
                || first.lag_ms != page.lag_ms
                || first.says != page.says
                || page.cells.is_empty()
            {
                return Err(state::invalid("mixed view pages"));
            }
            first.cells.extend(page.cells);
        } else {
            *view = Some(page);
        }
        if let Some(m) = motion {
            let frame = view.as_mut().expect("checked page");
            frame.prints = Some(reader.apply(frame.area, reset, m, tail)?);
        } else if !tail.is_empty() {
            return Err(state::invalid("orphan print data"));
        }
        Ok(reset)
    }
}

/// A short-lived public DER certificate shared only between processes on
/// this computer. The private key never leaves the server endpoint.
pub fn certificate(at: SocketAddrV4) -> PathBuf {
    std::env::temp_dir().join(format!("oxel-loopback-{}.der", at.port()))
}

pub struct Client {
    pub(crate) link: Link,
    pub received: usize,
    pub sent: usize,
    ack: Option<oxel_chunks::Digest>,
    marks: marks::Receiver,
    previous: crate::visible::Previous,
    sent_finish: Option<(Kind, Finish)>,
    finishes: BTreeMap<usize, Finish>,
}

impl Client {
    pub fn connect(at: SocketAddrV4) -> Result<Self> {
        ensure!(
            *at.ip() == Ipv4Addr::LOCALHOST && at.port() != 0,
            "expected 127.0.0.1:<port>"
        );
        let cert = std::fs::read(certificate(at))?;
        ensure!(cert.len() <= 4096, "bad local certificate");
        Ok(Self {
            link: Link::connect(at, cert)?,
            received: 0,
            sent: 0,
            ack: None,
            marks: Default::default(),
            previous: Default::default(),
            sent_finish: None,
            finishes: Default::default(),
        })
    }

    pub fn exchange(&mut self, mut input: Input) -> Result<Frame> {
        input.ack = self.ack;
        input.view = self.marks.sequence;
        let finish = input.finish;
        if finish == self.sent_finish {
            input.finish = None;
        }
        let data = state::encode(*b"PLAY", VERSION, &input)?;
        self.sent += data.len();
        let mut view = None;
        let mut full = None;
        self.received += self.link.exchange(&data, |page| {
            let reset = Frame::append(&mut view, page, &mut self.marks)?;
            if full.replace(reset).is_some_and(|old| old != reset) {
                return Err(state::invalid("mixed view bases"));
            }
            Ok(())
        })?;
        let mut frame = view.ok_or_else(|| anyhow::anyhow!("host refused seat or input"))?;
        ensure!(
            frame.prints.is_some() || self.marks.sequence == 0,
            "missing last view page"
        );
        self.previous
            .convert(&mut frame.cells, frame.area, full.unwrap_or(true), false);
        frame.wheels()?;
        self.sent_finish = finish;
        frame.apply_finishes(&mut self.finishes);
        self.ack = Some(frame.area.root);
        Ok(frame)
    }
}

#[test]
fn only_finite_controls_and_local_seats() {
    let mut input = Input::default();
    let valid = |p: &Input| Input::parse(&state::encode(*b"PLAY", VERSION, p).unwrap()).is_ok();
    assert!(valid(&input));
    let full = Input {
        seat: Some(1),
        session: u64::MAX,
        ack: Some([u8::MAX; 32]),
        view: u64::MAX,
        dig: Some([1., 1.]),
        action: Some(Action::Grab),
        ..input
    };
    for kind in [Kind::Pickup, Kind::Motorcycle] {
        let full = Input {
            craft: Some(kind),
            finish: Some((kind, Finish([[u8::MAX; 32]; 8]))),
            ..full
        };
        let bytes = state::encode(*b"PLAY", VERSION, &full).unwrap();
        assert!(
            bytes.len() <= 512,
            "PLAY {VERSION} uses {} bytes",
            bytes.len()
        );
        assert_eq!(Input::parse(&bytes).unwrap().finish, full.finish);
    }
    input.seat = Some(SEATS as u8);
    assert!(!valid(&input));
    input.seat = Some(1);
    input.drive.throttle = -1.1;
    assert!(!valid(&input));
    input.drive.throttle = 1.;
    input.dig = Some([f64::NAN, 0.]);
    assert!(!valid(&input));
    input.dig = Some([0., -100.]);
    assert!(valid(&input));
}

#[test]
fn large_compact_rejoin_crosses_page_boundaries() -> Result<()> {
    use crate::net::transport::local::{Event, Listener};
    let mut listener = Listener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
    let mut client = Client {
        link: Link::connect(listener.address, listener.certificate.clone())?,
        received: 0,
        sent: 0,
        ack: None,
        marks: Default::default(),
        previous: Default::default(),
        sent_finish: None,
        finishes: Default::default(),
    };
    let at = Location::ZERO;
    let cell = None;
    let n = 8 * PAGE_CELLS + 1;
    let saved = Frame {
        tick: 601,
        area: Window::new(at, [0; 32]),
        seat: 0,
        guests: Vec::new(),
        dug: [3; SEATS],
        prints: None,
        lag_ms: 0,
        says: None,
        cells: (0..n).map(|i| ([i as i128, 0], cell)).collect(),
    };
    let received = std::thread::scope(|s| -> Result<_> {
        let run = s.spawn(|| client.exchange(Input::default()));
        let Some(Event::Request(call)) = listener.events.blocking_recv() else {
            anyhow::bail!("no admission request");
        };
        call.pages(saved.pages());
        run.join().expect("returning driver")
    })?;
    assert!(client.received < 1 << 20);
    assert_eq!(received.tick, 601);
    assert_eq!(received.cells.len(), n);
    for (i, row) in received.cells.iter().enumerate() {
        assert_eq!(*row, ([i as i128, 0], cell));
    }
    Ok(())
}

#[test]
fn a_run_mode_occupies_one_checked_byte() {
    let send = |run| {
        let packet = state::encode(
            *b"PLAY",
            VERSION,
            &Input {
                run,
                ..Input::default()
            },
        )
        .unwrap();
        state::payload(*b"PLAY", VERSION, &packet).unwrap().to_vec()
    };
    let walk = send(Run::Walk);
    let sprint = send(Run::Sprint);
    let diff: Vec<_> = walk
        .iter()
        .zip(sprint.iter())
        .enumerate()
        .filter(|(_, (x, y))| x != y)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(walk.len(), sprint.len());
    let [i] = diff.as_slice() else {
        panic!("changed input positions {diff:?}")
    };
    for code in 0..=255 {
        let mut bytes = walk.clone();
        bytes[*i] = code;
        let packet = state::envelope(*b"PLAY", VERSION, &bytes).unwrap();
        let input = Input::parse(&packet);
        match code {
            0 => assert_eq!(input.unwrap().run, Run::Walk),
            1 => assert_eq!(input.unwrap().run, Run::Distance),
            2 => assert_eq!(input.unwrap().run, Run::Sprint),
            _ => assert!(input.is_err(), "accepted pace {code}"),
        }
    }
}
