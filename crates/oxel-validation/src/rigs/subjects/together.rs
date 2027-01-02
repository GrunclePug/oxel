//! Several laws at once in one small box. Each part is judged as in its own
//! rig, and between the parts whatever one side gives the other must get.
use crate::{Bench, Rig};

mod cargo;
mod dam;
mod dike;
mod joint;
mod moon;
mod sail;
mod shore;
mod splash;
mod thaw;
mod winched;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "together/bolted-joint",
        "VDI 2230; Junker 1969; rubber, cork and spruce as in matter/*",
        joint::bolted_joint,
    ),
    Rig::new(
        "together/strapped-crate",
        "MariTerm 2008, Practical Tests with Timber Deck Cargoes, 4; EN 12195-1:2010",
        cargo::strapped_crate,
    ),
    Rig::new(
        "together/breached-dam",
        "Schmocker 2011, ETH thesis 19983, Hydraulics of dike breaching, test 52 and eq. 5.19",
        dam::breached_dam,
    ),
    Rig::new(
        "together/sand-dike",
        "Hydrological Sciences Journal 46 (2001), run B-1; Water 15 (2023) 3094, fig. 5",
        dike::sand_dike,
    )
    .slow(),
    Rig::new(
        "together/breach-width",
        "Notched control derived from B-1. Widening by bank failure as in Rifai et al. (2017), doi:10.1002/2016WR020053. No measured width assumed.",
        dike::breach_width,
    )
    .slow(),
    Rig::new(
        "together/run-ashore",
        "Archimedes; US Navy Salvage Manual, freeing force on sand",
        shore::run_ashore,
    ),
    Rig::new(
        "together/into-shallow-water",
        "Galilei; Archimedes; Lagrange 1781, √(g h)",
        splash::into_shallow_water,
    ),
    Rig::new(
        "together/winched-into-a-pond",
        "Lundström 2007, doi:10.1093/treephys/27.8.1163; Fan 2022",
        winched::into_a_pond,
    ),
    Rig::new(
        "together/raft-under-sail",
        "Hoerner 1965, Fluid-Dynamic Drag, plates and blocks; the metacentre of a box",
        sail::raft_under_sail,
    ),
    Rig::new(
        "together/days-of-thaw",
        "Ismail 2023, degree-day factors; VTI meddelande 911A, tyres on snow",
        thaw::days_of_thaw,
    ),
    Rig::new(
        "together/moon",
        "Similarity under gravity: 1.62 against 9.81 m/s² through the shared gravity port",
        moon::moon_in_the_lake,
    ),
];

/// Lines for the scoreboard that were read beside others.
type Lines = Vec<Box<dyn FnOnce(&mut Bench) + Send>>;
