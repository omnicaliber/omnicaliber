"""Generate small PDF examples with no third-party dependencies."""

from pathlib import Path


def stream(content: str) -> str:
    return f"<< /Length {len(content.encode())} >>\nstream\n{content}\nendstream"


def document(pages: list[str], rotation: int = 0) -> bytes:
    kids = " ".join(f"{4 + 2 * index} 0 R" for index in range(len(pages)))
    objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        f"<< /Type /Pages /Kids [{kids}] /Count {len(pages)} >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    for index, content in enumerate(pages):
        objects.extend(
            [
                (
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
                    "/Resources << /Font << /F1 3 0 R >> >> "
                    f"/Contents {5 + 2 * index} 0 R /Rotate {rotation} >>"
                ),
                stream(content),
            ]
        )
    output = bytearray(b"%PDF-1.7\n")
    offsets = []
    for index, obj in enumerate(objects, 1):
        offsets.append(len(output))
        output.extend(f"{index} 0 obj\n{obj}\nendobj\n".encode())
    xref = len(output)
    output.extend(f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode())
    for offset in offsets:
        output.extend(f"{offset:010} 00000 n \n".encode())
    output.extend(
        f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\n"
        f"startxref\n{xref}\n%%EOF\n".encode()
    )
    return bytes(output)


def text(value: str, x: int = 72, y: int = 700) -> str:
    return f"BT /F1 16 Tf 1 0 0 1 {x} {y} Tm ({value}) Tj ET\n"


def main() -> None:
    root = Path(__file__).parent
    cover = "0 g 68 695 370 22 re f\n"
    cases = {
        "unsafe-redaction": [
            text("Publication example", y=748)
            + text("CONFIDENTIAL account 1234-5678")
            + cover
            + text("Contact support for help.", y=650)
        ],
        "removed-text": [
            text("Publication example", y=748)
            + cover
            + text("Contact support for help.", y=650)
        ],
        "release-draft": [
            text("Release notes", y=748)
            + text("Release date: {{release_date}}")
            + text("Please utilize the new portal.", y=660)
            + text("Please contact our support team for further assistance.", y=620)
            + text("Please contact our support team for further assistance.", y=580)
        ],
        "two-columns": [
            text("Left column starts here.", x=40)
            + text("Left column ends here.", x=40, y=670)
            + text("Right column starts here.", x=330)
            + text("Right column ends here.", x=330, y=670)
        ],
        "no-native-text": ["0 g 72 650 300 50 re f\n"],
        "mixed-pages": [
            text("Announcement: {{announcement}}"),
            "0 g 72 650 300 50 re f\n",
        ],
        "rendering-defects": [
            text("Overlapping heading", y=748)
            + text("Another heading", x=110, y=748)
            + text("This sentence runs beyond the page boundary.", x=500)
        ],
    }
    (root / "rotated.pdf").write_bytes(
        document([text("Rotated page text.")], rotation=90)
    )
    for name, pages in cases.items():
        (root / f"{name}.pdf").write_bytes(document(pages))


if __name__ == "__main__":
    main()
