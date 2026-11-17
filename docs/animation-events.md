# Animation events

An animation may add `events: [(18, "strike")]`. Empty clips omit the field;
existing clips continue to build with an empty event list. Events are immutable
asset data, independent of sampled bones and render LOD. Gameplay decides how
to use them.

Names must contain a non-whitespace character and must be unique on each tick.
Different names can share a tick; the same name can recur on different ticks.
Pairs retain file order, including when their ticks are not sorted.

Non-looping clips accept ticks `0..=length`: zero occurs at playback start and
`length` occurs once at the endpoint. Holding that pose emits nothing further.
Looping clips accept `0..length`: zero occurs at playback start and once per
wrap. Events at `length` are rejected for loops to avoid two representations
of the seam.

`AnimData.events` exposes the validated pairs. `events_at(elapsed: u64)` yields
names at one integer elapsed tick in file order, wrapping loops and yielding
nothing past a non-looping clip. It has no cursor: the consumer queries every
simulation tick once, including zero when starting a clip. Restarting a clip
starts a new elapsed clock. Skipped ticks must be queried individually if their
events matter.

Generated `anim::YARD_WOLF_LUNGE` is the typed ID for accessing the clip in
`AssetSet.anims`; event-bearing clips additionally generate immutable constants
such as `anim::events::YARD_WOLF_LUNGE: &[(u32, &str)]`. Clips without events add
no event constants. The demo lunge has exactly one `strike` at tick 18 (60 Hz).

## Compatibility evidence

Before implementation, 205 committed animation clips, dumps and golden files
were recorded by byte length and FNV-1a 64-bit fingerprint in
[animation-events-baseline.txt](animation-events-baseline.txt). After the
change every one matched except the lunge, which gained only its event line.
That file is a dated record of this check, not a running test, so later golden
and dump refreshes (`make golden`, `make golden-ci`) don't have to edit it.
Generator tests compare regenerated clips to the committed outputs and
check the lunge's single event. Existing renderer and simulation tests continue
to check their golden images and dumps. No new images are needed because
events do not affect rendering or simulation behavior.

Run the focused checks with `cargo test -p oxel-asset --test animation_events`
and `cargo test -p oxel-tool anims::tests`. `make anims` regenerates the clips.
