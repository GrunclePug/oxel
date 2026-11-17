//! Hall stair walk, shown in cutaway with the complete hall collision fixture.
use crate::{Act, assets, sole_markers};
use oxel_core::anim_state::{GroundPose, GroundingRequest, StairHistory};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    AnimState, ChunkCoord, ChunkSource, ChunkView, Clip, Dump, DumpError, EntityKey, Game,
    GameState, InputFrame, Instance, InstanceFlags, NoChunks, SaveError, SaveKind, Sim, Skinned,
    Snapshot, TICK_DT, Tick, libm,
};
use oxel_physics::{Capsule, Gaits, Physics, Stride, Walker};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct State {
    walker: Walker,
    anim: AnimState,
    ground: Option<GroundPose>,
    history: StairHistory,
}

/// A full hall collision world, shared by the walk and continuation tests.
///
/// # Errors
/// Returns a collider error for invalid hall assets.
pub fn physics() -> anyhow::Result<Physics> {
    let mut physics = Physics::new();
    physics.add_building(
        &crate::ASSETS.buildings[assets::building::HALL.0 as usize],
        &crate::ASSETS,
        oxel_asset::building::BuildingPose {
            origin: DVec3::ZERO,
            rotation: DQuat::IDENTITY,
        },
    )?;
    Ok(physics)
}

/// Stair demo at a height in decimetres: 14, 18 or 21.
/// The gait's world speed scales with the authored body stride.
pub struct Stairs<const HEIGHT: u32> {
    physics: Physics,
    state: State,
}

impl<const HEIGHT: u32> Stairs<HEIGHT> {
    fn scale() -> f64 {
        (f64::from(HEIGHT) / 10.0) / 1.8
    }

    fn step(&mut self, tick: Tick, input: &InputFrame<Act>) -> anyhow::Result<()> {
        self.step_with_epoch(tick, input, 0)
    }

    fn step_with_epoch(
        &mut self,
        tick: Tick,
        input: &InputFrame<Act>,
        epoch: u64,
    ) -> anyhow::Result<()> {
        let scale = Self::scale();
        let walking = input.held(Act::Forward);
        let gaits = Gaits {
            walk: Gaits::default().walk * scale,
            ..Gaits::default()
        };
        let walker = &mut self.state.walker;
        walker.step(
            &mut self.physics,
            &Stride {
                forward: walking,
                walk_held: true,
                ..Stride::default()
            },
            &gaits,
            0.1,
        );
        let anim = if walking {
            assets::anim::WALK
        } else {
            assets::anim::IDLE
        };
        if self.state.anim.current.anim != anim {
            self.state.anim.play(Clip::new(anim, tick), 8);
        }
        let yaw = walker.rig.yaw();
        let movement = if walking {
            DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw)).normalize_or_zero()
                * gaits.walk
                * TICK_DT
        } else {
            DVec3::ZERO
        };
        let request = GroundingRequest {
            state: self.state.anim,
            tick,
            scale,
            planned: true,
            active: true,
            work_limit: u32::MAX,
        };
        let (state, result) = walker.prepare_stair_ground(
            &mut self.physics,
            &mut self.state.history,
            &sole_markers::STAIRS,
            request,
            movement,
            epoch,
        );
        self.state.anim = state;
        // Forecast failure alone never stops playback. Current rejection has
        // already retried contact preparation; it cannot publish stale angles
        // on supported geometry. Falling beyond the hall is outside that gate.
        let supported = self
            .physics
            .ray_cast(
                walker.body.feet + DVec3::Y,
                -DVec3::Y,
                2.0,
                oxel_physics::HitFilter::WORLD,
            )
            .is_some();
        anyhow::ensure!(
            result.feasible || !supported,
            "stair contact recovery failed at tick {}: {}",
            tick.0,
            self.state.history.residual
        );
        if result.feasible {
            self.state.ground = result.pose;
        }
        Ok(())
    }
}

impl<const HEIGHT: u32> Game for Stairs<HEIGHT> {
    type Action = Act;
    type Chunk = ();
    fn chunk_source() -> Box<dyn ChunkSource<()>> {
        Box::new(NoChunks)
    }
    fn start_chunks() -> Vec<ChunkCoord> {
        Vec::new()
    }
    fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}
    fn new(_: &mut Sim, _: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
        anyhow::ensure!(
            [14, 18, 21].contains(&HEIGHT),
            "stair height must be 14, 18 or 21 decimetres"
        );
        let scale = Self::scale();
        let mut game = Self {
            physics: physics()?,
            state: State {
                walker: Walker::new(
                    Capsule {
                        radius: crate::BODY.radius * scale,
                        height: crate::BODY.height * scale,
                    },
                    DVec3::new(0.0, 0.03, -3.5),
                    std::f64::consts::PI,
                    0.0,
                    100.0,
                ),
                anim: AnimState::new(Clip::new(assets::anim::IDLE, Tick(0))),
                ground: None,
                history: StairHistory::default(),
            },
        };
        game.step(Tick(0), &InputFrame::default())?;
        Ok(game)
    }
    fn tick(
        &mut self,
        sim: &mut Sim,
        _: &ChunkView<'_, ()>,
        input: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        self.step(Tick(sim.tick.0 + 1), input)
    }
    fn extract(&self, _: &Sim, out: &mut Snapshot) {
        let walker = self.state.walker;
        let building = &crate::ASSETS.buildings[assets::building::HALL.0 as usize];
        // The first five blueprint placements are the entry, stairs and deck.
        // Walls and roof remain in physics; the cutaway exposes both feet.
        for (i, part) in building.instances.iter().take(5).enumerate() {
            let (pos, rot) = oxel_asset::building::BuildingPose {
                origin: DVec3::ZERO,
                rotation: DQuat::IDENTITY,
            }
            .instance(part);
            out.instances.push(Instance {
                key: EntityKey(u64::try_from(i + 1).expect("five hall parts fit u64")),
                model: part.model,
                pos,
                rot,
                scale: 1.0,
                flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
                fade: 0,
                skinned: None,
            });
        }
        out.instances.push(Instance {
            key: EntityKey(100),
            model: oxel_asset::ModelId(0),
            pos: walker.body.feet,
            rot: DQuat::from_rotation_y(walker.facing),
            scale: f32::from(u16::try_from(HEIGHT).expect("supported height fits u16"))
                / 10.0
                / 1.8,
            flags: InstanceFlags::CASTS_SHADOW,
            fade: 0,
            skinned: Some(
                Skinned::new(assets::body::WOMAN, self.state.anim).with_ground(self.state.ground),
            ),
        });
        out.camera = crate::walk::look_at(
            walker.body.feet + DVec3::new(3.0, 1.6, -2.0),
            walker.body.feet + DVec3::Y * 0.8,
        );
        out.lights.push(oxel_core::PointLight {
            key: EntityKey(101),
            pos: walker.body.feet + DVec3::new(1.0, 4.0, -1.0),
            color: [3.0, 2.7, 2.4],
            radius: 15.0,
            shadows: true,
        });
    }
    fn dump(&self, _: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("stairs", &self.state)
    }
    const SAVES: Option<SaveKind> = Some(SaveKind {
        game: match HEIGHT {
            14 => "oxel-stairs-14",
            21 => "oxel-stairs-21",
            _ => "oxel-stairs-18",
        },
        version: 1,
    });
    fn save(&self, _: &Sim, out: &mut GameState) -> Result<(), SaveError> {
        out.put("stairs", &self.state)
    }
    fn load(_: &mut Sim, _: &ChunkView<'_, ()>, state: &GameState) -> anyhow::Result<Self> {
        Ok(Self {
            physics: physics()?,
            state: state.get("stairs")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A saved swinging door beside the independently authored stair demo.
    struct SwingingStairs {
        stairs: Stairs<18>,
        door: oxel_core::Door,
    }

    impl Game for SwingingStairs {
        type Action = Act;
        type Chunk = ();
        fn chunk_source() -> Box<dyn ChunkSource<()>> {
            Box::new(NoChunks)
        }
        fn start_chunks() -> Vec<ChunkCoord> {
            Vec::new()
        }
        fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}
        fn new(sim: &mut Sim, chunks: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
            let mut door = oxel_core::Door::new(
                oxel_core::Hinge {
                    pos: DVec3::new(4.0, 0.0, -1.0),
                    yaw: 13.0,
                    swing: 90.0,
                },
                DVec3::new(1.0, 2.1, 0.06),
            );
            // Begin swinging when the walker already has stair preparation.
            door.swing_speed = 180.0;
            Ok(Self {
                stairs: Stairs::new(sim, chunks)?,
                door,
            })
        }
        fn tick(
            &mut self,
            sim: &mut Sim,
            _: &ChunkView<'_, ()>,
            input: &InputFrame<Act>,
        ) -> anyhow::Result<()> {
            if sim.tick == Tick(210) {
                self.door.toggle();
            }
            self.stairs
                .physics
                .step_door(EntityKey(700), &mut self.door, &[]);
            let tick = Tick(sim.tick.0 + 1);
            let epoch = tick.0.saturating_sub(210).min(30);
            self.stairs.step_with_epoch(tick, input, epoch)
        }
        fn extract(&self, sim: &Sim, out: &mut Snapshot) {
            self.stairs.extract(sim, out);
        }
        fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
            self.stairs.dump(sim, out)?;
            out.resource("door", &self.door)
        }
        const SAVES: Option<SaveKind> = Some(SaveKind {
            game: "swinging-stairs",
            version: 1,
        });
        fn save(&self, sim: &Sim, out: &mut GameState) -> Result<(), SaveError> {
            self.stairs.save(sim, out)?;
            out.put("door", &self.door)
        }
        fn load(
            sim: &mut Sim,
            chunks: &ChunkView<'_, ()>,
            state: &GameState,
        ) -> anyhow::Result<Self> {
            let mut stairs = Stairs::load(sim, chunks, state)?;
            let door = state.get("door")?;
            stairs.physics.set_door(EntityKey(700), &door);
            Ok(Self { stairs, door })
        }
    }

    #[test]
    fn swinging_door_full_stair_saves_continue_exactly() {
        use oxel_core::SimRunner;
        let script = oxel_core::InputScript::<Act>::parse(include_str!(
            "../tests/scripts/stairs-18.input.ron"
        ))
        .unwrap();
        let mut runner = SimRunner::<SwingingStairs>::new(script.seed).unwrap();
        let mut loaded: Vec<SimRunner<SwingingStairs>> = Vec::new();
        for input in script.compile().unwrap().iter().take(270) {
            runner.step(input).unwrap();
            for resumed in &mut loaded {
                resumed.step(input).unwrap();
                assert_eq!(runner.dump().unwrap(), resumed.dump().unwrap());
                assert_eq!(runner.save().unwrap(), resumed.save().unwrap());
                assert_eq!(runner.curr(), resumed.curr());
            }
            if [215, 227, 241].contains(&runner.sim.tick.0) {
                assert_eq!(
                    runner.game.door.state,
                    if runner.sim.tick.0 < 240 {
                        oxel_core::DoorState::Opening
                    } else {
                        oxel_core::DoorState::Open
                    }
                );
                assert!(!runner.game.stairs.state.history.bodies.is_empty());
                assert!(runner.game.stairs.state.history.motion.is_some());
                let saved = runner.save().unwrap();
                let restored = SimRunner::load(&saved).unwrap();
                assert_eq!(runner.dump().unwrap(), restored.dump().unwrap());
                loaded.push(restored);
            }
        }
        assert_eq!(loaded.len(), 3);
    }

    #[test]
    fn interrupted_stair_prefix_audit() {
        assert!(prefix_recovery(
            include_str!("../tests/fixtures/stairs-21-before-interruption.ron"),
            161,
            161,
            162,
            0
        ));
        assert!(prefix_recovery(
            include_str!("../tests/fixtures/stairs-21-before-reentry.ron"),
            220,
            211,
            220,
            0
        ));
    }

    #[test]
    fn rejected_current_pose_cannot_bypass_a_step_edge() {
        // This published prefix requires over 38 mm of next sole response
        // travel on every real tread. Its stepped capsule is farther than
        // 10 cm above the support beneath the body centre.
        let state: State = ron::from_str(include_str!(
            "../tests/fixtures/stairs-21-return-prefix.ron"
        ))
        .unwrap();
        let mut game = Stairs::<21> {
            physics: physics().unwrap(),
            state,
        };
        let published = game.state.ground;
        let applied = game.state.history.applied_tick;
        let response = game.state.history.response;
        let motion = game.state.history.motion;
        let input = oxel_core::InputScript::<Act>::parse(
            "InputScript(seed: 0, ticks: 1, segments: [(from: 0, to: 0, hold: [Forward])])",
        )
        .unwrap()
        .compile()
        .unwrap();
        assert!(game.step(Tick(204), &input[0]).is_err());
        let body = game.state.walker.body.feet;
        assert!(
            game.physics
                .ray_cast(
                    body + DVec3::Y * 0.1,
                    -DVec3::Y,
                    0.2,
                    oxel_physics::HitFilter::WORLD
                )
                .is_none()
        );
        assert!(
            game.physics
                .ray_cast(
                    body + DVec3::Y,
                    -DVec3::Y,
                    2.0,
                    oxel_physics::HitFilter::WORLD
                )
                .is_some()
        );
        assert_eq!(game.state.ground, published);
        assert_eq!(game.state.history.applied_tick, applied);
        assert_eq!(game.state.history.response, response);
        assert_eq!(game.state.history.motion, motion);
    }

    #[test]
    #[ignore = "CPU investigation: enumerate every fresh restart phase"]
    fn restart_phase_feasibility() {
        let initial: State = ron::from_str(include_str!(
            "../tests/fixtures/stairs-21-before-reentry.ron"
        ))
        .unwrap();
        let mut viable = Vec::new();
        for phase in 0..48 {
            let mut game = Stairs::<21> {
                physics: physics().unwrap(),
                state: initial.clone(),
            };
            game.state
                .anim
                .play(Clip::new(assets::anim::WALK, Tick(221)), 8);
            game.state.anim.current.start = Tick(221 - phase);
            let scale = Stairs::<21>::scale();
            let gaits = Gaits {
                walk: Gaits::default().walk * scale,
                ..Gaits::default()
            };
            game.state.walker.step(
                &mut game.physics,
                &Stride {
                    forward: true,
                    walk_held: true,
                    ..Stride::default()
                },
                &gaits,
                0.1,
            );
            let yaw = game.state.walker.rig.yaw();
            let movement = DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw)).normalize_or_zero()
                * gaits.walk
                * TICK_DT;
            let result = game.state.walker.probe_stair_ground(
                &mut game.physics,
                &mut game.state.history,
                &sole_markers::STAIRS,
                GroundingRequest {
                    state: game.state.anim,
                    tick: Tick(221),
                    scale,
                    planned: true,
                    active: true,
                    work_limit: u32::MAX,
                },
                movement,
                0,
            );
            let residual = game.state.history.residual;
            println!("Restart phase {phase}: forecast residual {residual} m");
            if result.feasible && result.forecast_feasible {
                viable.push(phase);
            }
        }
        let phase = *viable
            .first()
            .expect("a causal restart phase must be feasible");
        assert!(prefix_recovery(
            include_str!("../tests/fixtures/stairs-21-before-reentry.ron"),
            220,
            211,
            220,
            phase
        ));
    }

    #[test]
    #[ignore = "Record the normal pause prefix and inspect a fixed re-entry phase"]
    fn normal_reentry_preparation() {
        let mut script = oxel_core::InputScript::<Act>::parse(include_str!(
            "../tests/scripts/stairs-21-restart.input.ron"
        ))
        .unwrap();
        script.scene = Some("stairs-18".into());
        let mut runner = oxel_core::SimRunner::<Stairs<18>>::new(script.seed).unwrap();
        for input in script.compile().unwrap().iter().take(220) {
            runner.step(input).unwrap();
        }
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/stairs-18-211-220-branch-prefix.ron");
        std::fs::write(path, runner.save().unwrap()).unwrap();
        println!(
            "Normal tick-220 body {:?}, contacts {:?}, supports {:?}",
            runner.game.state.walker.body.feet,
            runner.game.state.ground,
            runner.game.state.history.occupied
        );
        let mut game = Stairs::<18> {
            physics: physics().unwrap(),
            state: runner.game.state.clone(),
        };
        game.state
            .anim
            .play(Clip::new(assets::anim::WALK, Tick(221)), 8);
        game.state.anim.current.start = Tick(218);
        game.state.walker.step(
            &mut game.physics,
            &Stride {
                forward: true,
                walk_held: true,
                ..Stride::default()
            },
            &Gaits::default(),
            0.1,
        );
        let yaw = game.state.walker.rig.yaw();
        let movement = DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw)).normalize_or_zero()
            * Gaits::default().walk
            * TICK_DT;
        let result = game.state.walker.probe_stair_ground(
            &mut game.physics,
            &mut game.state.history,
            &sole_markers::STAIRS,
            GroundingRequest {
                state: game.state.anim,
                tick: Tick(221),
                scale: 1.0,
                planned: true,
                active: true,
                work_limit: u32::MAX,
            },
            movement,
            0,
        );
        println!(
            "Normal phase 3 current/nominal/viability {}/{}/{}",
            result.feasible, result.forecast_feasible, game.state.history.viability_residual
        );
        assert!(
            result.feasible
                && result.forecast_feasible
                && game.state.history.viability_residual <= 1e-7
        );
    }

    #[test]
    #[ignore = "CPU audit of the interrupted return landing"]
    fn current_landing_feasibility() {
        let original: State = ron::from_str(include_str!(
            "../tests/fixtures/stairs-21-return-prefix.ron"
        ))
        .unwrap();
        let set = assets::asset_set();
        let skeleton = &set.skeletons[assets::skeleton::WOMAN.0 as usize];
        let rig = oxel_anim::Rig::new(assets::skeleton::WOMAN, skeleton);
        let ball = skeleton
            .bones
            .iter()
            .position(|b| b.name == "ball_r")
            .unwrap();
        let mut old_pose =
            oxel_anim::sample_state(&rig, &set.anims, &original.anim, 203.0).unwrap();
        let old_clip = oxel_anim::compose(&rig, &old_pose).unwrap();
        oxel_anim::apply_ground(&rig, &mut old_pose, original.ground.as_ref()).unwrap();
        let old_posed = oxel_anim::compose(&rig, &old_pose).unwrap();
        let rotation = DQuat::from_rotation_y(original.walker.facing);
        let scale = Stairs::<21>::scale();
        let correction = rotation
            * (old_posed[ball].w_axis.truncate() - old_clip[ball].w_axis.truncate())
            * scale;
        let input = oxel_core::InputScript::<Act>::parse(
            "InputScript(seed: 0, ticks: 1, segments: [(from: 0, to: 0, hold: [Forward])])",
        )
        .unwrap()
        .compile()
        .unwrap();
        let mut viable = Vec::new();
        for height in [0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0] {
            let mut state = original.clone();
            let mut cell = state.history.occupied[0].unwrap();
            let shift = (height - cell.height) * 2.0;
            cell.height = height;
            for edge in &mut cell.axes[1] {
                *edge += shift;
            }
            let mut world = physics().unwrap();
            for x in cell.axes[0] {
                for z in cell.axes[1] {
                    let hit = world
                        .ray_cast(
                            DVec3::new(x, height + 0.5, z),
                            -DVec3::Y,
                            1.0,
                            oxel_physics::HitFilter::WORLD,
                        )
                        .unwrap();
                    assert!(
                        (hit.point.y - height).abs() < 1e-8,
                        "candidate must be a real conservative hall patch"
                    );
                }
            }
            state.history.supports.insert((1, 204), cell);
            let initial = ron::to_string(&state).unwrap();
            let mut game = Stairs::<21> {
                physics: world,
                state,
            };
            game.step(Tick(204), &input[0]).unwrap();
            let pose = oxel_anim::sample_state(&rig, &set.anims, &game.state.anim, 204.0).unwrap();
            let bones = oxel_anim::compose(&rig, &pose).unwrap();
            let base =
                game.state.walker.body.feet + rotation * bones[ball].w_axis.truncate() * scale;
            let authored = bones[ball].w_axis.y * scale;
            let low = DVec3::new(-2.0, height + authored - 0.03, 2.0 * height - 0.25);
            let high = DVec3::new(2.0, height + authored + 0.03, 2.0 * height);
            let necessary = correction.distance(correction.clamp(low - base, high - base));
            println!(
                "Right landing {height}: applied {:?}, forecast residual {}, necessary actual sole response travel {necessary} m",
                game.state.history.applied_tick, game.state.history.residual
            );
            if game.state.history.applied_tick == Some(Tick(204))
                && game.state.history.residual <= 1e-7
            {
                viable.push(initial);
            }
        }
        let initial = viable
            .first()
            .expect("a complete current landing must be feasible");
        assert!(prefix_recovery(initial, 203, 199, 200, 0));
    }

    #[test]
    #[ignore = "Independent necessary response distances for rejected prefixes"]
    fn rejected_prefix_norm_audit() {
        let set = assets::asset_set();
        let skeleton = &set.skeletons[assets::skeleton::WOMAN.0 as usize];
        let rig = oxel_anim::Rig::new(assets::skeleton::WOMAN, skeleton);
        for (before, after, tick, side) in [
            (
                include_str!("../tests/fixtures/stairs-21-return-prefix.ron"),
                include_str!("../tests/fixtures/stairs-21-return-after.ron"),
                203_u32,
                "r",
            ),
            (
                include_str!("../tests/fixtures/stairs-21-three-before.ron"),
                include_str!("../tests/fixtures/stairs-21-three-after.ron"),
                323,
                "l",
            ),
            (
                include_str!("../tests/fixtures/stairs-21-pulse-before.ron"),
                include_str!("../tests/fixtures/stairs-21-pulse-after.ron"),
                220,
                "l",
            ),
        ] {
            let before: State = ron::from_str(before).unwrap();
            let after: State = ron::from_str(after).unwrap();
            let ball = skeleton
                .bones
                .iter()
                .position(|b| b.name == format!("ball_{side}"))
                .unwrap();
            let mut pose =
                oxel_anim::sample_state(&rig, &set.anims, &before.anim, f64::from(tick)).unwrap();
            let old_clip = oxel_anim::compose(&rig, &pose).unwrap();
            oxel_anim::apply_ground(&rig, &mut pose, before.ground.as_ref()).unwrap();
            let old_posed = oxel_anim::compose(&rig, &pose).unwrap();
            let rotation = DQuat::from_rotation_y(before.walker.facing);
            let scale = Stairs::<21>::scale();
            let correction = rotation
                * (old_posed[ball].w_axis.truncate() - old_clip[ball].w_axis.truncate())
                * scale;
            let pose = oxel_anim::sample_state(&rig, &set.anims, &after.anim, f64::from(tick + 1))
                .unwrap();
            let bones = oxel_anim::compose(&rig, &pose).unwrap();
            let base = after.walker.body.feet + rotation * bones[ball].w_axis.truncate() * scale;
            let authored = bones[ball].w_axis.y * scale;
            let mut best_norm = (f64::INFINITY, 0.0, DVec3::ZERO);
            let mut best_component = f64::INFINITY;
            for tread in 0..=16 {
                let height = f64::from(tread) * 0.125;
                let low = DVec3::new(
                    f64::NEG_INFINITY,
                    height + authored - 0.03,
                    if tread == 0 {
                        f64::NEG_INFINITY
                    } else {
                        2.0 * height - 0.25
                    },
                );
                let high = DVec3::new(
                    f64::INFINITY,
                    height + authored + 0.03,
                    if tread == 16 { 8.0 } else { 2.0 * height },
                );
                let delta = correction - correction.clamp(low - base, high - base);
                best_component = best_component.min(delta.abs().max_element());
                if delta.length() < best_norm.0 {
                    best_norm = (delta.length(), height, delta);
                }
            }
            println!(
                "Prefix {tick} ball_{side}: necessary actual norm/tread/vector {best_norm:?}; necessary component {best_component}; previously applied {:?}",
                before.history.applied_tick
            );
        }
    }

    fn prefix_recovery(initial: &str, start: u64, release: u64, restart: u64, phase: u64) -> bool {
        let set = assets::asset_set();
        let skeleton = &set.skeletons[assets::skeleton::WOMAN.0 as usize];
        let rig = oxel_anim::Rig::new(assets::skeleton::WOMAN, skeleton);
        let balls = ["ball_l", "ball_r"]
            .map(|name| skeleton.bones.iter().position(|b| b.name == name).unwrap());
        let script = oxel_core::InputScript::<Act>::parse(&format!("InputScript(scene: Some(\"stairs-21\"), seed: 0, ticks: 599, segments: [(from: 59, to: {}, hold: [Forward]), (from: {restart}, to: 598, hold: [Forward])])", release - 1)).unwrap();
        let mut runner = oxel_core::SimRunner::<Stairs<21>>::new(0).unwrap();
        runner.game.state = ron::from_str(initial).unwrap();
        runner.sim.tick = Tick(start);
        let mut previous: Option<(Vec<DVec3>, Vec<DVec3>)> = None;
        let mut maxima = [0.0_f64; 3];
        let mut first_invalid = None;
        let mut loaded: Vec<oxel_core::SimRunner<Stairs<21>>> = Vec::new();
        for (frame, input) in script.compile().unwrap().iter().enumerate() {
            let frame = u64::try_from(frame).unwrap();
            if frame + 1 < start {
                continue;
            }
            if frame == start && phase > 0 {
                runner
                    .game
                    .state
                    .anim
                    .play(Clip::new(assets::anim::WALK, Tick(start + 1)), 8);
                runner.game.state.anim.current.start = Tick(start + 1 - phase);
            }
            if frame >= start {
                runner.step(input).unwrap();
            }
            for resumed in &mut loaded {
                resumed.step(input).unwrap();
                assert_eq!(resumed.curr(), runner.curr());
                assert_eq!(resumed.dump().unwrap(), runner.dump().unwrap());
            }
            if [start, start + 1, start + 8].contains(&frame) {
                loaded.push(oxel_core::SimRunner::load(&runner.save().unwrap()).unwrap());
            }
            if runner.game.state.walker.body.feet.z >= 8.0 {
                break;
            }
            let s = &runner.game.state;
            let tick = runner.sim.tick;
            if frame >= start {
                assert_eq!(
                    s.history.applied_tick,
                    Some(tick),
                    "supported tick must publish a currently valid correction"
                );
            }
            let mut pose =
                oxel_anim::sample_state(&rig, &set.anims, &s.anim, tick.0 as f64).unwrap();
            let authored = oxel_anim::compose(&rig, &pose).unwrap();
            oxel_anim::apply_ground(&rig, &mut pose, s.ground.as_ref()).unwrap();
            let posed = oxel_anim::compose(&rig, &pose).unwrap();
            let baked = sole_markers::STAIRS.sample(&s.anim, tick).unwrap();
            if frame <= start + 2 {
                println!(
                    "tick {} frame {frame}: anim {:?}, body {:?}, occupied {:?}, residual {}",
                    tick.0, s.anim, s.walker.body.feet, s.history.occupied, s.history.residual
                );
            }
            let scale = Stairs::<21>::scale();
            let positions: Vec<_> = posed
                .iter()
                .map(|b| {
                    s.walker.body.feet
                        + DQuat::from_rotation_y(s.walker.facing) * b.w_axis.truncate() * scale
                })
                .collect();
            let corrections: Vec<_> = posed
                .iter()
                .zip(&authored)
                .map(|(p, a)| (p.w_axis.truncate() - a.w_axis.truncate()) * scale)
                .collect();
            if let Some((old_pos, old_correction)) = previous {
                for (bone, ((p, a), (op, oa))) in positions
                    .iter()
                    .zip(&corrections)
                    .zip(old_pos.iter().zip(&old_correction))
                    .enumerate()
                {
                    maxima[1] = maxima[1].max(p.distance(*op));
                    maxima[2] = maxima[2].max(a.distance(*oa));
                    if (p.distance(*op) > 0.15 || a.distance(*oa) > 0.03) && first_invalid.is_none()
                    {
                        first_invalid = Some((
                            tick,
                            skeleton.bones[bone].name.clone(),
                            p.distance(*op),
                            a.distance(*oa),
                        ));
                    }
                }
            }
            previous = Some((positions, corrections));
            for i in 0..2 {
                let scale = Stairs::<21>::scale();
                let world = |p: DVec3| {
                    s.walker.body.feet + DQuat::from_rotation_y(s.walker.facing) * p * scale
                };
                let actual = world(posed[balls[i]].w_axis.truncate());
                let g = s.ground.unwrap();
                let predicted = world(DVec3::from_array(g.feet[i].sole));
                let Some(hit) = runner.game.physics.ray_cast(
                    actual + DVec3::Y,
                    -DVec3::Y,
                    2.0,
                    oxel_physics::HitFilter::WORLD,
                ) else {
                    continue;
                };
                let error = (actual.y - authored[balls[i]].w_axis.y * scale - hit.point.y).abs();
                let rest = sole_markers::STAIRS.soles
                    [usize::try_from(assets::anim::WALK.0).unwrap()]
                .rest_height[i];
                if authored[balls[i]].w_axis.y <= rest + 0.005 {
                    maxima[0] = maxima[0].max(error);
                    if error > 0.03 && first_invalid.is_none() {
                        first_invalid =
                            Some((tick, skeleton.bones[balls[i]].name.clone(), error, 0.0));
                    }
                }
                if frame <= start + 2 {
                    println!(
                        " foot {i}: authored {:?}, baked {:?}, actual {actual:?}, predicted {predicted:?}, tread {:?}, sole error {error}, origin {:?}",
                        authored[balls[i]].w_axis, baked[i].sole, hit.point, g.origin
                    );
                }
            }
            if first_invalid.is_some() {
                break;
            }
        }
        println!(
            "Pinned-prefix recovery from {start} sole/absolute/correction {maxima:?}, first invalid {first_invalid:?}"
        );
        first_invalid.is_none()
    }
}
