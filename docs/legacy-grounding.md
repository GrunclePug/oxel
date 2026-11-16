# Legacy grounding retirement

The active stair certificate now has stair-owned `StairMotion`,
`StairMotionMetric` and `bake_stair_motion` entry points. The stair solver and
saved `StairHistory.motion` use those types. Their fields and serialization
remain identical to the pre-change differential state.

The original metric and bake are preserved in physics test support.
`games/demo/tests/legacy_motion.rs` compares all 110,250 baked coefficients
bit for bit and compares distance, factor and serialized state at 6,125 domain
positions, including boundary cases whose proposed step leaves the domain.
The original sole emitter is also preserved there, with its original
2,631,231-byte and FNV-1a `7379498428610215856` pins. Sole and reach comparisons
remove only the original metric declaration and sole metric associations.

Validation so far: `cargo test -p oxel-demo --test legacy_motion` passed both
tests. The attempt with `--no-default-features` failed because the existing
`games/demo/src/stairs.rs` references the client-gated `walk` module.

The real demo build generator now supports several bodies using `body_N`
modules in request order. Clip lookup matches both name and skeleton; one
body retains the original unscoped declarations. The seven-body regression
scales rest positions and authored translation keys on seven distinct
skeletons, compares complete sole output against the preserved emitter for
each body (including foreign-skeleton empty entries), checks all stair rest,
frame and fade payloads against its own rig, and compiles the combined source.
The first run exposed an incompatible choice of cached dependency rlibs in
the compilation harness; the harness now searches compatible pairs. The
seven-body compilation and the two certificate/emitter tests passed.

The demo library no longer stores or saves its unused grounding policy.
Its ordinary grounding request uses zero planner work, which the conventional
probe already ignores. The demo save/load round-trip test passed.

The island also no longer carries a grounding policy or schedules planner work.
Scripted walkers run in stable entity-key order, and conventional requests have
zero planner work. The scheduling policy and both original policy tests now
live in physics test support. Those tests passed (2 passed, 0 failed), including
save/reload during rank hysteresis. Reference profiling tests use the preserved
policy directly; the island profiling workload measures conventional grounding.

The production walker no longer stores `ground_plan` or `ground_lod`, clears
them during probes, or records movement into planner history. A synthetic
compatibility regression checks that structured nonempty unknown retired
fields are ignored for numeric modes 0, 1 and 2, preserving the conventional
transition at elapsed tick 4. Sixteen movement steps compare the complete
serialized walker with an uninterrupted baseline, followed by another reload.
That targeted physics test passed (1 passed, 0 failed). This does not replace
the required actual pre-change save fixtures or stair-contact continuation.

The planner history types `GroundPlanHistory` and `GroundingLod` now live only
in physics test support. Both archived planners use these preserved definitions;
their demo integration targets compile. The remaining island call to the old
movement recorder and its otherwise unused calculations have been removed.
The legacy bake and its original bending/bias regression also live in test
support. The sole emitter now omits retired metric metadata. Comparisons strip
only the original MOTION declaration and sole metric associations, comparing
all remaining sole and reach source bytes against the archived emitter.
The certificate/emitter target now passes 3 tests, including that regression.

Runtime metric types and sole metric links are now removed. Archived planners
use a test-only adapter supplying the preserved metric for baked tracks.
Actual old-save fixtures and live
continuation comparisons remain to be implemented. No claim
of complete save compatibility or complete table-payload comparison is made
by these certificate tests.

The active stair continuation regression now steps the normal-height script
through tick 330 and reloads at ticks 239, 247, 299 and 305. Each reload
requires a nonempty saved motion certificate. It compares snapshots (including
contacts), dumps and complete serialized state against an uninterrupted run,
and subsequently reloads again. It passed (1 passed, 0 failed, 57.35 s).
The initial assertion failed because it expected compact rather than formatted
RON; the assertion now ignores whitespace. Targeted Clippy for the stairs and
body-table harnesses passed with warnings denied. These current-format stair
saves do not replace actual pre-change save fixtures.

The walker compatibility test now uses the original pre-retirement `Walker`
Serde declaration preserved in physics test support. It serializes and decodes
valid nonempty `GroundPlanHistory` (all 17 control rows) and `GroundingLod`
with motion states, then loads that old-schema text into the current walker.
This replaces the earlier synthetic unknown fields. It covers numeric modes
0, 1 and 2 at transition tick 4. Full saves captured from an executing old
runtime remain outstanding; an old-schema serializer is not that evidence.
The original-schema walker regression passed (1 passed, 0 failed). Physics
library/tests Clippy passed with warnings denied after removing an unused
test import caught by the first run. The seven-body rerun was terminated
with exit 143 before completion; it supplies no new pass result.


Final baseline evidence: fixtures under
`games/demo/tests/fixtures/legacy-grounding` were produced by compiling the
unchanged `958b76c` sources in an ignored capture directory. Its typed public
walker fields set each numeric mode, a transition at elapsed tick 4, and nonempty
retired planner/detail history; the active stair certificate comes from normal
playback through tick 239. The baseline serializer wrote the saves. Uninterrupted
baseline continuation recorded live snapshots and dumps for ticks 240–250.
The new old-save test passed for all three modes, comparing those exact outputs
and current full saves across another reload. Dump normalization removes only
the retired ground_plan and ground_lod values; active history is compared.

The complete STAIRS declaration from that baseline build is committed as a
reference, comparing every payload byte and clip/fade index after renaming only
the motion static. The seven-body test additionally uses the preserved original
stair baker instead of the production baker for expected geometry. Its private
rig bone-name lookup is adapted to read the identical skeleton supplied to Rig.
The original sole emitter and its original fingerprint are retained unchanged.
