use oxel_camera::chase;
mod craft;
mod desktop;
mod display;
mod drive;
mod field;
mod film;
mod game;
mod hud;
mod join;
mod lookout;
mod looks;
mod making;
mod maps;
mod memory;
mod moved;
mod options;
mod pad;
mod pilot;
mod replay;
use oxel_camera::sight;
mod sound;
mod stage;
mod stamp;
mod trace;
mod truck;
mod tuning;
mod weather;

use clap::Parser;
fn main() -> anyhow::Result<()> {
    let mut opts = options::Options::parse();
    if opts.join.is_some() {
        opts.map = maps::find("grounds")?;
        anyhow::ensure!(
            opts.craft.is_none_or(|card| card.is_pickup()),
            "join as a pickup"
        );
    }
    if opts.credits {
        let own = [
            truck::pickup::CREDIT,
            craft::wheels::CREDIT,
            oxel_walker::draw::CREDIT,
        ];
        println!("{}", own.join("\n"));
        return Ok(());
    }
    if opts.headless || opts.film.film.is_some() {
        // The tick runs on this thread. In the window it has its own.
        oxel_ground::systems::cores::near_the_cache();
    }
    memory::end(|| {
        if opts.headless {
            replay::run(&opts)
        } else if opts.film.film.is_some() {
            film::run(&opts)
        } else {
            // Nobody loses a game to one bad cell. Replays and tests stop at it.
            oxel_ground::mend::forgive();
            desktop::run(opts)
        }
    })
}
