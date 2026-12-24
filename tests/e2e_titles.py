"""Validate title-only search via CLI and the live browser form, across editions."""
from html.parser import HTMLParser
from pathlib import Path
import tempfile
from urllib.parse import parse_qs, urlencode, urljoin, urlsplit
from urllib.error import HTTPError
from reader_index import ROOT, cmd, keys, opener, page, serve


class Results(HTMLParser):
    def __init__(self):
        super().__init__()
        self.paths = []
        self.more = []
        self.checked = False
        self.title_mode = False

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag == "input" and a.get("name") == "scope" and a.get("value") == "titles":
            self.checked = "checked" in a
        if a.get("data-search-mode") == "titles":
            self.title_mode = True
        if tag != "a":
            return
        link = a.get("href", "")
        u = urlsplit(link)
        args = parse_qs(u.query)
        if u.path == "/article" and a.get("class") == "row":
            self.paths.extend(args["p"])
        if u.path == "/search" and "cursor" in args:
            self.more.append(link)


def titles(url, query):
    path = "/search?" + urlencode({"q": query, "scope": "titles"})
    visited, paths = set(), []
    while path:
        assert path not in visited and len(visited) < 10000, "pagination must advance"
        visited.add(path)
        with opener.open(urljoin(url, path), timeout=30) as response:
            result = Results()
            result.feed(response.read().decode())
        assert result.checked and result.title_mode and len(result.paths) <= 24
        assert len(result.more) <= 1
        paths.extend(result.paths)
        path = result.more[0] if result.more else ""
        if path:
            assert parse_qs(urlsplit(path).query)["scope"] == ["titles"]
    assert len(set(paths)) == len(paths)
    return paths


def check():
    with tempfile.TemporaryDirectory() as tmp:
        state = Path(tmp) / "state"
        cmd("init", ROOT / "fixtures/base.zim", state)
        def cli(q):
            return keys(cmd("search", state, q, "--titles"))
        with serve(state) as old:
            assert 'name="scope" value="titles"' in page(old, "/")
            assert "guides/shore.html" in keys(cmd("search", state, "08:00"))
            assert titles(old, "08:00") == cli("08:00") == []
            assert titles(old, "  OLD    pIeR ") == cli("  OLD    pIeR ") == ["guides/old-pier.html"]
            assert titles(old, "Start the walk") == cli("Start the walk") == ["start"]
            assert titles(old, "Survey map") == []  # assets aren't browsable
            assert titles(old, "ОЗЕРО") == cli("ОЗЕРО") == ["guides/озеро.html"]
            plots = titles(old, "plot")
            assert len(plots) > 24 and plots == cli("plot")
            assert not list(state.glob("reader-search*")), "title search must not build an index"
            try:
                page(old, "search", q="plot", scope="unknown")
            except HTTPError as error:
                assert error.code == 400
            else:
                raise AssertionError("invalid scope silently produced a different search")
            cmd("index", state)
            assert titles(old, "plot") == plots == cli("plot")
            patch = ROOT / "demo/edition-1.fdp"
            digest = (ROOT / "demo/edition-1.sha256").read_text().split()[0]
            cmd("apply", state, patch, digest)
            with serve(state) as new:
                assert titles(old, "Old pier") == ["guides/old-pier.html"]
                assert titles(new, "Old pier") == cli("Old pier") == []
                assert titles(new, "blue bridge") == cli("blue bridge") == ["guides/bridge.html"]
                assert "guides/shore.html" in keys(cmd("search", state, "blue bridge"))
                assert 'data-search-mode="scan"' in page(new, "search", q="blue bridge")
    print("PASS: title scope via CLI and browser, zero index, body exclusions, Unicode, redirects, pagination, and simultaneous old/new editions.")


if __name__ == "__main__":
    check()
