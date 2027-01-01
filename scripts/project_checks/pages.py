"""Check Astro output against published source pages."""

from functools import cache
from html.parser import HTMLParser

from omnicaliber_worker import Document
from project_checks.paths import DOCS, ROOT

DIST = ROOT / "docs-site/dist"


class Page(HTMLParser):
    def __init__(self, html: str) -> None:
        super().__init__()
        self.ids: set[str] = set()
        self.navigation: set[str] = set()
        self.links: list[str] = []
        self.sidebar = False
        self.feed(html)
        self.close()

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        fields = dict(attrs)
        if anchor := fields.get("id"):
            self.ids.add(anchor)
        if tag == "nav":
            self.sidebar = fields.get("aria-label") == "Main"
        if tag == "a" and (href := fields.get("href")):
            if self.sidebar:
                self.navigation.add(href)
            if "#" in href:
                self.links.append(href)

    def handle_endtag(self, tag: str) -> None:
        if tag == "nav":
            self.sidebar = False


@cache
def rendered(route: str) -> Page:
    path = (DIST / route.lstrip("/") / "index.html").resolve()
    if not path.is_relative_to(DIST):
        raise ValueError("Invalid site path")
    html = path.read_text()
    if not html.strip():
        raise ValueError(f"Empty rendered page {route}")
    return Page(html)


def route(doc: Document) -> str:
    if doc.file is None:
        raise ValueError("Expected a documentation path")
    slug = doc.file.resolve().relative_to(DOCS).with_suffix("").as_posix()
    return "/" if slug == "index" else f"/{slug}/"
