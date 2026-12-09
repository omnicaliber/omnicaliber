"""Generate deterministic revision fixtures for native prose adapters."""

import runpy
from pathlib import Path
from xml.sax.saxutils import escape

ROOT = Path(__file__).parent
PDF = runpy.run_path(str(ROOT.parent / "pdf" / "generate.py"))
CASES = runpy.run_path(str(ROOT.parent / "docx-revisions" / "generate.py"))["CASES"]


def page(paragraphs: list[str]) -> str:
    return "".join(
        f"BT /F1 12 Tf 1 0 0 1 54 {740 - 36 * index} Tm ({value}) Tj ET\n"
        for index, value in enumerate(paragraphs)
    )


def main() -> None:
    for name, paragraphs in CASES.items():
        (ROOT / f"{name}.md").write_text("\n\n".join(paragraphs) + "\n")
        body = "\n".join(f"<p>{escape(p)}</p>" for p in paragraphs)
        (ROOT / f"{name}.html").write_text(
            f"<!doctype html><html><body>\n{body}\n</body></html>\n"
        )
        drawing = "\n".join(
            f'<text x="20" y="{30 + index * 30}">{escape(p)}</text>'
            for index, p in enumerate(paragraphs)
        )
        (ROOT / f"{name}.svg").write_text(
            '<svg xmlns="http://www.w3.org/2000/svg" width="800" height="200">\n'
            f"{drawing}\n</svg>\n"
        )
        (ROOT / f"{name}.eml").write_text(
            "From: author@example.com\nTo: reviewer@example.com\n"
            "Subject: Service review\nMIME-Version: 1.0\n"
            "Content-Type: text/plain; charset=utf-8\n\n"
            + "\n\n".join(paragraphs)
            + "\n"
        )
        (ROOT / f"{name}.pdf").write_bytes(PDF["document"]([page(paragraphs)]))
    (ROOT / "page-inserted.pdf").write_bytes(
        PDF["document"]([page(["Unrelated cover page."]), page(CASES["before"])])
    )
    (ROOT / "partial.pdf").write_bytes(
        PDF["document"]([page(CASES["before"]), "0 g 72 650 300 50 re f\n"])
    )


if __name__ == "__main__":
    main()
