# Assets

A game owns its `assets/` directory. Its [build script](../games/demo/build.rs) validates references and generates IDs such as `assets::model::LAMP_POST`. See [compiling game data](crates.md#compiling-game-data) for the dependencies and generated files.

Oxel reads RON. Within a kind, refer to another asset by its filename stem. For example, a texture named `cloth` lives at `texture/cloth.ron`. Names beginning with `preview_` are reserved for the preview tool. Invalid references fail the build with the source location.

## Formats

Follow a file from the demo or look up optional fields and their defaults in the [Rust definitions](../crates/oxel-asset/src/format.rs).

| Directory | What it describes | Example |
| --- | --- | --- |
| `palette/` | Named colours for text textures | [Demo palette](../games/demo/assets/palette/demo.ron) |
| `texture/` | A character grid and colour key | [Cloth](../games/demo/assets/texture/cloth.ron) |
| `material/` | Colour, shading and optional image maps | [Brass](../games/demo/assets/material/brass.ron) · [Slate](../games/demo/assets/material/slate.ron) |
| `model/` | Parts, transforms, materials and levels of detail | [Barrel](../games/demo/assets/model/barrel.ron) |
| `body/` | A skinned mesh, materials and rig | [Human](../games/demo/assets/body/woman.ron) · [Wolf](../games/demo/assets/body/yard_wolf.ron) |
| `anim/` | Keyframes and named events in simulation ticks | [Run cycle](../games/demo/assets/anim/run.ron) |
| `scene/` | One chunk of geometry, lights, fog, sky and spawn data | [Gallery](../games/demo/assets/scene/gallery.ron) |
| `kit/` and `building/` | Reusable pieces and their placements | [Kit](../games/demo/assets/kit/hall.ron) · [Hall](../games/demo/assets/building/hall.ron) |
| `quest/` and `dialogue/` | Objectives, conversations and effects | [Quest](../games/demo/assets/quest/welcome.ron) · [Dialogue](../games/demo/assets/dialogue/welcome.ron) |
| `recipe/` and `gather/` | Crafting recipes and resource yields | [Recipe](../games/demo/assets/recipe/boots_token.ron) · [Berries](../games/demo/assets/gather/berry.ron) |

Use metres, +Y up and −Z forward. Angles are degrees in text assets and radians in Rust. A chunk is 64 metres on each axis.

## Meshes and materials

A static model can also use a binary glTF mesh. The [importer](../crates/oxel-asset/src/gltf_model.rs) validates the file. For a skinned body, the exported GLB supplies the skeleton. The [body](bodies.md) and [creature](creatures.md) guides cover the two generators.

Image-based materials pair a base PNG for colour and occlusion with a surface PNG for normals, roughness and metalness. An optional height map supplies depth for parallax and displaced geometry. Keep the generator or source record with the output. See the demo's [material sources](../games/demo/assets/material/SOURCES.txt).

## Previews and motion

Run these commands from the checkout after installing `oxel`, or substitute `./target/release/oxel`.

```sh
oxel preview --assets games/demo/assets model/lamp_post --out out/lamp.png
oxel preview --assets games/demo/assets body/woman --out out/woman.png
oxel preview --assets games/demo/assets anim/run --out out/run.png
```

Use `make anims` to regenerate the demo clips. To adapt a Mixamo motion clip, convert its FBX with Blender and retarget the resulting skeleton to the body's rig. Here `--speed` sets metres per second and `--loop` closes the cycle.

```sh
blender -b --python tools/anims/fbx_to_glb.py -- walking.fbx walking.glb
oxel retarget --assets games/demo/assets body/woman --source walking.glb --loop --speed 1.6 --out walking.ron
```

Use `--from` and `--to` for a range of source frames or `--length` to resample a clip to a fixed number of ticks. [Animation events](animation-events.md) let game code respond on a particular tick.
