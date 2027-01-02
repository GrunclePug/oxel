# Models

The four models in the table are free models by **vinish.dev** (<https://vinish.dev/free-3d-models/>), licensed under **Creative Commons Attribution 4.0 International (CC BY 4.0)** (<https://creativecommons.org/licenses/by/4.0/>). `tools/vehicles/convert.py` made these files out of them: cut into the parts that move, with each joint as the origin of its part, colours and the shade of corners written into the corners instead of pictures, panes made of one sheet, coils replaced by their numbers, and glows and what nobody can see left away.

| File | From |
|---|---|
| `motorcycle.glb` | "Adventure Motorcycle", <https://vinish.dev/free-3d-models/motorcycles>, without its cases |
| `buggy.glb` | "Desert Buggy", <https://vinish.dev/free-3d-models/premium-off-road-racers> |
| `sixwheeler.glb` | "Six-Wheel Explorer", same page, with the spare tyre separated from the roof |
| `rally.glb` | "Rally Car", same page |

The four-door `sedan.glb` is an original model built from panels and sections in
this repository. From the workspace root run
`blender -b --factory-startup --python-exit-code 1 -P tools/vehicles/sedan/build.py`
with Blender 4.5 LTS. Append `-- DIRECTORY` for studio previews of the same
geometry and cabin. No downloaded model or texture is used.
