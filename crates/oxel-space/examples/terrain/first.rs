//! How long a first visit to the planet takes, and the next one: makes the
//! globe of a seed in an empty folder and reads it again.
//!
//! ```text
//! first FOLDER [LEVEL] [SEED]
//! ```
use oxel_space::terrain::store::{Globe, Progress, Step};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

fn main() {
    let mut words = std::env::args().skip(1);
    let folder = PathBuf::from(words.next().expect("a folder"));
    let level = words.next().map_or(10, |w| w.parse().expect("a level"));
    let seed = words.next().map_or(7, |w| w.parse().expect("a seed"));
    for visit in ["first", "next"] {
        let (clock, progress) = (Instant::now(), Progress::new());
        let seconds = || clock.elapsed().as_secs_f64();
        let globe = thread::scope(|s| {
            // As a window looks at it, a hundred times a second.
            s.spawn(|| {
                let mut last = Step::Idle;
                while last != Step::Done {
                    let (step, share) = progress.now();
                    if step != last {
                        let percent = 100. * share;
                        println!("{:6.2} s {percent:3.0} %  {}", seconds(), step.words());
                        last = step;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
            });
            Globe::open_and_tell(seed, level, &folder, &progress).expect("a globe")
        });
        println!("{visit} visit {:.2} s, {} cells", seconds(), globe.len());
    }
}
