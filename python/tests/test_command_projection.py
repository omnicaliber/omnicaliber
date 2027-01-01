"""Check the runbook example with a cache shared across source snapshots."""

import importlib.util
import unittest
from pathlib import Path

from omnicaliber_worker import Document, DocumentRule

PATH = Path(__file__).resolve().parents[2] / "examples/plugins/commands.py"
SPEC = importlib.util.spec_from_file_location("commands", PATH)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("missing commands example")
commands = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(commands)


class CommandProjectionTests(unittest.TestCase):
    def test_cache_reuses_analysis_but_never_source_offsets(self):
        cache = {}
        statuses = []

        def exchange(call):
            key = call["source"], call["revision"]
            if call["action"] == "put":
                cache[key] = call["value"]
                result = {"status": "stored"}
            elif key in cache:
                result = {"status": "hit", "value": cache[key]}
            else:
                result = {"status": "miss"}
            statuses.append(result["status"])
            return {"id": call["id"], "result": result}

        def run(source, spelling):
            doc = Document({"source": source, "cache_enabled": True}, exchange)
            result = DocumentRule(commands.check).result(doc, {})
            (finding,) = result["findings"]
            offset = source.encode().index(spelling.encode())
            self.assertEqual(
                finding["location"]["span"],
                {"start": offset, "end": offset + len(spelling.encode())},
            )
            self.assertNotIn("fix", finding)
            return result

        cold = run(r'run: "\ud83d\ude80 \"hi\" --force"', "--force")
        warm = run("é\r\n" + r'run: "🚀 \"hi\" --fo\u0072ce"', r"--fo\u0072ce")
        self.assertEqual(statuses, ["miss", "stored", "hit"])
        self.assertEqual(cold["findings"][0]["message"], warm["findings"][0]["message"])
        cache[next(iter(cache))] = "-1"
        invalid = run(r'run: "🚀 \"hi\" --force"', "--force")
        self.assertIn("Invalid cached", invalid["errors"][0])

    def test_matches_after_each_source_line_ending(self):
        for ending in ("\r", "\r\n", "\n"):
            source = f'run: "ok"{ending}run: "--force"'
            result = DocumentRule(commands.check).result(
                Document({"source": source}), {}
            )
            self.assertEqual(result["targets_examined"], 2)
            (finding,) = result["findings"]
            self.assertEqual(finding["location"]["span"]["start"], source.index("--"))

        source = '# A\rrun: "--force"'
        result = DocumentRule(commands.check).result(Document({"source": source}), {})
        self.assertEqual(result["findings"][0]["location"]["kind"], "source")

    def test_cache_limit_does_not_truncate_the_scan(self):
        calls = []

        def exchange(call):
            calls.append(call["id"])
            status = "miss" if call["action"] == "get" else "stored"
            return {"id": call["id"], "result": {"status": status}}

        source = 'run: "ok"\n' * 1024 + 'run: "--force"'
        doc = Document({"source": source, "cache_enabled": True}, exchange)
        result = DocumentRule(commands.check).result(doc, {})
        self.assertLessEqual(len(calls), 1024)
        self.assertEqual(result["targets_examined"], 1025)
        self.assertEqual(len(result["findings"]), 1)

    def test_unmapped_and_stale_commands_fail(self):
        with self.assertRaisesRegex(ValueError, "Missing"):
            commands.locate('"x"--force"', "x--force", 1)
        with self.assertRaisesRegex(ValueError, "Stale"):
            commands.locate('"x--force"', "y--force", 1)

    def test_incomplete_projection_preserves_independent_results(self):
        for source in ['run: "unfinished', r'run: "\ud800"']:
            doc = Document({"source": source + '\nrun: "--force"'})
            result = DocumentRule(commands.check).result(doc, {})
            self.assertIn("Command 1", result["errors"][0])
            self.assertEqual(len(result["findings"]), 1)
            self.assertEqual(result["findings"][0]["location"]["kind"], "source")
