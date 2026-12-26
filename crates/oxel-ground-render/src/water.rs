//! What of the look of water can be turned.
use oxel_ground::systems::params;

params! {
    /// How water looks. How it flows is not in here.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Water {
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
    }
}
