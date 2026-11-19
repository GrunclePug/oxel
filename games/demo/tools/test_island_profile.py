import unittest

from summarize_island_profile import STAGES, section, summarize


class RouteReport(unittest.TestCase):
    def test_boundaries(self):
        for tick, name in [(0, "cold"), (1, "idle"), (9, "idle"),
                           (10, "outbound-sprint"), (479, "outbound-sprint"),
                           (480, "outbound-walk"), (510, "turn"),
                           (570, "return"), (1200, "return")]:
            self.assertEqual(section(tick), name)

    def test_incomplete_replay_rejected(self):
        with self.assertRaises(ValueError):
            summarize([{"tick": "0"}])

    def test_cold_frame_and_route_are_separate(self):
        rows = [dict(tick=str(t), **{s: str(t) for s in STAGES}) for t in range(1201)]
        result = summarize(rows)
        self.assertIn("cold,1,frame_ms,0.000000,0.000000,0.000000", result)
        self.assertIn("outbound-walk,30,frame_ms,494.500000,508.000000,509.000000", result)
        self.assertIn("all,1201,frame_ms,600.000000,1140.000000,1200.000000", result)

    def test_optional_world_parts(self):
        parts = ("coverage_ms", "ground_ms", "models_ms", "bodies_ms", "water_ms")
        rows = [dict(tick=str(t), **{s: "1" for s in STAGES + parts}) for t in range(1201)]
        result = summarize(rows)
        for stage in parts:
            self.assertIn(f"all,1201,{stage},1.000000,1.000000,1.000000", result)

    def test_outbound_sprint_reports_scene_copies_and_water_pass_independently(self):
        parts = ("coverage_ms", "ground_ms", "models_ms", "bodies_ms", "water_ms")
        rows = [dict(tick=str(t), scene_copy_ms="0.5", water_pass_ms=str(t),
                     **{s: "1" for s in STAGES + parts}) for t in range(1201)]
        result = summarize(rows)
        self.assertIn("outbound-sprint,470,scene_copy_ms,0.500000,0.500000,0.500000", result)
        self.assertIn("outbound-sprint,470,water_pass_ms,244.500000,456.000000,479.000000", result)


if __name__ == "__main__":
    unittest.main()
