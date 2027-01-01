use oxel_camera::chase;
mod craft;
mod desktop;
mod display;
mod drive;
mod field;
mod film;
mod first;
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
mod stats;
mod trace;
use oxel_scene_render::vehicle::truck;
mod tuning;
mod weather;

use clap::Parser;
fn main() -> anyhow::Result<()> {
    let mut opts = options::Options::parse();
    if opts.local_host {
        return join::menu::host(opts.map.key);
    }
    anyhow::ensure!(
        opts.join.is_some() || opts.together || (opts.players.is_none() && opts.seat.is_none()),
        "use --seat and --players with --join or --together"
    );
    if (opts.join.is_some() || opts.together) && opts.map.key != "lake" {
        opts.map = maps::find("grounds")?;
    }
    if opts.credits {
        let own = [
            truck::pickup::CREDIT,
            oxel_scene_render::vehicle::CREDIT,
            oxel_walker::draw::CREDIT,
            oxel_audio::weather::CREDIT,
            oxel_audio::live::calls::CREDIT,
        ];
        println!("{}", own.join("\n"));
        return Ok(());
    }
    if opts.headless || opts.film.film.is_some() {
        // The tick runs on this thread. In the window it has its own.
        oxel_ground::systems::cores::near_the_cache();
    }
    let offscreen = opts.headless && !opts.blind;
    memory::end(|| {
        if opts.headless {
            replay::run(&opts)
        } else if opts.film.film.is_some() {
            film::run(&opts)
        } else {
            // Nobody loses a game to one bad cell. Replays and tests stop at it.
            oxel_ground::mend::forgive();
            desktop::run(opts)?;
            // The last window, clock, settings and save are closed. Linux
            // can now leave like a finished replay, without unloading the
            // driver under a compiler thread. Errors and other platforms
            // still go through memory::end and wait for every GPU user.
            #[cfg(target_os = "linux")]
            {
                memory::check()?;
                oxel_camera::capture::finish_headless()?;
            }
            Ok(())
        }
    })?;
    if offscreen {
        oxel_camera::capture::finish_headless()?;
    }
    Ok(())
}
