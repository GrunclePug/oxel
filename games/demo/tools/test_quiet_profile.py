import datetime
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from quiet_profile import RESERVATIONS, ISLAND_PROFILE_POLICY, permitted, preflight, WINDOW_START
from paired_island_profile import diagnostic_binary, plan, main, run_timed_replay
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

    def cooldown(self, policy, samples, start=None):
        if start is None:
            start = RESERVATIONS[policy][0]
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
                preflight(out, policy)
            except SystemExit as result:
                error = str(result)
            return elapsed[0], out.read_text(), error

    def test_load_decays_and_retains_every_poll(self):
        for policy in RESERVATIONS:
            with self.subTest(policy=policy):
                elapsed, report, error = self.cooldown(policy, [(18, 4), (12, 4), (8, 10)])
                self.assertIsNone(error)
                self.assertEqual(elapsed, 60)
                self.assertEqual(report.count("1 background 2"), 3)
                self.assertIn("(18, 20, 30)", report)
                self.assertIn("(12, 20, 30)", report)
                self.assertIn("passed: True", report)

    def test_persistent_busy_load_waits_five_minutes(self):
        for policy in RESERVATIONS:
            with self.subTest(policy=policy):
                elapsed, report, error = self.cooldown(policy, [(18, 30)])
                self.assertEqual(elapsed, 300)
                self.assertEqual(report.count("Background processes"), 11)
                self.assertIn("CPU contention", error)

    def test_quiet_load_lag_is_not_contention(self):
        for policy in RESERVATIONS:
            with self.subTest(policy=policy):
                elapsed, report, error = self.cooldown(policy, [(18, 4)])
                self.assertEqual(elapsed, 300)
                self.assertEqual(report.count("passed: False"), 11)
                self.assertIn("no contention claim", error)

    def test_window_expires_during_cooldown(self):
        for policy, (_, end) in RESERVATIONS.items():
            with self.subTest(policy=policy):
                elapsed, report, error = self.cooldown(
                    policy, [(18, 4)], end - datetime.timedelta(seconds=45))
                self.assertEqual(elapsed, 45)
                self.assertEqual(report.count("Background processes"), 3)
                self.assertIn("reservation expired", error)

    def test_busy_cpu_blocks_even_after_load_decays(self):
        for policy in RESERVATIONS:
            with self.subTest(policy=policy):
                elapsed, report, error = self.cooldown(policy, [(18, 4), (8, 10.001)])
                self.assertEqual(elapsed, 30)
                self.assertIn("CPU contention", error)
                self.assertNotIn("passed: True", report)

    def test_replay_cannot_start_at_expiry(self):
        end = RESERVATIONS[ISLAND_PROFILE_POLICY][1]
        with tempfile.TemporaryDirectory() as folder, \
             patch("paired_island_profile.preflight") as preflight_mock, \
             patch("paired_island_profile.datetime.datetime") as clock, \
             patch("paired_island_profile.subprocess.run") as replay:
            clock.now.return_value = end
            run = Path(folder)
            with self.assertRaisesRegex(SystemExit, "before replay launch"):
                run_timed_replay(run, ISLAND_PROFILE_POLICY, ["replay"], {})
            preflight_mock.assert_called_once_with(run / "preflight.txt", ISLAND_PROFILE_POLICY)
            replay.assert_not_called()

    def test_in_progress_replay_uses_remaining_reservation_as_timeout(self):
        end = RESERVATIONS[ISLAND_PROFILE_POLICY][1]
        with tempfile.TemporaryDirectory() as folder, \
             patch("paired_island_profile.preflight"), \
             patch("paired_island_profile.datetime.datetime") as clock, \
             patch("paired_island_profile.subprocess.run",
                   side_effect=subprocess.TimeoutExpired(["replay"], 15)) as replay:
            clock.now.return_value = end - datetime.timedelta(seconds=15)
            with self.assertRaisesRegex(SystemExit, "incomplete replay retained"):
                run_timed_replay(Path(folder), ISLAND_PROFILE_POLICY, ["replay"], {})
            self.assertEqual(replay.call_args.kwargs["timeout"], 15)

    def test_reserved_boundaries(self):
        self.assertEqual(tuple(bound.isoformat() for bound in RESERVATIONS[ISLAND_PROFILE_POLICY]),
                         ("2026-11-19T03:45:00-07:00", "2026-11-19T07:30:00-07:00"))
        for policy, (start, end) in RESERVATIONS.items():
            with self.subTest(policy=policy):
                for load, busy, expected in [(8, 10, True), (8.001, 10, False),
                                             (8, 10.001, False)]:
                    self.assertEqual(permitted(policy, (load, 99, 99), busy, 32, start), expected)
                self.assertFalse(permitted(policy, (0, 0, 0), 0, 32, end))
                self.assertFalse(permitted(policy, (0, 0, 0), 0, 32,
                                           start - datetime.timedelta(seconds=1)))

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

    def test_water_pairs_record_the_variant_and_enable_world_timestamps(self):
        def replay(command, *, env, **kwargs):
            run = Path(env["OXEL_PROFILE_OUT"])
            variant = env["OXEL_PROFILE_COMPONENT"]
            self.assertEqual(env["OXEL_PROFILE_WORLD"], "1")
            self.assertEqual(command[3], ("island_profile" if variant == "full"
                                          else "island_profile_components"))
            self.assertEqual(json.loads((run / "variant.json").read_text()),
                             {"variant": variant, "world_parts": True})
            (run / "frames.csv").write_text("tick\n0\n")
            variants.append(variant)

        variants = []
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            binary = root / "test-bin"
            binary.write_bytes(b"preserved executable")
            with patch("sys.argv", ["driver", "water", "--policy", "quiet",
                                    "--reservation", "reserved", "--out", str(root / "runs")]), \
                 patch("paired_island_profile.executable", return_value=binary), \
                 patch("paired_island_profile.ROOT", root), \
                 patch("paired_island_profile.snapshot_inputs", return_value={}), \
                 patch("paired_island_profile.subprocess.check_output", side_effect=["head\n", b"diff"]), \
                 patch("paired_island_profile.preflight") as preflight, \
                 patch("paired_island_profile.summarize", return_value="header\nsummary\n"), \
                 patch("paired_island_profile.subprocess.run", side_effect=replay):
                main()
                self.assertEqual(preflight.call_count, 4)
        self.assertEqual(variants, ["full", "no-water", "full", "no-water"])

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
