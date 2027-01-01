use super::*;
use crate::{Frame, Input, SEATS, Stream};
use oxel_ground::{Column, Contact, Location, Texel, Underside};

fn dirt(_: [f64; 2]) -> Column {
    Column {
        soil: [0., 0., 0.35, 0.],
        ..Default::default()
    }
}

fn load(at: Location, speed: f64, dt: f64, origin: Location) -> Contact {
    Contact {
        wheel: Some(7),
        point: at.relative_to(origin),
        normal: [0., 1., 0.],
        forward: [0., 0., 1.],
        normal_load: 3900.,
        pressure: 65000.,
        length: 0.2,
        width: 0.3,
        sinkage: 0.025,
        hub_speed: speed,
        dt,
        ..Default::default()
    }
}

#[derive(Default)]
struct Viewer {
    stream: Stream,
    receiver: Receiver,
    ack: Input,
}

impl Viewer {
    fn frame(&mut self, area: Window, world: &Domain) -> io::Result<Vec<u8>> {
        let reset = !self.stream.accepts(&self.ack, area.root);
        Frame {
            tick: 1,
            seat: 0,
            guests: vec![],
            dug: [0; SEATS],
            lag_ms: 0,
            says: None,
            area,
            cells: vec![],
            prints: None,
        }
        .hosted(&mut self.stream, reset, world, 100)
        .next()
        .expect("one page")
    }
    fn read(&mut self, page: &[u8]) -> io::Result<Arc<Imprints>> {
        let mut view = None;
        Frame::append(&mut view, page, &mut self.receiver)?;
        let frame = view.unwrap();
        self.ack.ack = Some(frame.area.root);
        self.ack.view = self.receiver.sequence;
        Ok(frame.prints.unwrap())
    }
    fn see(&mut self, area: Window, world: &Domain) -> io::Result<Arc<Imprints>> {
        let page = self.frame(area, world)?;
        self.read(&page)
    }
}

/// Same displayed words and every visible cover. Ignore a blank cell's
/// interpolation at a window boundary, where the other tile is absent.
fn same(host: &Imprints, seen: &Imprints, area: Window) -> bool {
    let mut a = vec![Texel::default(); 256 * 256];
    let mut b = a.clone();
    let mut va = [[0; 4]; 256];
    let mut vb = va;
    let mut count = 0;
    for key in host.changed_since(0).filter(|&k| area.contains(k)) {
        if !host.read(key, &mut a) {
            continue;
        }
        count += 1;
        if !seen.read(key, &mut b) || a != b {
            return false;
        }
        host.veil(key, &mut va);
        seen.veil(key, &mut vb);
        if a.iter().enumerate().any(|(i, t)| {
            let c = i / 4096 * 16 + i % 256 / 16;
            *t != Texel::default() && va[c] != vb[c]
        }) {
            return false;
        }
    }
    count > 0 && count == seen.len()
}

#[test]
fn two_views_recover_a_lost_page_ignore_a_late_page_and_return() -> io::Result<()> {
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut w = Domain::new_empty(dirt);
        let mut first = Viewer::default();
        let mut second = Viewer::default();
        let mut last = None;
        // The physical root stays the same throughout. Even a missing
        // print-only view must invalidate the old baseline.
        let area = Window::new(Location::ZERO, [7; 32]);
        let away = Window::new(Location::at_cell(-1200, 40), [7; 32]);
        let foot = Underside::block(0.21, 0.12);
        let mut next = 0.;
        let mut views = 0;
        let mut wrong = 0;
        for i in 0..hz {
            let z = 6. * (i as f64 * dt) - 2.;
            let centre = Location::new(-0.8, -0.025, z);
            w.step_with(dt, centre, |g, o, d| {
                g.apply(load(centre, 6., d, o));
                if i == 0 {
                    let mut c = load(Location::new(1.5, -0.025, 0.4), 0., d, o);
                    c.wheel = Some(8);
                    g.apply_shape(c, &foot);
                }
            });
            if i as f64 * dt + 1e-9 < next {
                continue;
            }
            next += 0.05;
            let good = first.see(area, &w)?;
            if !same(w.imprints(), &good, area) {
                wrong += 1;
            }
            let page = second.frame(area, &w)?;
            if views == 4 {
                last = Some(page);
            } else {
                let shown = second.read(&page)?;
                assert!(shown.changed_since(0).all(|k| area.contains(k)));
                if views == 5 {
                    assert!(second.read(last.take().as_ref().unwrap()).is_err());
                    assert_eq!(second.receiver.sequence, second.ack.view);
                }
            }
            views += 1;
        }
        assert_eq!(views, 20);
        assert!(
            first.receiver.marks.picture().stamp([0, 0]).is_some(),
            "no footprint"
        );
        w.set_imprints_enabled(false);
        let mut settled = false;
        for _ in 0..hz * 2 {
            w.step_empty(dt, Location::ZERO);
            let a = first.see(area, &w)?;
            let b = second.see(area, &w)?;
            if same(w.imprints(), &a, area) && same(w.imprints(), &b, area) {
                settled = true;
                break;
            }
        }
        println!(
            "{hz} Hz, {wrong}/20 views needed correction, {} host tiles",
            w.imprints().len()
        );
        assert_eq!(wrong, 0);
        assert!(settled);
        assert!(second.see(away, &w)?.is_empty());
        for _ in 0..hz {
            w.step_empty(dt, Location::ZERO);
            if same(w.imprints(), second.see(area, &w)?.as_ref(), area) {
                break;
            }
        }
        assert!(same(w.imprints(), &second.receiver.marks.picture(), area));
        let blank = Domain::new_empty(dirt);
        // Model removal of the last print with the clock still running.
        let mut plan = Plan::capture(&blank, area, 100);
        plan.time = w.diagnostics().time + 0.1;
        let seq = second.receiver.sequence + 1;
        let mut feed = second.stream.worker.lock().unwrap();
        let m = feed.marks.begin(&mut plan, area, seq, false);
        assert_ne!(m.clear, 0);
        assert!(second.receiver.apply(area, false, m, &[])?.is_empty());
    }
    Ok(())
}

#[test]
fn a_stalled_connection_keeps_one_bounded_tile_and_serves_the_nearest_first() -> io::Result<()> {
    let mut world = Domain::new_empty(dirt);
    let area = Window::new(Location::ZERO, [1; 32]);
    for k in 1..=10 {
        let p = Location::new(1., -0.02, 0.2 + 0.12 * k as f64);
        world.step_with(1. / 60., p, |g, o, d| g.apply(load(p, 7.2, d, o)));
    }
    let mut plan = Plan::capture(&world, area, 0);
    let tile = plan.tiles[&area.centre].clone();
    plan.tiles.clear();
    for i in 0..TILES {
        plan.tiles.insert(area.at_slot(i as u8)?, tile.clone());
    }
    let mut tx = Sender::default();
    let motion = tx.begin(&mut plan, area, 1, true);
    assert_eq!(motion.pending.count_ones(), TILES as u32);
    // Leave just enough credit to begin the nearest tile this turn.
    let body = tx.finish(&plan, area, tx.credit as usize - 16 - MIN_PART - 1)?;
    let parts: Vec<Part> = state::decode(*b"INKS", 1, &body)?;
    assert_eq!(parts.len(), 1);
    assert_eq!(area.at_slot(parts[0].slot)?, area.centre);
    assert!(parts[0].last.is_none());
    assert!(tx.sending.as_ref().unwrap().data.len() <= BLOCK);
    for seq in 2..100 {
        plan.time += 0.05;
        tx.begin(&mut plan, area, seq, false);
        assert!(tx.finish(&plan, area, 6000)?.is_empty());
        assert_eq!(tx.known.len(), TILES);
        assert!(tx.sending.as_ref().is_none_or(|s| s.data.len() <= BLOCK));
    }
    assert!(tx.sending.is_none());
    assert!(tx.known[&area.centre].snapshot);
    plan.time += 0.25;
    tx.begin(&mut plan, area, 100, false);
    let body = tx.finish(&plan, area, 0)?;
    let parts: Vec<Part> = state::decode(*b"INKS", 1, &body)?;
    assert_eq!(area.at_slot(parts[0].slot)?, area.centre);
    assert_eq!(parts[0].start, Some((tile.revision(), plan.time)));
    let key = area.at_slot(0)?;
    assert!(area.at_slot(TILES as u8).is_err());
    let mut rx = Receiver::default();
    let mut rejected = false;
    for seq in 1..=20 {
        let m = Motion {
            sequence: seq,
            time: seq as f64,
            pending: 1,
            ..Default::default()
        };
        let fragment = Part {
            slot: 0,
            start: (seq == 1).then_some((1, 0.)),
            last: None,
            bytes: vec![0; 8000],
        };
        let data = state::encode(*b"INKS", 1, &[fragment])?;
        if rx.apply(area, false, m, &data).is_err() {
            rejected = true;
            break;
        }
    }
    assert!(rejected);
    assert!(rx.marks.picture().stamp(key).is_none());
    Ok(())
}

mod own;
