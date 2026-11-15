"""Generic demo quadruped, generated without third-party sources."""
import sys
sys.dont_write_bytecode = True
from pathlib import Path

root = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(root / "tools" / "creatures"))
from generate import export

export(sys.argv[sys.argv.index("--") + 1], shoulder=0.8, length=0.9,
       neck=0.25, head=0.25, leg_width=0.075, tail=0.45)
