"""Rules over one document, and one process that answers many requests."""

import ast
import io
import json
import subprocess
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

import msgpack
from omnicaliber_worker import Document, DocumentRule, Edit, Fix, InputRule, Worker

PYTHON = Path(__file__).resolve().parents[1]


def request(number, checks, **inputs):
    return {
        "protocol": 2,
        "request": number,
        "operation": "check",
        "root": "/project",
        "checks": [{"export": name, "options": {}} for name in checks],
        **inputs,
    }


def run(worker, messages):
    """Run a worker over its own pipes, as the host does."""
    script = f"import sys; sys.path.insert(0, {str(PYTHON)!r})\n{worker}"
    return subprocess.run(
        [sys.executable, "-c", script], input=messages, capture_output=True, timeout=30
    )


def serve(worker, *requests):
    lines = "".join(json.dumps(value) + "\n" for value in requests)
    result = run(worker, lines.encode())
    result.check_returncode()
    responses = [json.loads(line) for line in result.stdout.splitlines()]
    return responses, result.stderr.decode()


def frame(value):
    body = msgpack.packb(value)
    return len(body).to_bytes(4, "big") + body


def unframe(data):
    stream = io.BytesIO(data)
    while prefix := stream.read(4):
        yield msgpack.unpackb(stream.read(int.from_bytes(prefix, "big")))


class DocumentTests(unittest.TestCase):
    def test_markdown_destination(self):
        source = "🐝[a]\n\n[a]: b"
        tree = [
            {"kind": "document", "span": {"start": 0, "end": 15}},
            {
                "kind": "link",
                "parent": 0,
                "span": {"start": 4, "end": 7},
                "link_kind": "shortcut",
                "destination": "b",
                "definition_span": {"start": 9, "end": 15},
            },
        ]
        node = Document({"source": source, "markdown_tree": tree}).markdown_tree[1]
        self.assertEqual((node.link_kind, node.destination), ("shortcut", "b"))
        self.assertEqual(node.definition_span, (6, 12))

    def test_markdown_tree(self):
        root = {"kind": "document", "span": {"start": 0, "end": 7}}
        text = {"kind": "text", "parent": 0, "span": {"start": 4, "end": 7}}
        document = Document({"source": "🐝bad", "markdown_tree": [root, text]})
        node = document.markdown_tree[1]
        self.assertEqual(document.source[node.start : node.end], "bad")
        self.assertEqual(
            document.source_finding(node.start, node.end, "bad").location["span"],
            text["span"],
        )
        self.assertIs(document.markdown_tree, document.markdown_tree)
        with self.assertRaises(ValueError):
            _ = Document({"source": ""}).markdown_tree
        for nodes in (
            [],
            [text],
            [root, dict(text, parent=1)],
            [root, dict(text, span={"start": 1, "end": 7})],
        ):
            with self.assertRaises(ValueError):
                _ = Document({"source": "🐝bad", "markdown_tree": nodes}).markdown_tree

    def test_comment_spans(self):
        source = "😀 /** x */ y"
        inputs = {
            "supported": True,
            "errors": ["parse error"],
            "spans": [
                {
                    "span": {"start": 5, "end": 13},
                    "documentation": True,
                    "context": {"start": 14, "end": 15},
                    "context_complete": False,
                }
            ],
        }
        document = Document(request(1, ["rule"], source=source, comment_spans=inputs))
        spans = document.comment_spans
        if spans is None:
            self.fail("expected supported comment extraction")
        (comment,) = spans
        self.assertEqual(source[comment.start : comment.end], "/** x */")
        self.assertTrue(comment.documentation)
        self.assertEqual(comment.context, (11, 12))
        self.assertFalse(comment.context_complete)
        self.assertEqual(document.comment_errors, ("parse error",))
        for supported, expected in [(False, None), (True, ())]:
            empty = {"supported": supported, "errors": [], "spans": []}
            self.assertEqual(
                Document({"source": "", "comment_spans": empty}).comment_spans, expected
            )
        with self.assertRaisesRegex(ValueError, "comment_spans"):
            _ = Document({"source": ""}).comment_spans

    def test_ast_span_slices_original_source(self):
        for newline in ("\n", "\r", "\r\n"):
            for prefix, argument in (("x = ", "42"), ("café = '😀'; ", "'é😀'")):
                call = f"show({newline}    {argument}{newline})"
                source = f"# header{newline}{prefix}{call}"
                document = Document({"source": source})
                tree = ast.parse(source)
                for node in ast.walk(tree):
                    if isinstance(node, (ast.expr, ast.stmt)):
                        with self.subTest(source=source, node=node):
                            start, end = document.ast_span(node)
                            self.assertEqual(
                                source[start:end], ast.get_source_segment(source, node)
                            )
                            if isinstance(node, ast.Call):
                                self.assertEqual(source[start:end], call)
                                finding = document.source_finding(start, end, "call")
                                span = finding.location["span"]
                                self.assertEqual(
                                    source.encode()[span["start"] : span["end"]],
                                    call.encode(),
                                )

    def test_ast_span_line_boundaries(self):
        source = "x = 'a\u2028b'\r\ny\r\n"
        document = Document({"source": source})
        node = ast.parse(source).body[1]
        self.assertEqual(document.ast_span(node), (source.index("y"), len(source) - 2))
        node.lineno = node.end_lineno = 3
        node.col_offset = node.end_col_offset = 0
        self.assertEqual(document.ast_span(node), (len(source), len(source)))

    def test_invalid_ast_locations(self):
        for source in ("abc\r\nx", "é😀\r\nx"):
            document = Document({"source": source})
            with self.assertRaises(ValueError):
                document.ast_span(ast.parse(""))
            for field, values in {
                "lineno": [None, False, 0, 3, 2],
                "end_lineno": [None, 1.0, 0, 3],
                "col_offset": [None, True, -1, 7],
                "end_col_offset": [None, -1, 7],
            }.items():
                for value in values:
                    with self.subTest(source=source, field=field, value=value):
                        node = ast.parse("ab").body[0]
                        setattr(node, field, value)
                        with self.assertRaises(ValueError):
                            document.ast_span(node)

        document = Document({"source": "é😀"})
        for start, end in ((1, 6), (0, 3), (4, 6), (0, 5), (6, 2)):
            node = ast.parse("ab").body[0]
            node.col_offset, node.end_col_offset = start, end
            with self.assertRaises(ValueError):
                document.ast_span(node)

    def test_data_is_ordered_and_copied(self):
        key = {"start": 1, "end": 4}
        value = {"start": 5, "end": 6}
        data = {
            "value": {"a": None, "z": 1},
            "locations": [
                {"pointer": ""},
                {"pointer": "/z", "key": key, "value": value},
                {"pointer": "/a"},
            ],
        }
        document = Document(request(1, [], data=data))
        copy = document.data
        if not isinstance(copy, dict):
            self.fail("expected a mapping")
        self.assertEqual(list(copy), ["z", "a"])
        copy.clear()
        self.assertEqual(document.data, data["value"])
        self.assertEqual(document.key_finding("/z", "key").location["span"], key)
        self.assertEqual(document.field_finding("/z", "value").location["span"], value)
        self.assertIsNone(
            Document(
                request(1, [], data={"value": None, "locations": [{"pointer": ""}]})
            ).data
        )

    def test_path_is_resolved_against_the_root(self):
        document = Document(request(1, [], path="skills/a/SKILL.md"))
        self.assertEqual(document.name, "SKILL.md")
        self.assertEqual(document.file, Path("/project/skills/a/SKILL.md"))
        outside = Document(request(1, [], path="/other/notes.md"))
        self.assertEqual(outside.file, Path("/other/notes.md"))

    def test_standard_input_has_no_path(self):
        document = Document(request(1, []))
        self.assertIsNone(document.path)
        self.assertIsNone(document.name)
        self.assertIsNone(document.file)

    def test_text_that_the_manifest_does_not_require_is_an_error(self):
        document = Document(request(1, [], source="text"))
        with self.assertRaisesRegex(ValueError, "must list 'prose'"):
            document.prose_finding(0, 1, "message")

    def test_findings_use_byte_spans_of_the_text_that_they_name(self):
        prose = {"text": "é TODO", "words": 2}
        document = Document(request(1, [], source="**é** TODO", prose=prose))
        self.assertEqual(
            document.prose_finding(2, 6, "prose").encode(),
            {
                "location": {"kind": "prose", "span": {"start": 3, "end": 7}},
                "message": "prose",
            },
        )
        self.assertEqual(
            document.source_finding(6, 10, "source").encode()["location"],
            {"kind": "source", "span": {"start": 7, "end": 11}},
        )

    def test_a_file_finding_can_insert_source(self):
        document = Document(request(1, [], source="é"))
        fix = Fix("safe", (Edit(1, 1, "\n"),))
        self.assertEqual(
            document.file_finding("add a newline", fix).encode(),
            {
                "location": {"kind": "file"},
                "message": "add a newline",
                "fix": {
                    "safety": "safe",
                    "edits": [{"span": {"start": 2, "end": 2}, "replacement": "\n"}],
                },
            },
        )

    def test_front_matter_keeps_source_order_and_is_a_copy(self):
        # The host sorts the keys of `fields`, and the locations give the order.
        locations = ["/z", "/a", "/a/y~1", "/a/b", "/a/b/0"]
        front_matter = {
            "fields": {"a": {"b": [1], "y/": None}, "z": "last"},
            "locations": [{"pointer": pointer} for pointer in locations],
        }
        document = Document(request(1, [], front_matter=front_matter))
        fields = document.front_matter or {}
        self.assertEqual(fields, front_matter["fields"])
        self.assertEqual(list(fields), ["z", "a"])
        self.assertEqual(list(fields["a"]), ["y/", "b"])
        fields["a"]["b"].append(2)
        self.assertEqual(document.front_matter, front_matter["fields"])

    def test_missing_front_matter_differs_from_empty(self):
        for fields in (None, {}):
            front_matter = {"fields": fields, "locations": []}
            document = Document(request(1, [], front_matter=front_matter))
            self.assertEqual(document.front_matter, fields)
        with self.assertRaisesRegex(ValueError, "must list 'front_matter'"):
            _ = Document(request(1, [])).front_matter

    def test_a_field_finding_covers_the_value_or_the_nearest_key(self):
        # ---\ntags: [[a]]\n---
        key, value = {"start": 4, "end": 8}, {"start": 12, "end": 13}
        front_matter = {
            "fields": {"tags": [["a"]]},
            "locations": [
                {"pointer": "/tags", "key": key},
                {"pointer": "/tags/0"},
                {"pointer": "/tags/0/0", "value": value},
            ],
        }
        document = Document(request(1, [], front_matter=front_matter))
        for pointer, span in (
            ("/tags", key),
            ("/tags/0", key),
            ("/tags/0/0", value),
        ):
            self.assertEqual(
                document.field_finding(pointer, "message").encode()["location"],
                {"kind": "source", "span": span},
            )
        for pointer in ("", "/name", "/tags/1"):
            with self.assertRaisesRegex(ValueError, "no field"):
                document.field_finding(pointer, "message")
        with self.assertRaisesRegex(ValueError, "must list 'source'"):
            document.field_finding("/tags", "message", Fix("safe", (Edit(0, 1, ""),)))

    def test_a_fix_can_replace_a_value(self):
        source = "\ufeff---\né: '😀 b'\nn:\n---\n"
        # The host counts bytes, and the range counts characters.
        front_matter = {
            "fields": {"é": "😀 b", "n": None},
            "locations": [
                {
                    "pointer": "/é",
                    "key": {"start": 7, "end": 9},
                    "value": {"start": 11, "end": 19},
                },
                {"pointer": "/n", "key": {"start": 20, "end": 21}},
            ],
        }
        document = Document(request(1, [], source=source, front_matter=front_matter))
        start, end = document.field_range("/é") or (0, 0)
        self.assertEqual(source[start:end], "'😀 b'")
        self.assertIsNone(document.field_range("/n"))
        fix = Fix("safe", (Edit(start, end, "c"),))
        encoded = document.field_finding("/é", "message", fix).encode()
        self.assertEqual(
            encoded["fix"]["edits"][0]["span"], encoded["location"]["span"]
        )

    def test_empty_text_has_no_span(self):
        document = Document(request(1, [], source=""))
        with self.assertRaises(ValueError):
            document.source_finding(0, 0, "message")
        location = document.file_finding("empty").encode()["location"]
        self.assertEqual(location, {"kind": "file"})


class RespondTests(unittest.TestCase):
    def test_partial_results_share_indexes_and_keep_findings_after_a_bad_count(self):
        indexes = []

        def check(document, _options):
            yield document.source_finding(0, 1, "keep")
            indexes.append(document._located_source)
            document.report_targets(-1)

        worker = Worker(
            "test", "1", {"a": DocumentRule(check), "b": DocumentRule(check)}
        )
        replies = list(worker.respond(request(1, ["a", "b"], source="é")))
        for reply in replies:
            result = reply["result"]
            self.assertEqual(result["findings"][0]["message"], "keep")
            self.assertIn("targets_examined", result["errors"][0])
            self.assertNotIn("targets_examined", result)
        self.assertIs(indexes[0], indexes[1])

    def test_dependencies_belong_to_one_export(self):
        worker = Worker(
            "test",
            "1",
            {
                "local": DocumentRule(lambda doc, _: doc.declare_dependencies({})),
                "silent": DocumentRule(lambda *_: None),
                "clock": DocumentRule(
                    lambda doc, _: doc.declare_dependencies({"year": "2026"})
                ),
            },
        )
        replies = list(worker.respond(request(1, ["local", "silent", "clock"])))
        self.assertEqual(replies[0]["result"]["dependencies"], {"values": {}})
        self.assertNotIn("dependencies", replies[1]["result"])
        self.assertEqual(
            replies[2]["result"]["dependencies"]["values"], {"year": "2026"}
        )

    def test_target_counts_belong_to_one_export(self):
        worker = Worker(
            "test",
            "1",
            {
                "zero": DocumentRule(lambda doc, _: doc.report_targets(0)),
                "silent": DocumentRule(lambda *_: None),
                "some": DocumentRule(lambda doc, _: doc.report_targets(3)),
            },
        )
        replies = list(worker.respond(request(1, ["zero", "silent", "some"])))
        self.assertEqual(replies[0]["result"]["targets_examined"], 0)
        self.assertNotIn("targets_examined", replies[1]["result"])
        self.assertEqual(replies[2]["result"]["targets_examined"], 3)
        for count in (True, -1, 2**32, 1.5):
            with self.assertRaises(ValueError):
                Document({}).report_targets(count)  # ty: ignore[invalid-argument-type]

    def test_one_failure_keeps_the_other_rules_findings(self):
        def broken(_document, _options):
            raise RuntimeError("broken rule")

        worker = Worker(
            "test",
            "1",
            {
                "broken": DocumentRule(broken),
                "name": DocumentRule(lambda d, _: [d.file_finding(str(d.path))]),
                "silent": DocumentRule(lambda *_: None),
                "facts": InputRule(lambda *_: None),
            },
        )
        names = ["broken", "name", "silent", "facts", "absent"]
        responses = list(worker.respond(request(7, names, path="a.md")))
        self.assertEqual([r["export"] for r in responses], names)
        self.assertEqual({r["request"] for r in responses}, {7})
        self.assertEqual(responses[0]["error"], "RuntimeError: broken rule")
        (finding,) = responses[1]["result"]["findings"]
        self.assertEqual(finding["message"], "a.md")
        self.assertEqual(responses[2]["result"], {"findings": []})
        self.assertIn("only document rules", responses[3]["error"])
        self.assertIn("unknown rule export", responses[4]["error"])

    def test_a_rule_must_return_findings(self):
        rule = DocumentRule(lambda *_: ["text"])  # ty: ignore[invalid-argument-type]
        worker = Worker("test", "1", {"rule": rule})
        (response,) = worker.respond(request(1, ["rule"]))
        self.assertIn("document's findings", response["error"])

    def test_another_protocol_is_rejected(self):
        worker = Worker("test", "1", {"rule": DocumentRule(lambda *_: None)})
        (response,) = worker.respond({**request(1, ["rule"]), "protocol": 99})
        self.assertIn("unsupported protocol", response["error"])


class ServeTests(unittest.TestCase):
    def test_one_process_answers_until_its_input_ends(self):
        responses, _ = serve(
            """
import os
from omnicaliber_worker import DocumentRule, Worker
rule = DocumentRule(lambda d, _: [d.file_finding(f"{os.getpid()} {d.path}")])
Worker("test", "1", {"rule": rule}).serve()
""",
            *(request(n, ["rule"], path=f"{n}.md") for n in (1, 2, 3)),
        )
        messages = [r["result"]["findings"][0]["message"].split() for r in responses]
        self.assertEqual([path for _, path in messages], ["1.md", "2.md", "3.md"])
        self.assertEqual(len({pid for pid, _ in messages}), 1)

    def test_a_rule_that_uses_the_standard_streams_cannot_break_the_messages(self):
        responses, diagnostics = serve(
            """
import subprocess, sys
from omnicaliber_worker import DocumentRule, Worker
def rule(document, _):
    print("printed")
    subprocess.run([sys.executable, "-c", "print('child', input())"])
    return [document.file_finding(repr(sys.stdin.read()))]
Worker("test", "1", {"rule": DocumentRule(rule)}).serve()
""",
            request(1, ["rule"]),
            request(2, ["rule"]),
        )
        self.assertEqual([r["request"] for r in responses], [1, 2])
        for response in responses:
            (finding,) = response["result"]["findings"]
            self.assertEqual(finding["message"], "''")
        self.assertIn("printed", diagnostics)
        self.assertIn("EOFError", diagnostics)

    def test_messagepack_gives_a_rule_the_same_document(self):
        worker = """
from omnicaliber_worker import DocumentRule, Worker
def rule(document, options):
    print("printed")
    start = document.source.index("TODO")
    return [document.source_finding(start, start + 4, f"{options} {document.path}")]
Worker("test", "1", {"rule": DocumentRule(rule)}).serve()
"""
        requests = [
            request(number, ["rule", "missing"], path="é.md", source=source)
            for number, source in enumerate(
                ["é\u2028\nTODO", "x" * 300_000 + "TODO"], 1
            )
        ]
        expected, _ = serve(worker, *requests)
        result = run(worker, b"".join(map(frame, requests)))
        self.assertEqual(list(unframe(result.stdout)), expected)
        self.assertEqual(len(expected), 4)
        self.assertIn(b"printed", result.stderr)

    def test_cache_callbacks_require_a_grant_and_follow_the_request_encoding(self):
        script = """
from omnicaliber_worker import DocumentRule, Worker
def check(document, options):
    reply = document.cache("get", "catalog", "1", ttl_seconds=60)
    if reply["status"] == "miss":
        reply = document.cache("put", "catalog", "1", ttl_seconds=60, value="ok")
    yield document.file_finding(reply["status"])
Worker("test", "1", {"rule": DocumentRule(check)}).serve()
"""
        messages = [
            request(1, ["rule"]),
            request(2, ["rule"], cache_enabled=True),
            {"id": "1", "result": {"status": "miss"}},
            {"id": "2", "result": {"status": "full"}},
        ]
        for replies in (
            serve(script, *messages)[0],
            list(unframe(run(script, b"".join(map(frame, messages))).stdout)),
        ):
            disabled, read, write, result = replies
            self.assertEqual(disabled["result"]["findings"][0]["message"], "disabled")
            self.assertEqual(read["operation"], "cache@1")
            self.assertEqual(write["value"], "ok")
            self.assertEqual(result["result"]["findings"][0]["message"], "full")

    def test_a_decision_uses_the_format_of_its_request(self):
        worker = """
from omnicaliber_worker._channel import standard_streams
with standard_streams() as channel:
    channel.write({"got": channel.exchange({"asked": channel.read()})})
"""
        result = run(worker, frame({"n": 1}) + frame({"n": 2}))
        answers = list(unframe(result.stdout))
        self.assertEqual(answers, [{"asked": {"n": 1}}, {"got": {"n": 2}}])

    def test_messagepack_without_its_package_names_it(self):
        worker = """
sys.modules["msgpack"] = None
from omnicaliber_worker import Worker
Worker("test", "1", {}).serve()
"""
        result = run(worker, frame(request(1, ["rule"])))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"needs the `msgpack` package", result.stderr)

    def test_a_message_that_ends_early_is_an_error(self):
        worker = """
from omnicaliber_worker import Worker
Worker("test", "1", {}).serve()
"""
        for cut in (2, 10):
            result = run(worker, frame(request(1, ["rule"]))[:cut])
            self.assertIn(b"inside a message", result.stderr)

    def test_serve_accepts_replaced_streams(self):
        worker = Worker("test", "1", {"rule": DocumentRule(lambda *_: None)})
        stdout = io.StringIO()
        with (
            patch("sys.stdin", io.StringIO(json.dumps(request(1, ["rule"])) + "\n")),
            patch("sys.stdout", stdout),
        ):
            worker.serve()
        self.assertEqual(json.loads(stdout.getvalue())["result"], {"findings": []})

    def test_worker_syntax_supports_python_3_10(self):
        # A project starts its workers with its own Python, which can be older than
        # the one that the native package needs.
        for path in (PYTHON / "omnicaliber_worker").glob("*.py"):
            with self.subTest(path.name):
                ast.parse(path.read_text(), feature_version=(3, 10))


if __name__ == "__main__":
    unittest.main()
