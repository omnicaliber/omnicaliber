"""Original-source diagnostics use the shared Rust fixtures."""

import json
import unittest
from dataclasses import asdict
from pathlib import Path

from omnicaliber import Document, _native

CASES = json.loads(
    (
        Path(__file__).resolve().parents[2] / "tests/fixtures/source-locations.json"
    ).read_text()
)


class SourceLocationTests(unittest.TestCase):
    def test_shared_locations(self):
        for case in CASES["valid"]:
            with self.subTest(name=case["name"]):
                document = Document(case["source"])
                expected = {
                    key: value
                    for key, value in case.items()
                    if key not in ("name", "source")
                }
                for _ in range(3):
                    self.assertEqual(
                        asdict(document.location(case["start"], case["end"])), expected
                    )
                    self.assertEqual(
                        document.source_text(case["start"], case["end"]),
                        case["source_text"],
                    )

    def test_invalid_ranges_and_integer_overflow(self):
        for case in CASES["invalid"] + [
            {"source": "abc", "start": start, "end": end}
            for start, end in [(-1, 0), (0, -1), (2**100, 2**100), (0, 2**100)]
        ]:
            for snapshot in (
                Document(case["source"]),
                _native.Snapshot(case["source"]),
            ):
                for operation in (snapshot.location, snapshot.source_text):
                    with self.subTest(case=case), self.assertRaises(ValueError):
                        operation(case["start"], case["end"])
