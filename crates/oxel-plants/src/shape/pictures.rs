//! The pages of bark and twigs. `tools/plants/pack.py` writes this file.

/// A page of pictures: colour, and relief with its height or what it covers.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub name: &'static str,
    pub colour: &'static [u8],
    pub relief: &'static [u8],
    /// What the page is wide and high.
    pub metres: f32,
    /// From the highest place of bark to its lowest, m. 0 for cut-outs.
    pub deep: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Leafy,
    Bare,
    Dead,
}
/// One cut-out on a page, by its corners in shares of the page: left, top, right, bottom.
#[derive(Clone, Copy, Debug)]
pub struct Card {
    pub name: &'static str,
    pub at: [f32; 4],
    /// Width and height, m.
    pub size: [f32; 2],
    /// Where it hangs, in shares of the card from its left and its top.
    pub foot: [f32; 2],
    pub kind: Kind,
}
pub static BARK: [Page; 13] = [
    Page {
        name: "birch-foot",
        colour: include_bytes!("../../assets/birch-foot-colour.jpg"),
        relief: include_bytes!("../../assets/birch-foot-relief.jpg"),
        metres: 1.,
        deep: 0.04,
    },
    Page {
        name: "birch-stem",
        colour: include_bytes!("../../assets/birch-stem-colour.jpg"),
        relief: include_bytes!("../../assets/birch-stem-relief.jpg"),
        metres: 0.8,
        deep: 0.005,
    },
    Page {
        name: "spruce",
        colour: include_bytes!("../../assets/spruce-colour.jpg"),
        relief: include_bytes!("../../assets/spruce-relief.jpg"),
        metres: 0.7,
        deep: 0.006,
    },
    Page {
        name: "pine-foot",
        colour: include_bytes!("../../assets/pine-foot-colour.jpg"),
        relief: include_bytes!("../../assets/pine-foot-relief.jpg"),
        metres: 1.,
        deep: 0.035,
    },
    Page {
        name: "pine-stem",
        colour: include_bytes!("../../assets/pine-stem-colour.jpg"),
        relief: include_bytes!("../../assets/pine-stem-relief.jpg"),
        metres: 1.,
        deep: 0.005,
    },
    Page {
        name: "oak",
        colour: include_bytes!("../../assets/oak-colour.jpg"),
        relief: include_bytes!("../../assets/oak-relief.jpg"),
        metres: 0.9,
        deep: 0.035,
    },
    Page {
        name: "hazel",
        colour: include_bytes!("../../assets/hazel-colour.jpg"),
        relief: include_bytes!("../../assets/hazel-relief.jpg"),
        metres: 0.68,
        deep: 0.002,
    },
    Page {
        name: "palm",
        colour: include_bytes!("../../assets/palm-colour.jpg"),
        relief: include_bytes!("../../assets/palm-relief.jpg"),
        metres: 1.,
        deep: 0.02,
    },
    Page {
        name: "root",
        colour: include_bytes!("../../assets/root-colour.jpg"),
        relief: include_bytes!("../../assets/root-relief.jpg"),
        metres: 0.9,
        deep: 0.008,
    },
    Page {
        name: "torn",
        colour: include_bytes!("../../assets/torn-colour.jpg"),
        relief: include_bytes!("../../assets/torn-relief.jpg"),
        metres: 0.7,
        deep: 0.018,
    },
    Page {
        name: "dead",
        colour: include_bytes!("../../assets/dead-colour.jpg"),
        relief: include_bytes!("../../assets/dead-relief.jpg"),
        metres: 0.6,
        deep: 0.008,
    },
    Page {
        name: "soil",
        colour: include_bytes!("../../assets/soil-colour.jpg"),
        relief: include_bytes!("../../assets/soil-relief.jpg"),
        metres: 1.,
        deep: 0.03,
    },
    Page {
        name: "sawn",
        colour: include_bytes!("../../assets/sawn-colour.jpg"),
        relief: include_bytes!("../../assets/sawn-relief.jpg"),
        metres: 0.35,
        deep: 0.004,
    },
];
/// Birch, spruce, pine, oak, hazel and palm.
pub static LEAVES: [(Page, &[Card]); 6] = [
    (
        Page {
            name: "birch",
            colour: include_bytes!("../../assets/birch-twigs-colour.jpg"),
            relief: include_bytes!("../../assets/birch-twigs-relief.jpg"),
            metres: 1.6777,
            deep: 0.,
        },
        &[
            Card {
                name: "birch-leafy-0",
                at: [0.0018, 0.4434, 0.3212, 0.9982],
                size: [0.536, 0.9308],
                foot: [0.5556, 0.9968],
                kind: Kind::Leafy,
            },
            Card {
                name: "birch-leafy-1",
                at: [0.3248, 0.0045, 0.5829, 0.4991],
                size: [0.433, 0.8298],
                foot: [0.3526, 0.9963],
                kind: Kind::Leafy,
            },
            Card {
                name: "birch-leafy-2",
                at: [0.5865, 0.0269, 0.9153, 0.4843],
                size: [0.5517, 0.7673],
                foot: [0.4408, 0.9961],
                kind: Kind::Leafy,
            },
            Card {
                name: "birch-leafy-3",
                at: [0.7072, 0.4878, 0.9626, 0.9982],
                size: [0.4285, 0.8563],
                foot: [0.4742, 0.9965],
                kind: Kind::Leafy,
            },
            Card {
                name: "birch-leafy-4",
                at: [0.1425, 0.1786, 0.2764, 0.4399],
                size: [0.2246, 0.4383],
                foot: [0.6908, 0.9931],
                kind: Kind::Leafy,
            },
            Card {
                name: "birch-bare-5",
                at: [0.5045, 0.5027, 0.7036, 0.9982],
                size: [0.3342, 0.8313],
                foot: [0.3602, 0.9964],
                kind: Kind::Bare,
            },
            Card {
                name: "birch-bare-6",
                at: [0.3248, 0.5478, 0.5009, 0.9982],
                size: [0.2954, 0.7556],
                foot: [0.4008, 0.996],
                kind: Kind::Bare,
            },
            Card {
                name: "birch-dead-7",
                at: [0.0018, 0.0627, 0.1389, 0.4399],
                size: [0.2301, 0.6327],
                foot: [0.562, 0.9952],
                kind: Kind::Dead,
            },
        ],
    ),
    (
        Page {
            name: "spruce",
            colour: include_bytes!("../../assets/spruce-twigs-colour.jpg"),
            relief: include_bytes!("../../assets/spruce-twigs-relief.jpg"),
            metres: 1.739,
            deep: 0.,
        },
        &[
            Card {
                name: "spruce-leafy-0",
                at: [0.0017, 0.5389, 0.303, 0.9983],
                size: [0.524, 0.7988],
                foot: [0.4733, 0.9962],
                kind: Kind::Leafy,
            },
            Card {
                name: "spruce-leafy-1",
                at: [0.539, 0.1363, 0.812, 0.5555],
                size: [0.4748, 0.729],
                foot: [0.4733, 0.9959],
                kind: Kind::Leafy,
            },
            Card {
                name: "spruce-leafy-2",
                at: [0.246, 0.1726, 0.4781, 0.5355],
                size: [0.4036, 0.6311],
                foot: [0.5272, 0.9948],
                kind: Kind::Leafy,
            },
            Card {
                name: "spruce-leafy-3",
                at: [0.3065, 0.5443, 0.5355, 0.9983],
                size: [0.3983, 0.7895],
                foot: [0.5179, 0.9958],
                kind: Kind::Leafy,
            },
            Card {
                name: "spruce-leafy-4",
                at: [0.8155, 0.0115, 0.9588, 0.1981],
                size: [0.2492, 0.3246],
                foot: [0.6334, 0.9902],
                kind: Kind::Leafy,
            },
            Card {
                name: "spruce-bare-5",
                at: [0.539, 0.5589, 0.8172, 0.9983],
                size: [0.4837, 0.764],
                foot: [0.4129, 0.9961],
                kind: Kind::Bare,
            },
            Card {
                name: "spruce-bare-6",
                at: [0.0017, 0.1622, 0.2425, 0.5355],
                size: [0.4188, 0.6492],
                foot: [0.4917, 0.9953],
                kind: Kind::Bare,
            },
            Card {
                name: "spruce-dead-7",
                at: [0.8155, 0.2016, 0.9954, 0.5555],
                size: [0.3129, 0.6154],
                foot: [0.5615, 0.9951],
                kind: Kind::Dead,
            },
        ],
    ),
    (
        Page {
            name: "pine",
            colour: include_bytes!("../../assets/pine-twigs-colour.jpg"),
            relief: include_bytes!("../../assets/pine-twigs-relief.jpg"),
            metres: 1.6092,
            deep: 0.,
        },
        &[
            Card {
                name: "pine-leafy-0",
                at: [0.4645, 0.5352, 0.7415, 0.9981],
                size: [0.4457, 0.7449],
                foot: [0.5822, 0.9953],
                kind: Kind::Leafy,
            },
            Card {
                name: "pine-leafy-1",
                at: [0.1913, 0.601, 0.4608, 0.9981],
                size: [0.4337, 0.6391],
                foot: [0.8948, 0.9945],
                kind: Kind::Leafy,
            },
            Card {
                name: "pine-leafy-2",
                at: [0.0019, 0.1572, 0.3295, 0.5973],
                size: [0.5272, 0.7081],
                foot: [0.5423, 0.995],
                kind: Kind::Leafy,
            },
            Card {
                name: "pine-leafy-3",
                at: [0.6643, 0.005, 0.992, 0.3866],
                size: [0.5273, 0.6141],
                foot: [0.497, 0.9942],
                kind: Kind::Leafy,
            },
            Card {
                name: "pine-leafy-4",
                at: [0.7452, 0.3904, 0.8657, 0.6298],
                size: [0.1939, 0.3853],
                foot: [0.0837, 0.9907],
                kind: Kind::Leafy,
            },
            Card {
                name: "pine-bare-5",
                at: [0.3332, 0.0822, 0.6605, 0.5315],
                size: [0.5268, 0.723],
                foot: [0.5027, 0.9951],
                kind: Kind::Bare,
            },
            Card {
                name: "pine-bare-6",
                at: [0.0019, 0.6236, 0.1875, 0.9981],
                size: [0.2988, 0.6026],
                foot: [0.3498, 0.9942],
                kind: Kind::Bare,
            },
            Card {
                name: "pine-dead-7",
                at: [0.7452, 0.6335, 0.9912, 0.9981],
                size: [0.3958, 0.5867],
                foot: [0.4542, 0.9939],
                kind: Kind::Dead,
            },
        ],
    ),
    (
        Page {
            name: "oak",
            colour: include_bytes!("../../assets/oak-twigs-colour.jpg"),
            relief: include_bytes!("../../assets/oak-twigs-relief.jpg"),
            metres: 1.9059,
            deep: 0.,
        },
        &[
            Card {
                name: "oak-leafy-0",
                at: [0.0016, 0.6242, 0.3388, 0.9984],
                size: [0.6428, 0.7132],
                foot: [0.4585, 0.9958],
                kind: Kind::Leafy,
            },
            Card {
                name: "oak-leafy-1",
                at: [0.342, 0.663, 0.6273, 0.9984],
                size: [0.5438, 0.6393],
                foot: [0.538, 0.9953],
                kind: Kind::Leafy,
            },
            Card {
                name: "oak-leafy-2",
                at: [0.6227, 0.0139, 0.9796, 0.3712],
                size: [0.6802, 0.681],
                foot: [0.6163, 0.9955],
                kind: Kind::Leafy,
            },
            Card {
                name: "oak-leafy-3",
                at: [0.342, 0.3374, 0.6196, 0.6598],
                size: [0.5291, 0.6146],
                foot: [0.4417, 0.9797],
                kind: Kind::Leafy,
            },
            Card {
                name: "oak-leafy-4",
                at: [0.6305, 0.7883, 0.8309, 0.9984],
                size: [0.382, 0.4004],
                foot: [0.4746, 0.9458],
                kind: Kind::Leafy,
            },
            Card {
                name: "oak-bare-5",
                at: [0.6305, 0.3744, 0.9497, 0.7852],
                size: [0.6084, 0.783],
                foot: [0.45, 0.9961],
                kind: Kind::Bare,
            },
            Card {
                name: "oak-bare-6",
                at: [0.0016, 0.216, 0.281, 0.6211],
                size: [0.5325, 0.772],
                foot: [0.4499, 0.996],
                kind: Kind::Bare,
            },
            Card {
                name: "oak-dead-7",
                at: [0.2841, 0.0029, 0.5143, 0.3342],
                size: [0.4387, 0.6314],
                foot: [0.5465, 0.9951],
                kind: Kind::Dead,
            },
        ],
    ),
    (
        Page {
            name: "hazel",
            colour: include_bytes!("../../assets/hazel-twigs-colour.jpg"),
            relief: include_bytes!("../../assets/hazel-twigs-relief.jpg"),
            metres: 1.5381,
            deep: 0.,
        },
        &[
            Card {
                name: "hazel-leafy-0",
                at: [0.002, 0.4933, 0.3056, 0.998],
                size: [0.467, 0.7763],
                foot: [0.447, 0.9955],
                kind: Kind::Leafy,
            },
            Card {
                name: "hazel-leafy-1",
                at: [0.3937, 0.045, 0.6508, 0.4506],
                size: [0.3954, 0.6238],
                foot: [0.1913, 0.9943],
                kind: Kind::Leafy,
            },
            Card {
                name: "hazel-leafy-2",
                at: [0.002, 0.0201, 0.3898, 0.4894],
                size: [0.5966, 0.7218],
                foot: [0.3757, 0.9951],
                kind: Kind::Leafy,
            },
            Card {
                name: "hazel-leafy-3",
                at: [0.6547, 0.0158, 0.9952, 0.4041],
                size: [0.5238, 0.5973],
                foot: [0.3334, 0.994],
                kind: Kind::Leafy,
            },
            Card {
                name: "hazel-leafy-4",
                at: [0.797, 0.408, 0.9702, 0.6719],
                size: [0.2665, 0.4059],
                foot: [0.5172, 0.9912],
                kind: Kind::Leafy,
            },
            Card {
                name: "hazel-bare-5",
                at: [0.5269, 0.4545, 0.7931, 0.998],
                size: [0.4095, 0.8361],
                foot: [0.3322, 0.9956],
                kind: Kind::Bare,
            },
            Card {
                name: "hazel-bare-6",
                at: [0.3095, 0.5673, 0.523, 0.998],
                size: [0.3284, 0.6626],
                foot: [0.336, 0.9948],
                kind: Kind::Bare,
            },
            Card {
                name: "hazel-dead-7",
                at: [0.797, 0.6758, 0.9625, 0.998],
                size: [0.2545, 0.4956],
                foot: [0.1845, 0.9928],
                kind: Kind::Dead,
            },
        ],
    ),
    (
        Page {
            name: "palm",
            colour: include_bytes!("../../assets/palm-twigs-colour.jpg"),
            relief: include_bytes!("../../assets/palm-twigs-relief.jpg"),
            metres: 3.8158,
            deep: 0.,
        },
        &[
            Card {
                name: "palm-leafy-0",
                at: [0.002, 0.002, 0.4024, 0.998],
                size: [1.5281, 3.8008],
                foot: [0.5179, 0.998],
                kind: Kind::Leafy,
            },
            Card {
                name: "palm-dead-1",
                at: [0.4064, 0.0361, 0.7778, 0.998],
                size: [1.4172, 3.6706],
                foot: [0.4887, 0.9979],
                kind: Kind::Dead,
            },
        ],
    ),
];
/// What grows and lies on the ground.
pub static FLOOR: [(Page, &[Card]); 0] = [];
