//! Octrees with a signed vertical index. Levels grow towards finer cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Address {
    face: Option<u8>,
    level: u8,
    ijh: [i128; 3],
}

/// The first four follow +i, +j, -i, -j on a chart, then away from and towards the centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    East,
    North,
    West,
    South,
    Up,
    Down,
}

const LATERAL: [Side; 4] = [Side::East, Side::North, Side::West, Side::South];

// (next face, counterclockwise quarter turns), in planet::sphere's right-handed
// frames. Face normals are +X, +Y, -X, -Y, +Z, -Z in that order.
const SEAMS: [[(u8, u8); 4]; 6] = [
    [(1, 0), (4, 0), (3, 0), (5, 0)],
    [(2, 0), (4, 1), (0, 0), (5, 3)],
    [(3, 0), (4, 2), (1, 0), (5, 2)],
    [(0, 0), (4, 3), (2, 0), (5, 1)],
    [(1, 3), (2, 2), (3, 1), (0, 0)],
    [(1, 1), (0, 0), (3, 3), (2, 2)],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Neighbour {
    pub address: Address,
    /// Rotate horizontal vectors into the neighbour's frame by this many quarter turns.
    pub turns: u8,
    pub back: Side,
}

impl Address {
    pub const fn flat(level: u8, ijh: [i128; 3]) -> Self {
        Self {
            face: None,
            level,
            ijh,
        }
    }

    /// A face has 2^level cells along either edge. At h=0 the inner edge is at
    /// the reference radius. At h=-2^level that edge reaches the centre.
    pub fn planet(face: u8, level: u8, ijh: [i128; 3]) -> Option<Self> {
        if face >= 6 || level > 126 {
            return None;
        }
        let n = 1_i128 << level;
        let [i, j, h] = ijh;
        ((0..n).contains(&i) && (0..n).contains(&j) && h >= -n).then_some(Self {
            face: Some(face),
            level,
            ijh,
        })
    }

    pub const fn face(self) -> Option<u8> {
        self.face
    }
    pub const fn level(self) -> u8 {
        self.level
    }
    pub const fn ijh(self) -> [i128; 3] {
        self.ijh
    }

    /// The cell at the reference height on the same chart and level.
    pub const fn surface(mut self) -> Self {
        self.ijh[2] = 0;
        self
    }

    pub fn parent(self) -> Option<Self> {
        Some(Self {
            level: self.level.checked_sub(1)?,
            ijh: self.ijh.map(|x| x.div_euclid(2)),
            ..self
        })
    }

    /// The bits of the octant select the upper half in i, j and h respectively.
    pub fn child(self, octant: u8) -> Option<Self> {
        if octant >= 8 || (self.face.is_some() && self.level == 126) {
            return None;
        }
        let mut ijh = self.ijh;
        for (axis, x) in ijh.iter_mut().enumerate() {
            *x = x
                .checked_mul(2)?
                .checked_add(i128::from((octant >> axis) & 1))?;
        }
        Some(Self {
            level: self.level.checked_add(1)?,
            ijh,
            ..self
        })
    }

    pub fn neighbour(mut self, side: Side) -> Option<Neighbour> {
        let d = side as usize;
        let mut turns = 0;
        let back = match side {
            Side::Up | Side::Down => {
                let up = side == Side::Up;
                let h = self.ijh[2].checked_add(if up { 1 } else { -1 })?;
                if self.face.is_some() && h < -(1_i128 << self.level) {
                    return None;
                }
                self.ijh[2] = h;
                if up { Side::Down } else { Side::Up }
            }
            _ => {
                let axis = d % 2;
                self.ijh[axis] = self.ijh[axis].checked_add(if d < 2 { 1 } else { -1 })?;
                if let Some(face) = self.face {
                    let n = 1_i128 << self.level;
                    if !(0..n).contains(&self.ijh[axis]) {
                        let (next, rotation) = SEAMS[face as usize][d];
                        self.face = Some(next);
                        turns = rotation;
                        self.ijh[axis] = self.ijh[axis].rem_euclid(n);
                        for _ in 0..turns {
                            let [i, j, h] = self.ijh;
                            self.ijh = [n - 1 - j, i, h];
                        }
                    }
                }
                LATERAL[(d + 2 + turns as usize) % 4]
            }
        };
        Some(Neighbour {
            address: self,
            turns,
            back,
        })
    }
}

/// A generator can return a uniform value without allocating a dense brick.
pub enum Contents<T, Dense> {
    Uniform(T),
    Cells(Dense),
}

impl Neighbour {
    /// The four finer neighbours touching this side, in peer octant order.
    /// Exchange once per subface using that subface's physical area.
    pub fn touching_children(self) -> Option<[Address; 4]> {
        let (bit, high) = match self.back {
            Side::East => (1, true),
            Side::West => (1, false),
            Side::North => (2, true),
            Side::South => (2, false),
            Side::Up => (4, true),
            Side::Down => (4, false),
        };
        let mut children = [self.address; 4];
        let touching = (0..8).filter(|k| (k & bit != 0) == high);
        for (child, k) in children.iter_mut().zip(touching) {
            *child = self.address.child(k)?;
        }
        Some(children)
    }
}
