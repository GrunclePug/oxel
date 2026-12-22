//! A game with one action, no world streaming and no window.
use oxel_core::{
    Action, ChunkSource, ChunkView, Dump, DumpError, Game, InputFrame, NoChunks, Sim, SimRunner,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
enum Act {
    Collect,
}

impl Action for Act {
    const ALL: &[Self] = &[Self::Collect];

    fn index(self) -> u32 {
        self as u32
    }
}

struct Counter {
    score: u64,
}

impl Game for Counter {
    type Action = Act;
    type Chunk = ();

    fn chunk_source() -> Box<dyn ChunkSource<()>> {
        Box::new(NoChunks)
    }

    fn new(_: &mut Sim, _: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
        Ok(Self { score: 0 })
    }

    fn tick(
        &mut self,
        _: &mut Sim,
        _: &ChunkView<'_, ()>,
        input: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        if input.pressed(Act::Collect) {
            self.score += 1;
        }
        Ok(())
    }

    fn dump(&self, _: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("score", &self.score)
    }
}

fn main() -> anyhow::Result<()> {
    let mut game = SimRunner::<Counter>::new(42)?;
    let collect = 1 << Act::Collect.index();
    game.step(&InputFrame::new(collect, collect, [0, 0]))?;
    game.step(&InputFrame::default())?;
    println!("{}", game.dump()?);
    Ok(())
}
