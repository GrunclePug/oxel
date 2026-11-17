"""The timing guard must reject island, overhead and gallery regressions."""
import tempfile
import json
import unittest
from pathlib import Path

from check_foliage_budget import check, mean_frame
from check_foliage_evidence import ORDER, ROOT, digest, load_record, validate, validate_record


class EvidenceTests(unittest.TestCase):
    def test_durable_record_without_build_output_or_current_sources(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "performance.md"
            path.write_text((ROOT / "docs/performance.md").read_text())
            # Only this document exists here: no target, binaries, goldens or sources.
            validate_record(load_record(path))

    def test_durable_record_rejections(self):
        mutations = [
            lambda r: r["runs"][1]["stages"].update({"cpu frame": [1200, 49]}),
            lambda r: r["runs"][0]["stages"].update({"cpu frame": [1201, 30]}),
            lambda r: r["runs"][1].update(dump_sha256="0" * 64),
            lambda r: r["runs"][1].update(preflight="missing preflight"),
            lambda r: r["identity"]["executables"]["cli"].update(sha256="invalid"),
        ]
        for index in range(4, 8):
            mutations.append(lambda r, i=index: r["runs"][i]["stages"].update({"cpu frame": [721, 40.001]}))
        for mutate in mutations:
            record = load_record(ROOT / "docs/performance.md")
            mutate(record)
            with self.subTest(mutate=mutate), self.assertRaises(ValueError):
                validate_record(record)

    def test_durable_pooled_mean_cannot_hide_failed_replay(self):
        for values in ((49, 50.001), (50.001, 49)):
            record = load_record(ROOT / "docs/performance.md")
            for index, mean in zip((1, 3), values):
                record["runs"][index]["stages"]["cpu frame"][1] = mean
            self.assertLess(sum(values) / 2, 50)
            with self.assertRaisesRegex(ValueError, "island exceeds"):
                validate_record(record)

    def test_durable_island_boundary(self):
        record = load_record(ROOT / "docs/performance.md")
        for index in (1, 3):
            record["runs"][index]["stages"]["cpu frame"][1] = 50.0
        validate_record(record)

    def fixture(self, root):
        out = root / "evidence"
        out.mkdir()
        identities = {}
        for name in ("cli", "bare", "diagnostic"):
            binary = out / (name + ".bin")
            binary.write_bytes(name.encode())
            identities[name] = {"sha256": digest(binary)}
        (out / "identity.json").write_text(json.dumps({
            "mode": "acceptance", "world_parts": False, "run_count": 8,
            "order": ORDER, "policy": "reserved-2026-11-17",
            "executables": identities, "inputs": {},
        }))
        golden = root / "games/demo/tests/golden"
        golden.mkdir(parents=True)
        for name in ("island-1200", "tour-720"):
            (golden / (name + ".ron")).write_text("exact dump")
        for pair, variants in enumerate(ORDER, 1):
            for index, variant in enumerate(variants, 1):
                run = out / f"pair-{pair}-{index}-{variant}"
                run.mkdir()
                ticks = 720 if variant == "gallery" else 1200
                mean = {"bare": 40, "full": 50, "gallery": 40}[variant]
                (run / "profile.txt").write_text(f"cpu frame {ticks + 1} {mean}\n")
                (run / f"state-{ticks:06}.ron").write_text("exact dump")
                (run / "run.txt").write_text(f"ticks: {ticks}\nresolution: 384x216\nadapter: llvmpipe\nstabilize: on\n")
                (run / "preflight.txt").write_text(
                    "poll: 1; time: 2026-11-17T14:12:00+00:00; policy: reserved-2026-11-17; passed: True\n"
                    "load (1/5/15): (8, 3, 3); fresh CPU busy: 10.00%; CPUs: 32\n"
                    "Background processes (ps lifetime CPU percentage):\n PID COMMAND %CPU\n 1 session 2\n")
        return out

    def test_complete_evidence_and_rejections(self):
        mutations = [
            ("pair-1-2-full/profile.txt", "cpu frame 1200 50\n"),
            ("pair-1-2-full/profile.txt", "cpu frame 1201 50.001\n"),
            ("pair-1-4-full/profile.txt", "cpu frame 1201 50.001\n"),
            ("pair-1-1-bare/profile.txt", "cpu frame 1201 34.999\n"),
            ("pair-1-2-full/state-001200.ron", "changed dump"),
            ("cli.bin", "changed binary"),
            ("pair-1-2-full/preflight.txt", "missing preflight"),
        ] + [(f"pair-2-{i}-gallery/profile.txt", "cpu frame 721 40.001\n") for i in range(1, 5)]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            out = self.fixture(root)
            validate(out, root)
            for name, content in mutations:
                path = out / name
                original = path.read_bytes()
                path.write_text(content)
                with self.subTest(name=name), self.assertRaises(ValueError):
                    validate(out, root)
                path.write_bytes(original)

            (out / "pair-1-2-full/profile.txt").write_text("cpu frame 1201 49\n")
            (out / "pair-1-4-full/profile.txt").write_text("cpu frame 1201 50.001\n")
            with self.assertRaisesRegex(ValueError, "island exceeds"):
                validate(out, root)


class BudgetTests(unittest.TestCase):
    def test_limits(self):
        check(50.0, 35, 40)
        for values, message in [
            ((50.001, 40, 30), "island exceeds"),
            ((39, 23.999, 30), "foliage exceeds"),
            ((39, 30, 40.001), "gallery exceeds"),
        ]:
            with self.subTest(values=values), self.assertRaisesRegex(ValueError, message):
                check(*values)

    def test_saved_round7_pairs_pass_individually(self):
        for forest, bare, galleries in [
            (48.623, 45.192, (37.493, 37.601)),
            (49.033, 45.663, (37.622, 37.744)),
        ]:
            for gallery in galleries:
                check(forest, bare, gallery)

    def test_passing_pooled_mean_cannot_hide_failed_replay(self):
        self.assertLess((49 + 50.001) / 2, 50)
        for means in [(49, 50.001), (50.001, 49)]:
            for mean in means:
                if mean > 50:
                    with self.assertRaisesRegex(ValueError, "island exceeds"):
                        check(mean, 40, 38)
                else:
                    check(mean, 40, 38)

    def test_recorded_pre_optimization_island_fails(self):
        # WP-0062 quiet measurements pinned in docs/performance.md. The old
        # guard accepted these despite the island missing its frame budget.
        with self.assertRaisesRegex(ValueError, "island exceeds"):
            check(53.385, 49.162, 34.476)

    def test_report_validation(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "profile.txt"
            path.write_text("cpu frame 1201 51.988 49.660\n", encoding="utf-8")
            self.assertEqual(mean_frame(path, 1201), 51.988)
            for text in ["", "cpu frame 1 50", "cpu frame 1201 nan", "cpu frame 1201 inf", "cpu frame 1201 0", "cpu frame 1201 -1"]:
                path.write_text(text, encoding="utf-8")
                with self.subTest(text=text), self.assertRaises(ValueError):
                    mean_frame(path, 1201)


if __name__ == "__main__":
    unittest.main()
