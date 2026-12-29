"""Exercise the offline glossary calibration helper."""

import io
import json
import runpy
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SKILL = Path(__file__).resolve().parents[2] / "skills/omnicaliber-calibrate"
helper = runpy.run_path(str(SKILL / "scripts/compare.py"))
summarize = helper["summarize"]


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


class CalibrationTests(unittest.TestCase):
    def test_pairs_keep_the_same_documents(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / "runs"
            data = read(SKILL / "example.json")
            data["development"] = {"test": [["Café.", False], ["Rule.", True]]}
            helper["prepare"](data, folder, 4, 0.8)
            root = folder / "development"
            self.assertEqual(read(root / "1/suite.json"), read(root / "4/suite.json"))
            self.assertEqual(read(root / "labels.json")[1], ["test", 7, 12, True])
            for size in (1, 4):
                policy = read(root / str(size) / "policy.json")
                options = policy["rules"][helper["RULE"]]["options"]
                self.assertEqual(options["language"]["batch_size"], size)

    def test_rejects_unlabeled_or_reused_documents(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / "runs"
            data = read(SKILL / "example.json")
            data["development"]["library"] = [["Same document.", True]]
            with self.assertRaisesRegex(ValueError, "distinct"):
                helper["prepare"](data, folder, 2, 0.8)
            data["development"] = {"renamed": data["heldout"]["library"]}
            with self.assertRaisesRegex(ValueError, "repeats development text"):
                helper["prepare"](data, folder, 2, 0.8)
            data["development"] = {"sample": [["Unknown.", None]]}
            with self.assertRaisesRegex(ValueError, "boolean"):
                helper["prepare"](data, folder, 2, 0.8)

    def test_interruption_preserves_completed_size(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / "runs"
            data = read(SKILL / "example.json")
            data["development"] = {"a": [["Rule.", True]]}
            helper["prepare"](data, folder, 2, 0.8)
            root = folder / "development"
            row = {
                "rule": helper["RULE"],
                "round": 1,
                "case": "a",
                "outcome": "violation",
                "decisions": [
                    {
                        "artifact": "sample.txt",
                        "target": {"start": 0, "end": 5},
                        "answers": [["terminology", 0.9]],
                    }
                ],
            }
            (root / "1/trials.json").write_text(json.dumps([row]))
            argv = ["compare.py", "score", str(root), "1", "0.8"]
            for content in (None, "", "[", "[]"):
                if content is not None:
                    (root / "2/trials.json").write_text(content)
                out = io.StringIO()
                with (
                    self.subTest(content=content),
                    patch("sys.argv", argv),
                    patch("sys.stdout", out),
                ):
                    if content == "[]":
                        helper["main"]()
                    else:
                        with self.assertRaises(SystemExit) as error:
                            helper["main"]()
                        self.assertEqual(error.exception.code, 1)
                    report = json.loads(out.getvalue())
                    self.assertEqual(report["1"][0]["counts"]["caught"], 1)
                    self.assertEqual(report["2"][0]["counts"]["unresolved"], 1)
                    self.assertEqual(
                        "2" in report.get("input_errors", {}), content != "[]"
                    )

    def test_partial_batch_missing_round_and_singleton(self):
        labels = [["a", 0, 2, True], ["a", 3, 5, True], ["a", 6, 8, False]]
        row = {
            "rule": helper["RULE"],
            "round": 1,
            "case": "a",
            "outcome": "failed",
            "decisions": [
                {
                    "artifact": "sample.txt",
                    "target": {"start": 6, "end": 8},
                    "answers": [["terminology", 0.9]],
                },
                {
                    "artifact": "sample.txt",
                    "target": None,
                    "targets": {"terminology_1": {"start": 3, "end": 5}},
                    "answers": [["terminology_1", 0.8]],
                },
            ],
        }
        report = summarize([row], labels, 2, 0.8)
        self.assertEqual(report["recall"], 0.25)
        self.assertEqual(
            report["counts"],
            {
                "caught": 1,
                "false_alarm": 1,
                "unresolved": 4,
                "correct_silence": 0,
                "miss": 0,
            },
        )
        self.assertEqual(report["outcomes"], {"failed": 1, "missing": 1})
        self.assertEqual(summarize([row], labels, 1, 0.85)["counts"]["miss"], 1)
        with self.assertRaisesRegex(ValueError, "duplicate"):
            summarize([row, row], labels, 1, 0.8)
        with self.assertRaisesRegex(ValueError, "Unmatched"):
            summarize([row], labels[:2], 1, 0.8)
