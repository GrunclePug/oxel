//! Probe the actual world after stepping. No parallel evaluation of a solver.
use crate::{
    field::Field,
    game::Game,
    options::{MEDIA, entry},
};
use oxel_ground::{Controls, Domain, Location, Mesh, TerrainSample, systems::clock::Frame};
use oxel_plants::woods::{Seen, Woods};
use oxel_walker::skeleton::{Joint, Pose};
use serde_json::{Value, json};

fn drive_input(control: &Controls) -> Value {
    json!({"throttle":control.throttle,"steer":control.steer,"brake":control.brake,"keys":control.keys,
        "handbrake":control.handbrake,"drivingHelp":format!("{:?}", control.help).to_lowercase(),
        "fourWheelDrive":control.four_wheel_drive,"diffLock":control.diff_lock,"lowGear":control.low_gear,
        "tyre":entry(crate::options::TYRES,control.tyre).key})
}

// The top-level wheel and pose readings always describe the ground's pickup.
// Keep them available while also reporting the craft actually being driven.
fn driver(game: &Game) -> Value {
    let c = game.here();
    let [x, y, z, w] = c.turn;
    let lean = (-2. * (x * y + z * w)).atan2(1. - 2. * (x * x + z * z));
    let mut row = json!({"position":c.at.relative_to(game.anchor),"velocity":c.velocity,
        "heading":c.heading(),"lean":lean});
    if let Some(e) = c.engine {
        row["rpm"] = json!(e.turns * 30. / std::f64::consts::PI);
        row["stalled"] = json!(e.stalled);
        if let Some(gear) = e.gear {
            row["gear"] = json!(gear);
        }
        if let Some((reason, _)) = c.engine_note {
            row["reason"] = json!(reason);
        }
    }
    row
}

pub fn desktop(game: &Game, frame: &Frame<'_, Field>, elapsed: f64) -> Value {
    use crate::options::{TOOLS, TYRES};
    let d = &game.desk;
    let diag = &game.diagnostics;
    let applied: Vec<_> = frame
        .passed
        .iter()
        .filter_map(|r| r.applied.as_ref())
        .collect();
    let terrain = json!({
        "active_tiles":diag.active_tiles,"active_cells":diag.active_cells,
        "dynamic_tiles":diag.dynamic_tiles,"offscreen_tiles":diag.offscreen_tiles,
        "refreshed_cells":diag.refreshed_cells,"substeps":diag.substeps
    });
    let mut row = json!({
        "map":frame.states[1].map.key,"site":d.site.key,
        "craft":d.craft.key,"driver":driver(game),"epoch":frame.states[1].epoch,"dt":elapsed,"steps":applied.len(),"behind":d.debt,
        "time":frame.time,"rate":frame.pace.rate,"step_ms":frame.pace.step_ms,
        "wait_ms":frame.pace.wait_ms,"look_ms":frame.pace.look_ms,"tick_ms":frame.pace.tick_ms,"ticks":frame.pace.ticks,
        // Of each tick since the last picture, as in the timings of a replay.
        "systems_ms":frame.passed.iter().map(|r| &*r.took).collect::<Vec<_>>(),
        "store_wait_ms":frame.passed.iter().map(|r| r.store_wait_ms).collect::<Vec<_>>(),
        "applied":applied.iter().map(|h| drive_input(&h.controls)).collect::<Vec<_>>(),
        "mended":oxel_ground::mend::mended(),
        "terrain":terrain,
        "tick":diag.tick,"speed":diag.speed,"position":game.pose.position.relative_to(game.anchor),
        "camera":d.camera.target.relative_to(game.anchor),
        "heading":heading(game.pose.orientation),
        "paused":d.paused,"hud":d.hud,"follow":d.camera.following,"view":d.view,
        "throttle":d.control.throttle,"steer":d.control.steer,"brake":d.control.brake,
        // As the picture shows it, so later than the key by what the player waits.
        "wheel":game.pose.wheels[0].steering,
        "tyre":entry(TYRES,d.control.tyre).key,"low":d.control.low_gear,
        "four":d.control.four_wheel_drive,"lock":d.control.diff_lock,
        "tool":entry(TOOLS,d.brush.tool).key,
        "pressing":d.pressing&&game.cursor.is_some(),
        "tip":game.cursor.and_then(|p|frame.picture.mesh.height_at(p)).unwrap_or(0.)
    });
    row["simulated_ms"] = (frame.elapsed * 1000.).into();
    row["blend"] = frame.blend.into();
    row["jumped"] = frame.jumped.into();
    row["step_cpu_ms"] = frame
        .passed
        .iter()
        .filter(|r| r.applied.is_some())
        .map(|r| r.step_cpu_ms)
        .collect();
    row
}

/// Where something looks from above, from Z towards X [rad].
fn heading([x, y, z, w]: [f64; 4]) -> f64 {
    (2. * (x * z + w * y)).atan2(1. - 2. * (x * x + y * y))
}
fn field(s: TerrainSample) -> Value {
    json!({"height":s.height,"normal":s.normal,"water":s.water,"water_normal":s.water_normal,
        "asphalt":s.asphalt,"soil":s.soil,"material":s.material,"bedrock":s.bedrock,
        "overburden":s.overburden,"transport":s.transport,"moisture":s.moisture,"compaction":s.compaction,
        "rut":s.rut,"snow":s.snow,"snow_density":s.snow_density,"snow_swe":s.snow_swe,"flow":s.flow,
        "sediment":s.sediment,"phase":s.phase,"substrate":s.substrate,"snow_transport":s.snow_transport})
}
pub fn row(game: &Game, w: &Domain, mesh: &Mesh, tick: u32) -> Value {
    let pose = w.pose();
    let origin = game.anchor;
    let relative = |point: Location| point.relative_to(origin);
    let d = w.diagnostics();
    let (momentum, spin) = w.truck_momenta();
    let wheels = pose.wheels.map(|a| {
        let patches: Vec<_> = a
            .patches
            .into_iter()
            // Only zero denotes an absent patch. Keep nonfinite data
            // visible to the trace validator.
            .filter(|p| p.load != 0.)
            .map(|p| {
                json!({
                    "point":relative(p.point),"normal":p.normal,"forward":p.forward,
                    "load":p.load,"compression":p.compression,"centre_offset":p.centre_offset,
                    "length":p.length,"width":p.width
                })
            })
            .collect();
        json!({
            "patches":patches,
            "position":relative(a.position),"orientation":a.orientation,"velocity":a.velocity,
            "omega":a.omega,"load":a.load,"slip":a.slip,"grounded":a.grounded,"radius":a.radius,
            "width":a.width,"compression":a.compression,"coating":a.coating,
            "point":relative(a.point),"normal":a.normal,"travel":a.travel,"pressure":a.pressure,
            "material":entry(MEDIA,a.material).key,"steering":a.steering,"spin":a.spin,
            "tractive_force":a.tractive_force,"lateral_force":a.lateral_force,"torque":a.torque,
            "sinkage":a.sinkage,"ground":field(w.sample(a.point))
        })
    });
    let mut diagnostics = json!({
        "time":d.time,"tick":d.tick,"speed":d.speed,"crossings":d.crossings,
        "soil_steps":d.soil_steps,"cut_steps":d.cut_steps, "moved_soil_m3":d.moved_soil_m3,"weather_m3":d.weather_m3,
        "snow_steps":d.snow_steps,"moved_snow_m3":d.moved_snow_m3,
        "tide_m3":d.tide_m3,"clipped_ns":d.clipped_ns,"substrate_ns":d.substrate_ns,"mobile_ns":d.mobile_ns,
        "active_cells":d.active_cells,"active_tiles":d.active_tiles,
        "particles":d.particles,"water_m3":d.water_m3,"snow_swe_m3":d.snow_swe_m3,
        "sediment_m3":d.sediment_m3,"dry_ns":d.dry_ns,"wet_ns":d.wet_ns,
        "offscreen_tiles":d.offscreen_tiles,"dynamic_tiles":d.dynamic_tiles,"substeps":d.substeps,
        "tyre_work_j":d.tyre_work_j,"water_drag_ns":d.water_drag_ns,"dry_contacts":d.dry_contacts,
        "immersed_contacts":d.immersed_contacts,"wet_contacts":d.wet_contacts,
        "transferred_m3":d.transferred_m3,"refreshed_cells":d.refreshed_cells,
        "entry_ns":d.entry_ns,"drag_ns":d.drag_ns,"displaced_m3":d.displaced_m3,
        "spray_hits":d.spray_hits,
        "solid_hits":d.solid_hits,"wheel_hits":d.wheel_hits,
        "edit_water_m3":d.edit_water_m3,"edit_minerals_m3":d.edit_minerals_m3,"edit_rock_m3":d.edit_rock_m3,
    });
    for (name, vector) in [
        ("spray_impulse_ns", d.spray_impulse_ns),
        ("solid_impulse_ns", d.solid_impulse_ns),
        ("body_solid_impulse_ns", d.body_solid_impulse_ns),
        ("solid_air_ns", d.solid_air_ns),
        ("pressure_impulse_ns", d.pressure_impulse_ns),
        ("pressure_couple_nms", d.pressure_couple_nms),
        ("ground_impulse_ns", d.ground_impulse_ns),
        ("ground_normal_ns", d.ground_normal_ns),
        ("cargo_impulse_ns", d.cargo_impulse_ns),
        ("immersion_impulse_ns", d.immersion_impulse_ns),
        ("truck_momentum_ns", momentum),
        ("truck_angular_momentum_nms", spin),
    ] {
        diagnostics[name] = json!(vector);
    }
    let control = game.desk.helm().controls;
    let observer = game.desk.camera.target;
    let probes: Vec<Value> = game
        .probes
        .iter()
        .map(|&p| {
            let mut record = field(w.sample(p));
            record["point"] = json!(relative(p));
            // Zero records an inactive patch without storing a JSON null,
            // which is reserved for missing probes and rejected for NaNs.
            record["active_pitch_m"] = json!(w.active_pitch(p).unwrap_or(0.));
            record
        })
        .collect();
    let input = drive_input(&control);
    let crafts: Vec<Value> = game
        .crafts
        .iter()
        .map(|c| {
            let mut row = json!({"key":c.card.key,"position":relative(c.at),"orientation":c.turn,"velocity":c.velocity});
            if let Some(person) = &c.person {
                row["joints"] = joints(w, &person.pose(), origin);
                let gait = c.gauges.iter().find(|(what, _)| *what == "Gait");
                row["does"] = json!(gait.map_or("", |(_, does)| does));
            }
            if let Some(pose) = c.seated.first() {
                row["joints"] = joints(w, pose, origin);
            }
            row
        })
        .collect();
    let unrest: Vec<Value> = w
        .unrest()
        .iter()
        .map(|u| json!({"at":relative(u.at),"why":u.why,"depth":u.depth,"speed":u.speed,"cells":u.cells}))
        .collect();
    let sky = game.desk.outside.map(|o| json!({"day":o.day,"hour":o.hour,"celsius":o.celsius,"wind":o.wind,"rain":o.rain,"snow":o.snow,"cloud":o.cloud}));
    json!({"tick":tick,"notice":game.notice.unwrap_or(""),"sky":sky.unwrap_or(json!({})),"craft":game.here().card.key,"crafts":crafts,"driver":driver(game),"input":input,"time":d.time,"position":relative(pose.position),"cell":pose.position.cell.map(|n|n.to_string()),
        "orientation":pose.orientation,"velocity":pose.velocity,"angular_velocity":pose.angular_velocity,
        "wheels":wheels,"diagnostics":diagnostics,"unrest":unrest,"probe":game.probe.map(|p|field(w.sample(p))),
        "probes":probes,"position_local":pose.position.local,
        "observer":relative(observer),"observer_cell":observer.cell.map(|n|n.to_string()),
        "observer_local":observer.local,"revision":mesh.revision})
}

/// Where a person has their joints, and how high the ground is below each.
fn joints(w: &Domain, pose: &Pose, origin: Location) -> Value {
    [
        ("pelvis", Joint::Pelvis),
        ("chest", Joint::Chest),
        ("neck", Joint::Neck),
        ("head", Joint::Head),
        ("shoulder_l", Joint::UpperArmL),
        ("shoulder_r", Joint::UpperArmR),
        ("wrist_l", Joint::HandL),
        ("wrist_r", Joint::HandR),
        ("knuckles_l", Joint::Middle1L),
        ("knuckles_r", Joint::Middle1R),
        ("knee_l", Joint::ShinL),
        ("knee_r", Joint::ShinR),
        ("ankle_l", Joint::FootL),
        ("ankle_r", Joint::FootR),
        ("toes_l", Joint::ToesL),
        ("toes_r", Joint::ToesR),
    ]
    .into_iter()
    .map(|(name, joint)| {
        let at = pose.place.translated(pose.joints[joint as usize].at);
        let [x, y, z] = at.relative_to(origin);
        let over = at.local[1] - w.sample(at).height;
        (name.to_owned(), json!([x, y, z, over]))
    })
    .collect::<serde_json::Map<_, _>>()
    .into()
}

/// This visits all modified patches, including offscreen ones. Call outside
/// the benchmark frame and report when a full inventory is sampled.
pub fn inventory(world: &Domain) -> Value {
    let i = world.inventory();
    json!({"water_equivalent_m3":i.water_equivalent_m3(),"minerals_m3":i.minerals_m3,
           "surface_water_m3":i.water_m3,"snow_swe_m3":i.snow_swe_m3,"pore_m3":i.pore_m3,
           "snow_liquid_m3":i.snow_liquid_m3,"spray_m3":i.spray_m3,
           "airborne_snow_m3":i.airborne_snow_m3,"sediment_m3":i.sediment_m3})
}
/// What moves of the trees, what hangs on their roots, and the cable.
pub fn trees(woods: &Woods, seen: &Seen, world: &Domain) -> Value {
    let [soil @ .., water] = woods.forest.carried(world);
    let cable = seen.line.as_ref().map_or(json!({}), |l| {
        json!({"pull":l.pull,"most":l.most,"tree":l.tree,"soil":l.soil,"height":l.height,"state":l.state})
    });
    json!({"pieces":seen.pieces.len(),"awake":woods.forest.awake(world),"minerals_m3":soil,"water_m3":water,"cable":cable})
}
pub fn finite(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Array(items) => items.iter().all(finite),
        Value::Object(obj) => obj
            .iter()
            .all(|(k, v)| finite(v) || (k == "probe" && v.is_null())),
        _ => true,
    }
}

#[test]
fn json_null_cannot_conceal_an_invalid_number() {
    assert!(!finite(&json!({"probe":null,"wheels":[{"load":f64::NAN}]})));
    assert!(!finite(&json!({"probe":{"water":f64::INFINITY}})));
    assert!(finite(&json!({"probe":null,"time":0.})));
}
