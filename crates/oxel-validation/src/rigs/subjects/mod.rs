//! One file and one list for each subject.
mod boat;
mod bodies;
mod bolts;
mod burn;
mod chunks;
mod cloth;
mod dust;
mod engines;
mod fenders;
mod fleet;
mod gravel;
mod matter;
mod mud;
mod person;
mod pickup;
mod plants;
mod prints;
mod race;
mod rates;
mod ruts;
mod sand;
mod sea;
mod ship;
mod skin;
mod sky;
mod snow;
mod soil;
mod space;
mod streams;
mod submerged;
mod together;
mod tyre;
mod wake;
mod water;
mod waves;
mod world;

/// Subjects that have no rig yet are here too, so that adding one touches only its file.
pub(crate) const ALL: &[&[crate::Rig]] = &[
    bodies::RIGS,
    boat::RIGS,
    bolts::RIGS,
    burn::RIGS,
    chunks::RIGS,
    cloth::RIGS,
    dust::RIGS,
    engines::RIGS,
    fenders::RIGS,
    fleet::RIGS,
    gravel::RIGS,
    matter::RIGS,
    mud::RIGS,
    person::RIGS,
    pickup::RIGS,
    plants::RIGS,
    prints::RIGS,
    race::RIGS,
    rates::RIGS,
    ruts::RIGS,
    sand::RIGS,
    sea::RIGS,
    ship::RIGS,
    skin::RIGS,
    sky::RIGS,
    snow::RIGS,
    soil::RIGS,
    space::RIGS,
    streams::RIGS,
    submerged::RIGS,
    together::RIGS,
    tyre::RIGS,
    wake::RIGS,
    water::RIGS,
    waves::RIGS,
    world::RIGS,
];
