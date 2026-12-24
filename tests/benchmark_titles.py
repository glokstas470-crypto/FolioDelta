"""Independent libzim oracle + all-page localhost timings (Python 3, libzim 4.1.0).
Usage: python tests/benchmark_titles.py PATH_TO_BINARY OLD.zim NEW.zim QUERY [QUERY ...]
No downloads; no article text or user paths are copied into reports.
"""
import hashlib
import json
import statistics
import sys
import tempfile
import time
from pathlib import Path
from libzim.reader import Archive
from e2e_titles import cmd, keys, serve, titles


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def expected(book, queries):
    archive = Archive(book)
    assert archive.check()
    pool = []
    for entry in archive.iter_by_path():
        if not entry.is_redirect and entry.get_item().mimetype.split(';')[0].strip().lower() not in {
                'text/plain','text/markdown','text/html','application/xhtml+xml'}:
            continue
        heading = entry.title if entry.title.strip() else entry.path
        pool.append((entry.path, ' '.join(heading.split()).lower()))
    return {q: sorted(path for path, title in pool if ' '.join(q.split()).lower() in title)
            for q in queries}


def check(state, book, queries):
    reference = expected(book, queries)
    out = []
    with serve(state) as url:
        for query in queries:
            assert keys(cmd("search", state, query, "--titles")) == reference[query]
            assert titles(url, query) == reference[query]  # warm-up
            elapsed = []
            for _ in range(7):
                start = time.perf_counter()
                assert titles(url, query) == reference[query]
                elapsed.append((time.perf_counter()-start)*1000)
            out.append({"query":query, "results":len(reference[query]),
                        "all_pages_p50_ms":round(statistics.median(elapsed), 2),
                        "all_pages_max_ms":round(max(elapsed), 2)})
    assert not list(state.glob("reader-search*"))
    print(json.dumps({"zim_sha256":digest(book), "index_bytes":0, "repeats":7,
                      "queries":out}, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    old, new = (Path(s).resolve(strict=True) for s in sys.argv[2:4])
    queries = sys.argv[4:]
    assert queries, __doc__
    with tempfile.TemporaryDirectory() as tmp:
        state = Path(tmp)/"library"
        cmd("init", old, state)
        check(state, old, queries)
        if old != new:
            patch = Path(tmp)/"next.fdp"
            h = cmd("publish", old, new, patch).strip()
            assert h == digest(patch)
            cmd("apply", state, patch, h)
            check(state, new, queries)
