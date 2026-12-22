# Save compatibility

These saves come from commit `958b76c`, before the old grounding planner was removed.

* `mode-1.ron` captures tick 239 of the stairs-18 script. It includes a live stair contact and the retired planner and detail fields. The next tick releases Forward.
* `yard.ron` captures tick 100 with the player standing on uneven supports, four ticks into a grounding transition. `yard-101.dump` is the next state from the original runtime with no input.
