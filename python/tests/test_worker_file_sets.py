"""Rules that collect facts from sets of files, then compare them."""

import unittest

from omnicaliber_worker import FileSetRule, Incomplete, Worker

COLLECT = {
    "protocol": 2,
    "request": 1,
    "operation": "collect",
    "export": "rule",
    "options": {},
    "root": "/project",
    "set": "usages",
    "path": "docs/é.md",
    "source": "---\nname: x\n---\né flag",
    "prose": {"text": "é flag", "words": 2},
    "front_matter": {
        "fields": {"name": "x"},
        "locations": [
            {"pointer": "", "value": {"start": 4, "end": 11}},
            {
                "pointer": "/name",
                "key": {"start": 4, "end": 8},
                "value": {"start": 10, "end": 11},
            },
        ],
    },
}

COMPARE = {
    "protocol": 2,
    "request": 2,
    "operation": "compare",
    "export": "rule",
    "options": {"minimum": 1},
    "root": "/project",
    "sets": {
        "usages": {
            "complete": False,
            "files": [
                {"path": "a.ts", "status": "collected", "facts": ["x", "y"]},
                {
                    "path": "b.ts",
                    "status": "failed",
                    "reason": "unreadable",
                    "facts": [],
                },
            ],
        },
        "registry": {"complete": True, "files": []},
    },
}


def nothing(_given, _options):
    return None


def respond(request, collect=nothing, compare=nothing):
    worker = Worker("team", "1.0.0", {"rule": FileSetRule(collect, compare)})
    (response,) = worker.respond(request)
    return response


class FileSetTests(unittest.TestCase):
    def test_markdown_image_fact(self):
        tree = [
            {"kind": "document", "span": {"start": 0, "end": 7}},
            {
                "kind": "image",
                "parent": 0,
                "span": {"start": 0, "end": 7},
                "link_kind": "inline",
                "destination": "b",
            },
        ]

        def collect(member, _options):
            node = member.markdown_tree[1]
            yield member.source_fact(node.start, node.end, node.destination)

        request = dict(COLLECT, source="![a](b)", markdown_tree=tree)
        (fact,) = respond(request, collect)["result"]["facts"]
        self.assertEqual(fact["value"], "b")
        self.assertEqual(fact["location"]["span"], tree[1]["span"])

    def test_stage_declarations_and_subjects(self):
        def compare(sets, _options):
            sets.declare_dependencies({"catalog": "r7"})
            sets.report_subjects(
                ["moto", "redis"], dependencies={"moto": {"pin": None}, "redis": {}}
            )
            yield sets["usages"].files[0].finding("pin", subject="moto")

        collected = respond(
            COLLECT, collect=lambda member, _: member.declare_dependencies({})
        )
        self.assertEqual(collected["result"]["dependencies"], {"values": {}})
        result = respond(COMPARE, compare=compare)["result"]
        self.assertEqual(result["subjects"], ["moto", "redis"])
        self.assertEqual(
            result["subject_dependencies"],
            {"moto": {"values": {"pin": None}}, "redis": {"values": {}}},
        )
        self.assertEqual(result["findings"][0]["subject"], "moto")
        self.assertEqual(result["dependencies"]["values"], {"catalog": "r7"})

    def test_counts_belong_to_comparison(self):
        collected = respond(COLLECT, collect=lambda member, _: member.report_targets(1))
        self.assertIn("CollectedSets.report_targets", collected["result"]["errors"][0])
        compared = respond(COMPARE, compare=lambda sets, _: sets.report_targets(0))
        self.assertEqual(compared["result"]["targets_examined"], 0)

    def test_comparison_names_only_examined_files(self):
        def compare(sets, _options):
            member = sets["usages"].files[0]
            sets.report_targets(1, files=[member, member])

        result = respond(COMPARE, compare=compare)["result"]
        self.assertEqual(result["targets_examined"], 1)
        self.assertEqual(result["examined_files"], ["a.ts"])

    def test_reference_fact_keeps_byte_offsets_without_source(self):
        span = {"start": 3, "end": 11}
        id_span = {"start": 5, "end": 10}
        request = {k: v for k, v in COLLECT.items() if k != "source"}
        request["references"] = {
            "origin": {"project": "p", "revision": "r", "path": "docs/é.md"},
            "matches": [
                {
                    "span": span,
                    "reference_type": "skill",
                    "spelling": "./a.txt,",
                    "id": "a.txt",
                    "id_span": id_span,
                    "resolution": {"kind": "missing", "reason": "p:a.txt"},
                }
            ],
        }

        def collect(member, _options):
            (match,) = member.references["matches"]
            yield member.reference_fact(match, match["spelling"])
            yield member.reference_fact(match, match["id"], span=match["id_span"])
            with self.assertRaises(ValueError):
                member.reference_fact(match, "bad", span={"start": 0, "end": 6})

        self.assertEqual(
            respond(request, collect)["result"]["facts"],
            [
                {"value": "./a.txt,", "location": {"kind": "source", "span": span}},
                {"value": "a.txt", "location": {"kind": "source", "span": id_span}},
            ],
        )

    def test_data_facts_without_source(self):
        key = {"start": 1, "end": 4}
        value = {"start": 5, "end": 6}
        data = {
            "value": {"a": 1},
            "locations": [
                {"pointer": ""},
                {"pointer": "/a", "key": key, "value": value},
            ],
        }
        request = {
            k: v for k, v in COLLECT.items() if k not in ("source", "front_matter")
        }

        def collect(member, _options):
            self.assertEqual(member.data, {"a": 1})
            yield member.key_fact("/a", "key")
            yield member.field_fact("/a", "value")
            yield member.field_fact("", "root")

        self.assertEqual(
            respond({**request, "data": data}, collect)["result"]["facts"],
            [
                {"value": "key", "location": {"kind": "source", "span": key}},
                {"value": "value", "location": {"kind": "source", "span": value}},
                {"value": "root"},
            ],
        )

    def test_a_member_gives_located_facts(self):
        seen = []

        def collect(member, _options):
            seen.append((member.set, member.name))
            yield member.source_fact(18, 22, "source")
            yield member.prose_fact(2, 6, "prose")
            yield member.field_fact("/name", "field")
            yield member.file_fact([None])

        def at(kind, start, end):
            return {"kind": kind, "span": {"start": start, "end": end}}

        result = respond(COLLECT, collect)["result"]
        self.assertEqual(seen, [("usages", "é.md")])
        self.assertEqual(
            result,
            {
                "facts": [
                    {"value": "source", "location": at("source", 19, 23)},
                    {"value": "prose", "location": at("prose", 3, 7)},
                    {"value": "field", "location": at("source", 10, 11)},
                    {"value": [None]},
                ],
                "errors": [],
            },
        )

    def test_facts_before_an_error_are_kept(self):
        def incomplete(member, _options):
            yield member.file_fact(1)
            yield Incomplete("unparsed")

        def failed(member, _options):
            yield member.file_fact(1)
            raise ValueError("unparsed")

        for collect, error in (
            (incomplete, "unparsed"),
            (failed, "ValueError: unparsed"),
        ):
            with self.subTest(error):
                self.assertEqual(
                    respond(COLLECT, collect)["result"],
                    {"facts": [{"value": 1}], "errors": [error]},
                )

    def test_findings_name_facts_and_files_of_the_request(self):
        def compare(sets, options):
            self.assertEqual(options, {"minimum": 1})
            self.assertEqual(list(sets), ["usages", "registry"])
            self.assertTrue(sets["registry"].complete)
            first, second = sets["usages"].facts
            failed = sets["usages"].files[1]
            self.assertEqual(failed.reason, "unreadable")
            yield second.finding(
                f"unlike {first.value}",
                related=[first, failed],
                requires_complete=["registry"],
            )
            yield failed.finding("whole file", code="missing")
            yield "not a finding"

        def fact(index):
            return {"kind": "fact", "set": "usages", "path": "a.ts", "index": index}

        whole = {"kind": "file", "path": "b.ts"}
        result = respond(COMPARE, compare=compare)["result"]
        self.assertEqual(
            result["findings"],
            [
                {
                    "primary": fact(1),
                    "message": "unlike x",
                    "related": [fact(0), whole],
                    "requires_complete": ["registry"],
                },
                {"primary": whole, "message": "whole file", "code": "missing"},
            ],
        )
        self.assertEqual(len(result["errors"]), 1)
        self.assertIn("SetFinding or Incomplete, not str", result["errors"][0])

    def test_steps_that_return_nothing_find_nothing(self):
        self.assertEqual(respond(COLLECT)["result"], {"facts": [], "errors": []})
        self.assertEqual(respond(COMPARE)["result"], {"findings": [], "errors": []})

    def test_other_operations_are_an_error(self):
        request = {**COMPARE, "operation": "check-inputs@1", "inputs": {}}
        self.assertIn("collect and compare", respond(request)["error"])


class ReplacementTests(unittest.TestCase):
    def test_replacements(self):
        from omnicaliber_worker import CollectedSets, SetFinding
        from omnicaliber_worker.file_sets import validate_replacements

        def check(*facts, complete=True):
            files = [{"path": "index.md", "facts": facts}]
            records = CollectedSets({"index": {"complete": complete, "files": files}})
            return list(validate_replacements(records["index"]))

        self.assertEqual(check(["a", "b"], ["b", "c"], ["c", None]), [])
        (missing,) = check(["a", "b"])
        self.assertIsInstance(missing, SetFinding)
        self.assertEqual(
            missing.primary,
            {"kind": "fact", "set": "index", "path": "index.md", "index": 0},
        )
        self.assertEqual(missing.requires_complete, ("index",))
        first, second = check(["a", "b"], ["b", "c"], ["c", "b"])
        self.assertIsInstance(first, SetFinding)
        self.assertIsInstance(second, SetFinding)
        self.assertEqual([first.primary["index"], second.primary["index"]], [1, 2])
        failure, cycle = check(["a", "b"], ["c", "c"], complete=False)
        self.assertIsInstance(failure, Incomplete)
        self.assertIsInstance(cycle, SetFinding)
        self.assertEqual(cycle.requires_complete, ())
        self.assertIsInstance(check(["a", "b"], ["b"])[0], Incomplete)
        (duplicate,) = check(["a", "a"], ["a", None])
        self.assertIsInstance(duplicate, SetFinding)
        self.assertIn("Duplicate", duplicate.message)


if __name__ == "__main__":
    unittest.main()
