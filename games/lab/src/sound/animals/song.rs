//! Call opportunities have dates on the world clock. A long frame can
//! cross several, and two readings of a paused world cross none.
use super::{Caller, Kind, Location, draw, habitat::Hours};
use crate::{craft::Shown, field::Report};
use glam::DVec3;
use oxel_ground::systems::Time;

#[derive(Clone, Copy)]
pub(super) struct Sun {
    pub day: f64,
    /// Sine of elevation.
    pub up: f64,
    pub morning: bool,
}

impl Sun {
    pub fn at(report: &Report, now: Time) -> Self {
        if let Some(sky) = &report.sky {
            let weather = sky.sky.at(now);
            let site = sky.sky.site();
            let days = weather.clock / 86_400. + site.longitude / 360.;
            Self {
                day: days.rem_euclid(crate::weather::YEAR),
                up: site.axes(weather.light.sun)[1],
                morning: days.rem_euclid(1.) < 0.5,
            }
        } else {
            let map = report.map;
            Self {
                day: map.climate.day,
                up: f64::from(map.sun.elevation).to_radians().sin(),
                morning: map.sun.azimuth.rem_euclid(360.) < 180.,
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Conditions {
    pub sun: Sun,
    pub celsius: f64,
    pub wind: f64,
    pub rain: f64,
}

fn ramp(from: f64, to: f64, x: f64) -> f64 {
    ((x - from) / (to - from)).clamp(0., 1.)
}

impl Conditions {
    // Chance of singing on the next opportunity. These gradual thresholds
    // approximate the seasonal and weather effects on a singing bout.
    // https://pmc.ncbi.nlm.nih.gov/articles/PMC4375366/
    pub fn activity(self, caller: &Caller) -> f64 {
        let Self {
            sun: Sun { up, day, morning },
            celsius,
            wind,
            rain,
        } = self;
        let rule = caller.rule;
        let warm = |start, end| ramp(start - 20., start, day) * ramp(end + 20., end, day);
        let daylight = ramp(-0.03, 0.04, up);
        let dusk = ramp(0.24, 0., up);
        let calm = ramp(11., 4., wind) * ramp(6., 0.2, rain);
        let singing = match rule.hours {
            Hours::Early | Hours::Day => {
                let first = if matches!(rule.hours, Hours::Early) {
                    -0.11
                } else {
                    -0.03
                };
                let light = ramp(first, first + 0.07, up);
                let chorus = ramp(0.35, 0.05, up) * if morning { 1. } else { 0.65 };
                let season = 0.14 + 0.86 * warm(78., 196.);
                light * season * (0.22 + 0.78 * chorus) * ramp(-12., 5., celsius)
            }
            Hours::Occasional => daylight * (0.52 + 0.40 * dusk),
            Hours::Night => ramp(0.01, -0.12, up) * (0.74 - 0.32 * warm(110., 210.)),
            Hours::Pool => {
                let season = if rule.kind == Kind::ChorusFrog {
                    warm(91., 187.) * ramp(4., 13., celsius)
                } else {
                    warm(139., 184.) * ramp(10., 18., celsius)
                };
                return season * (0.20 + 0.80 * dusk) * ramp(14., 5., wind) * ramp(20., 4., rain);
            }
            Hours::Meadow => {
                warm(166., 258.)
                    * ramp(14., 25., celsius)
                    * ramp(0., 0.25, up)
                    * ramp(0.9, 0., rain)
            }
            Hours::Evening => {
                warm(170., 268.) * ramp(10., 22., celsius) * dusk * ramp(1.5, 0., rain)
            }
        };
        singing * calm
    }
}

pub(super) struct Disturbance {
    pub at: Location,
    pub radius: f64,
    pub engine: bool,
}

impl Disturbance {
    pub fn from(craft: &Shown) -> Option<Self> {
        if craft.away() {
            return None;
        }
        let at = craft.at;
        if craft.person.is_some() {
            return Some(Self {
                at,
                radius: 7.,
                engine: false,
            });
        }
        let engine = craft.engine.as_ref()?;
        if engine.stalled || engine.turns < 8. {
            return None;
        }
        let speed = (engine.turns / engine.limit.max(1.)).clamp(0., 1.);
        Some(Self {
            at,
            radius: 10. + 47. * speed,
            engine: true,
        })
    }

    fn close(&self, c: &Caller) -> bool {
        if self.at.chart != c.at.chart {
            return false;
        }
        let [x, y, z] = c.at.relative_to(self.at);
        // Listen for footsteps near the foot of the tree, and allow
        // a little more separation for a bird on a high branch.
        let y = y - 0.75 * c.height;
        let radius = self.radius
            * if !self.engine && !c.rule.bird() {
                0.48
            } else {
                1.
            };
        x * x + y * y + z * z < radius * radius
    }
}

#[derive(Clone, Copy)]
pub(super) struct Phrase {
    pub id: u64,
    pub kind: Kind,
    pub start: f64,
    pub take: u8,
}

impl Phrase {
    pub fn end(self) -> f64 {
        self.start + self.kind.take(self.take).seconds()
    }
}

#[derive(Clone, Copy)]
struct Answer {
    at: f64,
    heard: u8,
}

#[derive(Clone, Copy)]
pub(super) struct State {
    pub playing: Option<Phrase>,
    next: f64,
    answer: Option<Answer>,
    last: Option<u8>,
    chance: f64,
    quiet_until: f64,
    startled: bool,
    alarm: u64,
}

fn opportunity(id: u64, period: f64, now: f64) -> f64 {
    // A different phase at each home, then jitter each interval.
    let phase = draw(id ^ 0x231b);
    let slot = (now / period - phase).floor();
    let time = |n: f64| (n + phase + 0.2 + 0.6 * draw(id ^ (n as i64 as u64))) * period;
    let t = time(slot);
    if t >= now { t } else { time(slot + 1.) }
}

impl State {
    pub fn new(id: u64, period: f64, now: f64) -> Self {
        Self {
            playing: None,
            next: opportunity(id, period, now),
            answer: None,
            last: None,
            chance: 0.,
            quiet_until: now,
            startled: false,
            alarm: id,
        }
    }

    fn due(&self) -> f64 {
        self.answer.map_or(self.next, |answer| answer.at)
    }

    fn busy(&self, at: f64) -> bool {
        at < self.quiet_until || self.playing.is_some_and(|p| p.end() + 0.20 > at)
    }
}

impl Caller {
    fn listen(&mut self, now: f64, conditions: Conditions, nearby: &[Disturbance]) {
        let chance = conditions.activity(self);
        let close = nearby.iter().any(|d| d.close(self));
        let state = &mut self.state;
        let singing = state.playing.is_some_and(|p| p.end() > now);
        if close || chance <= 0. {
            state.answer = None;
            if state.playing.is_some_and(|p| p.kind != Kind::Wings) || chance <= 0. {
                state.playing = None;
            }
        }
        if close && !state.startled {
            // A disturbance advances this sequence once, regardless of
            // when a frame first sees the person cross the boundary.
            state.alarm = draw(state.alarm ^ 0x3a71).to_bits();
            let seed = state.alarm;
            let flutter = if singing { 0.55 } else { 0.15 };
            if self.rule.bird()
                && state.chance > 0.
                && chance > 0.
                && now >= state.quiet_until
                && draw(seed) < flutter
            {
                state.playing = Some(Phrase {
                    id: seed,
                    kind: Kind::Wings,
                    start: now,
                    take: (draw(seed ^ 1) * f64::from(Kind::Wings.variants())) as u8,
                });
            }
        }
        if !close && state.startled {
            state.quiet_until = now + 4. + 7. * draw(state.alarm ^ 2);
        }
        state.startled = close;
        state.chance = if close { 0. } else { chance };
    }

    fn sing(&mut self, neighbours: impl Iterator<Item = Phrase> + Clone) -> Option<Phrase> {
        let s = &mut self.state;
        let at = s.due();
        let reply = s.answer.take();
        let id = self.id ^ at.to_bits();
        s.next = opportunity(self.id, self.rule.period, at + self.rule.period * 0.35);
        if s.busy(at) || s.chance <= 0. || (reply.is_none() && draw(id) >= s.chance) {
            return None;
        }
        let kind = self.rule.kind;
        // Leave a little room for sound in flight. If the whole bank is
        // in use, wait for another opportunity instead of doubling a note.
        let recent = neighbours.filter(|p| p.kind == kind);
        let previous = recent
            .clone()
            .max_by(|a, b| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)));
        let take = (0..kind.variants())
            .filter(|&t| Some(t) != s.last && reply.is_none_or(|r| r.heard != t))
            .filter(|&t| !recent.clone().any(|p| p.take == t && p.end() + 0.18 > at))
            .min_by_key(|&t| {
                (
                    previous.is_some_and(|p| p.take == t),
                    draw(id ^ (0x2160 + u64::from(t))).to_bits(),
                )
            })?;
        s.last = Some(take);
        let p = Phrase {
            id,
            kind,
            start: at,
            take,
        };
        s.playing = Some(p);
        // Only an unsolicited call can invite an answer.
        reply.is_none().then_some(p)
    }
}

// A neighbour may wait for the end of a phrase before replying.
// https://www.sciencedirect.com/science/article/pii/S0003347216000427
fn answer(callers: &mut [Caller], source: usize, song: Phrase) {
    if matches!(song.kind, Kind::Grasshopper | Kind::Cricket) || draw(song.id ^ 2) > 0.38 {
        return;
    }
    let from = callers[source].at;
    let at = song.end() + 0.32 + 1.4 * draw(song.id ^ 3);
    let other = callers
        .iter_mut()
        .enumerate()
        .filter(|(i, c)| {
            *i != source
                && c.rule.kind == song.kind
                && c.state.answer.is_none()
                && c.state.chance > 0.
                && !c.state.busy(at)
        })
        .filter_map(|(_, c)| {
            let d = DVec3::from(c.at.relative_to(from)).length_squared();
            (d < 35. * 35.).then_some((d, c))
        })
        .min_by(|(d, a), (e, b)| d.total_cmp(e).then(a.id.cmp(&b.id)));
    if let Some((_, c)) = other {
        c.state.answer = Some(Answer {
            at,
            heard: song.take,
        });
    }
}

pub(super) fn advance(
    callers: &mut [Caller],
    now: f64,
    nearby: &[Disturbance],
    conditions: impl Fn(&Caller) -> Conditions,
) {
    for c in &mut *callers {
        c.listen(now, conditions(c), nearby);
    }
    // Date order, even when a slow frame crosses both a call and its reply.
    while let Some(i) = callers
        .iter()
        .enumerate()
        .filter(|(_, c)| c.state.due() <= now)
        .min_by(|(_, a), (_, b)| {
            a.state
                .due()
                .total_cmp(&b.state.due())
                .then(a.id.cmp(&b.id))
        })
        .map(|(i, _)| i)
    {
        let (before, rest) = callers.split_at_mut(i);
        let (here, after) = rest.split_at_mut(1);
        let neighbours = before
            .iter()
            .chain(after.iter())
            .filter_map(|c| c.state.playing);
        if let Some(p) = here[0].sing(neighbours) {
            answer(callers, i, p);
        }
    }
}
