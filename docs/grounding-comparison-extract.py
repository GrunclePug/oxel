"""Restore the test-only WP-0057 round-10 candidate against today's API.

Run from the repository root, then make fmt. No runtime sources are changed.
"""
import json
from pathlib import Path

bundle = json.loads(Path("docs/grounding-planner-round10.json").read_text())
source = bundle["crates/oxel-physics/src/walker.rs"]
source = source.replace("oxel_core::anim_state::sample_composed_reach", "crate::composed_reach")
source = source.replace(".displacement(", ".factor(")
source = source.replace("GroundShape {\n", "GroundShape {\n                pelvis_z: None,\n                canonical: false,\n")
# Select the archived production branches, not diagnostic recording or solvers.
source = source.replace("#[cfg(test)]", "#[cfg(any())]")
source = source.replace("#[cfg(not(test))]", "")
Path("crates/oxel-physics/tests/support/grounding_exact_reference.rs").write_text(
    "// WP-0057 round-10 candidate from docs/grounding-planner-round10.json.\n"
    "// Adapted composed-reach lookup, metric factor name and GroundShape defaults.\n"
    "// Diagnostic cfg blocks disabled to measure the production path.\n"
    + source
)
