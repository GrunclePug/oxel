use oxel_chunks::*;
use std::{
    cell::Cell,
    fs::File,
    io::{self, Write},
};

struct Field {
    file: Option<File>,
    calls: Cell<usize>,
    edit: Option<[u8; 4]>,
}
fn value([i, j, h]: [u32; 3]) -> [u8; 4] {
    (i + 100 * j + 10000 * h).to_le_bytes()
}
impl Source for Field {
    type Reader = File;
    fn open(&self, _: Address, quantity: u16) -> io::Result<Option<File>> {
        assert_eq!(quantity, 7);
        self.file.as_ref().map(File::try_clone).transpose()
    }
    fn edits(
        &self,
        _: Address,
        _: u16,
        _: Slice,
        mut put: impl FnMut([u32; 3], &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if let Some(v) = self.edit {
            put([4, 0, 0], &v)?;
        }
        Ok(())
    }
    fn generate(
        &self,
        _: Address,
        _: u16,
        at: [u32; 3],
        _: [u32; 3],
        out: &mut [u8],
    ) -> io::Result<()> {
        self.calls.set(self.calls.get() + 1);
        out.copy_from_slice(&value(at));
        Ok(())
    }
}

#[test]
fn slices_are_exact_with_or_without_a_file() {
    let address = Address::flat(1, [0; 3]);
    for depth in [1, 8] {
        let end = [16, 8, depth];
        let layout = Layout::new(end, 8, 4).unwrap();
        let mut full = vec![[0; 4]; 128 * depth as usize];
        let mut seen = vec![false; full.len()];
        for h in 0..depth {
            for j in 0..8 {
                for i in 0..16 {
                    let at = [i, j, h];
                    let k = layout.index(at).unwrap();
                    assert!(!seen[k]);
                    seen[k] = true;
                    full[k] = value(at);
                }
            }
        }
        assert!(seen.iter().all(|x| *x));
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(full.as_flattened()).unwrap();
        let disk = Field {
            file: Some(file),
            calls: Cell::new(0),
            edit: None,
        };
        for step in [[1; 3], [2; 3], [4; 3], [8; 3], [3, 1, 5]] {
            let prefix = step[0] != 3;
            let start = if prefix { [0; 3] } else { [1, 2, 0] };
            let q = Slice { start, end, step };
            let mut expected = Vec::new();
            for h in (0..depth).step_by(step[2] as usize) {
                for j in (start[1]..8).step_by(step[1] as usize) {
                    for i in (start[0]..16).step_by(step[0] as usize) {
                        let at = [i, j, h];
                        let k = if prefix {
                            layout.index(at).unwrap()
                        } else {
                            expected.len()
                        };
                        expected.push((k, value(at)));
                    }
                }
            }
            expected.sort();
            let expected = expected.into_iter().map(|(_, v)| v).collect::<Vec<_>>();
            let generated = Field {
                file: None,
                calls: Cell::new(0),
                edit: None,
            };
            for source in [&generated, &disk] {
                let mut into = vec![255; expected.len() * 4];
                let order = layout.slice(source, address, 7, q, &mut into).unwrap();
                assert_eq!(
                    order,
                    if prefix {
                        Order::Hierarchical
                    } else {
                        Order::Rows
                    }
                );
                assert_eq!(into, expected.as_flattened());
            }
            assert_eq!(generated.calls.get(), expected.len());
            assert_eq!(disk.calls.get(), 0);
        }
        let q = Slice {
            start: [0; 3],
            end,
            step: [0; 3],
        };
        assert!(layout.slice(&disk, address, 7, q, &mut []).is_err());
        // The coarsest sample must not read beyond the short prefix.
        disk.file.as_ref().unwrap().set_len(8).unwrap();
        assert!(
            layout
                .slice(&disk, address, 7, Slice { step: [8; 3], ..q }, &mut [0; 8])
                .is_ok()
        );
        assert!(
            layout
                .slice(
                    &disk,
                    address,
                    7,
                    Slice { step: [1; 3], ..q },
                    full.as_flattened_mut()
                )
                .is_err()
        );
    }
}

#[test]
fn a_mixed_level_edge_has_four_subfaces_without_gaps() {
    let a = Address::planet(1, 3, [4, 7, -2]).unwrap();
    let next = a.neighbour(Side::North).unwrap();
    let mut children = next.touching_children().unwrap();
    children.sort();
    assert!(children.windows(2).all(|w| w[0] != w[1]));
    for child in children {
        assert_eq!(child.parent(), Some(next.address));
        assert_eq!(
            child.neighbour(next.back).unwrap().address.parent(),
            Some(a)
        );
    }
}

#[test]
fn zero_is_a_real_edit_over_a_generated_region() {
    let layout = Layout::new([8, 8, 1], 8, 4).unwrap();
    assert_eq!(layout.between(4, 2).unwrap(), 16..64);
    let q = Slice {
        start: [0; 3],
        end: [8, 8, 1],
        step: [4; 3],
    };
    let a = Address::flat(1, [0; 3]);
    for edit in [Some([0; 4]), None] {
        let field = Field {
            file: None,
            calls: Cell::new(0),
            edit,
        };
        let mut out = [0; 16];
        layout.slice(&field, a, 7, q, &mut out).unwrap();
        assert_eq!(&out[4..8], &edit.unwrap_or(value([4, 0, 0])));
        assert_eq!(&out[8..12], &value([0, 4, 0]));
    }
}
