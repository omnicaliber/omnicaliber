"""Generate scanned.pdf: a page of native text and a page that is only an image.

Needs Poppler's pdftoppm to draw the scanned page; no Python packages.
"""

import base64
import runpy
import shutil
import subprocess
import zlib
from pathlib import Path

PDF = runpy.run_path(str(Path(__file__).parent / "generate.py"))
document, text = PDF["document"], PDF["text"]

SCANNED = (
    text("Support addendum", y=748)
    + text("Customers must utilize the shared address.")
    + text("Please contact our support team for further assistance.", y=660)
    + text("Please contact our support team for further assistance.", y=620)
)


def scan(content: str) -> str:
    """Return page content that draws `content` as one black-and-white image."""
    pdftoppm = shutil.which("pdftoppm")
    if pdftoppm is None:
        raise FileNotFoundError("install Poppler to get pdftoppm")
    bitmap = subprocess.run(  # noqa: S603 - fixed arguments, no shell
        [pdftoppm, "-mono", "-r", "200", "-singlefile", "-"],
        input=document([content]),
        capture_output=True,
        check=True,
    ).stdout
    magic, size, pixels = bitmap.split(b"\n", 2)
    if magic != b"P4":
        raise ValueError(f"expected a PBM bitmap, got {magic!r}")
    width, height = size.decode().split()
    data = base64.a85encode(zlib.compress(pixels, 9), wrapcol=76).decode()
    # PBM stores black as 1; /D [1 0] inverts it for /CS /G.
    return (
        "q 612 0 0 792 0 0 cm\n"
        f"BI /W {width} /H {height} /BPC 1 /CS /G /D [1 0] /F [/A85 /Fl]\n"
        f"ID {data}~>\nEI\nQ\n"
    )


def main() -> None:
    pages = [
        text("Release notes", y=748)
        + text("Please utilize the new portal after the release."),
        scan(SCANNED),
    ]
    (Path(__file__).parent / "scanned.pdf").write_bytes(document(pages))


if __name__ == "__main__":
    main()
