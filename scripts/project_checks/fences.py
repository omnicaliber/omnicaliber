from collections.abc import Iterator

from markdown_it import MarkdownIt


def fences(source: str, languages: set[str]) -> Iterator[tuple[int, str]]:
    starts = [0]
    for line in source.splitlines(keepends=True):
        starts.append(starts[-1] + len(line))
    for token in MarkdownIt().parse(source):
        if (
            token.type == "fence"
            and token.info.split()[:1]
            and (token.info.split()[0] in languages and token.map)
        ):
            yield starts[token.map[0] + 1], token.content
