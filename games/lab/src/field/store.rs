//! One world save for each map, starting place and seed.
use super::*;
use crate::making::Making;
use std::{io, path::PathBuf};

params! {
    #[derive(Clone, Debug)]
    pub(super) struct Storage {
        /// Save ground and cloud changes on disk and read them when you return to this map, site and seed.
        /// Turning this off leaves the current tracks in memory and the last save on disk.
        pub keep: bool = false, "world kept in the store";
    }
}

/// Raise when the generated ground changes underneath a save.
const GENERATOR: u32 = 1;

fn identity(map: &Map, site: &Site, seed: u32) -> (String, u64) {
    // The keys come from the map catalogue. FNV-1a has the same value across
    // compiler versions and machines, unlike the standard library's map hash.
    let key = format!("{}/{}/{seed}", map.key, site.key);
    let world = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    (format!("{key}.redb"), world)
}

pub(crate) struct Files {
    dir: Option<PathBuf>,
    previous: Option<Making<()>>,
}

impl Files {
    pub(crate) fn new(previous: Option<Making<()>>) -> Self {
        let dir = crate::tuning::config()
            .filter(|_| !cfg!(test))
            .map(|p| p.join("worlds"));
        Self { dir, previous }
    }
    #[cfg(test)]
    pub(crate) fn at(dir: &std::path::Path, previous: Option<Making<()>>) -> Self {
        Self {
            dir: Some(dir.to_owned()),
            previous,
        }
    }
    fn released(&mut self) {
        if let Some(old) = self.previous.take() {
            let _ = old.take();
        }
    }
    fn open(&mut self, world: &mut Domain, file: &str, id: u64, seed: u32) -> io::Result<()> {
        self.released();
        let dir = self
            .dir
            .as_ref()
            .ok_or_else(|| io::Error::other("there is no home folder"))?;
        world.open_store(dir.join(file), id, u64::from(seed), GENERATOR)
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
            && self.storage.keep
            && self.report.site.show.is_none()
            && self.world.diagnostics().time > 0.
        {
            // Storage was switched on while a fresh, unsaved map was warming.
            // Discard its speculative tyre marks before opening the saved map.
            let selected = self.crafts[self.helm].0;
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
    pub(super) fn keep_ground(&mut self) {
        if self.link.is_some() {
            return;
        }
        let Some(files) = &mut self.files else { return };
        let (map, site) = (self.report.map, self.report.site);
        // Experiments always run on their measured bed. Away from the map
        // the visitor's temporary landing ground has no save of its own.
        let (world, changes, overhead) = match &mut self.home {
            Some(h) => (&mut h.world, &mut h.changes, &mut h.overhead),
            None => (
                &mut self.world,
                &mut self.report.changes,
                &mut self.overhead,
            ),
        };
        if site.show.is_some() || self.storage.keep == world.store_enabled() {
            return;
        }
        let (file, id) = identity(map, site, self.seed);
        let result = if self.storage.keep {
            files.open(world, &file, id, self.seed).map(|()| {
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
            })
        } else {
            world.close_store()
        };
        if let Err(error) = result {
            eprintln!(
                "Could not {} ground store {file}: {error}",
                if self.storage.keep { "open" } else { "close" }
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{maps, tuning::STORE};
    use oxel_ground::{Tool, systems::params::Value};
    use tempfile::tempdir;

    #[test]
    fn store_switch_during_travel_keeps_a_craft_without_a_berth() {
        let dir = tempdir().unwrap();
        let map = maps::find("grounds").unwrap();
        let site = map.site(Some("sand")).unwrap();
        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        field.warm();
        assert!(field.world.diagnostics().time > 0.);
        let boat = Card::find("boat").unwrap();
        assert!(stays(boat, site).is_none());
        field.command(vec![
            Command::Tune(Order::Set(STORE.into(), Value::Switch(true))),
            Command::Enter(boat),
            Command::Arrive(Files::at(dir.path(), None)),
        ]);
        assert!(field.world.store_enabled());
        assert_eq!(field.crafts[field.helm].0, boat);
    }

    #[test]
    fn store_keys_are_stable_and_separate_maps_sites_and_seeds() {
        let map = maps::find("grounds").unwrap();
        let site = &map.sites[0];
        assert_eq!(
            identity(map, site, 42),
            ("grounds/dirt/42.redb".into(), 0x8c22_db51_b2d5_8e08)
        );
        let mut paths = HashSet::new();
        let mut ids = HashSet::new();
        for map in maps::MAPS.iter() {
            for site in &map.sites {
                for seed in [42, 43] {
                    let (path, id) = identity(map, site, seed);
                    assert!(paths.insert(path) && ids.insert(id));
                }
            }
        }
    }

    #[test]
    fn store_keeps_a_rocket_trail_and_a_dig_on_the_same_map() -> io::Result<()> {
        let dir = tempdir()?;
        let map = maps::find("grounds").unwrap();
        let site = &map.sites[0];
        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        field.arrive(Files::at(dir.path(), None));
        let on = Order::Set(STORE.into(), Value::Switch(true));
        assert!(field.tune(&on).is_empty());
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
        assert!(field.report.changes.is_none());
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
    fn store_switch_keeps_tracks_across_reset_and_a_replacement_world() -> io::Result<()> {
        let dir = tempdir()?;
        let files = |previous| Files::at(dir.path(), previous);
        let map = maps::find("grounds").unwrap();
        let site = &map.sites[0];
        let mut field = Field::pending(map, site, 42, None, Configuration::default());
        field.arrive(files(None));
        assert!(!field.world.store_enabled());
        assert!(dir.path().read_dir()?.next().is_none());
        let on = Order::Set(STORE.into(), Value::Switch(true));
        // A failed open leaves the world playable. The next opt-in can retry.
        let blocked = dir.path().join(map.key);
        std::fs::write(&blocked, b"occupied")?;
        assert!(field.tune(&on).is_empty());
        assert!(!field.world.store_enabled());
        std::fs::remove_file(blocked)?;
        assert!(field.tune(&Order::Reset(STORE.into())).is_empty());
        assert!(field.tune(&on).is_empty());
        assert!(field.world.store_enabled());
        let at = field.world.pose().position.translated([6., 0., 6.]);
        let original = field.world.sample(at).height;
        let brush = Brush {
            tool: Tool::Excavate,
            ..Brush::default()
        };
        field.world.brush(at, brush, STEP);
        let dug = field.world.sample(at).height;
        assert!(dug < original - 1e-4);
        let kept = |f: &Field| (f.world.sample(at).height - dug).abs() < 1e-4;
        field.reset(map, site);
        assert!(field.world.store_enabled() && kept(&field));
        assert!(field.tune(&Order::Reset(STORE.into())).is_empty());
        assert!(!field.world.store_enabled() && kept(&field));
        assert!(field.tune(&on).is_empty());
        assert!(field.world.store_enabled());

        // The window builds this one while the player is still on the same ground.
        let mut next = Field::pending(map, site, 42, None, field.tuned.clone());
        assert!(!next.world.store_enabled());
        let old = Making::start("test-farewell", move || drop(field));
        next.arrive(files(Some(old)));
        assert!(next.world.store_enabled() && kept(&next));
        next.reset(map, &map.sites[1]);
        assert!(next.world.store_enabled());
        assert!(dir.path().join("grounds/gravel/42.redb").is_file());
        let hall = maps::find("hall").unwrap();
        next.reset(hall, hall.site(Some("dam-break-box")).unwrap());
        assert!(!next.world.store_enabled());
        Ok(())
    }
}
