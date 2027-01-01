//! A terrain slot per map. Starting places on the same ground share every edit.
use super::*;
use crate::{making::Making, options::Options};
use std::{
    io,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

params! {
    #[derive(Clone, Debug)]
    pub(super) struct Storage {
        /// Disk budget for this terrain file in decimal gigabytes.
        pub limit: f64 = 2., "save limit" [0.016..=1000., "GB", 0.1];
    }
}

/// Raise when the generated ground changes underneath a save.
const GENERATOR: u32 = 1;

impl Map {
    /// Different generators can overlap at the same coordinates. Divide's
    /// dam and quarry, for instance, must not share the valley's edits.
    pub(crate) fn shared_terrain(&self) -> bool {
        !matches!(self.key, "divide" | "planet")
    }
}

fn identity(map: &Map, site: &Site) -> (String, u64) {
    let bed = if map.shared_terrain() {
        "terrain"
    } else {
        site.key
    };
    let key = format!("{}/{bed}", map.key);
    // Unlike the standard library's map hash, FNV-1a is stable across builds.
    let world = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    (format!("{key}.redb"), world)
}

// The generator on Planet depends on these settings as well as the seed.
// Other maps use a fixed covering. Canonical little-endian bits keep the
// identity stable across builds and platforms.
fn terrain_id(map: &Map, id: u64, covering: Covering) -> u64 {
    if map.key != "planet" {
        return id;
    }
    let Covering {
        sea,
        relief,
        trees,
        snow,
        green,
        woods,
        grass,
        cliffs,
        sand,
    } = covering;
    [sea, relief, trees, snow, green, woods, grass, cliffs, sand]
        .into_iter()
        .flat_map(f64::to_le_bytes)
        .fold(id, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

#[derive(Debug, Default, PartialEq)]
enum Destination {
    #[default]
    Temporary,
    Directory(PathBuf),
    Unavailable,
}

/// Each new world waits for its predecessor before reading a final error.
#[derive(Clone, Default)]
pub(crate) struct LastSave(Arc<std::sync::Mutex<Option<String>>>);

#[derive(Default)]
pub(crate) struct Files {
    pub(crate) last: LastSave,
    /// Only the opening screen has no previous world or active contacts.
    pub(crate) opening: Option<Arc<AtomicBool>>,
    failed: bool,
    dir: Destination,
    previous: Option<Making<()>>,
}

impl Files {
    pub(crate) fn new(opts: &Options, previous: Option<Making<()>>) -> Self {
        let dir = if cfg!(test) && opts.store.is_none() {
            Destination::Temporary
        } else {
            Self::directory(opts, crate::tuning::config)
        };
        Self {
            dir,
            previous,
            last: LastSave::default(),
            opening: None,
            failed: false,
        }
    }

    fn directory(opts: &Options, config: impl FnOnce() -> Option<PathBuf>) -> Destination {
        if opts.no_store || opts.join.is_some() {
            return Destination::Temporary;
        }
        if let Some(path) = &opts.store {
            return Destination::Directory(path.clone());
        }
        if opts.headless || opts.start_within.is_some() || opts.film.film.is_some() {
            return Destination::Temporary;
        }
        match config() {
            Some(path) => Destination::Directory(path.join("worlds")),
            None => Destination::Unavailable,
        }
    }

    #[cfg(test)]
    pub(crate) fn at(dir: &std::path::Path, previous: Option<Making<()>>) -> Self {
        Self {
            last: LastSave::default(),
            opening: None,
            failed: false,
            dir: Destination::Directory(dir.to_owned()),
            previous,
        }
    }

    fn released(&mut self) {
        if let Some(old) = self.previous.take() {
            let _ = old.take();
        }
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        // A quick return through another map must wait for the first map too.
        self.released();
    }
}

impl Field {
    /// The destination receives edits made during the journey before this message.
    pub(super) fn finish_arrival(&mut self, files: Files) {
        if self.link.is_none()
            && matches!(files.dir, Destination::Directory(_))
            && self.report.site.show.is_none()
            && self.world.diagnostics().time > 0.
        {
            // A fresh, unsaved world was warming before a slot was chosen.
            // Discard its speculative tyre marks before opening the saved map.
            let selected = self.crafts[self.helm].0;
            self.files = None;
            self.reset(self.report.map, self.report.site);
            self.arrive(files);
            if self.crafts[self.helm].0 != selected {
                self.enter(selected);
            }
        } else {
            self.arrive(files);
        }
        if self.world.diagnostics().time == 0. {
            self.warm();
        }
    }

    pub(crate) fn arrive(&mut self, files: Files) {
        self.files = Some(files);
        self.keep_ground();
    }

    pub(super) fn save_failed(&mut self, error: impl std::fmt::Display) {
        let message = format!("{} terrain: {error}", self.report.map.label);
        eprintln!("{message}");
        if let Some(files) = &mut self.files {
            files.failed = true;
        }
        self.report.save_error = Some(match &self.report.save_error {
            Some(previous) => format!("{previous}\n{message}").into(),
            None => message.into(),
        });
    }

    fn save_cuts(&mut self) -> io::Result<()> {
        let (world, woods) = match &mut self.home {
            Some(h) => (&mut h.world, &h.woods),
            None => (&mut self.world, &self.woods),
        };
        if world.store_enabled()
            && let Some(woods) = woods
            && let Some(bytes) = woods.forest.cut_record(world)?
        {
            world.save_world_record(oxel_plants::forest::Forest::CUT_VERSION, &bytes);
        }
        Ok(())
    }

    pub(super) fn step_with_cuts(
        world: &mut Domain,
        woods: Option<&Woods>,
        step: impl FnOnce(&mut Domain),
    ) -> io::Result<()> {
        let Some(woods) = woods.filter(|w| world.store_enabled() && w.forest.keeps_record(world))
        else {
            step(world);
            return Ok(());
        };
        world.with_world_record(|world| {
            step(world);
            let bytes = woods.forest.cut_record(world)?;
            Ok(bytes.map(|b| (oxel_plants::forest::Forest::CUT_VERSION, b)))
        })
    }

    pub(super) fn check_store(&mut self) {
        if self.files.as_ref().is_some_and(|f| !f.failed)
            && let Some(error) = self
                .home
                .as_ref()
                .map_or(&self.world, |h| &h.world)
                .store_error()
        {
            self.save_failed(error);
        }
    }

    pub(super) fn change_limit(&mut self) {
        let world = self.home.as_mut().map_or(&mut self.world, |h| &mut h.world);
        if world.store_enabled()
            && let Err(e) = world.set_store_limit((self.storage.limit * 1e9).round() as u64)
        {
            self.save_failed(e);
        }
    }

    pub(super) fn keep_ground(&mut self) {
        self.report.save_error = None;
        if self.link.is_some() {
            return;
        }
        let Some(files) = &mut self.files else { return };
        let (map, site) = (self.report.map, self.report.site);
        // Experiments always run on their measured bed. Away from the map
        // the visitor's temporary landing ground has no save of its own.
        files.released();
        let stop = files.opening.take().unwrap_or_default();
        files.failed = false;
        if let Some(error) = files.last.0.lock().expect("last save").take() {
            self.report.save_error = Some(error.into());
        }
        if site.show.is_some() {
            return;
        }
        let dir = match &files.dir {
            Destination::Temporary => return,
            Destination::Directory(dir) => dir,
            Destination::Unavailable => {
                return self.save_failed("no configuration directory, use --store DIR");
            }
        };
        let (world, changes, overhead, woods) = match &mut self.home {
            Some(h) => (&mut h.world, &mut h.changes, &mut h.overhead, &h.woods),
            None => (
                &mut self.world,
                &mut self.report.changes,
                &mut self.overhead,
                &self.woods,
            ),
        };
        let bytes = (self.storage.limit * 1e9).round() as u64;
        let (file, id) = identity(map, site);
        let id = terrain_id(map, id, self.terrain_cover);
        let path = dir.join(&file);
        match world.open_slot_until(&path, id, u64::from(self.seed), GENERATOR, bytes, &stop) {
            Err(error)
                if error.kind() == io::ErrorKind::Interrupted && stop.load(Ordering::Relaxed) =>
            {
                // No contact has run. Keep it that way while the clock stops.
                self.files = None;
            }
            Ok(previous) => {
                if let Some(air) = changes.as_ref() {
                    world.save_clouds(Some(air));
                } else {
                    let sky = weather::local(world, &map.climate, &self.heaven);
                    match world.load_clouds(&sky) {
                        Ok(saved) => {
                            *changes = saved;
                            overhead.restoring = changes.is_some() && overhead.turn().is_none();
                        }
                        Err(e) => eprintln!(
                            "Clouds in {file} could not be read, keeping them on disk: {e}"
                        ),
                    }
                }
                let last = files.last.clone();
                world.on_store_close_error(move |error| {
                    *last.0.lock().expect("last save") = Some(format!(
                        "Could not finish saving {} terrain: {error}",
                        map.label
                    ));
                });
                if let Some(old) = previous {
                    eprintln!("Previous terrain kept at {}", old.display());
                }
                if let Some(woods) = woods {
                    let forest = &woods.forest;
                    match world.load_world_record(|world, version, bytes| {
                        forest.read_cuts(world, version, bytes)
                    }) {
                        Ok(Some(changes)) => forest.restore_cuts(world, changes),
                        Ok(None) => {}
                        Err(error) => self.save_failed(format_args!(
                            "keeping unreadable wood in {file} on disk: {error}"
                        )),
                    }
                }
            }
            Err(error) => {
                self.save_failed(format_args!("could not open {}: {error}", path.display()))
            }
        }
    }

    pub(crate) fn flush_ground(&mut self) -> io::Result<()> {
        self.save_cuts()?;
        let world = self.home.as_mut().map_or(&mut self.world, |h| &mut h.world);
        if world.store_enabled() {
            world.flush_store()?;
        }
        Ok(())
    }

    pub(super) fn start_fresh(&mut self) {
        let (map, site) = (self.report.map, self.report.site);
        if self.link.is_some() || site.show.is_some() || self.files.is_none() {
            return;
        }
        if let Err(error) = self.flush_ground() {
            // The confirmed reset also lets a full slot start fresh. Keep
            // its last committed root even when unsaved edits cannot fit.
            eprintln!("Could not save the final terrain changes before reset: {error}");
        }
        // Drop the old Domain before moving its file. Closing it into memory
        // instead would first read back the entire explored world.
        let files = self.files.take().expect("the active place has arrived");
        self.reset(map, site);
        let aside = match &files.dir {
            Destination::Directory(dir) => Some(oxel_ground::put_aside_store(
                dir.join(identity(map, site).0),
            )),
            _ => None,
        };
        // The player explicitly discarded edits which could not be saved.
        files.last.0.lock().expect("last save").take();
        self.arrive(files);
        match aside {
            Some(Ok(Some(old))) => eprintln!("Previous terrain kept at {}", old.display()),
            Some(Err(error)) => self.save_failed(format_args!("could not start fresh: {error}")),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{maps, tuning::STORE_LIMIT};
    use clap::Parser;
    use oxel_ground::{Tool, systems::params::Value};
    use tempfile::tempdir;

    #[test]
    fn a_saw_cut_and_the_hole_beside_it_share_a_world_save() -> io::Result<()> {
        use oxel_plants::forest::{Forest, saw::POWER};
        let dir = tempdir()?;
        let map = maps::find("lake").unwrap();
        let site = map.site(Some("trees")).unwrap();
        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        field.arrive(Files::at(dir.path(), None));
        let mut pine = Location::new(15., 0., -46.);
        pine.local[1] = field.world.sample(pine).height + 0.3;
        let ground = pine.translated([-2., 0., 0.]);
        let forest = field.woods.as_ref().unwrap().forest.clone();
        let which = forest
            .find(&field.world, pine, 0.4)
            .expect("pine in plan")
            .which;
        let lay = forest
            .lay(&field.world, which, glam::DVec3::Z)
            .expect("room at the lake");
        let mut work = lay.work;
        let dt = 1. / 60.;
        for _ in 0..24 {
            forest.work(&mut field.world, which, 7, &work, work.pass(), POWER);
            field.world.step_empty(dt, pine);
            work = forest.sawing(&field.world, which).unwrap().work;
        }
        let before = field.world.sample(ground).height;
        field.world.brush(
            ground,
            Brush {
                tool: Tool::Excavate,
                ..Default::default()
            },
            0.1,
        );
        let after = field.world.sample(ground).height;
        assert!(after < before - 1e-4);
        field.check_store();
        field.flush_ground()?;
        drop(field);
        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        field.arrive(Files::at(dir.path(), None));
        assert!(
            field.report.save_error.is_none(),
            "{:?}",
            field.report.save_error
        );
        // Compare the same moment, before the first step of settling
        // can move any grains on the new edge of the excavation.
        field.world.load_ground_at(ground);
        let opened = field.world.sample(ground).height;
        assert!(
            (opened - after).abs() < 1e-4,
            "before {before} saved {after} open {opened}"
        );
        field.warm();
        let forest = &field.woods.as_ref().unwrap().forest;
        assert_eq!(forest.sawing(&field.world, which).unwrap().work, work);
        let after = field.world.sample(ground).height;
        eprintln!("pit at arrival {opened:.6} m after contact {after:.6} m");
        // A later, unreadable version must be preserved, with an explanation.
        field
            .world
            .save_world_record(Forest::CUT_VERSION + 1, b"newer");
        field.world.flush_store()?;
        drop(field);
        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        field.arrive(Files::at(dir.path(), None));
        assert!(
            field
                .report
                .save_error
                .as_deref()
                .is_some_and(|s| s.contains("unknown version"))
        );
        field.world.load_ground_at(ground);
        let reopened = field.world.sample(ground).height;
        assert!(
            (reopened - after).abs() < 1e-4,
            "after warm {after} open {reopened}"
        );
        field.world.brush(
            ground,
            Brush {
                tool: Tool::Excavate,
                ..Default::default()
            },
            0.1,
        );
        assert!(field.flush_ground().is_err());
        drop(field);
        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        field.arrive(Files::at(dir.path(), None));
        assert!(
            field
                .report
                .save_error
                .as_deref()
                .is_some_and(|s| s.contains("unknown version"))
        );
        field.world.load_ground_at(ground);
        let reopened = field.world.sample(ground).height;
        assert!(
            (reopened - after).abs() < 1e-4,
            "after warm {after} open {reopened}"
        );
        Ok(())
    }

    #[test]
    fn store_keeps_a_rocket_trail_and_a_dig_on_the_same_map() -> io::Result<()> {
        let dir = tempdir()?;
        let map = maps::find("grounds").unwrap();
        let site = &map.sites[0];
        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        field.arrive(Files::at(dir.path(), None));
        let at = field.world.pose().position.translated([6., 0., 6.]);
        let before = field.world.sample(at).height;
        field.world.brush(
            at,
            Brush {
                tool: Tool::Excavate,
                ..Brush::default()
            },
            STEP,
        );
        let dug = field.world.sample(at).height;
        assert!(dug < before - 1e-4);
        let clouds = weather::local(&field.world, &map.climate, &field.heaven);
        let jet = clouds.blow(
            Location::new(-2000., 3000., 0.),
            [0., -4e6, 0.],
            60.,
            [9e10, 1500.],
        );
        let mut air = Changes::new(clouds.pattern.age() - 21.);
        air.step(&clouds, &field.heaven.habit, 1., &[jet]);
        let key = air.bricks.keys().next().unwrap();
        let mut saved = Vec::new();
        assert!(air.bricks.write(key, &mut saved));
        field.report.changes = Some(Arc::new(air));
        field.stir_clouds(STEP);
        field.reset(map, &map.sites[1]);
        assert!(field.report.changes.is_some());
        field.reset(map, site);
        let mut reloaded = Vec::new();
        assert!(
            field
                .report
                .changes
                .as_ref()
                .unwrap()
                .bricks
                .write(key, &mut reloaded)
        );
        assert_eq!(saved, reloaded);
        assert!((field.world.sample(at).height - dug).abs() < 1e-4);
        // The forecast arrives after the map. Only a later choice of sky
        // should replace the weather that owns this trail.
        let Command::Orders(mut orders) = crate::field::tests::orders(false) else {
            unreachable!()
        };
        orders.passes = Some(Passes {
            day: 123.,
            hour: 12.,
            pace: 1.,
            turn: 1,
        });
        field.patient = true;
        field.orders = Some(orders);
        field.obey();
        assert_eq!(field.overhead.turn(), Some(1));
        assert!(field.report.changes.is_some());
        field.orders.as_mut().unwrap().passes = None;
        field.obey();
        assert!(field.report.changes.is_none());
        field.reset(map, site);
        assert!(field.report.changes.is_none());
        Ok(())
    }

    #[test]
    fn scripts_need_an_explicit_slot() {
        let config = || Some(PathBuf::from("user"));
        let play = Options::parse_from(["test"]);
        assert_eq!(
            Files::directory(&play, config),
            Destination::Directory(PathBuf::from("user").join("worlds"))
        );
        let mut field = Field::new(play.map, play.site().unwrap(), play.seed, None);
        field.arrive(Files {
            dir: Files::directory(&play, || None),
            previous: None,
            last: LastSave::default(),
            opening: None,
            failed: false,
        });
        assert!(field.report.save_error.is_some());
        for flags in [
            &["--headless"][..],
            &["--no-store"],
            &["--join", "127.0.0.1:4020"],
        ] {
            let opts = Options::parse_from(["test"].into_iter().chain(flags.iter().copied()));
            assert_eq!(Files::directory(&opts, config), Destination::Temporary);
        }
        let opts = Options::parse_from(["test", "--headless", "--store", "film"]);
        assert_eq!(
            Files::new(&opts, None).dir,
            Destination::Directory(PathBuf::from("film"))
        );
        assert!(Options::try_parse_from(["test", "--store", "film", "--no-store"]).is_err());
    }

    #[test]
    fn only_planet_uses_the_covering_to_identify_terrain() {
        let now = Covering::default();
        let changed = Covering { sea: 20., ..now };
        for key in ["planet", "grounds"] {
            let map = maps::find(key).unwrap();
            assert_eq!(
                terrain_id(map, 1, now) != terrain_id(map, 1, changed),
                key == "planet"
            );
        }
    }

    #[test]
    fn starting_places_share_only_the_same_terrain() {
        let mut paths = HashSet::new();
        let mut ids = HashSet::new();
        for map in maps::MAPS.iter() {
            let mut beds = map.sites.iter().filter(|s| s.show.is_none());
            let first = beds.next().expect("an interactive site");
            let (path, id) = identity(map, first);
            assert!(paths.insert(path) && ids.insert(id));
            for site in beds {
                let (path, id) = identity(map, site);
                if matches!(map.key, "divide" | "planet") {
                    assert!(paths.insert(path) && ids.insert(id));
                } else {
                    assert_eq!((path, id), identity(map, first));
                }
            }
        }
    }

    #[test]
    fn closing_before_the_opening_slot_skips_first_contact() -> io::Result<()> {
        let dir = tempdir()?;
        let map = maps::find("grounds").unwrap();
        let site = &map.sites[0];
        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        let mut files = Files::at(dir.path(), None);
        files.opening = Some(Arc::new(AtomicBool::new(true)));
        field.finish_arrival(files);
        assert!(field.files.is_none());
        assert!(!field.world.store_enabled());
        assert!(field.report.save_error.is_none());
        assert_eq!(field.world.diagnostics().time, 0.);
        Ok(())
    }

    #[test]
    fn slots_survive_travel_and_restart_until_confirmed_fresh() -> io::Result<()> {
        let dir = tempdir()?;
        let files = |previous| Files::at(dir.path(), previous);
        let map = maps::find("grounds").unwrap();
        let site = &map.sites[0];
        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        field.warm();
        assert_eq!(field.world.diagnostics().time, 0.);
        field.arrive(files(None));
        assert!(field.world.store_enabled());
        assert_eq!(field.storage.limit, 2.);
        assert!(
            field
                .tune(&Order::Set(STORE_LIMIT.into(), Value::Number(0.5)))
                .is_empty()
        );
        assert!(field.report.save_error.is_none());
        let at = field.world.pose().position.translated([6., 0., 6.]);
        let original = field.world.sample(at).height;
        field.world.brush(
            at,
            Brush {
                tool: Tool::Excavate,
                ..Brush::default()
            },
            0.25,
        );
        let dug = field.world.sample(at).height;
        assert!(dug < original - 1e-4);
        let kept = |f: &Field| (f.world.sample(at).height - dug).abs() < 1e-4;
        field.reset(map, &map.sites[1]);
        assert!(field.world.store_enabled() && kept(&field));

        // The destination began as a temporary visit. A later instruction
        // brings a slot and a new limit while the previous map is closing.
        let mut next = Field::tuned(map, site, 42, None, field.tuned.clone());
        next.warm();
        assert!(next.world.diagnostics().time > 0.);
        let old = Making::start("test-farewell", move || drop(field));
        next.command(vec![
            Command::Tune(Order::Set(STORE_LIMIT.into(), Value::Number(0.75))),
            Command::Arrive(files(Some(old))),
        ]);
        assert_eq!(next.storage.limit, 0.75);
        assert!(next.report.save_error.is_none());
        assert!(next.world.store_enabled() && kept(&next));
        next.command(vec![Command::Fresh(map, &map.sites[1])]);
        assert!(kept(&next));
        next.world.set_store_limit(0)?;
        next.world.brush(
            at,
            Brush {
                tool: Tool::Excavate,
                ..Brush::default()
            },
            0.1,
        );
        assert!(next.flush_ground().is_err(), "slot is at its ceiling");
        next.command(vec![Command::Fresh(map, site)]);
        assert!(next.world.store_enabled());
        assert!((next.world.sample(at).height - original).abs() < 1e-4);
        assert!(dir.path().join(map.key).read_dir()?.count() >= 2);
        let hall = maps::find("hall").unwrap();
        next.reset(hall, hall.site(Some("dam-break-box")).unwrap());
        assert!(!next.world.store_enabled());
        Ok(())
    }

    #[test]
    fn leaving_a_full_slot_reports_the_last_save_on_the_next_map() -> io::Result<()> {
        let dir = tempdir()?;
        let map = maps::find("grounds").unwrap();
        let mut field = Field::new(map, &map.sites[0], 42, None);
        let files = Files::at(dir.path(), None);
        let last = files.last.clone();
        field.arrive(files);
        field.world.set_store_limit(0)?;
        field.world.brush(
            Location::new(35., 0., 20.),
            Brush {
                tool: Tool::Excavate,
                ..Brush::default()
            },
            0.2,
        );
        let lake = maps::find("lake").unwrap();
        let mut next = Field::new(lake, &lake.sites[0], 42, None);
        std::fs::write(dir.path().join(lake.key), b"occupied")?;
        let mut files = Files::at(
            dir.path(),
            Some(Making::start("test-farewell", move || drop(field))),
        );
        files.last = last;
        next.arrive(files);
        assert!(
            next.report
                .save_error
                .as_deref()
                .is_some_and(|s| s.contains(map.label) && s.contains(lake.label))
        );
        Ok(())
    }

    #[test]
    fn foreign_files_survive_and_io_errors_leave_the_world_playable() -> io::Result<()> {
        let dir = tempdir()?;
        let map = maps::find("grounds").unwrap();
        let site = &map.sites[0];
        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        let folder = dir.path().join(map.key);
        std::fs::write(&folder, b"occupied")?;
        field.arrive(Files::at(dir.path(), None));
        assert!(!field.world.store_enabled() && field.report.save_error.is_some());
        field.warm();
        assert!(field.world.diagnostics().time > 0.);
        std::fs::remove_file(&folder)?;
        assert!(
            field
                .tune(&Order::Set(STORE_LIMIT.into(), Value::Number(1.)))
                .is_empty()
        );
        assert!(!field.world.store_enabled() && field.report.save_error.is_some());
        assert!(!folder.exists());
        std::fs::create_dir(&folder)?;
        std::fs::write(dir.path().join(identity(map, site).0), b"unrelated")?;
        field.reset(map, site);
        assert!(field.world.store_enabled() && field.report.save_error.is_none());
        assert!(
            folder
                .read_dir()?
                .flatten()
                .any(|f| std::fs::read(f.path()).is_ok_and(|b| b == b"unrelated"))
        );
        Ok(())
    }

    #[test]
    fn person_and_rescue_on_stored_ground_stay_level_across_reveal() -> io::Result<()> {
        let dir = tempdir()?;
        let map = maps::find("grounds").unwrap();
        let site = &map.sites[0];
        let spot_person = Location::new(40., 0., 0.);
        let spot_rescue = Location::new(-40., 0., 0.);
        {
            let mut seed = Field::pending(map, site, 42, None, Configuration::default());
            seed.arrive(Files::at(dir.path(), None));
            for spot in [spot_person, spot_rescue] {
                seed.world.step_empty(STEP, spot);
                let before = seed.world.sample(spot).height;
                for _ in 0..8 {
                    seed.world.brush(
                        spot.translated([-1.5, 0., 0.]),
                        Brush {
                            tool: Tool::Excavate,
                            radius: 0.7,
                            strength: 1.5,
                            ..Brush::default()
                        },
                        STEP,
                    );
                }
                assert!(seed.world.sample(spot.translated([-1.5, 0., 0.])).height < before - 0.05);
            }
            seed.flush_ground()?;
        }

        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        field.arrive(Files::at(dir.path(), None));
        field.command(vec![Command::Orders(Orders {
            observer: None,
            rain: 0.,
            temperature: 17.,
            wind: oxel_ground::Wind::default(),
            passes: None,
            tide: false,
            stroke: None,
            tool: Tool::Drive,
            helm: Helm::default(),
            paused: false,
            tuning: false,
            radius_m: 300.,
            detail: 1,
        })]);
        // Place a person directly via `Field::put` onto an unvisited retired
        // edited area (never pre-loaded by `relocate`), and verify stability across REVEAL_S.
        let person = field.put(&FLEET[1], spot_person, 0.);
        field.helm = person;
        let before_reveal = (oxel_ground::REVEAL_S / STEP).floor() as usize - 2;
        for _ in 0..before_reveal {
            assert!(field.step(STEP));
        }
        let y0 = field.state().crafts[field.helm].at.local[1];
        for _ in 0..8 {
            assert!(field.step(STEP));
        }
        let y1 = field.state().crafts[field.helm].at.local[1];
        assert!(
            (y1 - y0).abs() < 0.002,
            "person moved {:.4} m across reveal on stored ground",
            y1 - y0
        );
        // Relocate the pickup to a separate retired edited spot and run
        // `Command::Rescue`; verify stability across reveal.
        field.helm = 0;
        field.world.relocate(spot_rescue, 0.);
        field.command(vec![Command::Rescue]);
        for _ in 0..before_reveal {
            assert!(field.step(STEP));
        }
        let p0 = field.world.pose().position.local[1];
        for _ in 0..8 {
            assert!(field.step(STEP));
        }
        let p1 = field.world.pose().position.local[1];
        assert!(
            (p1 - p0).abs() < 0.002,
            "rescued pickup moved {:.4} m across reveal on stored ground",
            p1 - p0
        );
        Ok(())
    }
}
