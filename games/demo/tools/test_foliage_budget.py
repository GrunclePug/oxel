"""The timing guard must reject island, overhead and gallery regressions."""
import tempfile
import unittest
from pathlib import Path

from check_foliage_budget import check, mean_frame


class BudgetTests(unittest.TestCase):
    def test_limits(self):
        check(40, 25, 40)
        for values, message in [
            ((40.001, 30, 30), "island exceeds"),
            ((39, 23.999, 30), "foliage exceeds"),
            ((39, 30, 40.001), "gallery exceeds"),
        ]:
            with self.subTest(values=values), self.assertRaisesRegex(ValueError, message):
                check(*values)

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
