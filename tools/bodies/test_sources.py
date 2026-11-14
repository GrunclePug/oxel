"""Integration regression: run with Blender and MPFB2, after fetching sources.

blender -b --python-exit-code 1 --python tools/bodies/test_sources.py
"""

import hashlib
from pathlib import Path
import sys
import tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import dress


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    for name, stem in (("first", "custom"), ("second", "second")):
        dress.export(
            dress.Body(
                name=name,
                skin="skins/young_caucasian_female/young_caucasian_female.mhmat",
                skin_maps=dress.Maps(32, 0.5),
                parts=[],
                body_levels=[100, 50, 25],
            ),
            out=str(root / "body" / f"{stem}.glb"),
        )
    assert sorted(p.name for p in (root / "body").glob("SOURCES*")) == [
        "SOURCES-first.txt", "SOURCES-second.txt"
    ]
    for name, stem, other in (("first", "custom", "second"), ("second", "second", "first")):
        text = (root / "body" / f"SOURCES-{name}.txt").read_text()
        assert f"bodies/{name}.py" in text
        outputs = text.split("# Outputs (SHA-256 of the committed files).\n")[1].splitlines()
        expected = [f"body/{stem}.glb", f"material/{name}_skin.base.png", f"material/{name}_skin.surface.png"]
        assert len(outputs) == len(expected)
        for line, rel in zip(outputs, expected):
            digest = hashlib.sha256((root / rel).read_bytes()).hexdigest()
            assert line == f"# {rel} sha256={digest}"
        assert f"{other}_skin" not in text
        assert all(line.startswith("skins/") for line in text.splitlines() if not line.startswith("#"))
print("PASS: two bodies retain separate source records, including a custom output stem")
