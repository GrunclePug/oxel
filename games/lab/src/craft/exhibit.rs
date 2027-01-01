//! An experiment in the fixture hall. Nobody sits in it, but the player looks
//! at it as at a craft: it has parts, and the camera goes along with it.
use super::{Camera, Card, Craft, Helm, Shown, bumps::Moves};
use oxel_ground::{Domain, Location};
use oxel_ground_render::Part;
use oxel_validation::scenes::scene::{Play, Seen};
use std::sync::Arc;

pub static CARD: Card = Card {
    key: "exhibit",
    label: "Experiment",
    stick: ["", "Previous, next experiment", "Start again"],
    keys: &[],
    help: &[],
    // The camera looks at the very middle.
    camera: Camera {
        range: 5.,
        lift: 0.,
        behind: false,
    },
    eyes: &[],
    reach: 0.,
    only: None,
    build: || unreachable!("an experiment comes with its place"),
    shapes: Vec::new,
    hooks: &[],
    switches: &[],
    bench: false,
};

pub struct Exhibit {
    play: Play,
    /// What it showed last, for as long as nothing moves.
    shown: Arc<Seen>,
}
impl Exhibit {
    pub fn new(play: Play) -> Self {
        let shown = Arc::new(play.seen.clone());
        Self { play, shown }
    }
}

impl Craft for Exhibit {
    fn place(&mut self, _: &mut Domain, _: Location, _: f64) {}
    fn steer(&mut self, _: Option<&Helm>, _: f64) {}
    /// It has a world of its own and steps it below.
    fn moves(&mut self) -> Moves<'_> {
        Moves::World
    }
    fn run(&mut self, world: &mut Domain, dt: f64) -> Option<bool> {
        let goes = self.play.step(world, dt);
        if goes {
            self.shown = Arc::new(self.play.seen.clone());
        }
        Some(goes)
    }
    fn show(&self, _: &Domain) -> Shown {
        let seen = &self.shown;
        Shown {
            // Its bodies are its shapes.
            parts: (seen.bodies.iter().enumerate())
                .map(|(shape, body)| Part {
                    key: 0,
                    shape,
                    at: body.at,
                    turn: body.turn,
                })
                .collect(),
            exhibit: Some(seen.clone()),
            ..Shown::new(&CARD, seen.view.middle)
        }
    }
}
