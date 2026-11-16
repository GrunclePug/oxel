# Pre-retirement reference

Captured from commit `958b76c` using its unchanged runtime, serializer and build script.
The stairs-18 input runs through tick 239. Each mode fixture sets the public
walker mode to 0, 1 or 2, transition elapsed to 4, and nonempty planner and detail
history through the baseline typed structs before the baseline serializer saves.
The active stair history is retained from playback. Snapshot Debug output and
world dumps for ticks 240 through 250 come from uninterrupted baseline continuation.
`stairs-table.txt` is the complete STAIRS declaration from the baseline build.
The tests normalize only the renamed motion static in this declaration.

WP-0114 adds `yard.ron` (tick 100) and `gallery.ron` (tick 20), captured
with the same baseline runtime and serializer. Yard uses seed 0, Travel at
tick 10 and Camera at tick 12, with no held inputs. After tick 11 its public
player feet are placed at (1061.6, 2, 26.6) over the fallen column, facing
pi/2. The camera rig updates the facing to -10 degrees on subsequent ticks;
the save records that facing. It settles onto unequal foot supports (height offsets approximately
-0.003 and -0.194 m) in third person. Before saving, its typed walker sets
numeric mode 1 (matching the next conventional probe) and a transition from the current ground pose with authored
markers [[0.1, 0.2, 0.3]; 2], elapsed 4. Gallery uses seed 0 and empty inputs,
mode 2. Ten uninterrupted subsequent snapshots and dumps accompany each save.
