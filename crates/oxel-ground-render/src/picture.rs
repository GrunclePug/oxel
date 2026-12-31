//! The numbers of the picture that can be turned while it shows, for Rust and for shaders.
//!
//! Each part of the picture has a group here, declared where that part is written. A shader
//! reads a number as `frame.picture.` and its path, with `_` for whatever is no letter:
//! `finish/contrast` is `frame.picture.finish_contrast`, in SI. The struct in WGSL is written
//! from this one, so there is nothing else to do for a new number.
use crate::{crowd::Woods, crowd_floor::Undergrowth, road::Road, water::Water};
use oxel_ground::systems::{
    params,
    params::{shader, unit},
};

params! {
    /// Fraction of the output width and height drawn before reconstruction.
    #[derive(Debug)]
    pub enum Upscale {
        Off = "off",
        Calm = "calm",
        UltraQuality = "ultra quality",
        Quality = "quality",
        Balanced = "balanced",
        Performance = "performance",
        DlssQuality = "DLSS RR quality",
        DlssBalanced = "DLSS RR balanced",
        DlssPerformance = "DLSS RR performance",
    }
}

impl Upscale {
    /// The matching portable mode if the device cannot reconstruct rays.
    pub fn portable(self) -> Self {
        match self {
            Self::DlssQuality => Self::Quality,
            Self::DlssBalanced => Self::Balanced,
            Self::DlssPerformance => Self::Performance,
            mode => mode,
        }
    }

    pub(crate) fn size(self, output: [u32; 2]) -> [u32; 2] {
        let percent = match self {
            Self::Off | Self::Calm => 100,
            Self::UltraQuality => 77,
            Self::Quality | Self::DlssQuality => 67,
            Self::Balanced | Self::DlssBalanced => 59,
            Self::Performance | Self::DlssPerformance => 50,
        };
        output.map(|side| ((side * percent + 50) / 100).max(1))
    }
}

params! {
    /// What of the picture is a matter of taste. Hand it over in [`Settings`](crate::Settings).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Picture {
        /// Calm edges at full size, or draw fewer pixels. DLSS Ray Reconstruction runs with ray traced light. Without a supported RTX card it uses ordinary upscaling at the matching scale.
        pub upscale: Upscale = Upscale::Off, "upscale";
        /// The last step, from the light in the scene to the screen.
        pub finish: Finish = Finish::default(), "finish";
        /// Soil, stones and asphalt.
        pub ground: Relief = Relief::default(), "ground";
        /// Trees near and far.
        pub woods: Woods = Woods::default(), "woods";
        /// Grass, ferns, moss and litter below them.
        pub undergrowth: Undergrowth = Undergrowth::default(), "undergrowth";
        /// Rocket plumes, shock diamonds and ground fire.
        pub flames: crate::flames::Look = crate::flames::Look::default(), "flames";
        /// The planet from high up.
        pub planet: Planet = Planet::default(), "planet";
        /// The water of lakes, rivers and the sea.
        pub water: Water = Water::default(), "water";
        /// Asphalt and the paint on it.
        pub road: Road = Road::default(), "road";
        /// Diffuse reference with ray traced light. Zero keeps normal shading.
        pub bounce: u32 = 0, "bounce samples" [0.0..=256.];
        /// Use matching samples from the previous draw with one ray per pixel.
        pub reuse: bool = true, "reuse bounce";
        /// Filter the incident light before applying the surface colour.
        pub filter: bool = true, "filter bounce";
        /// Trace indirect diffuse light at half resolution and upsample along depth and normals.
        pub half_bounce: bool = true, "half-resolution bounce";
    }
}
params! {
    /// How the ground shows its lumps and stones, and what is left of whoever was there.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Relief {
        /// Up to here lumps and stones have real depth and throw shade on each other. From
        /// here on they get flat bit by bit. Nearer costs less time.
        pub deep: f64 = 30., "depth fades from" [0.0..=300., "m", 1.];
        /// Beyond this distance the ground has colour and slopes, but no depth of its own.
        pub flat: f64 = 70., "depth ends at" [1.0..=600., "m", 1.];
        /// How high lumps and stones are, beside the ground that was scanned.
        pub rough: f64 = 1., "height of lumps" [0.0..=2.5, "×", 0.05];
        /// How far away land shows more than the corners of its triangles know: 0 blurs it
        /// between them, 1 shows all that a pixel can.
        pub sharp: f64 = 1., "sharp far land" [0.0..=1., unit::PERCENT, 0.1];
        /// Prints of boots, tyres and whatever else pressed on it.
        pub prints: Prints = Prints::default(), "prints";
        /// Walls and steep slopes.
        pub steep: Steep = Steep::default(), "steep";
    }
}
params! {
    /// Ground that stands up. Its points are closest together on the level, so a wall has
    /// hardly any.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Steep {
        /// Hard ground has a sharp edge where it turns by more than this over 14 cm, the
        /// width of a cell. Everything below is rounded. 180° rounds all of it.
        pub edges: f64 = 25_f64.to_radians(), "edges" [0.1..=std::f64::consts::PI, unit::DEGREE];
        /// How rough a steep face of soil or rock is beyond what level ground has. 0 adds
        /// nothing.
        pub relief: f64 = 1.5, "relief" [0.0..=8., "", 0.1];
    }
}
params! {
    /// Tracks and footprints, as they are drawn.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Prints {
        /// So far from the middle of the view, footprints and tracks of tyres keep their
        /// shape. Beyond, they fade into dark bands. More than 30 m the card does not hold.
        pub distance: f64 = 30., "distance" [2.0..=30., "m", 1.];
    }
}
params! {
    /// How the land and the sea look from an orbit.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Planet {
        /// Share of the blue veil of the air that the camera takes out, as is done with
        /// photographs from space stations. Colours below get clear, the rim stays blue.
        /// (atmosphere, air, orbit)
        pub clear_view: f64 = 0.9, "clear view" [0.0..=1., unit::PERCENT, 0.05];
        /// Dust and mist in the air over that of a clear day. (fog, smog, visibility)
        pub haze: f64 = 1., "haze" [0.0..=20., "×", 0.1];
    }
}
params! {
    /// As a camera and its film make them.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Finish {
        /// How bright everything is. The eye gets used to dark and light by itself.
        pub exposure: f64 = 3.8, "exposure" [0.2..=50., "×", 0.1];
        /// How far it does, from noon to night. 0 shows how dark it really gets, at 1 a
        /// night is as bright as a day.
        pub adapts: f64 = 0.86, "gets used to light" [0.0..=1., unit::PERCENT, 0.01];
        /// How far the shade of a cloud over the eye counts for that, and not only the
        /// land around it. At 0 shade stays dark.
        pub shade: f64 = 0.65, "gets used to shade" [0.0..=1., unit::PERCENT, 0.05];
        /// How far it takes the blue of such a shade for white, so that snow in it is cool
        /// and not blue. Sunlight keeps its colour.
        pub balance: f64 = 0.3, "gets used to colour" [0.0..=1., unit::PERCENT, 0.05];
        /// How much light is white on the screen. Middle grey is 0.18.
        pub white: f64 = 10., "white at" [1.0..=64., "", 0.5];
        /// Clouds in the sun brighter than this are held back, as a photographer does by hand.
        /// Else they would be white patches while the eye is used to the shade.
        pub from: f64 = 1.2, "bright clouds from" [0.5..=16., "", 0.1];
        /// How far they are.
        pub holds: f64 = 0.8, "holds back bright clouds" [0.0..=1., unit::PERCENT, 0.05];
        /// How much more their folds stand out.
        pub folds: f64 = 0.6, "folds in bright clouds" [0.0..=2., unit::PERCENT, 0.05];
        /// Darker shade beside brighter light. 1 is what the film curve gives.
        pub contrast: f64 = 1.2, "contrast" [0.4..=3., "×", 0.01];
        /// How strong colours are. 0 is black and white.
        pub colour: f64 = 1.2, "colour" [0.0..=3., "×", 0.01];
    }
}

/// `struct Picture` for the shaders. It ends the block of the frame.
pub(crate) fn wgsl() -> String {
    shader::wgsl::<Picture>("Picture")
}
/// What the shaders have of it.
pub(crate) struct Shown {
    last: Picture,
    words: Vec<u32>,
}
impl Shown {
    /// Nothing yet.
    pub fn new() -> Self {
        let mut words = vec![];
        shader::words(&Picture::default(), &mut words);
        Self {
            last: Picture::default(),
            words,
        }
    }
    pub fn bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.words)
    }
    /// The new bytes, if it is another one.
    pub fn turn(&mut self, to: Picture) -> Option<&[u8]> {
        if std::mem::replace(&mut self.last, to) == to {
            return None;
        }
        shader::words(&to, &mut self.words);
        Some(self.bytes())
    }
}
