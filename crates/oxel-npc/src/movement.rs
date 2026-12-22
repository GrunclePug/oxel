//! Scheduled capsule movement shared by games.
use crate::{Activity, Npc, NpcState, Schedule};
use oxel_asset::AnimId;
use oxel_character::{Gait, Gaits, Stride, Walker};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, Rng, Tick};
use oxel_nav::{Filter, NavMesh};
use oxel_physics::{Capsule, Physics};
use oxel_world::Door;

/// Action after waiting for a blocked local route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// Continue waiting and retrying.
    Wait,
    /// Return to the current activity origin.
    TurnBack,
}

/// Movement and presentation choices supplied by a game.
#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    /// Gait speeds and stamina rules.
    pub gaits: Gaits,
    /// Horizontal waypoint arrival distance in metres.
    pub arrival_radius: f64,
    /// Ticks before walking changes to running.
    pub run_after: u64,
    /// Stop and face the player on noticing her.
    pub face_player: bool,
    /// Player notice range in metres.
    pub reaction_radius: f64,
    /// Maximum body turn per tick in radians.
    pub turn: f64,
    /// Animation crossfade in ticks.
    pub crossfade: u32,
    /// Ticks between alternating foot contacts in the walk clip.
    pub walk_contact: u64,
    /// Ticks between alternating foot contacts in the run clip.
    pub run_contact: u64,
    /// Extra horizontal separation between character capsules in metres.
    pub clearance: f64,
    /// Consecutive blocked ticks before the fallback.
    pub wait_ticks: u64,
    /// Action when the wait expires.
    pub fallback: Fallback,
}
impl Default for Tuning {
    fn default() -> Self {
        Self {
            gaits: Gaits::default(),
            arrival_radius: 0.1,
            run_after: 600,
            face_player: true,
            reaction_radius: 2.5,
            turn: 0.1,
            crossfade: 8,
            walk_contact: 24,
            run_contact: 20,
            clearance: 0.05,
            wait_ticks: 180,
            fallback: Fallback::Wait,
        }
    }
}

/// Another character in the same world, with a feet position and body size.
#[derive(Clone, Copy, Debug)]
pub struct Blocker {
    /// Bottom of the capsule.
    pub feet: DVec3,
    /// Character dimensions.
    pub capsule: Capsule,
}

/// Inputs for one scheduled tick. Blockers exclude this resident and are in stable key order.
pub struct Context<'a> {
    /// Current simulation tick.
    pub tick: Tick,
    /// Local solar hour.
    pub hour: f64,
    /// Player feet, used only for the optional facing reaction.
    pub player: DVec3,
    /// Other character capsules, including the player.
    pub blockers: &'a [Blocker],
    /// Current door states; synchronize their nav links before stepping residents.
    pub doors: &'a [Door],
}

/// A stable door identity and its mesh link index, supplied by the game.
#[derive(Clone, Copy, Debug)]
pub struct KeyedDoor {
    /// Saved entity identity.
    pub key: oxel_core::EntityKey,
    /// Index returned by `NavMesh::add_link`.
    pub link: usize,
    /// Current simulation state.
    pub door: Door,
}

/// Advances a resident with permission to operate doors.
/// Returns the footstep flag and an optional door to toggle. Apply actions
/// in resident key order before stepping the next resident, refreshing snapshots.
/// Actions avoid borrowing the world's doors while stepping its walker.
#[expect(
    clippy::too_many_arguments,
    reason = "explicit game state and dependencies"
)]
pub fn step_with_doors(
    npc: &mut Npc,
    walker: &mut Walker,
    anim: &mut AnimState,
    schedule: &Schedule,
    rng: &mut Rng,
    physics: &mut Physics,
    nav: &NavMesh,
    context: &Context<'_>,
    tuning: &Tuning,
    doors: &[KeyedDoor],
    anchor: impl Fn(&Activity) -> Option<DVec3>,
    clips: impl Fn(Gait) -> AnimId,
) -> (bool, Option<oxel_core::EntityKey>) {
    use crate::DoorProgress;
    use oxel_world::DoorState;
    let feet = walker.body.feet;
    // An empty approach route is a saved invalidation marker. Retain the
    // pending operation if discovery fails, and preserve its elapsed wait.
    let pending = if npc.slot == schedule.at(context.hour) {
        npc.door_progress.clone()
    } else {
        None
    };
    if npc.slot != schedule.at(context.hour) {
        npc.door_progress = None;
    }
    if npc.door_progress.is_none()
        && !npc.door_keys.is_empty()
        && npc.slot == schedule.at(context.hour)
        && let Some(goal) = npc.destination
        && nav
            .path(feet, goal, &Filter::walking())
            .is_some_and(|p| !p.corridor.complete)
    {
        let allowed: Vec<_> = doors
            .iter()
            .filter(|d| npc.door_keys.contains(&d.key))
            .map(|d| d.link)
            .collect();
        if let Some(path) = nav.path_with_links(feet, goal, &Filter::walking(), &allowed)
            && path.corridor.complete
        {
            let door = path.corridor.link_entries().find_map(|(link, from)| {
                doors
                    .iter()
                    .filter(|d| {
                        d.link == link && !d.door.passable() && npc.door_keys.contains(&d.key)
                    })
                    .min_by_key(|d| d.key)
                    .map(|d| (d, from))
            });
            if let Some((d, entry)) = door {
                let side = if (entry - d.door.doorway()).dot(d.door.across()) < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                // A full-width radius conservatively encloses the entire swing,
                // including swings beyond a quarter turn and either sign.
                let distance = d.door.leaf.x
                    + d.door.leaf.z / 2.0
                    + walker.body.capsule.radius
                    + tuning.clearance
                    + tuning.arrival_radius;
                for attempt in 0..8 {
                    let approach = d.door.doorway()
                        + d.door.across() * side * distance * (1.0 + f64::from(attempt) * 0.5);
                    if let Some(p) = nav.path(feet, approach, &Filter::walking())
                        && p.corridor.complete
                    {
                        // Corners on the approach can cut through the swing even
                        // when the destination itself is clear. Validate every
                        // segment, trying a farther stand-off when necessary.
                        let mut previous = feet;
                        let safe = p.waypoints.iter().all(|w| {
                            if flat(w.pos - previous).length() <= tuning.arrival_radius {
                                return true;
                            }
                            // A follower departs anywhere in the arrival disk.
                            // Inflate nominal segments by that disk's radius.
                            let margin = Tuning {
                                clearance: tuning.clearance + tuning.arrival_radius,
                                ..*tuning
                            };
                            let safe =
                                door_segment(d.door, walker.body.capsule, &margin, previous, w.pos);
                            previous = w.pos;
                            safe
                        });
                        if !safe
                            || p.waypoints
                                .last()
                                .is_none_or(|w| flat(w.pos - d.door.hinge.pos).length() < distance)
                        {
                            continue;
                        }
                        npc.path = p.waypoints.iter().map(|p| p.pos).collect();
                        npc.waypoint = 0;
                        npc.door_progress = Some(DoorProgress {
                            key: d.key,
                            approach: p.waypoints.last().map_or(approach, |w| w.pos),
                            side,
                            opened: false,
                            crossing: false,
                            recovering: flat(feet - d.door.hinge.pos).length()
                                < distance - tuning.arrival_radius,
                        });
                        break;
                    }
                }
                if npc.door_progress.is_none() {
                    npc.door_progress = Some(DoorProgress {
                        key: d.key,
                        approach: feet,
                        side,
                        opened: false,
                        crossing: false,
                        recovering: true,
                    });
                    npc.path.clear();
                }
            }
        }
    }
    if npc.door_progress.is_none() {
        npc.door_progress = pending;
    }
    let mut action = None;
    let mut hold = false;
    let mut exiting_door = None;
    if let Some(mut progress) = npc.door_progress.clone() {
        if let Some(d) = doors.iter().find(|d| d.key == progress.key) {
            let distance =
                d.door.leaf.x + d.door.leaf.z / 2.0 + walker.body.capsule.radius + tuning.clearance;
            if progress.recovering {
                if flat(feet - d.door.hinge.pos).length() >= distance + 2.0 * tuning.arrival_radius
                {
                    if npc.path.is_empty() {
                        waiting(npc, tuning);
                    }
                    progress.recovering = false;
                    progress.approach = d.door.doorway()
                        + d.door.across() * progress.side * (distance + tuning.arrival_radius);
                    npc.door_progress = Some(progress);
                    npc.path.clear();
                    npc.avoidance.clear();
                    // Resume the same operation from recovered actual feet.
                    return (false, None);
                }
                let radial = flat(feet - d.door.hinge.pos).normalize_or_zero();
                let along = DVec3::new(d.door.across().z, 0.0, -d.door.across().x);
                let retreat = [radial, d.door.across() * progress.side, -along, along]
                    .into_iter()
                    .map(|direction| feet + direction * (distance + tuning.arrival_radius))
                    .find(|to| {
                        door_segment(d.door, walker.body.capsule, tuning, feet, *to)
                            && local_clear_from(
                                nav,
                                physics,
                                walker.envelope().0,
                                feet,
                                *to,
                                context.doors,
                                walker.body.capsule.radius,
                            )
                    });
                npc.path = retreat.into_iter().collect();
                npc.waypoint = 0;
                npc.avoidance.clear();
                progress.approach = retreat.unwrap_or(feet);
            }
            if !progress.recovering && !progress.crossing && npc.path.is_empty() {
                // Route invalidation never implies arrival, even if another
                // actor has enabled the link in the meantime.
                for attempt in 0..8 {
                    let approach = if attempt == 0 {
                        progress.approach
                    } else {
                        d.door.doorway()
                            + d.door.across()
                                * progress.side
                                * (distance + tuning.arrival_radius)
                                * (1.0 + f64::from(attempt) * 0.5)
                    };
                    if let Some(path) = nav.path(feet, approach, &Filter::walking())
                        && path.corridor.complete
                    {
                        let margin = Tuning {
                            clearance: tuning.clearance + tuning.arrival_radius,
                            ..*tuning
                        };
                        let mut previous = feet;
                        let safe = path.waypoints.iter().all(|w| {
                            if flat(w.pos - previous).length() <= tuning.arrival_radius {
                                return true;
                            }
                            let safe =
                                door_segment(d.door, walker.body.capsule, &margin, previous, w.pos);
                            previous = w.pos;
                            safe
                        });
                        if safe
                            && path.waypoints.last().is_some_and(|w| {
                                flat(w.pos - d.door.hinge.pos).length()
                                    >= distance + tuning.arrival_radius
                            })
                        {
                            progress.approach =
                                path.waypoints.last().expect("validated endpoint").pos;
                            npc.path = path.waypoints.iter().map(|w| w.pos).collect();
                            npc.waypoint = 0;
                            break;
                        }
                    }
                }
                hold = npc.path.is_empty();
            }
            npc.door_progress = Some(progress.clone());
            let far_side =
                (feet - d.door.doorway()).dot(d.door.across()) * progress.side < -distance;
            if progress.crossing && far_side {
                if progress.opened && npc.close_doors {
                    // Closing is housekeeping after successful traversal. Its
                    // timeout must not send her back through the doorway.
                    if npc.blocked_ticks.saturating_add(1) >= tuning.wait_ticks {
                        npc.door_progress = None;
                        npc.path.clear();
                        npc.avoidance.clear();
                        npc.blocked_ticks = 0;
                        return (false, None);
                    }
                    hold = true;
                    let occupied = context.blockers.iter().any(|b| {
                        flat(b.feet - d.door.hinge.pos).length()
                            < d.door.leaf.x + b.capsule.radius + tuning.clearance
                    });
                    if d.door.state == DoorState::Open && !occupied {
                        action = Some(d.key);
                    }
                    if d.door.state == DoorState::Closed {
                        npc.door_progress = None;
                        npc.path.clear();
                        hold = false;
                    }
                } else {
                    npc.door_progress = None;
                    npc.path.clear();
                }
            } else if progress.crossing && !d.door.passable() {
                if (feet - d.door.doorway()).dot(d.door.across()) * progress.side > 0.0
                    && flat(feet - d.door.hinge.pos).length() >= distance
                {
                    // Still outside the swing: resume the validated approach
                    // and opening operation rather than waiting on the route.
                    progress.crossing = false;
                    npc.door_progress = Some(progress);
                    npc.path.clear();
                    npc.avoidance.clear();
                    return (false, None);
                }
                // Already committed inside the swing. Physics protects her
                // capsule; allow the existing exit route past the door plane.
                exiting_door = Some(d.door);
                if npc.door_keys.contains(&d.key)
                    && matches!(d.door.state, DoorState::Closed | DoorState::Closing)
                {
                    action = Some(d.key);
                    progress.opened = true;
                    npc.door_progress = Some(progress);
                }
            } else if !progress.crossing
                && !progress.recovering
                && flat(feet - progress.approach).length() <= tuning.arrival_radius
                && flat(feet - d.door.hinge.pos).length() >= distance
            {
                hold = true;
                if !progress.recovering
                    && flat(feet - d.door.hinge.pos).length() >= distance
                    && matches!(d.door.state, DoorState::Closed | DoorState::Closing)
                {
                    action = Some(d.key);
                    progress.opened = true;
                }
                if d.door.passable() && nav.link_enabled(d.link) {
                    // Cross this door independently: another closed door
                    // farther along must not prevent this crossing route.
                    let exit = d.door.doorway()
                        - d.door.across()
                            * progress.side
                            * (distance + tuning.arrival_radius + 0.1);
                    if let Some(path) = nav.path(feet, exit, &Filter::walking())
                        && path.corridor.complete
                    {
                        progress.crossing = true;
                        npc.path = path.waypoints.iter().map(|p| p.pos).collect();
                        npc.waypoint = 0;
                        npc.avoidance.clear();
                        hold = false;
                    }
                }
                npc.door_progress = Some(progress);
            }
        } else {
            npc.door_progress = None;
            npc.path.clear();
        }
    }
    if hold {
        waiting(npc, tuning);
        if tuning.fallback == Fallback::TurnBack && npc.blocked_ticks >= tuning.wait_ticks {
            npc.door_progress = None;
        }
        let destination = npc.destination.replace(feet);
        let path = std::mem::take(&mut npc.path);
        let sound = step(
            npc, walker, anim, schedule, rng, physics, nav, context, tuning, &anchor, clips,
        );
        npc.destination = destination;
        npc.path = path;
        return (sound, action);
    }
    let before = walker.body;
    let blocked_before = npc.blocked_ticks;
    let exit_doors: Vec<_> = context
        .doors
        .iter()
        .copied()
        .filter(|door| Some(*door) != exiting_door)
        .collect();
    let exit_context = Context {
        doors: &exit_doors,
        ..*context
    };
    let sound = step(
        npc,
        walker,
        anim,
        schedule,
        rng,
        physics,
        nav,
        &exit_context,
        tuning,
        anchor,
        clips,
    );
    if let Some(progress) = npc.door_progress.clone()
        && let Some(d) = doors.iter().find(|d| d.key == progress.key)
    {
        if !progress.crossing
            && !door_segment(d.door, walker.body.capsule, tuning, feet, walker.body.feet)
        {
            walker.body = before;
        }
        if npc.state != NpcState::Alarmed
            && flat(walker.body.feet - feet).length() < DETOUR_PROGRESS
        {
            npc.blocked_ticks = blocked_before;
            waiting(npc, tuning);
            if tuning.fallback == Fallback::TurnBack && npc.blocked_ticks >= tuning.wait_ticks {
                npc.door_progress = None;
            } else if !progress.recovering && !progress.crossing {
                npc.path.clear();
                npc.avoidance.clear();
            }
        }
    }
    (sound, action)
}

// Distance along a segment is nondecreasing exactly when its initial radial
// derivative is nonnegative. Outside the bound, check its closest point.
fn door_segment(door: Door, capsule: Capsule, tuning: &Tuning, from: DVec3, to: DVec3) -> bool {
    let a = flat(from - door.hinge.pos);
    let delta = flat(to - from);
    let radius = door.leaf.x + door.leaf.z / 2.0 + capsule.radius + tuning.clearance;
    if a.length() < radius {
        return a.dot(delta) >= -1e-12;
    }
    let t = if delta.length_squared() > 0.0 {
        (-a.dot(delta) / delta.length_squared()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + delta * t).length() >= radius
}

/// Advances a resident and returns whether a footstep should sound this tick.
/// Games resolve anchors and map gaits to their own animation IDs. By default,
/// walk and run clips have foot contacts every 24 and 20 ticks respectively.
/// Save `Npc`, `Walker`, `AnimState` and the simulation RNG to resume exactly.
#[expect(
    clippy::too_many_arguments,
    reason = "explicit state and game supplied dependencies"
)]
pub fn step(
    npc: &mut Npc,
    walker: &mut Walker,
    anim_state: &mut AnimState,
    schedule: &Schedule,
    rng: &mut Rng,
    physics: &mut Physics,
    nav: &NavMesh,
    context: &Context<'_>,
    tuning: &Tuning,
    anchor: impl Fn(&Activity) -> Option<DVec3>,
    clips: impl Fn(Gait) -> AnimId,
) -> bool {
    let Context {
        tick,
        hour,
        player,
        blockers,
        doors,
    } = *context;
    let Some(slot) = schedule.at(hour) else {
        return false;
    };
    let activity = &schedule.slots[slot].activity;
    let feet = walker.body.feet;
    if npc.slot != Some(slot) {
        npc.slot = Some(slot);
        npc.started = tick;
        npc.wander_origin = feet;
        npc.destination = anchor(activity);
        npc.avoidance.clear();
        npc.blocked_ticks = 0;
        npc.retrying = false;
        npc.path.clear();
        npc.waypoint = 0;
        npc.state = NpcState::Idle;
    }
    if let Activity::Wander(radius) = activity
        && (npc.destination.is_none()
            || (npc.state == NpcState::Idle && tick.0.is_multiple_of(120)))
    {
        // Sample the disk itself: random_point_around samples entire
        // polygons, which can extend far beyond the requested radius.
        npc.destination = (0..8).find_map(|_| {
            let angle = rng.unit_f64() * std::f64::consts::TAU;
            let distance = oxel_core::libm::sqrt(rng.unit_f64()) * radius;
            let candidate = npc.wander_origin
                + DVec3::new(
                    oxel_core::libm::cos(angle) * distance,
                    0.0,
                    oxel_core::libm::sin(angle) * distance,
                );
            nav.nearest(candidate, DVec3::new(0.5, 2.0, 0.5), &Filter::walking())
                .map(|(_, p)| p)
                .filter(|p| p.distance(npc.wander_origin) <= *radius)
        });
        npc.avoidance.clear();
        npc.blocked_ticks = 0;
        npc.retrying = false;
        npc.path.clear();
    }
    if npc.path.is_empty()
        && let Some(destination) = npc.destination
        && let Some(path) = nav.path(feet, destination, &Filter::walking())
        && path.corridor.complete
    {
        npc.path = path.waypoints.iter().map(|p| p.pos).collect();
        npc.waypoint = 0;
    }
    while npc.waypoint < npc.path.len() {
        let d = npc.path[npc.waypoint] - feet;
        if DVec3::new(d.x, 0.0, d.z).length() > tuning.arrival_radius {
            break;
        }
        npc.waypoint += 1;
    }
    let delta = player - feet;
    let flat = DVec3::new(delta.x, 0.0, delta.z);
    let forward = DVec3::new(
        -oxel_core::libm::sin(walker.facing),
        0.0,
        -oxel_core::libm::cos(walker.facing),
    );
    let aware = tuning.face_player
        && flat.length() < tuning.reaction_radius
        && delta.y.abs() < 2.0
        && (npc.state == NpcState::Alarmed || forward.dot(flat.normalize_or_zero()) >= 0.5);
    let mut stride = Stride::default();
    let direction = if aware {
        npc.state = NpcState::Alarmed;
        Some(flat)
    } else if let Some(next) = npc.path.get(npc.waypoint) {
        let blocked = blocked_door(doors, walker.body.capsule, feet, *next);
        npc.state = if blocked {
            NpcState::Idle
        } else {
            NpcState::Navigating
        };
        stride.forward = !blocked;
        stride.walk_held = tick.0.saturating_sub(npc.started.0) < tuning.run_after;
        Some(*next - feet)
    } else {
        npc.state =
            if !npc.path.is_empty() && matches!(activity, Activity::Work(_) | Activity::Sleep(_)) {
                NpcState::Interacting
            } else {
                NpcState::Idle
            };
        None
    };
    let mut direction = direction;
    if stride.forward {
        direction = steer(
            npc,
            walker,
            nav,
            physics,
            blockers,
            doors,
            tuning,
            direction.expect("route direction"),
        );
        stride.forward = direction.is_some();
    }
    if let Some(d) = direction
        && d.x * d.x + d.z * d.z > 1e-12
    {
        let yaw = oxel_core::libm::atan2(-d.x, -d.z);
        stride.look[0] = yaw - walker.rig.yaw();
    }
    // Do not overshoot a close waypoint at a running pace.
    let mut gaits = tuning.gaits;
    if let Some(p) = npc.avoidance.first().or_else(|| npc.path.get(npc.waypoint)) {
        let d = *p - feet;
        let limit = DVec3::new(d.x, 0.0, d.z).length() / oxel_core::TICK_DT;
        gaits.walk = gaits.walk.min(limit);
        gaits.run = gaits.run.min(limit);
    }
    let before = *walker;
    walker.step(physics, &stride, &gaits, tuning.turn);
    if !clear_capsules(
        feet,
        walker.body.feet,
        walker.body.capsule,
        blockers,
        tuning.clearance,
    ) {
        *walker = before;
        walker.step(physics, &Stride::default(), &gaits, tuning.turn);
    }
    if let Some(&next) = npc.avoidance.first()
        && npc.state == NpcState::Navigating
    {
        let progress =
            self::flat(next - feet).length() - self::flat(next - walker.body.feet).length();
        npc.blocked_ticks = if progress < DETOUR_PROGRESS {
            npc.blocked_ticks.saturating_add(1)
        } else {
            npc.retrying = false;
            0
        };
    }
    let anim = clips(walker.animation_gait());
    let shown = Tick(tick.0 + 1);
    if anim_state.current.anim != anim {
        anim_state.play(Clip::new(anim, shown), tuning.crossfade);
    }
    let moved = walker.body.feet - feet;
    // The authored cycles land alternating feet every 24 walk ticks
    // or 20 run ticks. Use the clip phase, including across saves.
    let half_cycle = match walker.gait {
        oxel_character::Gait::Walk => tuning.walk_contact,
        oxel_character::Gait::Run => tuning.run_contact,
        _ => 0,
    };
    walker.body.grounded
        && moved.length_squared() > 1e-8
        && half_cycle > 0
        && shown.0 > anim_state.current.start.0
        && shown
            .0
            .saturating_sub(anim_state.current.start.0)
            .is_multiple_of(half_cycle)
}

/// Least progress per tick toward a detour point, in metres, that counts as moving.
const DETOUR_PROGRESS: f64 = 0.002;

/// Follows an externally chosen destination using the routine follower's
/// navigation, avoidance, gaits and animations. `None` stops at the current
/// position. Replans when the destination moves by at least half a metre.
#[expect(
    clippy::too_many_arguments,
    reason = "same explicit dependencies as the routine follower"
)]
pub fn move_to(
    destination: Option<DVec3>,
    npc: &mut Npc,
    walker: &mut Walker,
    anim: &mut AnimState,
    rng: &mut Rng,
    physics: &mut Physics,
    nav: &NavMesh,
    context: &Context<'_>,
    tuning: &Tuning,
    clips: impl Fn(Gait) -> AnimId,
) -> bool {
    let goal = destination.unwrap_or(walker.body.feet);
    if npc.destination.is_none_or(|old| old.distance(goal) >= 0.5) || destination.is_none() {
        npc.slot = None;
    }
    let schedule = Schedule {
        slots: vec![crate::Slot {
            hour: 0.0,
            activity: Activity::TravelTo(goal),
        }],
    };
    let tuning = Tuning {
        face_player: false,
        run_after: 0,
        ..*tuning
    };
    step(
        npc,
        walker,
        anim,
        &schedule,
        rng,
        physics,
        nav,
        context,
        &tuning,
        |_| Some(goal),
        clips,
    )
}

fn blocked_door(doors: &[Door], capsule: Capsule, from: DVec3, to: DVec3) -> bool {
    doors.iter().any(|door| {
        if door.state == oxel_world::DoorState::Open {
            return false;
        }
        let inverse = DQuat::from_rotation_y(-door.hinge.yaw.to_radians());
        let a = inverse * (from - door.hinge.pos);
        let b = inverse * (to - door.hinge.pos);
        if a.z * b.z > 0.0 || (a.z - b.z).abs() < 1e-9 {
            return false;
        }
        let t = a.z / (a.z - b.z);
        let x = a.x + (b.x - a.x) * t;
        x >= -capsule.radius
            && x <= door.leaf.x + capsule.radius
            && a.y < door.leaf.y
            && a.y + capsule.height > 0.0
    })
}

fn flat(v: DVec3) -> DVec3 {
    DVec3::new(v.x, 0.0, v.z)
}

fn distance_segment(p: DVec3, a: DVec3, b: DVec3) -> f64 {
    let d = flat(b - a);
    let t = (flat(p - a).dot(d) / d.length_squared().max(1e-20)).clamp(0.0, 1.0);
    flat(p - a - d * t).length()
}

fn clear_capsules(a: DVec3, b: DVec3, capsule: Capsule, blockers: &[Blocker], margin: f64) -> bool {
    blockers.iter().all(|other| {
        a.y.min(b.y) >= other.feet.y + other.capsule.height
            || a.y.max(b.y) + capsule.height <= other.feet.y
            || distance_segment(other.feet, a, b) >= capsule.radius + other.capsule.radius + margin
            // A player can enter a resident's capsule. Let her separate, but
            // never move closer to an already overlapping blocker.
            || distance_segment(other.feet, a, b) >= flat(other.feet - a).length()
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "local steering uses the same explicit context as step"
)]
fn steer(
    npc: &mut Npc,
    walker: &Walker,
    nav: &NavMesh,
    physics: &mut Physics,
    blockers: &[Blocker],
    doors: &[Door],
    tuning: &Tuning,
    direction: DVec3,
) -> Option<DVec3> {
    let feet = walker.body.feet;
    let capsule = walker.body.capsule;
    while npc
        .avoidance
        .first()
        .is_some_and(|p| flat(*p - feet).length() <= 0.03)
    {
        npc.avoidance.remove(0);
    }
    let forward = flat(direction).normalize_or_zero();
    let ahead = feet + forward * flat(direction).length().min(2.0);
    if npc.avoidance.is_empty() && !clear_capsules(feet, ahead, capsule, blockers, tuning.clearance)
    {
        // Prefer the right-hand side of travel. Opposing walkers therefore
        // choose opposite sides in world coordinates, without random choices.
        let right = DVec3::new(-forward.z, 0.0, forward.x);
        for other in blockers {
            if clear_capsules(feet, ahead, capsule, &[*other], tuning.clearance) {
                continue;
            }
            let radius = capsule.radius + other.capsule.radius + tuning.clearance + 0.15;
            for side in [1.0, -1.0] {
                let centre = DVec3::new(other.feet.x, feet.y, other.feet.z);
                let mut route = [
                    centre - forward * radius + right * radius * side,
                    centre + forward * radius + right * radius * side,
                ];
                // A blocker already beside her puts the first point behind
                // her. Move it forward, level with her, so she steps aside
                // instead of backing up.
                let behind = forward.dot(flat(feet - route[0]));
                if behind > 0.0 {
                    route[0] += forward * behind;
                }
                let mut from = feet;
                let valid = route.iter().all(|to| {
                    let ok = local_clear(nav, physics, walker.envelope().0, from, *to, doors)
                        && clear_capsules(from, *to, capsule, blockers, tuning.clearance);
                    from = *to;
                    ok
                });
                if valid {
                    npc.avoidance = route.to_vec();
                    // Detours found while she waits do not extend the wait.
                    // One found after it ran out gets a single fresh try;
                    // once that try runs out too she keeps waiting.
                    if npc.blocked_ticks >= tuning.wait_ticks && !npc.retrying {
                        npc.blocked_ticks = 0;
                        npc.retrying = true;
                    }
                    break;
                }
            }
            break;
        }
        if npc.avoidance.is_empty() {
            return waiting(npc, tuning);
        }
    }
    if let Some(&next) = npc.avoidance.first() {
        if !local_clear(nav, physics, walker.envelope().0, feet, next, doors)
            || !clear_capsules(feet, next, capsule, blockers, tuning.clearance)
        {
            npc.avoidance.clear();
            return waiting(npc, tuning);
        }
        // Ticks without progress toward a detour point count as blocked, so a
        // point she cannot reach is abandoned after `wait_ticks`.
        if npc.blocked_ticks >= tuning.wait_ticks {
            npc.avoidance.clear();
            return waiting(npc, tuning);
        }
        Some(next - feet)
    } else {
        npc.blocked_ticks = 0;
        npc.retrying = false;
        Some(direction)
    }
}

fn waiting(npc: &mut Npc, tuning: &Tuning) -> Option<DVec3> {
    npc.state = NpcState::Idle;
    npc.blocked_ticks = npc.blocked_ticks.saturating_add(1);
    if npc.blocked_ticks >= tuning.wait_ticks && tuning.fallback == Fallback::TurnBack {
        npc.destination = Some(npc.wander_origin);
        npc.path.clear();
        npc.waypoint = 0;
        npc.avoidance.clear();
    }
    None
}

fn local_clear(
    nav: &NavMesh,
    physics: &mut Physics,
    envelope: oxel_physics::Envelope,
    a: DVec3,
    b: DVec3,
    doors: &[Door],
) -> bool {
    local_clear_from(nav, physics, envelope, a, b, doors, 0.05)
}

fn local_clear_from(
    nav: &NavMesh,
    physics: &mut Physics,
    envelope: oxel_physics::Envelope,
    a: DVec3,
    b: DVec3,
    doors: &[Door],
    projection_tolerance: f64,
) -> bool {
    let capsule = match envelope {
        oxel_physics::Envelope::Human(c) => c,
        oxel_physics::Envelope::Creature(c) => c.clearance(),
    };
    let filter = Filter::walking();
    let extent = projection_tolerance.max(0.1);
    let Some((poly, projected)) = nav.nearest(a, DVec3::new(extent, 0.5, extent), &filter) else {
        return false;
    };
    if flat(projected - a).length() > projection_tolerance
        || nav.raycast(poly, projected, b, &filter).t.is_some()
        || blocked_door(doors, capsule, a, b)
    {
        return false;
    }
    if matches!(envelope, oxel_physics::Envelope::Creature(_)) {
        return physics.envelope_cast(envelope, a, b).is_none();
    }
    // Sweep the vertical capsule as overlapping spheres. The actual Walker
    // still performs the authoritative collision step, including slopes.
    let mut height = capsule.radius + 0.04;
    while height <= capsule.height - capsule.radius {
        if physics
            .sphere_cast(a + DVec3::Y * height, b + DVec3::Y * height, capsule.radius)
            .is_some()
        {
            return false;
        }
        height += capsule.radius;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Slot;
    use oxel_nav::{Config, Geometry, TileCoord, build_tile};
    const BODY: Capsule = Capsule {
        radius: 0.3,
        height: 1.8,
    };
    fn street(width: f64) -> (NavMesh, Physics) {
        let cfg = Config {
            radius: 0.3,
            cell_size: 0.1,
            cell_height: 0.025,
            min_height: -1.0,
            max_height: 4.0,
            ..Config::default()
        };
        let mut geometry = Geometry::new();
        crate::testyard::add_box(
            &mut geometry,
            DVec3::new(8.0 - width / 2.0, -0.2, 1.0),
            DVec3::new(8.0 + width / 2.0, 0.0, 19.0),
        );
        let mut nav = NavMesh::new(&cfg);
        nav.add_tile(build_tile(&geometry.tile_input(TileCoord::new(0, 0), &cfg), &cfg).unwrap());
        let mut physics = Physics::new();
        physics.add_box(
            DVec3::new(8.0, -0.1, 10.0),
            DQuat::IDENTITY,
            DVec3::new(width / 2.0, 0.1, 9.0),
        );
        for sign in [-1.0, 1.0] {
            physics.add_box(
                DVec3::new(8.0 + sign * (width / 2.0 + 0.1), 1.5, 10.0),
                DQuat::IDENTITY,
                DVec3::new(0.1, 1.5, 9.0),
            );
        }
        (nav, physics)
    }
    fn resident(z: f64) -> (Npc, Walker, AnimState, Rng) {
        (
            Npc::default(),
            Walker::new(BODY, DVec3::new(8.0, 0.02, z), 0.0, 0.0, 100.0),
            AnimState::new(Clip::new(AnimId(0), Tick(0))),
            Rng::new(17),
        )
    }
    fn clips(gait: Gait) -> AnimId {
        AnimId(match gait {
            Gait::Idle => 0,
            Gait::Walk => 1,
            _ => 2,
        })
    }
    #[cfg(feature = "hostile")]
    #[test]
    fn hostile_follows_shared_route_around_blocker_then_flees_and_returns() {
        use crate::hostile::{Hostile, Kind, MeleeSlots, State, View};
        use oxel_combat::Health;
        use oxel_core::EntityKey;
        let (nav, mut physics) = street(8.0);
        let (mut npc, mut walker, mut anim, mut rng) = resident(16.0);
        let home = walker.body.feet;
        let mut hostile = Hostile::new(home);
        let kind = Kind {
            senses: crate::hostile::Senses {
                range: 20.0,
                half_angle: 180.0,
                hearing: 10.0,
                cadence: 1,
                memory_ticks: 12,
            },
            melee_range: 1.5,
            ranged_range: 0.0,
            cooldown: 60,
            melee_limit: 1,
            flee_fraction: 0.3,
            flee_distance: 4.0,
            leash: 30.0,
        };
        let goal = DVec3::new(8.0, 0.02, 3.0);
        let blockers = [Blocker {
            feet: DVec3::new(8.0, 0.0, 10.0),
            capsule: BODY,
        }];
        let mut went_round = false;
        for tick in 0..700 {
            hostile.perceive(
                &kind.senses,
                &View {
                    tick: Tick(tick),
                    key: EntityKey(1),
                    eyes: walker.body.feet,
                    forward: DVec3::NEG_Z,
                    target: (tick < 300).then_some((EntityKey(9), goal)),
                },
                &[],
                |_, _| true,
            );
            let health = Health {
                current: if tick < 300 { 100 } else { 20 },
                max: 100,
            };
            let intent = hostile.think(
                &kind,
                Tick(tick),
                walker.body.feet,
                health,
                &mut MeleeSlots::default(),
            );
            move_to(
                intent.destination,
                &mut npc,
                &mut walker,
                &mut anim,
                &mut rng,
                &mut physics,
                &nav,
                &Context {
                    tick: Tick(tick),
                    hour: 0.0,
                    player: goal,
                    blockers: &blockers,
                    doors: &[],
                },
                &tuning(),
                clips,
            );
            went_round |= (walker.body.feet.x - 8.0).abs() > 0.6;
        }
        println!("hostile route transitions: {:?}", hostile.transitions);
        assert!(went_round);
        for state in [
            State::Chase,
            State::Attack,
            State::Flee,
            State::Home,
            State::Idle,
        ] {
            assert!(
                hostile.transitions.iter().any(|t| t.state == state),
                "{state:?}"
            );
        }
        assert_eq!(
            hostile
                .transitions
                .iter()
                .map(|t| (t.tick.0, t.state))
                .collect::<Vec<_>>(),
            [
                (0, State::Chase),
                (201, State::Attack),
                (300, State::Flee),
                (311, State::Home),
                (500, State::Idle)
            ]
        );
        assert!(
            walker.body.feet.distance(home) < 0.3,
            "{:?}",
            walker.body.feet
        );
    }
    #[expect(clippy::too_many_arguments, reason = "test fixture")]
    fn advance(
        state: &mut (Npc, Walker, AnimState, Rng),
        tick: u64,
        goal: DVec3,
        nav: &NavMesh,
        physics: &mut Physics,
        blockers: &[Blocker],
        doors: &[Door],
        tuning: &Tuning,
    ) -> bool {
        let schedule = Schedule {
            slots: vec![Slot {
                hour: 0.0,
                activity: Activity::TravelTo(goal),
            }],
        };
        step(
            &mut state.0,
            &mut state.1,
            &mut state.2,
            &schedule,
            &mut state.3,
            physics,
            nav,
            &Context {
                tick: Tick(tick),
                hour: 12.0,
                player: DVec3::ZERO,
                blockers,
                doors,
            },
            tuning,
            |_| Some(goal),
            clips,
        )
    }
    fn tuning() -> Tuning {
        Tuning {
            face_player: false,
            ..Tuning::default()
        }
    }

    fn creature_mesh(
        envelope: oxel_physics::CreatureEnvelope,
        obstacle: bool,
    ) -> (NavMesh, Physics) {
        let cfg = Config {
            cell_size: 0.1,
            cell_height: 0.025,
            min_height: -1.0,
            max_height: 4.0,
            ..Config::default()
        }
        .for_creature(envelope.clearance().radius, envelope.clearance().height);
        let mut geometry = Geometry::new();
        crate::testyard::add_box(
            &mut geometry,
            DVec3::new(1.0, -0.2, 1.0),
            DVec3::new(19.0, 0.0, 24.0),
        );
        let mut physics = Physics::new();
        physics.add_box(
            DVec3::new(10.0, -0.1, 12.5),
            DQuat::IDENTITY,
            DVec3::new(9.0, 0.1, 11.5),
        );
        if obstacle {
            crate::testyard::add_box(
                &mut geometry,
                DVec3::new(8.0, 0.0, 10.0),
                DVec3::new(12.0, 2.0, 14.0),
            );
            physics.add_box(
                DVec3::new(10.0, 1.0, 12.0),
                DQuat::IDENTITY,
                DVec3::new(2.0, 1.0, 2.0),
            );
        }
        let mut nav = NavMesh::new(&cfg);
        nav.add_tile(build_tile(&geometry.tile_input(TileCoord::new(0, 0), &cfg), &cfg).unwrap());
        (nav, physics)
    }

    #[test]
    fn creature_local_clear_sweeps_the_full_envelope() {
        let envelope = oxel_physics::CreatureEnvelope::from_bounds(
            DVec3::new(-0.5, 0.0, -1.0),
            DVec3::new(0.5, 0.8, 1.0),
        )
        .unwrap();
        let (nav, mut physics) = creature_mesh(envelope, false);
        let from = DVec3::new(10.0, 0.02, 20.0);
        let to = DVec3::new(10.0, 0.02, 16.0);
        assert!(local_clear(
            &nav,
            &mut physics,
            envelope.into(),
            from,
            to,
            &[]
        ));
        // This unbaked obstacle touches the outer upper rim, where an
        // inscribed sphere would miss. Navigation alone cannot reject it.
        physics.add_box(
            DVec3::new(11.05, 0.75, 18.0),
            DQuat::IDENTITY,
            DVec3::splat(0.05),
        );
        assert!(!local_clear(
            &nav,
            &mut physics,
            envelope.into(),
            from,
            to,
            &[]
        ));
    }

    #[test]
    fn creature_move_to_uses_kind_clearance_along_actual_obstacle_route() {
        for length in [0.8, 1.6, 2.5] {
            for height in [0.6, 1.0] {
                let envelope = oxel_physics::CreatureEnvelope::from_bounds(
                    DVec3::new(-0.2, 0.1, -length * 0.6),
                    DVec3::new(0.3, height + 0.3, length * 0.4),
                )
                .unwrap();
                let (nav, _) = creature_mesh(envelope, true);
                // Only navigation knows the obstacle: body collision cannot
                // conceal an incorrectly baked agent radius.
                let mut physics = Physics::new();
                physics.add_box(
                    DVec3::new(10.0, -0.1, 12.5),
                    DQuat::IDENTITY,
                    DVec3::new(9.0, 0.1, 11.5),
                );
                let (mut npc, _, mut anim, mut rng) = resident(20.0);
                let mut walker =
                    Walker::new_creature(envelope, DVec3::new(10.0, 0.02, 20.0), 0.0, 100.0);
                let goal = DVec3::new(10.0, 0.02, 4.0);
                let mut detoured = false;
                for tick in 0..1000 {
                    move_to(
                        Some(goal),
                        &mut npc,
                        &mut walker,
                        &mut anim,
                        &mut rng,
                        &mut physics,
                        &nav,
                        &Context {
                            tick: Tick(tick),
                            hour: 12.0,
                            player: DVec3::ZERO,
                            blockers: &[],
                            doors: &[],
                        },
                        &tuning(),
                        clips,
                    );
                    let p = walker.body.feet;
                    let closest = DVec3::new(p.x.clamp(8.0, 12.0), p.y, p.z.clamp(10.0, 14.0));
                    assert!(
                        flat(p - closest).length() >= envelope.clearance().radius,
                        "{length}/{height} tick {tick}: {p}"
                    );
                    detoured |= (p.x - 10.0).abs() > 2.0;
                }
                assert!(detoured);
                assert!(
                    flat(walker.body.feet - goal).length() < 0.15,
                    "{length}/{height}: {:?}",
                    walker.body
                );
            }
        }
    }

    #[test]
    fn two_creatures_and_a_person_avoid_each_other_and_arrive() {
        let envelope = oxel_physics::CreatureEnvelope::from_bounds(
            DVec3::new(-0.2, 0.0, -0.8),
            DVec3::new(0.3, 0.9, 0.5),
        )
        .unwrap();
        let (nav, mut physics) = creature_mesh(envelope, false);
        let mut actors = [resident(20.0), resident(4.0), resident(12.0)];
        actors[0].1 = Walker::new_creature(envelope, DVec3::new(9.0, 0.02, 20.0), 0.0, 100.0);
        actors[1].1 = Walker::new_creature(envelope, DVec3::new(9.0, 0.02, 4.0), 0.0, 100.0);
        actors[2].1.body.feet = DVec3::new(4.0, 0.02, 12.0);
        let goals = [
            DVec3::new(9.0, 0.02, 4.0),
            DVec3::new(9.0, 0.02, 20.0),
            DVec3::new(16.0, 0.02, 12.0),
        ];
        for tick in 0..1500 {
            for i in 0..3 {
                let blockers: Vec<_> = actors
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, a)| Blocker {
                        feet: a.1.body.feet,
                        capsule: a.1.body.capsule,
                    })
                    .collect();
                advance(
                    &mut actors[i],
                    tick,
                    goals[i],
                    &nav,
                    &mut physics,
                    &blockers,
                    &[],
                    &tuning(),
                );
                for other in &blockers {
                    assert!(
                        flat(actors[i].1.body.feet - other.feet).length()
                            >= actors[i].1.body.capsule.radius + other.capsule.radius + 0.049
                    );
                }
            }
        }
        for (actor, goal) in actors.iter().zip(goals) {
            assert!(
                flat(actor.1.body.feet - goal).length() < 0.15,
                "{:?} -> {goal}",
                actor.1.body.feet
            );
        }
    }
    fn trace() -> String {
        let (nav, mut physics) = street(4.0);
        let mut state = resident(16.0);
        let blocker = [Blocker {
            feet: DVec3::new(8.0, 0.02, 10.0),
            capsule: BODY,
        }];
        let goal = DVec3::new(8.0, 0.02, 4.0);
        let mut tick = 0;
        while state.0.avoidance.is_empty() && tick < 400 {
            advance(
                &mut state,
                tick,
                goal,
                &nav,
                &mut physics,
                &blocker,
                &[],
                &tuning(),
            );
            assert!(flat(state.1.body.feet - blocker[0].feet).length() >= 0.65);
            tick += 1;
        }
        assert!(!state.0.avoidance.is_empty(), "must save during a detour");
        let saved = ron::to_string(&state).unwrap();
        let mut loaded = ron::from_str(&saved).unwrap();
        let (_, mut loaded_physics) = street(4.0);
        let mut footsteps = 0;
        let mut trace = String::new();
        for n in tick..tick + 1200 {
            let sound = advance(
                &mut state,
                n,
                goal,
                &nav,
                &mut physics,
                &blocker,
                &[],
                &tuning(),
            );
            let loaded_sound = advance(
                &mut loaded,
                n,
                goal,
                &nav,
                &mut loaded_physics,
                &blocker,
                &[],
                &tuning(),
            );
            assert_eq!(sound, loaded_sound);
            footsteps += u32::from(sound);
            let encoded = ron::to_string(&state).unwrap();
            assert_eq!(encoded, ron::to_string(&loaded).unwrap(), "tick {n}");
            assert!(
                flat(state.1.body.feet - blocker[0].feet).length() >= 0.65,
                "tick {n}: {:?}",
                state.1.body.feet
            );
            assert!((6.3..=9.7).contains(&state.1.body.feet.x), "wall crossed");
            trace.push_str(&encoded);
        }
        assert!(
            flat(state.1.body.feet - goal).length() < 0.15,
            "{:?}",
            state.1.body.feet
        );
        assert!(footsteps > 0);
        trace
    }
    #[test]
    fn overlapping_capsules_reject_approach_but_allow_separation() {
        let feet = DVec3::new(8.0, 0.02, 16.0);
        let blockers = [Blocker {
            feet: feet + DVec3::Z * 0.2,
            capsule: BODY,
        }];
        assert!(!clear_capsules(
            feet,
            feet + DVec3::Z * 0.1,
            BODY,
            &blockers,
            0.05
        ));
        assert!(!clear_capsules(
            feet,
            feet + DVec3::Z,
            BODY,
            &blockers,
            0.05
        ));
        assert!(clear_capsules(feet, feet - DVec3::Z, BODY, &blockers, 0.05));
    }

    #[test]
    fn resident_can_separate_from_player_behind_or_overlapping() {
        for z in [16.5, 16.2, 16.0] {
            let (nav, mut physics) = street(4.0);
            let mut state = resident(16.0);
            let blockers = [Blocker {
                feet: DVec3::new(8.0, 0.02, z),
                capsule: BODY,
            }];
            let goal = DVec3::new(8.0, 0.02, 4.0);
            let schedule = Schedule {
                slots: vec![Slot {
                    hour: 0.0,
                    activity: Activity::TravelTo(goal),
                }],
            };
            let mut previous = flat(state.1.body.feet - blockers[0].feet).length();
            for tick in 0..1200 {
                step(
                    &mut state.0,
                    &mut state.1,
                    &mut state.2,
                    &schedule,
                    &mut state.3,
                    &mut physics,
                    &nav,
                    &Context {
                        tick: Tick(tick),
                        hour: 12.0,
                        player: blockers[0].feet,
                        blockers: &blockers,
                        doors: &[],
                    },
                    &Tuning::default(),
                    |_| Some(goal),
                    clips,
                );
                let distance = flat(state.1.body.feet - blockers[0].feet).length();
                assert!(distance >= previous.min(0.65), "tick {tick}, blocker z {z}");
                previous = distance;
                if tick == 299 {
                    assert!(
                        state.1.body.feet.z < 15.0,
                        "must escape: {:?}",
                        state.1.body.feet
                    );
                }
            }
            assert!(flat(state.1.body.feet - goal).length() < 0.15);
        }
    }

    #[test]
    fn side_brush_goes_round_without_backing_up() {
        // A player overlapping her from the side, 70 degrees off her heading.
        let (nav, mut physics) = street(4.0);
        let mut state = resident(16.0);
        let angle = 70.0_f64.to_radians();
        let blockers = [Blocker {
            feet: DVec3::new(
                8.0 + 0.5 * oxel_core::libm::sin(angle),
                0.02,
                16.0 - 0.5 * oxel_core::libm::cos(angle),
            ),
            capsule: BODY,
        }];
        let goal = DVec3::new(8.0, 0.02, 4.0);
        let mut back: f64 = 0.0;
        for tick in 0..600 {
            advance(
                &mut state,
                tick,
                goal,
                &nav,
                &mut physics,
                &blockers,
                &[],
                &tuning(),
            );
            back = back.max(state.1.body.feet.z - 16.0);
        }
        println!("side brush backwards {back:.4} m");
        assert!(back <= 0.05, "backed up {back} m");
        assert!(
            flat(state.1.body.feet - goal).length() < 0.15,
            "{:?} {:?}",
            state.1.body.feet,
            state.0
        );
    }

    #[test]
    fn unreachable_detour_point_is_abandoned() {
        // A low beam at head height stops the body, but local_clear sweeps
        // spheres only up to 1.54 m, so the detour stays valid.
        let (nav, mut physics) = street(4.0);
        physics.add_box(
            DVec3::new(8.0, 1.8, 12.0),
            DQuat::IDENTITY,
            DVec3::new(2.0, 0.18, 0.1),
        );
        let mut state = resident(16.0);
        let goal = DVec3::new(8.0, 0.02, 4.0);
        let tuning = Tuning {
            wait_ticks: 60,
            fallback: Fallback::TurnBack,
            ..tuning()
        };
        advance(&mut state, 0, goal, &nav, &mut physics, &[], &[], &tuning);
        // The body stops at about z 12.39; the point is a few centimetres past.
        let point = DVec3::new(8.0, 0.02, 12.33);
        state.0.avoidance = vec![point];
        let mut abandoned = None;
        for tick in 1..600 {
            advance(
                &mut state,
                tick,
                goal,
                &nav,
                &mut physics,
                &[],
                &[],
                &tuning,
            );
            if state.0.avoidance.is_empty() {
                abandoned = Some(tick);
                break;
            }
        }
        let gap = flat(state.1.body.feet - point).length();
        println!("abandoned at {abandoned:?}, gap {gap:.4} m");
        assert!(gap > 0.03, "point was reachable: {gap}");
        let tick = abandoned.expect("detour followed forever");
        // Travel to the beam takes about 150 ticks, then `wait_ticks`.
        assert!(tick <= 260, "abandoned at tick {tick}");
        assert_eq!(state.0.destination, Some(state.0.wander_origin));
    }

    #[test]
    fn stationary_player_clearance_arrival_and_saved_detour() {
        assert_eq!(trace(), trace());
    }
    #[test]
    fn fresh_process_trace() {
        println!("{}", trace());
    }
    #[test]
    fn identical_across_fresh_processes() {
        let run = || {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "movement::tests::fresh_process_trace",
                    "--exact",
                    "--nocapture",
                ])
                .output()
                .unwrap();
            assert!(output.status.success());
            let stdout = String::from_utf8(output.stdout).unwrap();
            stdout
                .lines()
                .find(|line| line.starts_with('('))
                .unwrap()
                .to_owned()
        };
        assert_eq!(run(), run());
    }
    #[test]
    fn opposing_residents_pass() {
        let (nav, mut physics) = street(4.0);
        let mut a = resident(16.0);
        let mut b = resident(4.0);
        for tick in 0..1200 {
            let blocker = [Blocker {
                feet: b.1.body.feet,
                capsule: BODY,
            }];
            advance(
                &mut a,
                tick,
                DVec3::new(8.0, 0.02, 4.0),
                &nav,
                &mut physics,
                &blocker,
                &[],
                &tuning(),
            );
            let blocker = [Blocker {
                feet: a.1.body.feet,
                capsule: BODY,
            }];
            advance(
                &mut b,
                tick,
                DVec3::new(8.0, 0.02, 16.0),
                &nav,
                &mut physics,
                &blocker,
                &[],
                &tuning(),
            );
            assert!(
                flat(a.1.body.feet - b.1.body.feet).length() >= 0.65,
                "tick {tick}"
            );
        }
        assert!(a.1.body.feet.z < 4.15, "{:?}", a.1.body.feet);
        assert!(b.1.body.feet.z > 15.85, "{:?}", b.1.body.feet);
    }
    #[test]
    fn detour_opens_after_wait_timeout() {
        let (nav, mut physics) = street(4.0);
        let mut state = resident(12.0);
        let goal = DVec3::new(8.0, 0.02, 4.0);
        let tuning = Tuning {
            wait_ticks: 30,
            ..tuning()
        };
        let mut blockers = [Blocker {
            feet: DVec3::new(8.0, 0.02, 10.0),
            capsule: Capsule {
                radius: 1.4,
                ..BODY
            },
        }];
        for _ in 0..600 {
            assert!(
                steer(
                    &mut state.0,
                    &state.1,
                    &nav,
                    &mut physics,
                    &blockers,
                    &[],
                    &tuning,
                    goal - state.1.body.feet
                )
                .is_none()
            );
        }
        assert!(state.0.blocked_ticks > tuning.wait_ticks);
        blockers[0].feet.x = 9.2;
        assert!(!clear_capsules(
            state.1.body.feet,
            goal,
            BODY,
            &blockers,
            tuning.clearance
        ));
        assert!(
            steer(
                &mut state.0,
                &state.1,
                &nav,
                &mut physics,
                &blockers,
                &[],
                &tuning,
                goal - state.1.body.feet
            )
            .is_some()
        );
        let mut detoured = false;
        for tick in 600..1800 {
            advance(
                &mut state,
                tick,
                goal,
                &nav,
                &mut physics,
                &blockers,
                &[],
                &tuning,
            );
            detoured |= !state.0.avoidance.is_empty();
        }
        assert!(detoured);
        assert!(
            flat(state.1.body.feet - goal).length() < 0.15,
            "{:?}",
            state.1.body.feet
        );
    }

    #[test]
    fn moving_blockers_do_not_extend_the_wait() {
        // The blocker shifts every three ticks: aside it leaves a detour,
        // nearer her it closes the detour she just took and leaves none.
        let (nav, mut physics) = street(4.0);
        let goal = DVec3::new(8.0, 0.02, 4.0);
        for (fallback, legacy_save) in [
            (Fallback::TurnBack, false),
            (Fallback::Wait, false),
            (Fallback::Wait, true),
        ] {
            let tuning = Tuning {
                fallback,
                wait_ticks: 30,
                ..tuning()
            };
            // Keep the walker stalled while still exercising step and its progress accounting.
            let tuning = Tuning {
                gaits: Gaits {
                    walk: 0.0,
                    run: 0.0,
                    ..tuning.gaits
                },
                ..tuning
            };
            let mut state = resident(12.0);
            state.0.destination = Some(goal);
            let mut last_detour = None;
            let mut retries = Vec::new();
            let mut turned = None;
            for tick in 0..900_u64 {
                if legacy_save && tick == 47 {
                    assert_eq!(state.0.blocked_ticks, 17);
                    assert!(state.0.retrying);
                    let text = ron::to_string(&state.0)
                        .expect("save NPC")
                        .replace("blocked_ticks:17", "blocked_ticks:4611686018427387921")
                        .replace("retrying:true,", "");
                    state.0 = ron::from_str(&text).expect("load legacy retry");
                    assert_eq!(state.0.blocked_ticks, 17);
                    assert!(state.0.retrying);
                }
                let feet = if (tick / 3) % 2 == 0 {
                    DVec3::new(9.2, 0.02, 10.0)
                } else {
                    DVec3::new(8.0, 0.02, 11.0)
                };
                let blockers = [Blocker {
                    feet,
                    capsule: Capsule {
                        radius: 1.4,
                        ..BODY
                    },
                }];
                let was_retrying = state.0.retrying;
                let blocked_before = state.0.blocked_ticks;
                advance(
                    &mut state,
                    tick,
                    goal,
                    &nav,
                    &mut physics,
                    &blockers,
                    &[],
                    &tuning,
                );
                let moved = (!state.0.avoidance.is_empty()).then_some(());
                if state.0.retrying && !was_retrying {
                    retries.push(tick);
                }
                if fallback == Fallback::Wait && tick == 59 {
                    assert_eq!(state.0.blocked_ticks, tuning.wait_ticks);
                    assert!(state.0.retrying);
                }
                if moved.is_some() {
                    last_detour = Some(tick);
                }
                // A tick adds at most one blocked tick, so the tick she turns
                // back on is the one that brings the count to `wait_ticks`.
                assert!(
                    state.0.blocked_ticks <= blocked_before + 1 || state.0.blocked_ticks == 0,
                    "tick {tick}: blocked ticks {blocked_before} -> {}",
                    state.0.blocked_ticks
                );
                if turned.is_none() && state.0.destination != Some(goal) {
                    turned = Some(tick);
                    assert_eq!(blocked_before + 1, tuning.wait_ticks);
                }
            }
            match fallback {
                Fallback::TurnBack => {
                    let turned = turned.expect("she turns back");
                    assert_eq!(turned, tuning.wait_ticks - 1);
                    assert!(retries.is_empty());
                }
                Fallback::Wait => {
                    assert_eq!(turned, None);
                    let last = last_detour.expect("she tries the detour");
                    // The wait, then one fresh try of the same length.
                    assert_eq!(last, 56);
                    assert_eq!(retries, [30]);
                    assert!(state.0.blocked_ticks >= tuning.wait_ticks);
                }
            }
        }
    }

    #[test]
    fn narrow_doorway_waits_then_returns_or_keeps_waiting() {
        for fallback in [Fallback::Wait, Fallback::TurnBack] {
            let (nav, mut physics) = street(1.4);
            let mut state = resident(16.0);
            let blockers = [Blocker {
                feet: DVec3::new(8.0, 0.02, 10.0),
                capsule: BODY,
            }];
            let tuning = Tuning {
                fallback,
                wait_ticks: 30,
                ..tuning()
            };
            let mut waited = false;
            for tick in 0..1200 {
                advance(
                    &mut state,
                    tick,
                    DVec3::new(8.0, 0.02, 4.0),
                    &nav,
                    &mut physics,
                    &blockers,
                    &[],
                    &tuning,
                );
                waited |= state.0.blocked_ticks >= 29;
                assert!(state.1.body.feet.z > 10.65);
                assert!((7.6..=8.4).contains(&state.1.body.feet.x));
            }
            assert!(waited);
            match fallback {
                Fallback::Wait => assert!(state.0.blocked_ticks >= 30),
                Fallback::TurnBack => assert!((state.1.body.feet.z - 16.0).abs() < 0.15),
            }
        }
    }
    #[test]
    fn closing_door_stops_existing_route_until_opened() {
        let (nav, mut physics) = street(4.0);
        let mut state = resident(16.0);
        let goal = DVec3::new(8.0, 0.02, 4.0);
        advance(&mut state, 0, goal, &nav, &mut physics, &[], &[], &tuning());
        assert!(!state.0.path.is_empty());
        let door = Door::new(
            oxel_world::Hinge {
                pos: DVec3::new(6.0, 0.0, 10.0),
                yaw: 0.0,
                swing: 90.0,
            },
            DVec3::new(4.0, 2.2, 0.1),
        );
        physics.set_door(oxel_core::EntityKey(1), &door);
        let blockers = [Blocker {
            feet: DVec3::new(8.0, 0.02, 12.0),
            capsule: BODY,
        }];
        for tick in 1..600 {
            advance(
                &mut state,
                tick,
                goal,
                &nav,
                &mut physics,
                &blockers,
                &[door],
                &tuning(),
            );
            assert!(state.1.body.feet.z > 10.3);
        }
        let mut opened = door;
        opened.state = oxel_world::DoorState::Open;
        opened.open = 1.0;
        physics.remove_door(oxel_core::EntityKey(1));
        for tick in 600..1800 {
            advance(
                &mut state,
                tick,
                goal,
                &nav,
                &mut physics,
                &blockers,
                &[opened],
                &tuning(),
            );
            assert!(flat(state.1.body.feet - blockers[0].feet).length() >= 0.65);
        }
        assert!(flat(state.1.body.feet - goal).length() < 0.15);
    }

    #[test]
    fn detour_crossing_closed_door_is_rejected() {
        let (nav, mut physics) = street(4.0);
        let mut state = resident(12.0);
        let blockers = [Blocker {
            feet: DVec3::new(8.0, 0.02, 10.5),
            capsule: BODY,
        }];
        let door = Door::new(
            oxel_world::Hinge {
                pos: DVec3::new(6.0, 0.0, 10.0),
                yaw: 0.0,
                swing: 90.0,
            },
            DVec3::new(4.0, 2.2, 0.1),
        );
        // Call steering directly so the route-level door check cannot mask
        // rejection of the detour's second segment across the door plane.
        assert!(
            steer(
                &mut state.0,
                &state.1,
                &nav,
                &mut physics,
                &blockers,
                &[door],
                &tuning(),
                -DVec3::Z * 8.0,
            )
            .is_none()
        );
        assert!(state.0.avoidance.is_empty());
        assert_eq!(state.0.blocked_ticks, 1);
        let mut opened = door;
        opened.state = oxel_world::DoorState::Open;
        assert!(
            steer(
                &mut state.0,
                &state.1,
                &nav,
                &mut physics,
                &blockers,
                &[opened],
                &tuning(),
                -DVec3::Z * 8.0,
            )
            .is_some()
        );
        assert!(state.0.avoidance.last().unwrap().z < 10.0);
    }
}
