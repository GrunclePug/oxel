import datetime
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from quiet_profile import permitted, preflight, WINDOW_START, WINDOW_END
from paired_island_profile import diagnostic_binary, plan, main
from guarded_rotation import main as rotation_main


class WindowPolicy(unittest.TestCase):
    def test_acceptance_rejects_diagnostic_flags_before_launch(self):
        for flag in ("--cpu-samples", "--world-parts", "--island-only"):
            with self.subTest(flag=flag), tempfile.TemporaryDirectory() as folder:
                out = Path(folder) / "runs"
                with patch("sys.argv", ["driver", "acceptance", flag, "--policy", "quiet",
                                        "--reservation", "reserved", "--out", str(out)]), \
                     patch("paired_island_profile.subprocess.run") as replay:
                    with self.assertRaises(SystemExit):
                        main()
                    replay.assert_not_called()
                    self.assertFalse(out.exists())

    def cooldown(self, samples, start=WINDOW_START):
        elapsed = [0]
        def sleep(seconds):
            elapsed[0] += seconds
        def sample():
            load, busy = samples[min(int(elapsed[0] / 30), len(samples) - 1)]
            return (start + datetime.timedelta(seconds=elapsed[0]),
                    (load, 20, 30), busy, 32, ["PID COMMAND %CPU", "1 background 2"])
        with tempfile.TemporaryDirectory() as folder, \
             patch("quiet_profile.time.monotonic", side_effect=lambda: elapsed[0]), \
             patch("quiet_profile.time.sleep", side_effect=sleep), \
             patch("quiet_profile.sample_host", side_effect=sample):
            out = Path(folder) / "preflight.txt"
            error = None
            try:
                preflight(out, "reserved-2026-11-17")
            except SystemExit as result:
                error = str(result)
            return elapsed[0], out.read_text(), error

    def test_load_decays_and_retains_every_poll(self):
        elapsed, report, error = self.cooldown([(18, 4), (12, 4), (8, 10)])
        self.assertIsNone(error)
        self.assertEqual(elapsed, 60)
        self.assertEqual(report.count("Background processes"), 3)
        self.assertIn("(18, 20, 30)", report)
        self.assertIn("(12, 20, 30)", report)
        self.assertIn("passed: True", report)

    def test_persistent_busy_load_waits_five_minutes(self):
        elapsed, report, error = self.cooldown([(18, 30)])
        self.assertEqual(elapsed, 300)
        self.assertEqual(report.count("Background processes"), 11)
        self.assertIn("CPU contention", error)

    def test_quiet_load_lag_is_not_contention(self):
        elapsed, report, error = self.cooldown([(18, 4)])
        self.assertEqual(elapsed, 300)
        self.assertEqual(report.count("passed: False"), 11)
        self.assertIn("no contention claim", error)

    def test_window_expires_during_cooldown(self):
        elapsed, report, error = self.cooldown(
            [(18, 4)], WINDOW_END - datetime.timedelta(seconds=45))
        self.assertEqual(elapsed, 45)
        self.assertEqual(report.count("Background processes"), 3)
        self.assertIn("reservation expired", error)

    def test_busy_cpu_blocks_even_after_load_decays(self):
        elapsed, report, error = self.cooldown([(18, 4), (8, 10.001)])
        self.assertEqual(elapsed, 30)
        self.assertIn("CPU contention", error)
        self.assertNotIn("passed: True", report)

    def test_reserved_boundaries(self):
        for load, busy, expected in [(8, 10, True), (8.001, 10, False),
                                     (8, 10.001, False)]:
            self.assertEqual(permitted("reserved-2026-11-17", (load, 99, 99), busy,
                                       32, WINDOW_START), expected)
        self.assertFalse(permitted("reserved-2026-11-17", (0, 0, 0), 0, 32, WINDOW_END))
        self.assertFalse(permitted("reserved-2026-11-17", (0, 0, 0), 0, 32,
                                   WINDOW_START - datetime.timedelta(seconds=1)))

    def test_default_not_relaxed(self):
        self.assertTrue(permitted("quiet", (8, 9, 9), 5, 32, WINDOW_START))
        self.assertFalse(permitted("quiet", (8, 0, 0), 5.001, 32, WINDOW_START))
        self.assertFalse(permitted("quiet", (8.001, 0, 0), 5, 32, WINDOW_START))

    def test_failed_sample_retains_evidence(self):
        with tempfile.TemporaryDirectory() as folder, \
             patch("quiet_profile.cpu", side_effect=[(100, 0), (200, 50)]), \
             patch("quiet_profile.time.sleep"), \
             patch("quiet_profile.os.getloadavg", return_value=(1, 2, 3)), \
             patch("quiet_profile.subprocess.check_output", return_value="PID COMMAND %CPU\n1 example 50\n"):
            out = Path(folder) / "preflight.txt"
            with self.assertRaises(SystemExit):
                preflight(out, "quiet")
            report = out.read_text()
            self.assertIn("50.00%", report)
            self.assertIn("(1, 2, 3)", report)
            self.assertIn("example", report)

    def test_declared_pairs(self):
        self.assertEqual(plan("routes"), [("bare", "full"), ("gallery", "gallery")])
        self.assertEqual(len(plan("components")), 5)
        self.assertEqual(plan("bodies"), [("full", "no-bodies")])
        self.assertTrue(all(a == "full" and b.startswith("no-") for a, b in plan("components")))

    def test_optimization_preserves_abab_executable_order(self):
        self.assertEqual(plan("optimization"), [("full", "full"), ("gallery", "gallery")])
        self.assertEqual(plan("optimization", True), [("full", "full")])
        binaries = {"baseline": "preserved-A", "diagnostic": "candidate-B"}
        self.assertEqual([diagnostic_binary(binaries, "optimization", i) for i in range(4)],
                         ["preserved-A", "candidate-B", "preserved-A", "candidate-B"])
        self.assertEqual(diagnostic_binary(binaries, "routes", 0), "candidate-B")

    def test_rejected_preflight_never_launches_replay(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            binary = root / "test-bin"
            binary.write_bytes(b"preserved executable")
            fixture = root / "crates/oxel-render/src/new.wgsl"
            fixture.parent.mkdir(parents=True)
            fixture.write_text("preserved source")
            with patch("sys.argv", ["driver", "routes", "--policy", "quiet",
                                    "--reservation", "reserved", "--out", str(root / "runs")]), \
                 patch("paired_island_profile.executable", return_value=binary), \
                 patch("paired_island_profile.ROOT", root), \
                 patch("paired_island_profile.DEMO", root / "games/demo"), \
                 patch("paired_island_profile.digest", return_value="hash"), \
                 patch("paired_island_profile.subprocess.check_output", side_effect=["head\n", b"diff"]), \
                 patch("paired_island_profile.preflight", side_effect=SystemExit("busy")), \
                 patch("paired_island_profile.subprocess.run") as replay:
                with self.assertRaises(SystemExit):
                    main()
                replay.assert_not_called()
                self.assertTrue((root / "runs/identity.json").is_file())
                self.assertEqual((root / "runs/inputs/crates/oxel-render/src/new.wgsl").read_text(), "preserved source")
                with self.assertRaises(FileExistsError):
                    main()

    def test_rejected_rotation_preflight_never_launches_report(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            binary = root / "test-bin"
            binary.write_bytes(b"preserved executable")
            with patch("sys.argv", ["rotation", "--policy", "quiet", "--reservation", "reserved",
                                    "--out", str(root / "runs")]), \
                 patch("guarded_rotation.executable", return_value=binary), \
                 patch("guarded_rotation.ROOT", root), \
                 patch("guarded_rotation.digest", return_value="hash"), \
                 patch("guarded_rotation.snapshot_inputs", return_value={}), \
                 patch("guarded_rotation.subprocess.check_output", return_value=b"diff"), \
                 patch("guarded_rotation.preflight", side_effect=SystemExit("busy")), \
                 patch("guarded_rotation.subprocess.run") as report:
                with self.assertRaises(SystemExit):
                    rotation_main()
                report.assert_not_called()
                self.assertTrue((root / "runs/identity.json").is_file())
                with self.assertRaises(FileExistsError):
                    rotation_main()


if __name__ == "__main__":
    unittest.main()
