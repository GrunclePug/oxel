"""Two independent Blender runs must reproduce the committed creature exactly."""
import hashlib
import difflib
import json
import struct
from pathlib import Path
import subprocess
import tempfile

root = Path(__file__).resolve().parents[2]
body = root / "games/demo/assets/body"
woman = {
    "woman.glb": "372973e7b689061a39e02c481b38e8e725862faf11243ba7c001b62f2dbd8866",
    "woman.ron": "12d5b3413a95e33dec7c4b4e758501751250b80afe9a21bb071c892db4e73379",
}
for name, digest in woman.items():
    assert hashlib.sha256((body / name).read_bytes()).hexdigest() == digest, name
with tempfile.TemporaryDirectory(prefix="oxel-creatures-") as tmp:
    for run in range(2):
        out = Path(tmp) / str(run) / "yard_wolf.glb"
        subprocess.run(["blender", "-b", "--python-exit-code", "1", "--python",
                        str(root / "games/demo/creatures/yard_wolf.py"), "--", str(out)], check=True)
        for name in ["yard_wolf.glb", "SOURCES-yard_wolf.txt"]:
            if name.endswith(".glb") and out.read_bytes() != (body / name).read_bytes():
                def document(data):
                    size = struct.unpack_from("<I", data, 12)[0]
                    return json.dumps(json.loads(data[20:20+size]), indent=2, sort_keys=True).splitlines()
                print("\n".join(list(difflib.unified_diff(document((body/name).read_bytes()), document(out.read_bytes())))[:100]), flush=True)
                debug = root / "target/creature-repro.glb"
                debug.write_bytes(out.read_bytes())
            assert (out.parent / name).read_bytes() == (body / name).read_bytes(), name
print("PASS: two independent exports match committed yard_wolf bytes and source record; human hashes unchanged")
