"""Documentation text must belong to the compiler declaration being checked."""

import unittest

from rustdoc_inventory import bind_documents, compiler_span


class RustdocBindingTests(unittest.TestCase):
    def test_attributes_do_not_replace_the_documented_declaration(self) -> None:
        source = b"/// See [`Known`].\n#[derive(Clone)]\nstruct Known;\n"
        first = source.index(b"struct Known;")
        result = bind_documents(
            source,
            [
                {
                    "body": "See [`Known`].",
                    "links": {"`Known`": "rustdoc/self/1"},
                    "span": (first, first + len(b"struct Known;")),
                    "module": False,
                }
            ],
        )
        self.assertEqual(len(result), 1)
        self.assertEqual(result[0]["declaration"]["start"], first)
        self.assertEqual(result[0]["comment"]["start"], 0)

    def test_disabled_comment_cannot_borrow_doc_attribute_coverage(self) -> None:
        source = (
            b'#[doc = "See [`Known`]."]\nstruct Enabled;\n'
            b"/// See [`Known`].\n#[cfg(any())]\nstruct Disabled;\n"
        )
        first = source.index(b"struct Enabled;")
        result = bind_documents(
            source,
            [
                {
                    "body": "See [`Known`].",
                    "links": {"`Known`": "rustdoc/self/1"},
                    "span": (first, first + len(b"struct Enabled;")),
                    "module": False,
                }
            ],
        )
        self.assertEqual(result, [])

    def test_inner_docs_bind_to_the_module(self) -> None:
        source = b"mod inner {\n//! See [`Known`].\nstruct Known;\n}\n"
        result = bind_documents(
            source,
            [
                {
                    "body": "See [`Known`].",
                    "links": {"`Known`": "rustdoc/self/1"},
                    "span": (0, len(source) - 1),
                    "module": True,
                }
            ],
        )
        self.assertEqual(len(result), 1)
        self.assertEqual(result[0]["declaration"]["start"], 0)

    def test_unicode_scalar_columns_map_to_original_bytes(self) -> None:
        text = "é; struct Known;"
        source = text.encode()
        self.assertEqual(
            compiler_span({"begin": [1, 4], "end": [1, len(text) + 1]}, source),
            (source.index(b"struct"), len(source)),
        )

    def test_invalid_columns_remain_uncovered(self) -> None:
        self.assertIsNone(
            compiler_span({"begin": [1, 1], "end": [1, 50]}, b"fn f() {}")
        )


if __name__ == "__main__":
    unittest.main()
