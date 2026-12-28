# oxel-coat-render

Draws what sticks to things, the same way for all of them, in the picture of `oxel-ground-render`.

The thickness of a coat raises the shape and bends the light. Soils, snow and ice have the colours that they have on the ground, wet ones are dark and shine, and water stands in drops until they meet.

## Starting points

- `Coats` is one of the `Actors` of a `Renderer`. Call `restyle` once with the kit of the renderer.
- `shape` for each mesh with its `oxel_coat::Surface`, then `thing` for each object of that shape with the `Paint` below its coat.
- `layer` in place of `thing` for an object that has a shader of its own, such as the body of a car. Only the coat is drawn then, with holes where the object is clean. Draw it after the object. `glaze` says which of its triangles are glass.
- `show` once a frame with the `oxel_coat::Coat` and where it is. Only tiles that changed go to the card. `place` moves a thing without a look at its coat, and `forget` takes it away.
- When simulation runs ahead, keep a `Snapshot` for each tick with `snapshot.next(&coat)`. Give `show_sample` the result of `before.towards(&after, t)` with the same fraction as the pose. Snapshots share unchanged tiles. Each picture sends one batch of changed tile indices and missing endpoints for all the parts. The card keeps both endpoints and blends each real spot once, also writing its aliases. A new interpolation fraction costs no pixel upload. Call `upload` after all the parts to time this transfer, or let `prepare` do it.
- An actor containing `Coats` forwards `resolve` before any shadow, ray or raster work, and `opaque_gbuffer`, `selected`, `transparent_motion`, `cast` and `finish_picture` too. After the last view, `finish_picture` saves the pose and the depth of the coat for motion in the next picture.

## Look at it

```sh
cargo run --release -p oxel-coat-render --example look -- target/captures/coat drum
```

`drum` spins mud off, `rain` falls on a dusty plate, and `road` and `field` show a drum that rolls out of a muddy field onto a road.

## Limits

- No pass of its own for the surfaces that light from the screen needs, so coats take no part in reflections of the screen.
- Water on a thing that somebody else draws is shine without the bent light below it.
