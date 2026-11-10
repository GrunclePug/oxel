---
id: WP-0051
title: Mix positional and ambient audio in oxel-audio
milestone: M4
lane: audio
status: todo
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-audio/**, crates/oxel-core/src/audio.rs, crates/oxel-app/**, Cargo.toml, Cargo.lock, Makefile, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
Create the `oxel-audio` crate for positional 3D sound effects, ambient loops, and music mixing, driven purely by simulation snapshot events, with deterministic offline buffer rendering for headless tests, strictly complying with pure-Rust build requirements.

## Context
- SPEC 5.14 and 6 note: "Kira maintained, but depends on cpal, which links ALSA through `alsa-sys`. That needs ALSA development headers and pkg-config at build time, which conflicts with the pure-Rust rule. Decided when audio is needed."
- **Backend Research & Pure-Rust Rule**:
  - Oxel's architecture requires pure Rust at build time: no C build scripts, no `-dev` system headers required by Cargo on the host.
  - Research findings:
    1. Standard `cpal` pulls `alsa-sys`, requiring `libasound2-dev` and `pkg-config` at build time on Linux, which directly violates the pure-Rust build rule.
    2. However, loading system libraries dynamically at runtime via `dlopen` (e.g. `libasound.so.2` or `libpulse.so.0`) without requiring development header packages at build time is explicitly permitted by Oxel rules ("loading a system library at run time is fine").
    3. Architecture: The mixing engine (audio channel mixer, 3D spatial attenuation with inverse-square falloff and head obstruction, volume buses, pitch modulation, and sample rate conversion) is implemented in 100% pure Rust in `crates/oxel-audio`, rendering audio chunks (48 kHz 32-bit float stereo) to an abstract output stream.
    4. Output backends:
       - **Headless & Tests**: In-memory software device that renders sample buffers deterministically. Bit-identical across runs, independent of audio hardware.
       - **Live output (out of scope here, orchestrator):** playing through the sound device is the owner's decision (SPEC 5.14: "Decided when audio is needed"). Both obvious routes break a rule: cpal needs ALSA headers at build time, and hand-written `dlopen` bindings need `unsafe`, which oxel forbids. This WP builds the mixer and the headless and null backends behind an output trait, so a live backend can be added later without changing them. In the Handoff, write the options (cpal with headers, a `dlopen` backend with a documented `unsafe` exception, a pure-Rust PulseAudio/PipeWire protocol client, or others you find) with build needs, `cargo tree` size and risks, so the owner can choose.
- **Simulation Integration**:
  - The simulation emits sound events in snapshots: `SoundEvent { sound: SoundId, pos: Option<DVec3>, volume: f32, pitch: f32 }`.
  - The simulation never reads back audio state; audio playback does not affect tick execution or state dumps.
- **Deterministic Testing**:
  - In headless runs, audio renders to a memory buffer for N ticks. A unit test compares the resulting sample buffer or SHA-256 hash against a committed reference.

## Deliverables
- New workspace crate `crates/oxel-audio`.
- Pure-Rust mixer: 3D spatial attenuation, stereo panning, ambient loops, music buses.
- Headless deterministic buffer renderer.
- Runtime dynamic library loader for Linux audio output without build-time C headers.
- Sound event triggers in simulation snapshots.
- SPEC 5.14, 6, and new section on audio.

## Steps
- [ ] Implement pure-Rust core mixer (resampling, 3D attenuation, bus mixing) in `oxel-audio`.
- [ ] Implement headless audio buffer device for deterministic offline rendering.
- [ ] Write the live-output options for the owner in the Handoff (no live backend in this WP).
- [ ] Connect simulation sound events (`SoundEvent`) in snapshot extraction.
- [ ] Add sound triggers for footsteps, combat swings, water splash, and environmental ambience.
- [ ] Add deterministic buffer comparison tests and update SPEC documentation.

## Acceptance criteria
1. `cargo check` and `cargo build` compile `oxel-audio` without requiring ALSA C headers (`libasound2-dev`) or `pkg-config` installed on the host.
2. Positional sounds attenuate with 3D distance and pan smoothly across stereo channels relative to the camera.
3. Headless tests render audio to a memory buffer and verify sample data matches reference vectors bit-for-bit.
4. Simulation sound events appear in snapshots without feeding back into simulation state.
5. Windowed play runs with the null backend (silent, logged once). The Handoff lists the live-output options with build needs, `cargo tree` size, `unsafe` needs and risks, for the owner to choose.
6. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-audio
cargo test -p oxel-core
cargo test -p oxel-app
```

## Out of scope
- HRTF binaural convolution (simple stereo panning and distance attenuation is sufficient).
- Real-time microphone input / voice chat.

## Progress log

## Review

## Try it

## Handoff
