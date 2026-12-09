"""All native rule languages share exact scalar comparison cases."""

import json
import unittest
from pathlib import Path

from omnicaliber import compare_dates, compare_decimal

CASES = json.loads(
    (
        Path(__file__).resolve().parents[2] / "tests/fixtures/scalar-comparisons.json"
    ).read_text()
)
COMPARE = {"decimal": compare_decimal, "date": compare_dates}


class ScalarComparisonTests(unittest.TestCase):
    def test_ordering_without_float_rounding(self):
        for case in CASES["valid"]:
            with self.subTest(case=case):
                self.assertEqual(
                    COMPARE[case["kind"]](case["left"], case["right"]),
                    case["ordering"],
                )

    def test_invalid_either_operand_and_oversized_decimal(self):
        for case in CASES["invalid"]:
            compare = COMPARE[case["kind"]]
            valid = "1" if case["kind"] == "decimal" else "2027-01-15"
            for left, right in [(case["value"], valid), (valid, case["value"])]:
                with (
                    self.subTest(left=left, right=right),
                    self.assertRaises(ValueError),
                ):
                    compare(left, right)
        with self.assertRaises(ValueError):
            compare_decimal("1" * 4097, "1")
