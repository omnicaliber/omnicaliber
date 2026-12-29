"""Read tab-separated names and guidance, preserving each line as evidence."""

from collections.abc import Iterator

from omnicaliber_worker import Fact, FileSetRule, Incomplete, Member, Worker


def collect(member: Member, _options: dict) -> Iterator[Fact | Incomplete]:
    offset = 0
    for line in member.source.splitlines(keepends=True):
        start = offset
        offset += len(line)
        if not line.strip():
            continue
        term, _, guidance = line.strip().partition("\t")
        if not term or not guidance.strip():
            yield Incomplete("Expected a name and guidance on each line")
            continue
        yield member.source_fact(
            start, start + len(line.rstrip()), f"{term}: {guidance}"
        )


if __name__ == "__main__":
    Worker("terms", "1.0.0", {"read": FileSetRule(collect=collect)}).serve()
