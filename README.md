# oxel

A modular Rust engine for pixel-art games in 3D and 2D.

![Oxel crate map grouped by foundation, world, characters, gameplay, presentation and tools. Gold diamonds mark crates that can run without other Oxel crates.](docs/crate-map.png)

## Overview

Oxel is a collection of Rust crates. Pick the systems your game needs, connect them in Rust and use the same simulation for live play and recorded input. The workspace includes a playable demo and the `oxel` command-line tool for working with assets.

Start with a [minimal game](examples/game.rs), try [inventory](examples/inventory.rs) or [terrain](examples/terrain.rs) on its own, [choose crates for a game](docs/crates.md), [make a 2D game](docs/2d.md), or [explore the demo](docs/demo.md).

![Third-person view of the demo gallery](docs/demo.png)

## Features

* **Pixel art in 3D**: An anchored canvas keeps pixels attached to surfaces as the camera turns, with full-colour lighting, soft shadows and fog.
* **2D games**: Build tile worlds to dig through and lay belts in, with sprites drawn as text, spreading light and a window of their own.
* **Game systems**: Combine movement, combat, inventories, dialogue and quests independently of the renderer.
* **Worlds**: Generate and stream terrain, navigate buildings and simulate water and weather.
* **Simulation**: Drive on soil, snow and water that give way, checked against published measurements.
* **Assets**: Write scenes and models as text and catch invalid references when the game builds.
* **Replay**: Drive a 60 Hz simulation with a seed and recorded input, then compare state dumps or render frames offscreen.

## Installation

### Requirements

* Rust 1.100 or newer and Make
* For the demo’s default sound output, pkg-config and ALSA development files (`pkgconf` and `alsa-lib` on Arch, `pkg-config` and `libasound2-dev` on Debian and Ubuntu)
* On Linux, for the gamepads of the lab, pkg-config and udev development files (part of `systemd-libs` on Arch, `libudev-dev` on Debian and Ubuntu)
* A Vulkan driver for rendering, plus Wayland or X11 for windowed play
* Mesa lavapipe for software rendering and graphical tests (`vulkan-swrast` on Arch, `mesa-vulkan-drivers` on Debian and Ubuntu)

### Build

```sh
git clone https://github.com/GrunclePug/oxel
cd oxel
make build
sudo make install    # optional, installs oxel and oxel-demo
```

Use `make build-no-device` to build both binaries without ALSA. The demo can still mix sound to a WAV file in headless mode.

## Usage

Run these examples from the repository root without a display, GPU, sound device or prior release build.

```sh
make example-game        # step a game twice and print its state
make example-inventory   # pick up ten apples and leave two on the ground
make example-terrain     # sample heights and biomes on a seeded island
```

This one opens a window. Walk with A and D, jump with Space and dig with the left mouse button.

```sh
make example-tiles       # tunnel through a small 2D world
```

After `make build`, walk the gallery with WASD, look around with the mouse and press V to switch cameras. Use [`play --bindings`](docs/demo.md#rebinding-controls) to change the controls.

```sh
./target/release/oxel-demo play
./target/release/oxel-demo play --island
```

Drive, sail, walk or fly in the simulation lab. It needs a Vulkan, Metal or DX12 graphics card.

```sh
make lab
```

To render a frame and save the final state without a window, replay the bundled tour.

```sh
./target/release/oxel-demo headless --adapter software \
    --script games/demo/tests/scripts/tour.input.ron --shots 120 --dumps 720 --out out/tour
```

## Guides

| Goal | Guide |
| --- | --- |
| Build a game from a few crates | [Crates, features and game data](docs/crates.md) |
| Play, record or replay | [Demo controls and configuration](docs/demo.md) |
| Make a 2D game | [Tiles, sprites and light](docs/2d.md) |
| Create a scene or character | [Asset formats and previews](docs/assets.md) · [Bodies](docs/bodies.md) · [Creatures](docs/creatures.md) · [Animation events](docs/animation-events.md) |
| Generate a world and find routes | [Terrain](docs/terrain.md) · [Navigation](docs/nav.md) |
| Hold items, fluids and loot | [Inventory](docs/inventory.md) |
| Add life skills | [Crafting](docs/crafting.md) · [Gathering](docs/gathering.md) · [Fishing](docs/fishing.md) |
| Drive on simulated ground, water and snow | [The lab](games/lab/README.md) · [Its crates](docs/crates.md#simulation-crates) |
| Work on visuals | [Rendering, ray tracing and pixel stability](docs/rendering.md) |

## Development

Both test suites use [cargo-nextest](https://nexte.st/) and run doctests with Cargo. The audit step uses `cargo-audit`.

```sh
make run ARGS=play   # start the demo in a debug build
make fmt             # format the workspace
make lint            # check crate boundaries and run Clippy
make test            # check engine crates, demo simulation, saves and replays
make test-demo       # check the demo simulation and scripts without a client
make test-modules    # test isolated features and dependency boundaries
make test-sim        # test the simulation crates and the lab
make test-full       # run all workspace tests, including the demo smoke test and render checks
make vuln            # check Cargo.lock with cargo-audit
make ci              # add isolated features, formatting, lint, render checks and audit
make ci-full         # run the same checks with the full test suite
make build           # build the release binaries
make sweep           # reclaim build space above the configured limit
make clean           # remove build output
```

See [development](docs/development.md) for test setup, asset generation, profiling and the crate map.

## Contributing

Fork the repository and open a pull request.

[Report a bug or request a feature](https://github.com/GrunclePug/oxel/issues/new/choose).

## License

MIT. See [LICENSE](LICENSE). Parts of `oxel-nav` are adapted from Recast and Detour under the [Zlib license](crates/oxel-nav/NOTICE).

The [demo character](games/demo/assets/body/SOURCES-woman.txt), [materials](games/demo/assets/material/SOURCES.txt), [terrain textures](games/demo/assets/material/SOURCES-terrain.txt) and [scanned samples](tools/look/materials/scanned/SOURCES.txt) use CC0 source assets.

The simulation crates include measured data and models under their own licenses, named beside the files. The [pickup](games/lab/assets/ATTRIBUTION.md) and the [person](crates/oxel-walker/assets/ATTRIBUTION.md) are CC BY 4.0, so a game that shows them must credit their authors.

## Authors

Chad Humphries | [Website](https://grunclepug.com/) | [GitHub](https://github.com/GrunclePug) | [More projects](https://github.com/GrunclePug?tab=repositories)

poipoi300 | [GitHub](https://github.com/poipoi300) | [More projects](https://github.com/poipoi300?tab=repositories)
