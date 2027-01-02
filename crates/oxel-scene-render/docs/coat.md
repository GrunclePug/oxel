# oxel-scene-render

Draws what sticks to things, the same way for all of them, in the picture of `oxel-ground-render`.

The thickness of a coat raises the shape and bends the light. Soils, snow and ice have the colours that they have on the ground, wet ones are dark and shine, and water stands in drops until they meet.

## Starting points

- `Coats` is one of the `Actors` of a `Renderer`. Call `restyle` once with the kit of the renderer.
- `shape` for each mesh with its `oxel_coat::Surface`, then `thing` for each object of that shape with the `Paint` below its coat.
- `layer` in place of `thing` for an object that has a shader of its own, such as the body of a car. Only the coat is drawn then, with holes where the object is clean. Draw it after the object. `glaze` says which of its triangles are glass.
- `show` once a frame with the `oxel_coat::Coat` and where it is. Only tiles that changed go to the card. `place` moves a thing without a look at its coat, and `forget` takes it away.
- When simulation runs ahead, keep a `Snapshot` for each tick with `snapshot.next(&coat)`. Give `show_sample` the result of `before.towards(&after, t)` with the same fraction as the pose. Snapshots share unchanged tiles. Each picture sends one batch of changed tile indices and missing endpoints for all the parts. The card keeps both endpoints and blends each real spot once, also writing its aliases. A tile of clear water sends one word per texel. The remaining five planes are zero, and a change back to water clears them on the card. A new interpolation fraction costs no pixel upload. Call `upload` after all the parts to time this transfer, or let `prepare` do it.
- An actor containing `Coats` forwards `resolve` before any shadow, ray or raster work, and `opaque_gbuffer`, `selected`, `transparent_motion`, `cast` and `finish_picture` too. After the last view, `finish_picture` saves the pose and the depth of the coat for motion in the next picture.

## Rain and runoff

The finish comes from the triangle. It gives the contact angle, the thickness held back on a vertical surface, and the amount by which the underlying rough surface darkens. The pinning threshold follows the local pull and determines when the tracks start to move. On a downward-facing lip, the veil between hanging drops thins. At grazing angles the high points of a rough surface screen the water in the hollows. A clear layer over an existing material absorbs part of its light and adds a Fresnel reflection of sky and sun, with water's normal-incidence reflectance of 0.0204. On an opaque deposit the concentration of water in the pores darkens and smooths the mud. The clod and grain normals use the slopes stored in the noise texture.

The simulation supplies mass per area and the movement of the panel. Details smaller than a texel are reconstructed in the resting mesh's local metres. Two populations of caps have a broad distribution of radii. Their scales follow spherical-cap volume, and a smooth maximum joins overlapping caps. Features smaller than a pixel fade into the sheen. The transport model moves water between texels. Inside one texel, short winding trails respond to gravity and the relative airflow, arriving at a moving head and fading in its wake. Pinned caps stay in the same places and shrink as their water evaporates. These are sub-texel estimates. Individual drops do not have identities across texels.

## Look at it

```sh
cargo run --release -p oxel-scene-render --example coat_look -- target/captures/coat drum
```

`drum` spins mud off, `rain` falls on a dusty plate, and `road` and `field` show a drum that rolls out of a muddy field onto a road.

## Limits

- No pass of its own for the surfaces that light from the screen needs, so coats take no part in reflections of the screen.
- The clear layer over a separately drawn thing reflects the sky and sunlight. It does not refract the underlying image or reflect nearby objects.
