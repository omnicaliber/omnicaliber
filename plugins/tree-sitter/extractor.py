"""Extract source-backed comments and bounded syntax context for worker hosts."""

import json
import sys
from typing import Any

from tree_sitter import Language, Node, Parser

COMMENT_TYPES = {"comment", "line_comment", "block_comment"}
FUNCTION_TYPES = {
    "function_item",
    "function_declaration",
    "function_expression",
    "arrow_function",
    "method_definition",
    "generator_function_declaration",
    "impl_item",
    "class_declaration",
}


def parser(language: str) -> Parser:
    if language == "rust":
        import tree_sitter_rust

        grammar = tree_sitter_rust.language()
    elif language == "javascript":
        import tree_sitter_javascript

        grammar = tree_sitter_javascript.language()
    elif language in {"typescript", "tsx"}:
        import tree_sitter_typescript

        grammar = (
            tree_sitter_typescript.language_tsx()
            if language == "tsx"
            else tree_sitter_typescript.language_typescript()
        )
    else:
        raise ValueError(f"unsupported language: {language}")
    return Parser(Language(grammar))


def span(start: int, end: int) -> dict[str, int]:
    return {"start": start, "end": end}


def context(
    node: Node, following: Node | None, data: bytes, maximum: int
) -> tuple[dict | None, bool]:
    # A leading comment describes the following declaration; an inline comment
    # uses its enclosing function. Neither association proves semantic ownership.
    parent = node.parent
    while parent is not None and parent.type not in FUNCTION_TYPES:
        parent = parent.parent
    line_start = data.rfind(b"\n", 0, node.start_byte) + 1
    trailing = bool(data[line_start : node.start_byte].strip())
    if trailing:
        candidate = parent if parent is not None else node.prev_named_sibling
    else:
        candidate = parent
        if following is not None and following.type in FUNCTION_TYPES:
            candidate = following
        if candidate is None:
            candidate = following
    if candidate is None:
        return None, False
    start, end = candidate.start_byte, candidate.end_byte
    complete = end - start <= maximum and not candidate.has_error
    if end - start > maximum:
        # Truncation is explicit; the retained span must still be valid UTF-8.
        end = start + maximum
        while end > start and data[end] & 0xC0 == 0x80:
            end -= 1
    return span(start, end), complete


def body_fragments(data: bytes, start: int, end: int) -> list[dict]:
    raw = data[start:end]
    if raw.startswith(b"//"):
        marker = 3 if raw.startswith((b"///", b"//!")) else 2
        start += marker
    else:
        start += 3 if raw.startswith((b"/**", b"/*!")) and len(raw) > 4 else 2
        end -= 2
    fragments = []
    offset = start
    for line in data[start:end].splitlines(keepends=True):
        content = line.rstrip(b"\r\n")
        stripped = content.lstrip(b" \t")
        left = 0
        if stripped.startswith(b"*") and raw.startswith(b"/*"):
            left = len(content) - len(stripped) + 1
        if content[left : left + 1] == b" ":
            left += 1
        if content[left:]:
            fragments.append(
                {
                    "text": content[left:].decode(),
                    "span": span(offset + left, offset + len(content)),
                }
            )
        elif len(line) > len(content):
            fragments.append(
                {
                    "text": line[len(content) :].decode(),
                    "span": span(offset + len(content), offset + len(line)),
                }
            )
        offset += len(line)
    return fragments


def extract(source: str, language: str, maximum: int = 8000) -> dict[str, Any]:
    data = source.encode()
    tree = parser(language).parse(data)
    stack: list[tuple[Node, Node | None]] = [(tree.root_node, None)]
    comments: list[dict[str, Any]] = []
    errors = []
    while stack:
        node, following = stack.pop()
        if node.is_error or node.is_missing:
            errors.append(f"parse error at bytes {node.start_byte}..{node.end_byte}")
        if node.type in COMMENT_TYPES:
            # Nested Rust block comments belong to their outer comment.
            fragments = body_fragments(data, node.start_byte, node.end_byte)
            context_span, complete = context(node, following, data, maximum)
            raw = data[node.start_byte : node.end_byte]
            comments.append(
                {
                    "span": span(node.start_byte, node.end_byte),
                    "fragments": fragments,
                    "context": context_span,
                    "context_complete": complete,
                    "documentation": raw.startswith((b"///", b"//!", b"/**", b"/*!")),
                }
            )
        else:
            # Resolve following code once per sibling list; scanning forward from
            # every comment makes long comment runs expensive.
            next_code = None
            for child in reversed(node.named_children):
                stack.append((child, next_code))
                if child.type not in COMMENT_TYPES:
                    next_code = child
    if tree.root_node.has_error and not errors:
        errors.append("parser reported incomplete syntax")
    grouped = []
    for comment in comments:
        if grouped:
            previous = grouped[-1]
            previous_end = previous["span"]["end"]
            while previous_end > previous["span"]["start"] and data[
                previous_end - 1 : previous_end
            ] in {b"\r", b"\n"}:
                previous_end -= 1
            gap = data[previous_end : comment["span"]["start"]]
            if (
                data[previous["span"]["start"] :].startswith(b"//")
                and data[comment["span"]["start"] :].startswith(b"//")
                and not data[
                    data.rfind(b"\n", 0, previous["span"]["start"]) + 1 : previous[
                        "span"
                    ]["start"]
                ].strip()
                and gap.strip() == b""
                and gap.count(b"\n") == 1
                and previous["documentation"] == comment["documentation"]
            ):
                previous["span"]["end"] = comment["span"]["end"]
                if not comment["fragments"] and previous["fragments"]:
                    newline = data.index(b"\n", previous_end, comment["span"]["start"])
                    previous["fragments"].append(
                        {"text": "\n", "span": span(newline, newline + 1)}
                    )
                previous["fragments"].extend(comment["fragments"])
                previous["context"] = comment["context"]
                previous["context_complete"] = comment["context_complete"]
                continue
        grouped.append(comment)
    return {"comments": grouped, "errors": errors}


def main() -> None:
    request = json.load(sys.stdin)
    if request["protocol"] != 1 or request["operation"] != "extract-comments@1":
        raise ValueError("expected protocol-1 extract-comments@1 request")
    options = request["options"]
    result = extract(
        request["source"], options["language"], options.get("context_bytes", 8000)
    )
    result["snapshot"] = request["snapshot"]
    print(  # noqa: T201 - worker transport
        json.dumps(
            {"protocol": 1, "id": "tree-sitter", "version": "0.1.0", "result": result}
        )
    )


if __name__ == "__main__":
    main()
