"""Regenerate the embedded-image fixtures using only Python's standard library."""

import math
import struct
import zipfile
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent
SIZE = 256


def chart_pixels() -> bytes:
    """Draw four wedges on an opaque white background."""
    colors = [(68, 119, 170), (238, 102, 119), (34, 136, 51), (204, 187, 68)]
    pixels = bytearray()
    for y in range(SIZE):
        for x in range(SIZE):
            dx, dy = x - SIZE / 2, y - SIZE / 2
            if dx * dx + dy * dy > 110 * 110:
                color = (255, 255, 255)
            else:
                turn = (math.atan2(dy, dx) / math.tau) % 1
                index = sum(turn >= boundary for boundary in (0.4, 0.65, 0.85))
                color = colors[index]
            pixels.extend(color)
    return bytes(pixels)


def png_chunk(kind: bytes, data: bytes) -> bytes:
    return (
        struct.pack(">I", len(data))
        + kind
        + data
        + struct.pack(">I", zlib.crc32(kind + data))
    )


def write_png(pixels: bytes) -> bytes:
    scanlines = b"".join(
        b"\0" + pixels[y * SIZE * 3 : (y + 1) * SIZE * 3] for y in range(SIZE)
    )
    return (
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", struct.pack(">IIBBBBB", SIZE, SIZE, 8, 2, 0, 0, 0))
        + png_chunk(b"IDAT", zlib.compress(scanlines))
        + png_chunk(b"IEND", b"")
    )


def stream(data: bytes, attributes: str = "") -> bytes:
    return (
        f"<< /Length {len(data)} {attributes} >>\nstream\n".encode()
        + data
        + b"\nendstream"
    )


def write_pdf(pixels: bytes) -> bytes:
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        (
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 320 320] "
            b"/Resources << /XObject << /Chart 4 0 R >> >> /Contents 5 0 R >>"
        ),
        stream(
            zlib.compress(pixels),
            f"/Type /XObject /Subtype /Image /Width {SIZE} /Height {SIZE} "
            "/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode",
        ),
        stream(b"q 256 0 0 256 32 32 cm /Chart Do Q"),
    ]
    output = bytearray(b"%PDF-1.4\n")
    offsets = []
    for index, obj in enumerate(objects, 1):
        offsets.append(len(output))
        output.extend(f"{index} 0 obj\n".encode() + obj + b"\nendobj\n")
    xref = len(output)
    output.extend(b"xref\n0 6\n0000000000 65535 f \n")
    for offset in offsets:
        output.extend(f"{offset:010} 00000 n \n".encode())
    output.extend(
        f"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    )
    return bytes(output)


def write_docx(png: bytes) -> None:
    package_ns = "http://schemas.openxmlformats.org/package/2006/relationships"
    rel_ns = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    parts = {
        "[Content_Types].xml": """<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels"
ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="png" ContentType="image/png"/>
<Override PartName="/word/document.xml"
ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>""",
        "_rels/.rels": f"""<Relationships xmlns="{package_ns}">
<Relationship Id="document" Type="{rel_ns}/officeDocument" Target="word/document.xml"/>
</Relationships>""",
        "word/_rels/document.xml.rels": f"""<Relationships xmlns="{package_ns}">
<Relationship Id="chart" Type="{rel_ns}/image" Target="media/pie-chart.png"/>
</Relationships>""",
        "word/document.xml": f"""<w:document
xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
xmlns:r="{rel_ns}"
xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
<w:body><w:p><w:r><w:t>Embedded pie chart example</w:t></w:r></w:p>
<w:p><w:r><w:drawing><wp:inline>
<wp:extent cx="2438400" cy="2438400"/><wp:docPr id="1" name="Pie chart"/>
<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">
<pic:pic><pic:nvPicPr>
<pic:cNvPr id="1" name="pie-chart.png"/><pic:cNvPicPr/></pic:nvPicPr>
<pic:blipFill>
<a:blip r:embed="chart"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2438400" cy="2438400"/></a:xfrm>
<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>
</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>
<w:sectPr><w:pgSz w="12240" h="15840"/></w:sectPr></w:body></w:document>""",
    }
    with zipfile.ZipFile(ROOT / "pie-chart.docx", "w") as archive:
        for name, text in parts.items():
            archive.writestr(zipfile.ZipInfo(name), text.encode())
        archive.writestr(zipfile.ZipInfo("word/media/pie-chart.png"), png)


def main() -> None:
    pixels = chart_pixels()
    png = write_png(pixels)
    (ROOT / "pie-chart.png").write_bytes(png)
    (ROOT / "pie-chart.pdf").write_bytes(write_pdf(pixels))
    write_docx(png)


if __name__ == "__main__":
    main()
