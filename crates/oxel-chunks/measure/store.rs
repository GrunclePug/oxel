use redb::{Database, Durability, ReadableDatabase, ReadableTable, TableDefinition};
use std::{
    fs::File,
    hint::black_box,
    io::{Read, Seek, SeekFrom, Write},
    sync::Arc,
    time::Instant,
};
use zarrs::{
    array::{ArrayBuilder, ArraySubset, data_type},
    filesystem::FilesystemStore,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const TABLE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("blocks");
const SIZE: usize = 512;
fn key(i: usize) -> [u8; 50] {
    let mut k = [0; 50];
    k[42..].copy_from_slice(&i.to_be_bytes());
    k
}
fn main() -> Result<()> {
    for level in 0..3 {
        let count = 8192 >> (level * 3);
        let len = 1024 >> (level * 2);
        let dir = tempfile::tempdir_in(".")?;
        let db = Database::create(dir.path().join("kv"))?;
        let durable = Database::create(dir.path().join("sync"))?;
        let mut reg = File::create_new(dir.path().join("region"))?;
        let store = Arc::new(FilesystemStore::new(dir.path().join("zarr"))?);
        let array = ArrayBuilder::new(
            vec![count as u64, SIZE as u64],
            vec![64, SIZE as u64],
            data_type::uint8(),
            0_u8,
        )
        .subchunk_shape(vec![1, SIZE as u64])
        .build(store, "/a")?;
        array.store_metadata()?;
        let mut expected: Vec<u8> = (0..count * SIZE)
            .map(|i| ((i * 37 + i / 512) % 251) as u8)
            .collect();
        for target in [&db, &durable] {
            let txn = target.begin_write()?;
            {
                let mut t = txn.open_table(TABLE)?;
                for (i, data) in expected.chunks_exact(SIZE).enumerate() {
                    t.insert(key(i).as_slice(), data)?;
                }
            }
            txn.commit()?;
        }
        reg.write_all(&expected)?;
        reg.sync_data()?;
        array.store_array_subset(&array.subset_all(), expected.as_slice())?;
        let subset = |start: usize, n: usize| {
            ArraySubset::new_with_ranges(&[start as u64..(start + n) as u64, 0..SIZE as u64])
        };
        let mut seed = 20261227u64;
        let mut stats = [[0.; 5]; 7];
        for round in 0..6 {
            let mut updates = Vec::new();
            for salt in 0..64 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let i = (seed >> 32) as usize % count;
                let data = [(1 + round * 64 + salt) as u8; SIZE];
                expected[i * SIZE..(i + 1) * SIZE].copy_from_slice(&data);
                updates.push((i, data));
            }
            for offset in 0..3 {
                let method = (round + offset) % 3;
                let begin = Instant::now();
                match method {
                    0 => {
                        for (i, data) in &updates {
                            array.store_array_subset(&subset(*i, 1), data.as_slice())?;
                        }
                    }
                    1 => {
                        let mut tx = db.begin_write()?;
                        tx.set_durability(Durability::None)?;
                        {
                            let mut t = tx.open_table(TABLE)?;
                            for (i, data) in &updates {
                                t.insert(key(*i).as_slice(), data.as_slice())?;
                            }
                        }
                        tx.commit()?;
                    }
                    _ => {
                        for (i, data) in &updates {
                            reg.seek(SeekFrom::Start((i * SIZE) as u64))?;
                            reg.write_all(data)?;
                        }
                    }
                }
                let write = begin.elapsed().as_secs_f64() * 1e6;
                let mut read = 0.;
                for j in 0..8 {
                    let first = (j % (count / len)) * len;
                    let begin = Instant::now();
                    let data = match method {
                        0 => array.retrieve_array_subset::<Vec<u8>>(&subset(first, len))?,
                        1 => {
                            let tx = db.begin_read()?;
                            let t = tx.open_table(TABLE)?;
                            let mut data = Vec::with_capacity(SIZE * len);
                            for entry in
                                t.range(key(first).as_slice()..key(first + len).as_slice())?
                            {
                                data.extend_from_slice(entry?.1.value());
                            }
                            data
                        }
                        _ => {
                            let mut data = vec![0; SIZE * len];
                            reg.seek(SeekFrom::Start((first * SIZE) as u64))?;
                            reg.read_exact(&mut data)?;
                            data
                        }
                    };
                    read += begin.elapsed().as_secs_f64() * 1e6;
                    assert_eq!(
                        black_box(&data),
                        &expected[first * SIZE..(first + len) * SIZE]
                    );
                }
                if round > 0 {
                    stats[method][round - 1] = write;
                    stats[method + 3][round - 1] = read / 8.;
                }
            }
            let begin = Instant::now();
            let tx = durable.begin_write()?;
            {
                let mut t = tx.open_table(TABLE)?;
                for (i, data) in &updates {
                    t.insert(key(*i).as_slice(), data.as_slice())?;
                }
            }
            tx.commit()?;
            if round > 0 {
                stats[6][round - 1] = begin.elapsed().as_secs_f64() * 1e6;
            }
            let tx = durable.begin_read()?;
            let t = tx.open_table(TABLE)?;
            for (i, _) in updates {
                assert_eq!(
                    t.get(key(i).as_slice())?.expect("updated key").value(),
                    &expected[i * SIZE..(i + 1) * SIZE]
                );
            }
        }
        for (name, mut times) in [
            "Zwrite", "Kwrite", "Rwrite", "Zread", "Kread", "Rread", "Ksync",
        ]
        .into_iter()
        .zip(stats)
        {
            times.sort_by(f64::total_cmp);
            println!(
                "{level} {name} {:.1} {:.1} {:.1}",
                times[2], times[0], times[4]
            );
        }
    }
    Ok(())
}
