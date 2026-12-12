"""Compiler spans map to original source bytes."""

import unittest

from rustdoc_inventory import compiler_span


class CompilerSpanTests(unittest.TestCase):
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
