"""Observable extraction and semantic uncertainty behavior."""

import unittest

from comment_rules import check
from extractor import extract
from omnicaliber_worker import Decisions, Invocation


def check_comments(comments, rule, decide):
    comments = {
        "capability": "omnicaliber/code-comments@1",
        "complete": True,
        "snapshot": {"digest": "a" * 64, "byte_length": 100},
        **comments,
    }
    invocation = Invocation(
        {"comments": comments},
        Decisions(
            lambda message: {
                "id": message["id"],
                "result": {"answers": decide(message["state"], message["questions"])},
            }
        ),
    )
    result = invocation.result(check(invocation, rule))
    return result["findings"], result["errors"] + [
        item["reason"] for item in result["outcomes"]
    ]


class ExtractionTests(unittest.TestCase):
    def test_unicode_crlf_and_strings(self) -> None:
        source = (
            'const x = "// not a comment";\r\n'
            "// café rationale\r\nfunction f() { return 1; }"
        )
        result = extract(source, "javascript")
        self.assertEqual(result["errors"], [])
        self.assertEqual(len(result["comments"]), 1)
        comment = result["comments"][0]
        fragment = comment["fragments"][0]
        self.assertEqual(fragment["text"], "café rationale")
        self.assertEqual(
            source.encode()[
                fragment["span"]["start"] : fragment["span"]["end"]
            ].decode(),
            "café rationale",
        )
        self.assertTrue(comment["context_complete"])

    def test_documentation_lines_group_for_markdown(self) -> None:
        result = extract(
            "/// A [link](./file.md)\n/// with continuation.\nfn f() {}", "rust"
        )
        self.assertEqual(len(result["comments"]), 1)
        self.assertTrue(result["comments"][0]["documentation"])
        self.assertEqual(len(result["comments"][0]["fragments"]), 2)

    def test_long_comment_header_keeps_following_context(self) -> None:
        source = "// rationale\n" * 3000 + "fn f() {}"
        result = extract(source, "rust")
        self.assertEqual(result["errors"], [])
        self.assertEqual(len(result["comments"]), 1)
        comment = result["comments"][0]
        self.assertEqual(len(comment["fragments"]), 3000)
        context = comment["context"]
        self.assertEqual(
            source.encode()[context["start"] : context["end"]], b"fn f() {}"
        )
        self.assertTrue(comment["context_complete"])

    def test_markdown_indentation_is_preserved(self) -> None:
        result = extract("///     code_sample();\nfn f() {}", "rust")
        self.assertEqual(
            result["comments"][0]["fragments"][0]["text"], "    code_sample();"
        )

    def test_trailing_comment_keeps_preceding_code_context(self) -> None:
        source = "fn first() {} // trailing\n// leading\nfn second() {}"
        comments = extract(source, "rust")["comments"]
        self.assertEqual(len(comments), 2)
        first, second = (item["context"] for item in comments)
        self.assertEqual(
            source.encode()[first["start"] : first["end"]], b"fn first() {}"
        )
        self.assertEqual(
            source.encode()[second["start"] : second["end"]], b"fn second() {}"
        )

    def test_parse_failure_retains_comments(self) -> None:
        result = extract("// useful rationale\nfn f( {", "rust")
        self.assertTrue(result["errors"])
        self.assertEqual(
            result["comments"][0]["fragments"][0]["text"], "useful rationale"
        )

    def test_truncation_is_explicit(self) -> None:
        result = extract(
            '// rationale\nfn f() { let x = "' + "é" * 200 + '"; }', "rust", 80
        )
        self.assertFalse(result["comments"][0]["context_complete"])

    def test_tsx_and_nested_rust_comment(self) -> None:
        self.assertEqual(
            len(extract("const x = <div>{/* reason */}</div>;", "tsx")["comments"]), 1
        )
        self.assertEqual(
            len(extract("/* outer /* inner */ end */ fn f() {}", "rust")["comments"]), 1
        )

    def test_unknown_language_fails(self) -> None:
        with self.assertRaisesRegex(ValueError, "unsupported language"):
            extract("", "unknown")

    def test_semantic_findings_survive_uncertainty(self) -> None:
        comments = {
            "identity": "snapshot",
            "errors": [],
            "comments": [
                {
                    "id": "comment-0",
                    "text": "Returns zero",
                    "context_id": "context-0",
                    "context": "return 1",
                    "documentation": False,
                    "context_complete": True,
                },
                {
                    "id": "comment-1",
                    "text": "why",
                    "context": "",
                    "documentation": False,
                    "context_complete": False,
                },
            ],
        }
        findings, errors = check_comments(
            comments,
            "consistent-with-code",
            lambda *_: {"sufficient": 0.99, "violation": 0.99},
        )
        self.assertEqual(len(findings), 1)
        self.assertEqual(
            [x["fact"] for x in findings[0]["facts"]], ["comment-0", "context-0"]
        )
        self.assertTrue(any("insufficient" in error for error in errors))
        findings, errors = check_comments(
            comments,
            "consistent-with-code",
            lambda *_: {"sufficient": 0.5, "violation": 0.99},
        )
        self.assertEqual(findings, [])
        self.assertTrue(errors)

    def test_confident_clean_judgment_completes(self) -> None:
        comments = {
            "identity": "snapshot",
            "errors": [],
            "comments": [
                {
                    "id": "comment-0",
                    "text": "Reserve one byte",
                    "context_id": "context-0",
                    "context": "value.min(255)",
                    "documentation": False,
                    "context_complete": True,
                },
            ],
        }
        findings, errors = check_comments(
            comments, "what-not-why", lambda *_: {"violation": 0.01}
        )
        self.assertEqual(findings, [])
        self.assertEqual(errors, [])

    def test_extraction_errors_survive_without_comments(self) -> None:
        findings, errors = check_comments(
            {"identity": "snapshot", "errors": ["parse failed"], "comments": []},
            "what-not-why",
            lambda *_: {"violation": 0.01},
        )
        self.assertEqual(findings, [])
        self.assertEqual(errors, ["comments: parse failed"])

    def test_missing_sufficiency_answer_is_a_failure(self) -> None:
        findings, errors = check_comments(
            {
                "identity": "snapshot",
                "errors": [],
                "comments": [
                    {
                        "id": "comment-0",
                        "text": "Returns zero",
                        "context_id": "context-0",
                        "context": "return 1",
                        "documentation": False,
                        "context_complete": True,
                    }
                ],
            },
            "consistent-with-code",
            lambda *_: {"violation": 0.99},
        )
        self.assertEqual(findings, [])
        self.assertEqual(errors, ["model answer set mismatch"])


if __name__ == "__main__":
    unittest.main()
