//! Measure a durable writer and one waiting reader, or a large clean restart.
use oxel_chunks::*;
use std::{
    io,
    path::Path,
    sync::mpsc::sync_channel,
    thread,
    time::{Duration, Instant},
};

const SCHEMA: [Quantity; 1] = [Quantity {
    id: 1,
    merge: Merge::Replace,
}];
const BAND: Band = Band {
    quantity: 1,
    step: 1,
};

fn open(path: &Path) -> io::Result<WorldStore> {
    WorldStore::open(path, 11, 42, 3, &SCHEMA)
}
fn address(i: usize) -> Address {
    Address::flat(8, [(i % 2048) as i128, (i / 2048) as i128, -1])
}

#[expect(
    clippy::disallowed_methods,
    reason = "time the writer outside the simulation"
)]
fn measure(path: &Path, n: usize) -> io::Result<()> {
    let db = open(path)?;
    let mut parent = db.head()?;
    thread::scope(|s| -> io::Result<()> {
        let (tx, rx) = sync_channel::<(Commit, Instant, u8)>(1);
        let (ack, seen) = sync_channel(1);
        let reader = &db;
        let handle = s.spawn(move || -> io::Result<()> {
            for (c, t, value) in rx {
                let delay = t.elapsed();
                assert_eq!(reader.head()?, c);
                let data = reader
                    .read(c.root, address(n - 1), BAND)?
                    .expect("latest band");
                assert_eq!(data[0], value);
                ack.send(delay).expect("writer alive");
            }
            Ok(())
        });
        let mut deadline = Instant::now();
        for i in 0..=40u8 {
            // One changed 16 by 16 plane of i16 samples per cube.
            let arrays = (0..n)
                .map(|k| {
                    let mut v = [i; 512];
                    v[8..16].copy_from_slice(&(k as u64).to_le_bytes());
                    v
                })
                .collect::<Vec<_>>();
            let edits = arrays
                .iter()
                .enumerate()
                .map(|(k, v)| Edit {
                    address: address(k),
                    band: BAND,
                    values: Some(v),
                })
                .collect::<Vec<_>>();
            if i != 0 {
                thread::sleep(deadline.saturating_duration_since(Instant::now()));
            }
            let start = Instant::now();
            let prepared = db.prepare(parent, &edits, &[])?;
            let bytes = prepared.bytes();
            let built = Instant::now();
            parent = db.publish(prepared)?;
            let done = Instant::now();
            tx.send((parent, done, i)).expect("reader alive");
            let wake = seen.recv().expect("checked data");
            if i == 0 {
                deadline = Instant::now();
            } else {
                deadline += Duration::from_millis(50);
                println!(
                    "{n} {i} {bytes} {} {} {} {} {}",
                    (built - start).as_micros(),
                    (done - built).as_micros(),
                    wake.as_micros(),
                    start.elapsed().as_micros(),
                    done.saturating_duration_since(deadline).as_micros()
                );
            }
        }
        drop(tx);
        handle.join().expect("reader completed")
    })?;
    drop(db);
    eprintln!(
        "{n} cubes, {} bytes after 41 commits",
        path.metadata()?.len()
    );
    Ok(())
}

#[expect(
    clippy::disallowed_methods,
    reason = "time clean restarts outside the simulation"
)]
fn restart(path: &Path) -> io::Result<()> {
    const COUNT: usize = 2_000_000;
    const BATCH: usize = 20000;
    let db = open(path)?;
    let mut c = db.head()?;
    let start = Instant::now();
    for first in (0..COUNT).step_by(BATCH) {
        let values = (first..first + BATCH)
            .map(|i| (i as u64).to_le_bytes())
            .collect::<Vec<_>>();
        let edits = values
            .iter()
            .enumerate()
            .map(|(j, v)| Edit {
                address: address(first + j),
                band: BAND,
                values: Some(v),
            })
            .collect::<Vec<_>>();
        c = db.commit(c, &edits, &[])?;
        eprintln!("{} cubes in {:?}", first + BATCH, start.elapsed());
    }
    drop(db);
    println!("{} bytes on disk", path.metadata()?.len());
    for _ in 0..6 {
        let start = Instant::now();
        let db = open(path)?;
        assert_eq!(db.head()?, c);
        assert_eq!(
            db.read(c.root, address(COUNT - 1), BAND)?
                .expect("last cube"),
            ((COUNT - 1) as u64).to_le_bytes()
        );
        println!("{:?}", start.elapsed());
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let dir = tempfile::tempdir_in(".")?;
    if std::env::args().nth(1).as_deref() == Some("restart") {
        restart(&dir.path().join("large"))
    } else {
        for n in [10, 100, 1000] {
            measure(&dir.path().join(n.to_string()), n)?;
        }
        Ok(())
    }
}
