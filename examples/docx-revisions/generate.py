"""Generate small DOCX inputs for the extraction, overlay, and rule pipeline."""

import zipfile
from pathlib import Path
from xml.sax.saxutils import escape

CONTENT_TYPES = """<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels"
ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/word/document.xml"
ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"""
RELS = """<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="main"
Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument"
Target="word/document.xml"/></Relationships>"""
REQUIREMENT = "Requirement REQ-001: The service shall respond promptly."
VERIFICATION = "Verification REQ-001: Check response latency."
BASE = ["Service response review", REQUIREMENT, VERIFICATION]
CASES = {
    "before": BASE,
    "inserted": ["An unrelated paragraph added during review.", *BASE],
    "duplicate": [BASE[0], REQUIREMENT, REQUIREMENT, VERIFICATION],
    "support-edited": [
        *BASE[:2],
        "Verification REQ-001: Check response latency under load.",
    ],
}


def main() -> None:
    for name, paragraphs in CASES.items():
        body = "".join(
            f"<w:p><w:r><w:t>{escape(p)}</w:t></w:r></w:p>" for p in paragraphs
        )
        xml = (
            '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
            f"<w:body>{body}<w:sectPr/></w:body></w:document>"
        )
        with zipfile.ZipFile(Path(__file__).with_name(f"{name}.docx"), "w") as archive:
            for part, content in {
                "[Content_Types].xml": CONTENT_TYPES,
                "_rels/.rels": RELS,
                "word/document.xml": xml,
            }.items():
                archive.writestr(zipfile.ZipInfo(part), content.encode())


if __name__ == "__main__":
    main()
