"""The timing guard must reject overhead and gallery regressions independently."""
import tempfile
import unittest
from pathlib import Path

from check_foliage_budget import check, mean_frame


class BudgetTests(unittest.TestCase):
    def test_limits(self):
        check(65, 50, 40)
        for values in [(65.001, 50, 30), (60, 50, 40.001)]:
            with self.subTest(values=values), self.assertRaises(ValueError):
                check(*values)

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
