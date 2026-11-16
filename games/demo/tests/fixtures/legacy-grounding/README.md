# Pre-retirement reference

Captured from commit `958b76c` using its unchanged runtime, serializer and build script.
The stairs-18 input runs through tick 239. Each mode fixture sets the public
walker mode to 0, 1 or 2, transition elapsed to 4, and nonempty planner and detail
history through the baseline typed structs before the baseline serializer saves.
The active stair history is retained from playback. Snapshot Debug output and
world dumps for ticks 240 through 250 come from uninterrupted baseline continuation.
`stairs-table.txt` is the complete STAIRS declaration from the baseline build.
The tests normalize only the renamed motion static in this declaration.
