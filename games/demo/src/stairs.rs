//! Hall stair walk, shown in cutaway with the complete hall collision fixture.
use crate::{Act, assets, sole_markers};
use oxel_character::{Gaits, Stride, Walker};
use oxel_core::anim_state::{GroundPose, GroundingRequest, StairHistory};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    AnimState, ChunkCoord, ChunkSource, ChunkView, Clip, Dump, DumpError, EntityKey, Game,
    GameState, InputFrame, Instance, InstanceFlags, NoChunks, SaveError, SaveKind, Sim, Skinned,
    Snapshot, TICK_DT, Tick, libm,
};
use oxel_physics::{Capsule, Physics};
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
    const WEATHER: bool = true;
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
        out.camera = crate::look_at(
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

    use oxel_core::SimRunner;

    #[test]
    fn saved_stair_contact_continues_after_release() {
        // This older save is on the last moving tick before releasing Forward.
        let saved = include_str!("../tests/fixtures/legacy-grounding/mode-1.ron");
        let mut runner = SimRunner::<Stairs<18>>::load(saved).unwrap();
        assert!(runner.game.state.history.motion.is_some());
        assert!(runner.game.state.ground.is_some());
        runner.step(&InputFrame::default()).unwrap();
        let mut restored = SimRunner::<Stairs<18>>::load(&runner.save().unwrap()).unwrap();
        for _ in 0..4 {
            runner.step(&InputFrame::default()).unwrap();
            restored.step(&InputFrame::default()).unwrap();
            assert_eq!(
                runner.game.state.history.applied_tick,
                Some(runner.sim.tick)
            );
            assert_eq!(runner.curr(), restored.curr());
            assert_eq!(runner.dump().unwrap(), restored.dump().unwrap());
        }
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
    fn unsupported_stair_clocks_are_rejected() {
        let tracks = &sole_markers::STAIRS;
        let mut state =
            oxel_core::AnimState::new(oxel_core::Clip::new(assets::anim::WALK, Tick(0)));
        state.current.speed = 2.0;
        assert!(tracks.sample(&state, Tick(1)).is_none());
        state.current = oxel_core::Clip::new(assets::anim::RUN, Tick(0));
        assert!(tracks.sample(&state, Tick(1)).is_none());
        state.current = oxel_core::Clip::new(assets::anim::IDLE, Tick(0));
        state.play(oxel_core::Clip::new(assets::anim::WALK, Tick(10)), 12);
        assert!(tracks.sample(&state, Tick(11)).is_none());
    }

    #[test]
    fn stair_saves_reject_a_different_body_height() {
        let runner = SimRunner::<Stairs<14>>::new(0).unwrap();
        assert!(SimRunner::<Stairs<18>>::load(&runner.save().unwrap()).is_err());
    }
}
