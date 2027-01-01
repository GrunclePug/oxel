//! What of the look of water can be turned.
use oxel_ground::systems::params;

params! {
    /// How water mirrors and shadows are drawn: off skips all water passes and memory,
    /// simple mirrors only the sky with surface shadow, fast shortens marches, full is best.
    #[derive(Debug)]
    pub enum WaterLook {
        Off = "off",
        Simple = "simple",
        Fast = "fast",
        Full = "full",
    }
}

params! {
    /// Optical class of a body of water, using published spectral absorption and
    /// backscattering measurements (Pope & Fry 1997; Morel 1974; Smith et al. 1973;
    /// Boss et al. 2007; Kallio 1999; Ylöstalo et al. 2014; Gallegos et al. 2008;
    /// Binding et al. 2012; Babin et al. 2003; Kirk 2011).
    #[derive(Debug)]
    pub enum WaterKind {
        HumicForest = "humic forest",
        ClearMountain = "clear mountain",
        GlacialFlour = "glacial flour",
        Muddy = "muddy",
    }
}

params! {
    /// How water looks. How it flows is not in here.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Water {
        /// Quality level of water mirrors, shadows and refraction (off, simple, fast, full).
        /// Off skips water passes and allocates nothing.
        pub look: WaterLook = WaterLook::Full, "mirrors and shadows";
        /// Trace water reflections at half resolution and upsample along depth and normals.
        /// Off: it still loses colour and fine ripples of what stands close to the water.
        pub half_mirrors: bool = false, "half-resolution mirrors";
        /// Measured optical water type for this body of water (humic forest, clear mountain,
        /// glacial flour, muddy).
        pub kind: WaterKind = WaterKind::ClearMountain, "kind";
        /// What leaves and bogs dye it with. 0 is as clear and blue as the open sea, a clear
        /// lake has 0.05, a green one 0.5, and a bog is brown like tea from 3 on.
        pub dissolved: f64 = 0.05, "dissolved matter" [0.0..=10., "1/m", 0.01];
        /// Fine dust that never settles. More of it makes water milky, and one sees less far.
        pub dust: f64 = 0.02, "dust" [0.0..=2., "1/m", 0.01];
        /// How high the ripples are that the wind makes, over what they are. 0 is a mirror.
        pub ripples: f64 = 1., "ripples" [0.0..=4., "×", 0.05];
        /// How much ripples too far away to be seen blur the reflections of the shore.
        pub blur: f64 = 1., "blur of mirrors" [0.0..=10., "×", 0.1];
        /// How bright it is under water in a thick cloud of mud or bubbles, over the daylight
        /// around it.
        pub clouds: f64 = 0.2, "light in clouds" [0.0..=1., "×", 0.01];
        /// Seconds over which wet beach sand left by receding water dries back to dry sand.
        pub dries: f64 = 45., "wet sand dries in" [1.0..=300., "s", 1.];
        /// Seconds over which the glossy sheen on freshly washed sand drains into the pores.
        pub sheen: f64 = 8., "wet sheen dries in" [0.5..=60., "s", 0.5];
    }
}
