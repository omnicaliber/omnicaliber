from collections.abc import Iterator
from urllib.parse import unquote, urljoin, urlsplit

from omnicaliber_worker import Document, DocumentFinding
from project_checks import pages

ORIGIN = "https://www.omnicaliber.com"


def fragments(doc: Document, _options: dict) -> Iterator[DocumentFinding]:
    path = pages.route(doc)
    links = set(pages.rendered(path).links)
    count = 0
    for link in sorted(links):
        url = urlsplit(urljoin(ORIGIN + path, link))
        if url.netloc != urlsplit(ORIGIN).netloc or not url.fragment:
            continue
        count += 1
        try:
            valid = unquote(url.fragment) in pages.rendered(url.path).ids
        except FileNotFoundError:
            valid = False
        if not valid:
            start = doc.source.find(link)
            end = start + len(link)
            if start < 0:
                start, end = 0, 3
            yield doc.source_finding(start, end, f"Repair the rendered link {link}.")
    doc.report_targets(count)
