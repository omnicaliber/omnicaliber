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
            self.assertEqual(
                read(root / "4/plan.json")["identity"], read(root / "4/identity.json")
            )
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

    def test_paired_revisions_and_shared_requests(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            plan = helper["glossary_plan"](
                [["campaign", 0, 2, True], ["campaign", 3, 5, True]],
                "development",
                "policy",
                0.8,
            )
            for target in plan["targets"]:
                target["candidate"] = {
                    "start": target["start"] + 5,
                    "end": target["end"] + 5,
                }
            plan["targets"] += [
                dict(t, revision="edit", trial="edited") for t in plan["targets"]
            ]
            folders = {}
            for side, shift, scores in [
                ("baseline", 0, [1, 0]),
                ("candidate", 5, [0, 1]),
            ]:
                folder = root / side
                folders[side] = folder
                folder.mkdir()
                decision = {
                    "artifact": "sample.txt",
                    "request_id": 1,
                    "targets": {
                        f"terminology_{i}": {
                            "start": shift + i * 3,
                            "end": shift + i * 3 + 2,
                        }
                        for i in range(2)
                    },
                    "answers": [
                        [f"terminology_{i}", score] for i, score in enumerate(scores)
                    ],
                }
                row = {
                    "case": "campaign",
                    "rule": helper["RULE"],
                    "round": 1,
                    "outcome": "failed",
                    "decisions": [decision],
                }
                entry = {
                    "context": {"request_id": 1},
                    "model": "test",
                    "attempt": 0,
                    "reported_usd": None,
                    "estimated_usd": 0.1,
                }
                ledger = {
                    "entries": [entry],
                    "estimated_usd": 0.1,
                    "reported_usd": None,
                    "unknown_charges": 1,
                    "cached_decisions": 0,
                    "trials": [row],
                }
                helper["write"](folder / "trials.json", ledger)
            report = helper["compare"](plan, 2, folders)
            self.assertEqual(report["counts"]["gain"], 1)
            self.assertEqual(report["counts"]["regression"], 1)
            self.assertEqual(report["counts"]["positives"], 8)
            self.assertEqual(report["unique"]["positives"], 2)
            self.assertIn("1/8 caught", helper["readable"](report))
            run = report["runs"]["candidate"]
            self.assertEqual(run["recall"], 1 / 8)
            self.assertEqual(run["accounting"]["estimated_usd"], 0.1)
            self.assertIsNone(run["accounting"]["reported_usd"])
            self.assertEqual(
                report["pairs"][0]["candidate"]["evidence"][0]["source"]["start"], 5
            )

    def test_conflicts_leave_other_answers_intact(self):
        plan = helper["glossary_plan"](
            [["a", i, i + 1, False] for i in range(3)], "dev", "policy", 0.8
        )
        plan["targets"].append(dict(plan["targets"][0], target="ambiguous"))
        decisions = [
            {
                "artifact": "sample.txt",
                "target": {"start": i, "end": i + 1},
                "answers": [["terminology", 1]],
            }
            for i in (0, 1, 1, 2, 3)
        ]
        row = {
            "case": "a",
            "rule": helper["RULE"],
            "round": 1,
            "outcome": "failed",
            "decisions": [None, *decisions],
        }
        errors = []
        result = helper["match"](plan, "baseline", 1, [row], False, errors)
        self.assertEqual(result[0, 1]["reason"], "ambiguous")
        self.assertEqual(result[1, 1]["reason"], "duplicate")
        self.assertEqual(result[2, 1]["actual"], "finding")
        self.assertEqual(len(errors), 2)

    def test_comment_judgments_require_explicit_inconclusive_evidence(self):
        labels = [{"file": "example.rs", "consistent-with-code": "incomplete"}]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            helper["write"](root / "labels.json", labels)
            plan = helper["comment_plan"](root / "labels.json", "development", 1)
            folders = {}
            for side, actual in [("baseline", "incomplete"), ("candidate", "failed")]:
                folder = root / side
                folders[side] = folder
                folder.mkdir()
                row = {
                    "file": "example.rs",
                    "rule": "consistent-with-code",
                    "actual": actual,
                }
                helper["write"](folder / "comment-calibration-comparison.json", [row])
            report = helper["compare"](plan, 1, folders, True)
            self.assertEqual(report["counts"]["regression"], 1)
            self.assertEqual(report["counts"]["candidate_unresolved"], 1)
            self.assertIsNone(report["runs"]["baseline"]["recall"])

    def test_ledger_retries_and_missing_links(self):
        entry = {
            "context": {"request_id": 7},
            "attempt": 0,
            "estimated_usd": 1,
            "reported_usd": 0.5,
        }
        ledger = {"entries": [entry, dict(entry, attempt=1, reported_usd=None)]}
        rows = [{"decisions": [{"request_id": 7}]}]
        errors = []
        summary = helper["accounting_summary"](ledger, errors, rows)
        self.assertEqual(summary["requests"], 1)
        self.assertEqual(summary["estimated_usd"], 2)
        self.assertIsNone(summary["reported_usd"])
        self.assertEqual(summary["reported_subtotal_usd"], 0.5)
        self.assertFalse(errors)
        summary = helper["accounting_summary"]({"entries": []}, errors, rows)
        self.assertIsNone(summary["reported_usd"])
        self.assertTrue(errors)

    def test_cached_comment_replay_warns_without_charging_again(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            helper["write"](folder / "comment-calibration-comparison.json", [])
            ledger = {"entries": [], "cached_decisions": 8}
            helper["write"](folder / "comment-calibration-accounting.json", ledger)
            _, run = helper["load_run"](folder, True)
            self.assertEqual(run["accounting"]["reported_usd"], 0)
            self.assertIn("Cached judgments", run["warnings"][0])
            self.assertFalse(run["errors"])

    def test_retry_without_original_attempt_preserves_only_subtotal(self):
        retry = {
            "context": {"request_id": 7},
            "attempt": 1,
            "estimated_usd": 1,
            "reported_usd": 0.01,
        }
        errors = []
        summary = helper["accounting_summary"]({"entries": [retry]}, errors, [])
        self.assertEqual(summary["unknown_charges"], 1)
        self.assertEqual(summary["reported_subtotal_usd"], 0.01)
        self.assertIsNone(summary["reported_usd"])
        self.assertIsNone(summary["estimated_usd"])
        self.assertEqual(errors, [["missing ledger attempts", 1]])

    def test_diff_keeps_healthy_side_on_truncated_input(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "runs"
            data = read(SKILL / "example.json")
            data["development"] = {"a": [["Rule.", True]]}
            helper["prepare"](data, root, 2, 0.8)
            base = root / "development"
            decision = {
                "artifact": "sample.txt",
                "target": {"start": 0, "end": 5},
                "answers": [["terminology", 1]],
            }
            row = {
                "rule": helper["RULE"],
                "case": "a",
                "round": 1,
                "outcome": "violation",
                "decisions": [decision],
            }
            helper["write"](base / "1/trials.json", [row])
            (base / "2/trials.json").write_text("[")
            argv = [
                "compare.py",
                "diff",
                str(base / "plan.json"),
                str(base / "1"),
                str(base / "2"),
                "--rounds",
                "1",
            ]
            out = io.StringIO()
            with (
                patch("sys.argv", argv),
                patch("sys.stdout", out),
                self.assertRaises(SystemExit) as exc,
            ):
                helper["main"]()
            self.assertEqual(exc.exception.code, 2)
            report = json.loads(out.getvalue())
            self.assertEqual(report["counts"]["baseline_caught"], 1)
            self.assertTrue(report["runs"]["candidate"]["errors"])
            self.assertEqual(report["pairs"][0]["candidate"]["reason"], "missing trial")


class PreparationTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.output = self.root / "runs"
        self.labels = self.root / "labels.json"
        self.policy = self.root / "policy.json"
        self.rule = "consistent-with-code"
        helper["write"](self.policy, {"rules": {"comment-policy/" + self.rule: {}}})
        self.rows = [
            {"file": "a.rs", self.rule: "incomplete"},
            {"file": "b.rs", self.rule: "clean"},
        ]
        helper["write"](self.labels, self.rows)
        self.mapping = {}
        for name in ("a.rs", "b.rs"):
            (self.root / name).write_text("// " + name)
            self.mapping[name] = {
                "case": "size",
                "revision": name,
                "targets": ["claim"],
                "split": "development",
            }

    def prepare(self):
        helper["prepare_comments"](
            self.labels, self.policy, self.output, None, self.mapping, "test"
        )

    def test_comment_revisions_and_missing_answer(self):
        self.prepare()
        plan = read(self.output / "development/plan.json")
        self.assertEqual(plan["targets"][0]["questions"], ["sufficient", "violation"])
        self.assertEqual(plan["policy"]["configuration"], read(self.policy))
        folders = {}
        for side, outcomes in (
            ("baseline", ["incomplete", "finding"]),
            ("candidate", ["failed", "clean"]),
        ):
            folder = self.output / side
            folders[side] = folder
            folder.mkdir()
            helper["write"](
                folder / "comment-calibration-accounting.json", {"entries": []}
            )
            helper["write"](
                folder / "comment-calibration-comparison.json",
                [
                    {"file": row["file"], "rule": self.rule, "actual": actual}
                    for row, actual in zip(self.rows, outcomes, strict=False)
                ],
            )
        plan["comment_round"] = 2
        report = helper["compare"](plan, 1, folders, True)
        self.assertEqual(report["counts"]["gain"], 1)
        self.assertEqual(report["counts"]["regression"], 1)
        self.assertEqual(report["pairs"][0]["candidate"]["reason"], "failed")
        self.assertEqual(report["runs"]["baseline"]["precision"], 0)
        self.assertIsNone(report["runs"]["candidate"]["precision"])
        self.assertIn("precision unknown", helper["readable"](report))
        self.assertEqual(report["pairs"][1]["target"], "claim")
        with self.assertRaisesRegex(ValueError, "Categorical"):
            helper["tune"](plan, self.root, 1, {}, False)

    def test_missing_label_for_enabled_rule(self):
        policy = read(self.policy)
        policy["rules"]["comment-policy/what-not-why"] = {}
        helper["write"](self.policy, policy)
        with self.assertRaisesRegex(ValueError, "labels"):
            self.prepare()
        self.assertFalse(self.output.exists())

    def test_reject_before_writing(self):
        for change in ({"split": "heldout"}, {"revision": "a.rs"}, {"targets": []}):
            with (
                patch.dict(self.mapping["b.rs"], change),
                self.assertRaises(ValueError),
            ):
                self.prepare()
        helper["write"](self.labels, self.rows * 2)
        with self.assertRaisesRegex(ValueError, "unique"):
            self.prepare()
        helper["write"](self.labels, self.rows)
        (self.root / "a.rs").unlink()
        with self.assertRaises(FileNotFoundError):
            self.prepare()
        self.assertFalse(self.output.exists())
        self.labels.write_text('{"a":1,"a":2}')
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            helper["read_input"](self.labels)

    def test_glossary_mapping_and_replay(self):
        data = {
            "glossary": "Use rule.",
            "model": "test",
            "prompt": "v1",
            "development": {"a": [["Café.", False]]},
            "heldout": {"b": [["Test.", True]]},
            "mapping": {
                "a": {"case": "intro", "revision": "edited", "targets": ["term"]},
                "b": {"case": "guide", "revision": "new", "targets": ["term"]},
            },
        }
        with (
            patch.dict(data["mapping"]["b"], case="intro"),
            self.assertRaises(ValueError),
        ):
            helper["prepare"](data, self.output, 2, 0.8)
        helper["prepare"](data, self.output, 2, 0.8)
        root = self.output / "development"
        folders = {"baseline": root / "1", "candidate": root / "2"}
        for folder in folders.values():
            helper["write"](
                folder / "trials.json",
                [
                    {
                        "case": "a",
                        "rule": helper["RULE"],
                        "round": 1,
                        "outcome": "clean",
                        "decisions": [
                            {
                                "artifact": "sample.txt",
                                "target": {"start": 0, "end": 6},
                                "answers": [["terminology", 0.1]],
                            }
                        ],
                    }
                ],
            )
        report = helper["compare"](read(root / "plan.json"), 1, folders)
        pair = report["pairs"][0]
        self.assertEqual(
            (pair["case"], pair["revision"], pair["target"]),
            ("intro", "edited", "term"),
        )
        self.assertEqual(pair["candidate"]["actual"], "clean")
        plan = read(root / "2/plan.json")
        self.assertEqual(plan["identity"], read(root / "2/identity.json"))
        self.assertEqual(plan["identity"]["grouping"], 2)
        settings = {
            "cutoffs": [0.8],
            "limits": {"min_recall": 0, "max_false_alarms": 0, "max_unresolved": 0},
        }
        replay = helper["tune"](plan, root / "2", 1, settings, False)
        self.assertFalse(replay["run"]["errors"])
        self.assertEqual(replay["configured"]["targets"][0]["actual"], "clean")


class OfflineTuning(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.plan = helper["glossary_plan"](
            [["a", 0, 1, True], ["a", 2, 3, False]], "development", "policy", 0.8
        )
        self.plan["identity"] = {
            "prompt": "v1",
            "model": "m",
            "grouping": 2,
            "evidence": "a",
        }
        helper["write"](self.root / "identity.json", self.plan["identity"])
        self.decision: dict = {
            "artifact": "sample.txt",
            "request_id": 1,
            "targets": {
                "terminology_1": {"start": 0, "end": 1},
                "terminology_2": {"start": 2, "end": 3},
            },
            "answers": [["terminology_1", 0.6], ["terminology_2", 0.5]],
        }
        self.row: dict = {
            "rule": helper["RULE"],
            "case": "a",
            "round": 1,
            "outcome": "clean",
            "decisions": [self.decision],
        }
        self.settings = {
            "limits": {"min_recall": 1, "max_false_alarms": 0, "max_unresolved": 0},
            "cutoffs": [0.8, 0.5, 0.6],
        }

    def run_tuning(self, frozen=None):
        helper["write"](
            self.root / "trials.json",
            {
                "trials": [self.row],
                "entries": [
                    {
                        "context": {"request_id": 1},
                        "attempt": 0,
                        "reported_usd": 0.03,
                        "model": "m",
                    }
                ],
            },
        )
        with patch("socket.socket") as socket, patch("subprocess.Popen") as process:
            result = helper["tune"](
                self.plan, self.root, 1, frozen or self.settings, frozen is not None
            )
            socket.assert_not_called()
            process.assert_not_called()
        return result

    def test_batch_and_frozen_choice(self):
        report = self.run_tuning()
        self.assertEqual(report["choice"], 0.6)
        self.assertEqual(report["configured"]["targets"][0]["stage"], "threshold")
        self.assertEqual(report["results"][1]["failed"], ["max_false_alarms"])
        self.assertIsNone(report["configured"]["precision"])
        self.assertEqual(report["results"][1]["precision"], 0.5)
        self.assertEqual(report["run"]["accounting"]["reported_usd"], 0.03)
        self.assertIsNone(report["fallback_usd"])
        self.plan["split"] = "heldout"
        with self.assertRaisesRegex(ValueError, "related cases"):
            self.run_tuning(report)
        for t in self.plan["targets"]:
            t["case"] = "b"
            t["replay"] = {"trial": "a"}
        self.plan["identity"]["evidence"] = "b"
        helper["write"](self.root / "identity.json", self.plan["identity"])
        with self.assertRaisesRegex(ValueError, "distinct held-out trials"):
            self.run_tuning(report)
        for t in self.plan["targets"]:
            del t["replay"]
        self.row["case"] = "b"
        self.decision["answers"][1][1] = 0.61
        heldout = self.run_tuning(report)
        self.assertIsNone(heldout["choice"])
        self.assertEqual([r["cutoff"] for r in heldout["results"]], [0.6])

    def test_unknown_and_filtered_miss_keep_sibling(self):
        self.decision["answers"].pop(0)
        self.row["outcome"] = "failed"
        report = self.run_tuning()
        self.assertIsNone(report["choice"])
        self.assertEqual(report["configured"]["recall"], 0)
        self.assertEqual(report["configured"]["targets"][0]["stage"], "unknown")
        for stage in (
            "selection",
            "discovery",
            "extraction",
            "budget",
            "provider",
            "context",
        ):
            self.plan["targets"][0]["trace"] = {"1": {stage: "saved trace"}}
            first, second = self.run_tuning()["configured"]["targets"]
            self.assertEqual(first["stage"], stage)
            self.assertEqual(second["actual"], "clean")
        self.plan["targets"][0]["expected"] = "clean"
        self.assertIsNone(self.run_tuning()["configured"]["recall"])

    def test_reject_stale_or_unreproducible(self):
        self.row["outcome"] = "violation"
        with self.assertRaisesRegex(ValueError, "reproduce"):
            self.run_tuning()
        for key in self.plan["identity"]:
            with (
                patch.dict(self.plan["identity"], {key: "changed"}),
                self.assertRaisesRegex(ValueError, "fresh"),
            ):
                self.run_tuning()

    def test_sufficiency_precedes_violation(self):
        self.plan["targets"] = [
            dict(
                self.plan["targets"][0],
                rule="comment",
                question="violation",
                sufficiency=0.9,
                clean_max=0.1,
            )
        ]
        self.row.update(rule="comment", outcome="abstained")
        self.decision.update(
            target={"start": 0, "end": 1},
            answers=[["sufficient", 0.89], ["violation", 0.8]],
        )
        self.assertEqual(
            self.run_tuning()["configured"]["targets"][0]["stage"], "sufficiency"
        )
        self.decision["answers"][0][1] = 0.9
        self.row["outcome"] = "violation"
        self.assertEqual(self.run_tuning()["choice"], 0.8)
        self.decision["answers"].pop(0)
        self.row["outcome"] = "failed"
        self.assertIsNone(self.run_tuning()["choice"])

    def test_document_boundary_and_model_rejection(self):
        rule = "omnicaliber/unslop-decision-model"
        self.plan["targets"] = [
            dict(
                self.plan["targets"][0],
                rule=rule,
                question="goal_as_object",
                max_per_1000_words=2,
            )
        ]
        self.row.update(rule=rule)
        self.decision.update(
            target={"start": 0, "end": 1, "words": 500},
            answers=[["goal_as_object", 0.8]],
        )
        report = self.run_tuning()
        self.assertIsNone(report["choice"])
        self.assertEqual(
            report["configured"]["targets"][0]["stage"], "document frequency"
        )
        self.decision["answers"][0][1] = 0
        self.assertEqual(
            self.run_tuning()["configured"]["targets"][0]["stage"], "model judgment"
        )

    def test_freeze_request_settings(self):
        report = self.run_tuning()
        self.plan["split"] = "heldout"
        self.plan["identity"]["deployment"] = "other"
        helper["write"](self.root / "identity.json", self.plan["identity"])
        with self.assertRaisesRegex(ValueError, "policy and model"):
            self.run_tuning(report)
        del self.plan["identity"]["deployment"]
        helper["write"](self.root / "identity.json", self.plan["identity"])
        language = {"threshold": 0.8, "batch_size": 2, "context_radius": 1}
        helper["write"](
            self.root / "policy.json",
            {"rules": {helper["RULE"]: {"options": {"language": language}}}},
        )
        with self.assertRaisesRegex(ValueError, "policy and model"):
            self.run_tuning(report)

    def test_reject_implicit_detector_threshold(self):
        rule = "omnicaliber/unslop-decision-model"
        item = {
            "rule": rule,
            "question": "puffery",
            "case": "a",
            "cutoff": 0.8,
            "max_per_1000_words": 1.5,
        }
        config = {"rules": {rule: {"options": {"detectors": {"puffery": {}}}}}}
        with self.assertRaisesRegex(ValueError, "explicit threshold"):
            helper["reporting_policy"]([item], config, self.plan["identity"])


sensitivity = runpy.run_path(str(SKILL / "scripts/sensitivity.py"))


class SensitivityTests(unittest.TestCase):
    def setUp(self):
        data = read(SKILL / "example.json")
        copy = [row[:] for row in data["heldout"]["external"]]
        copy[2][0] = copy[2][0].replace("a timestamp", "a date")
        data["heldout"]["date"] = copy
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "runs"
            helper["prepare"](data, root, 4, 0.45)
            split = root / "heldout"
            self.plan = read(split / "plan.json")
            self.sources = {c["name"]: c for c in read(split / "1/suite.json")["cases"]}
        self.plan["targets"][10]["evidence"] = [[0, 4]]
        self.study: dict = {
            "rounds": 2,
            "retries": 1,
            "attempt_micros": 20,
            "model": "fixture",
            "prompts": {"terminology": "Misuse?"},
            "radius": 0,
            "contains": "library",
            "edits": [[6, 14], [6, 10]],
        }

    def prepare_requests(self):
        self.preview = sensitivity["schedule"](self.plan, self.study, self.sources)
        self.rows: list[dict] = []
        for key, req in self.preview["requests"].items():
            answers = []
            for slot, (task, i) in enumerate(
                zip(req["payload"]["tasks"], req["batch"], strict=True)
            ):
                score = 0.9 if self.plan["targets"][i]["expected"] == "finding" else 0.1
                answers.append(
                    {
                        "slot": slot,
                        "score": score,
                        **{k: task[k] for k in ("question", "start", "end")},
                    }
                )
            self.rows.append(
                {
                    "id": key,
                    "sample": key,
                    "cached": False,
                    "attempts": [1, 2],
                    "answers": answers,
                }
            )

    def report(self):
        return sensitivity["compare_runs"](
            self.plan, self.study, self.preview, self.rows
        )

    def test_mapped_revisions_use_their_own_trial_text(self):
        targets = self.plan["targets"][:2]
        sources = {}
        for item, trial, text in zip(targets, ("a", "b"), ("AA.", "BB."), strict=True):
            item.update(
                case="a", trial=trial, revision=trial, target="claim", start=0, end=3
            )
            sources[trial] = {"path": item["artifact"], "text": text}
        preview = sensitivity["schedule"](
            {**self.plan, "targets": targets}, {**self.study, "edits": []}, sources
        )
        for request in preview["requests"].values():
            payload = request["payload"]
            expected = ("AA.", "BB.")[request["batch"][0]]
            self.assertEqual(payload["context"], expected)
            self.assertEqual(payload["tasks"][0]["candidate"], expected)

    def test_rotations_edits_filter_and_window(self):
        self.prepare_requests()
        self.assertEqual(self.preview["max_micros"], len(self.rows) * 40)
        report = self.report()
        self.assertFalse(report["errors"])
        self.assertEqual(report["distinct_targets"], 15)
        self.assertTrue(
            all(e["passed"] for e in report["edits"] if e["mode"] != "filter")
        )
        pairs = {
            p["mode"]: p
            for p in report["pairs"]
            if p["index"] == 10 and p["round"] == 1
        }
        self.assertEqual(pairs["window"]["after"]["outside"], [[0, 4]])
        self.assertEqual(pairs["filter"]["after"]["status"], "excluded")
        self.assertEqual(report["summaries"]["filter"]["recall"], 0.5)
        self.assertTrue(
            any(
                p["membership_changed"] and p["after"]["status"] == "finding"
                for p in report["pairs"]
                if p["mode"] == "filter"
            )
        )
        self.assertEqual(
            {
                pairs[m]["after"]["slot"]
                for m in ("four", "rotate1", "rotate2", "rotate3")
            },
            set(range(4)),
        )
        self.assertFalse(pairs["rotate1"]["membership_changed"])
        self.assertEqual(report["summaries"]["four"]["accounting"]["charge_micros"], 24)

    def test_grouping_shift_and_ordinary_repeat_variation(self):
        compare = sensitivity["score_shift"]
        stable = compare([0.78, 0.72], [0.23, 0.22])
        self.assertEqual(stable["deltas"], [-0.55, -0.5])
        self.assertEqual(stable["largest_repeat_spread"], 0.06)
        self.assertTrue(stable["beyond_spread"])
        self.assertFalse(compare([0.15, 0.65], [0.25, 0.23])["beyond_spread"])
        self.assertFalse(compare([0.1, 0.2], [0.2, 0.3])["beyond_spread"])
        for scores in ([None, 0.2], ["defer", 0.2], [0.1]):
            self.assertIsNone(compare(scores, [0.2] * len(scores)))

    def test_stable_reversal_without_required_evidence(self):
        self.prepare_requests()
        for row in self.rows:
            req = self.preview["requests"][row["id"]]
            if req["mode"] == "window" and req["batch"] == [10]:
                row["answers"][0]["score"] = 0
        report = self.report()
        self.assertFalse(report["errors"])
        reversals = [
            p
            for p in report["pairs"]
            if p["mode"] == "window" and p["change"] == "newly_missed"
        ]
        self.assertEqual(len(reversals), 2)
        self.assertTrue(all(p["insufficient"] for p in reversals))

    def test_stale_sample_and_missing_answers_are_not_verdict_changes(self):
        self.prepare_requests()
        for row in list(self.rows):
            req = self.preview["requests"][row["id"]]
            if req["mode"] == "single" and req["batch"] == [1] and req["round"] == 1:
                self.rows.append(row | {"id": "stale"})
            if req["mode"] == "four" and req["batch"][0] == 0 and req["round"] == 2:
                row["answers"].pop(1)
        report = self.report()
        self.assertTrue(report["errors"])
        for mode in ("single", "four"):
            self.assertEqual(report["summaries"][mode]["recall"], 0.75)
        summary = report["summaries"]["four"]
        self.assertEqual(summary["unresolved_positive_pairs"], 2)
        self.assertNotIn("recovered", summary)
        self.assertNotIn("newly_missed", summary)

    def test_variation_and_assignment_failures(self):
        self.prepare_requests()
        for row in self.rows:
            req = self.preview["requests"][row["id"]]
            if req["mode"] == "four" and req["batch"][0] == 0:
                if req["round"] == 1:
                    row["answers"][1]["score"] = 0
                else:
                    row["answers"][0]["score"] = 1
                    row["answers"][2]["score"] = "defer"
            if req["mode"] == "single" and req["batch"] == [1] and req["round"] == 2:
                row["answers"][0]["score"] = 0
        report = self.report()
        summary = report["summaries"]["four"]
        for field in ("newly_missed", "recovered", "false_alarms", "incomplete"):
            self.assertEqual(summary[field], 1)
        self.assertTrue(
            any(p["insufficient"] and p["control_changed"] for p in report["pairs"])
        )
        self.rows[0]["cached"] = True
        self.rows[1]["attempts"] = [None]
        self.rows[2]["sample"] = self.rows[3]["sample"]
        self.rows.pop()
        report = self.report()
        self.assertIsNone(report["summaries"]["single"]["accounting"]["charge_micros"])
        self.assertEqual(report["summaries"]["single"]["missing"], 3)
        self.assertTrue(report["errors"])

    def test_group_questions_and_keep_valid_sibling(self):
        item = self.plan["targets"][1]
        self.plan["targets"] = [
            item,
            item | {"question": "other"},
            item | {"question": "third"},
        ]
        self.study["prompts"].update(other="Other?", third="Third?")
        self.study.pop("edits")
        self.prepare_requests()
        self.assertEqual(
            set(self.preview["controls"]), {"single", "questions", "filter", "window"}
        )
        row = next(r for r in self.rows if len(r["answers"]) == 3)
        row["answers"][0]["question"] = "third"
        row["answers"][1]["end"] += 1
        report = self.report()
        self.assertEqual(report["summaries"]["questions"]["caught"], 4)
        self.assertEqual(report["summaries"]["questions"]["missing"], 2)
        self.assertEqual(report["distinct_targets"], 1)
        self.study["model"] = "changed"
        new = sensitivity["schedule"](self.plan, self.study, self.sources)
        self.assertTrue(new["requests"].keys().isdisjoint(self.preview["requests"]))


class PromptReplayTests(unittest.TestCase):
    """Replay the writing question example with synthetic categorical reports."""

    def setUp(self):
        self.development = {
            "rationale.rs": "clean",
            "external-claim.rs": "clean",
            "restatement.rs": "finding",
        }
        self.original = {
            "rationale.rs": "incomplete",
            "external-claim.rs": "incomplete",
            "restatement.rs": "finding",
        }

    def compare_round(self, labels, baseline, candidate, split="development", number=1):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "labels.json"
            rule = "what-not-why"
            helper["write"](path, [{"file": k, rule: v} for k, v in labels.items()])
            folders = {}
            for side, answers in (("baseline", baseline), ("candidate", candidate)):
                folder = folders[side] = root / side
                folder.mkdir()
                helper["write"](
                    folder / "comment-calibration-comparison.json",
                    [
                        {"file": k, "rule": rule, "actual": v}
                        for k, v in answers.items()
                    ],
                )
                helper["write"](
                    folder / "comment-calibration-accounting.json",
                    {"entries": [], "cached_decisions": 0},
                )
            argv = [
                "compare.py",
                "diff",
                str(path),
                str(folders["baseline"]),
                str(folders["candidate"]),
                "--comments",
                split,
                "--round",
                str(number),
            ]
            out = io.StringIO()
            with patch("sys.argv", argv), patch("sys.stdout", out):
                if labels.keys() - baseline.keys() or labels.keys() - candidate.keys():
                    with self.assertRaises(SystemExit) as error:
                        helper["main"]()
                    self.assertEqual(error.exception.code, 2)
                else:
                    helper["main"]()
            report = json.loads(out.getvalue())
            self.assertEqual(report["split"], split)
            self.assertEqual(report["rounds"], 1)
            self.assertEqual({p["round"] for p in report["pairs"]}, {number})
            self.assertIn(
                f"Split {split}, rounds [{number}]", helper["readable"](report)
            )
            for run in report["runs"].values():
                self.assertFalse(run["errors"])
            return report["pairs"]

    def qualifies(self, rounds, repairs):
        return len(rounds) == 2 and all(
            {p["round"] for p in pairs} == {number}
            and all(
                pair["baseline"]["reason"] is None
                and pair["candidate"]["reason"] is None
                and pair["candidate"]["actual"] == pair["expected"]
                for pair in pairs
            )
            and (
                not repairs
                or {p["case"] for p in pairs if "gain" in p["flags"]} == repairs
            )
            for number, pairs in enumerate(rounds, 1)
        )

    def test_reserved_regressions_despite_equal_totals(self):
        rounds = [
            self.compare_round(
                self.development, self.original, self.development, number=n
            )
            for n in (1, 2)
        ]
        self.assertTrue(self.qualifies(rounds, {"rationale.rs", "external-claim.rs"}))
        reserved = {"queue.rs": "clean", "tag.rs": "finding"}
        swapped = {"queue.rs": "finding", "tag.rs": "clean"}
        verification = [
            self.compare_round(reserved, reserved, swapped, "heldout", n)
            for n in (1, 2)
        ]
        self.assertFalse(self.qualifies(verification, set()))
        for explanation, narration in verification:
            self.assertIn("candidate_false_alarm", explanation["flags"])
            self.assertIn("regression", explanation["flags"])
            self.assertIn("regression", narration["flags"])

    def test_tie_variation_and_missing_control(self):
        labels = self.development
        repairs = {"rationale.rs", "external-claim.rs"}
        gain = self.compare_round(labels, self.original, labels)
        tie = self.compare_round(labels, labels, labels, number=2)
        self.assertFalse(self.qualifies([gain, gain], repairs))
        self.assertFalse(
            self.qualifies([self.compare_round(labels, labels, labels), tie], repairs)
        )
        self.assertFalse(self.qualifies([gain, tie], repairs))
        partial = labels.copy()
        del partial["restatement.rs"]
        missing = self.compare_round(labels, self.original, partial, number=2)
        self.assertIn("candidate_unresolved", missing[-1]["flags"])
        self.assertFalse(self.qualifies([gain, missing], repairs))

    def test_missing_baseline_is_not_a_correction(self):
        control = {"restatement.rs": "finding"}
        pairs = self.compare_round(self.development, control, self.development)
        self.assertEqual(pairs[0]["baseline"]["reason"], "missing trial")
        self.assertFalse(any("gain" in p["flags"] for p in pairs))
        repairs = {"rationale.rs", "external-claim.rs"}
        second = self.compare_round(
            self.development, control, self.development, number=2
        )
        self.assertFalse(self.qualifies([pairs, second], repairs))
        self.assertFalse(self.qualifies([pairs, second], set()))
