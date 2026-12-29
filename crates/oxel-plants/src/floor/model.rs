//! The shapes of `assets/floor.bin`. `tools/plants/floor_pack.py` writes them down and says how.
use std::sync::OnceLock;

/// Bytes of a corner, as they go to the graphics card.
pub const VERTEX: usize = 24;

/// How a shape meets the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// Each of its pieces has a foot on it.
    Plant,
    /// It lies on it like a cloth.
    Cloth,
    /// It is stiff and lies as the ground slopes.
    Solid,
}
/// One level of detail: some of the indices.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub first: u32,
    pub count: u32,
    pub base: u32,
    /// Of a solid or unbroken leaf bed, metres per pixel at the next cut. Of others,
    /// the highest rank of the pieces that it has.
    pub until: f32,
}
/// What the rule and the picture need to know of a shape.
#[derive(Clone, Debug)]
pub struct Look {
    pub name: &'static str,
    pub cuts: Vec<Cut>,
    pub stands: Stands,
    /// How far it reaches from its foot, and how high, m.
    pub radius: f32,
    pub high: f32,
    /// What one hides of the ground from above, m², and the mean colour of that, linear.
    pub hides: f32,
    pub colour: [f32; 3],
}
pub struct Models {
    looks: Vec<Look>,
    /// Corners of [`VERTEX`] bytes, and triangles.
    pub corners: &'static [u8],
    pub indices: Vec<u16>,
}

macro_rules! kinds {
    ($($kind:ident $name:literal),* $(,)?) => {
        /// What grows and lies there. The numbers go to the graphics card.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        pub enum Kind { $($kind),* }
        impl Kind {
            pub const ALL: &[Self] = &[$(Self::$kind),*];
            pub fn name(self) -> &'static str {
                match self { $(Self::$kind => $name),* }
            }
        }
    };
}
kinds! {
    GrassTall "grass-tall", GrassDry "grass-dry", GrassShort "grass-short",
    Fern "fern", FernSmall "fern-small", Bilberry "bilberry", Heather "heather",
    Nettle "nettle", Fir "fir", Birchling "birchling", Oakling "oakling",
    MossA "moss-a", MossB "moss-b", Needles "needles",
    LitterBirch "litter-birch", LitterOak "litter-oak",
    Sorrel "sorrel", Celandine "celandine", Dandelion "dandelion",
    LeavesBirch "leaves-birch", LeavesOak "leaves-oak", Cone "cone",
    Stump "stump", Log "log", StoneA "stone-a", StoneB "stone-b", StoneC "stone-c",
    BranchA "branch-a", BranchB "branch-b", BranchC "branch-c", BarkA "bark-a", BarkB "bark-b",
    Wrack "wrack", Marram "marram", DriftA "drift-a", DriftB "drift-b",
    Fescue "fescue", Bent "bent", MeadowGrass "meadow-grass", HairGrass "hair-grass",
    Cocksfoot "cocksfoot", Timothy "timothy", Sedge "sedge", Rush "rush",
    Reed "reed", Cattail "cattail", Cogon "cogon", Yarrow "yarrow", Plantain "plantain",
    Bracken "fern-bracken", OstrichFern "fern-ostrich", SwordFern "fern-sword",
}

/// Reads one value after another.
struct Reader(&'static [u8]);
impl Reader {
    fn take(&mut self, count: usize) -> &'static [u8] {
        let (own, rest) = self.0.split_at(count);
        self.0 = rest;
        own
    }
    fn word(&mut self) -> [u8; 4] {
        self.take(4).try_into().expect("four bytes")
    }
    fn count(&mut self) -> u32 {
        u32::from_le_bytes(self.word())
    }
    fn number(&mut self) -> f32 {
        f32::from_le_bytes(self.word())
    }
}
impl Models {
    /// The same for everybody, read once.
    pub fn get() -> &'static Self {
        static READ: OnceLock<Models> = OnceLock::new();
        READ.get_or_init(|| Self::read(include_bytes!("../../assets/floor.bin")))
    }
    fn read(file: &'static [u8]) -> Self {
        let mut from = Reader(file);
        assert_eq!(from.take(4), b"FLOR", "the embedded models are whole");
        let [models, cuts, corners, triangles, _] = std::array::from_fn(|_| from.count() as usize);
        let raw: Vec<_> = (0..models)
            .map(|_| {
                let name = std::str::from_utf8(from.take(16)).expect("a plain name");
                let [first, count, stands] = std::array::from_fn(|_| from.count() as usize);
                let numbers: [f32; 6] = std::array::from_fn(|_| from.number());
                from.count();
                (
                    name.trim_end_matches('\0'),
                    first..first + count,
                    stands,
                    numbers,
                )
            })
            .collect();
        let cuts: Vec<Cut> = (0..cuts)
            .map(|_| {
                let [first, count, base, _] = std::array::from_fn(|_| from.count());
                Cut {
                    first,
                    count,
                    base,
                    until: from.number(),
                }
            })
            .collect();
        let mut looks: Vec<_> = Kind::ALL
            .iter()
            .map(|kind| {
                let (name, own, stands, [radius, high, hides, r, g, b]) = raw
                    .iter()
                    .find(|m| m.0 == kind.name())
                    .unwrap_or_else(|| panic!("no model of {}", kind.name()));
                Look {
                    name,
                    cuts: cuts[own.clone()].to_vec(),
                    stands: [Stands::Plant, Stands::Cloth, Stands::Solid][*stands],
                    radius: *radius,
                    high: *high,
                    hides: *hides,
                    colour: [*r, *g, *b],
                }
            })
            .collect();
        let mut corners = from.take(corners * VERTEX).to_vec();
        let mut indices: Vec<u16> = from
            .take(triangles * 6)
            .as_chunks::<2>()
            .0
            .iter()
            .map(|i| u16::from_le_bytes(*i))
            .collect();
        let (mut bracken_look, bracken_corners, bracken_indices) = super::bracken::clump();
        let base_vertex = (corners.len() / VERTEX) as u32;
        let first_index = indices.len() as u32;
        for cut in &mut bracken_look.cuts {
            cut.base += base_vertex;
            cut.first += first_index;
        }
        corners.extend_from_slice(&bracken_corners);
        indices.extend_from_slice(&bracken_indices);
        looks[Kind::Bracken as usize] = bracken_look;
        Self {
            looks,
            // Cached once for the process lifetime inside `Models::get()`.
            corners: Box::leak(corners.into_boxed_slice()),
            indices,
        }
    }
    pub fn look(&self, kind: Kind) -> &Look {
        &self.looks[kind as usize]
    }
    /// In the order of [`Kind::ALL`].
    pub fn looks(&self) -> &[Look] {
        &self.looks
    }
}
