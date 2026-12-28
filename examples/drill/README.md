# Drill

An endless block of rock to fly over and drill into. There are no physics, so what you see is `oxel-chunks` alone.

```sh
cargo run --release -p oxel-drill -- --world drill.redb
cargo run --release -p oxel-drill -- --tour pictures
```

The second line flies a fixed route without a window and prints how long pictures took.

Rock is computed from its [address](src/rock.rs). Only cubes that somebody drilled into are kept, saved every five seconds as one commit. Ten [boxes](src/levels.rs) of 132 cubes surround the eye, each twice as wide and half as fine as the one inside. A worker prepares a box and it is swapped as a whole. A late box shows the coarser one behind it, never a gap.

The [picture](src/picture.wgsl) sends one ray per pixel through the boxes with the walk from `oxel-chunks`. A ray changes to coarser cells where a finer one gets as small as a pixel. Only distance decides that, so no line shows where a box ends and nothing jumps when it moves. [Pictures settle](src/screen.wgsl) on the ones before them, which takes the shimmer out of what is smaller than a pixel. The tour measures both.

Holes are drawn out to about 2 km. A change sends the chunks it touched and the tree over them, so one more hole costs about the same beside a thousand others. To time that, drill a place full of holes without a window:

```sh
cargo run --release -p oxel-drill -- --world stress.redb --stress 4000
```
