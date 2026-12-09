"""Generate a reproducible DOCX extraction fixture without third-party packages."""

import zipfile
from pathlib import Path

PARTS = {
    "[Content_Types].xml": """<Types
xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels"
ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/word/document.xml"
ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>""",
    "_rels/.rels": """<Relationships
xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="main"
Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument"
Target="word/document.xml"/></Relationships>""",
    "word/document.xml": """<w:document
xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body>
<w:p><w:r><w:t>Ca</w:t></w:r><w:r><w:rPr><w:b/></w:rPr>
<w:t>fé &amp; tea</w:t></w:r></w:p>
<w:p><w:r><w:t>Review this\u2014before publication.</w:t></w:r></w:p>
<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid>
<w:tr><w:tc><w:tcPr/><w:p><w:r><w:t>Table text.</w:t></w:r></w:p></w:tc></w:tr>
</w:tbl>
<w:p><w:r><w:t>Check the totals before sending this report to customers.
Check the totals before sending this report to customers.</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>Hidden draft.</w:t></w:r></w:p>
<w:sectPr/>
</w:body></w:document>""",
}


def main() -> None:
    with zipfile.ZipFile(Path(__file__).with_name("sample.docx"), "w") as archive:
        for name, content in PARTS.items():
            archive.writestr(zipfile.ZipInfo(name), content.encode())


if __name__ == "__main__":
    main()
