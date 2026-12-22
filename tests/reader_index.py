#!/usr/bin/env python3
"""Real entry point + live loopback viewer tests; Python standard library, no Internet.

Run: python3 tests/reader_index.py ./target/release/foliodelta
"""
import contextlib, hashlib, pathlib, queue, sqlite3, subprocess, sys, tempfile, threading, time, urllib.parse, urllib.request
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=pathlib.Path(sys.argv[1]).resolve(strict=True)
def cmd(*args):
    p=subprocess.run([BIN,*map(str,args)],capture_output=True,timeout=120)
    if p.returncode: raise RuntimeError(f"{args}: {p.stderr.decode(errors='replace')}")
    return p.stdout.decode()
def props(s): return dict(line.split("=",1) for line in s.splitlines() if "=" in line)
def keys(v): return [s.split("\t")[0] for s in v.splitlines()]
@contextlib.contextmanager
def serve(s):
    p=subprocess.Popen([BIN,"serve",s,"0"],stdout=subprocess.PIPE,stderr=subprocess.DEVNULL)
    try:
        ready=queue.Queue()
        threading.Thread(target=lambda:ready.put(p.stdout.readline()),daemon=True).start()
        u=ready.get(timeout=30).decode().strip(); assert u.startswith("http://127.0.0.1:")
        yield u
    finally: p.terminate();p.wait(6);p.stdout.close()
opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
def page(u,path,**args):
    url=urllib.parse.urljoin(u,path)
    if args: url+="?"+urllib.parse.urlencode(args)
    with opener.open(url,timeout=30) as r: return r.read().decode()
def kill_rebuild(s,db):
    """Wait for the subprocess's real SQLite write transaction; kill it mid-build."""
    with contextlib.closing(sqlite3.connect(db,timeout=0,isolation_level=None)) as observer:
        p=subprocess.Popen([BIN,"index",s,"--rebuild"],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            limit=time.monotonic()+10
            while p.poll() is None and time.monotonic()<limit:
                try: observer.execute("BEGIN IMMEDIATE"); observer.execute("ROLLBACK")
                except sqlite3.OperationalError as e:
                    assert "lock" in str(e).lower(),e
                    p.kill();p.wait(5);return
                time.sleep(.001)
            raise AssertionError("could not observe index writer lock")
        finally:
            if p.poll() is None: p.kill();p.wait(5)
if __name__=="__main__":
    base=ROOT/"fixtures/base.zim"; nextz=ROOT/"fixtures/update-1.zim"
    with tempfile.TemporaryDirectory(prefix="fd-index-") as t:
        tmp=pathlib.Path(t); s=tmp/"state"; db=s/"reader-search-v1.sqlite3"
        cmd("init",base,s)
        assert props(cmd("status",s))["search_index"]=="missing" and not db.exists()
        queries=["ПОЛЕВОЙ","вдоль озера","з","BlUe    bridge","08:00","Plot 003-02",'"quoted"',"OR","%","é","Model data only"]
        scanned={q:keys(cmd("search",s,q)) for q in queries}
        assert scanned["ПОЛЕВОЙ"]==["guides/озеро.html"] and "guides/shore.html" in scanned["08:00"]
        assert len(scanned["Model data only"])>24
        with serve(s) as old:
            assert 'data-search-mode="scan"' in page(old,"/")
            first=props(cmd("index",s))
            assert first["search_index_rebuilt"]=="true" and int(first["search_index_bytes"])>0
            assert props(cmd("index",s))["search_index_rebuilt"]=="false"
            assert 'data-search-mode="indexed"' in page(old,"/")
            for q in queries:
                got=keys(cmd("search",s,q)); assert sorted(got)==sorted(scanned[q]),(q,got,scanned[q])
            firstpage=page(old,"search",q="model data only")
            assert f'data-total="{len(scanned["Model data only"])}"' in firstpage
            assert firstpage.count('class="row"')==24 and "cursor=24" in firstpage
            assert firstpage!=page(old,"search",q="model data only",cursor=24)
            kill_rebuild(s,db)
            assert props(cmd("status",s))["search_index"]=="ready"
            assert keys(cmd("search",s,"ПОЛЕВОЙ"))==scanned["ПОЛЕВОЙ"]
            patch=tmp/"new.fd"; h=cmd("publish",base,nextz,patch).strip()
            assert h==hashlib.sha256(patch.read_bytes()).hexdigest()
            cmd("apply",s,patch,h)
            assert props(cmd("status",s))["search_index"]=="stale"
            assert 'data-search-mode="indexed"' in page(old,"/") # old, pinned edition
            assert not keys(cmd("search",s,"08:00")) and "guides/shore.html" in keys(cmd("search",s,"08:30"))
            assert not keys(cmd("search",s,"Old pier"))
            with serve(s) as new:
                assert 'data-search-mode="scan"' in page(new,"/")
                assert 'data-search-mode="scan"' in page(new,"search",q="08:30")
                cmd("index",s)
                assert 'data-search-mode="indexed"' in page(new,"/")
                assert 'data-total="0"' in page(new,"search",q="08:00")
                assert "guides%2Fshore.html" in page(new,"search",q="08:30")
                assert 'data-search-mode="scan"' in page(old,"/") # no NEW hits in OLD view
                assert "08:00" in page(old,"article",p="guides/shore.html")
                assert "08:30" in page(new,"article",p="guides/shore.html")
                assert "Из обновления" in page(new,"article",p="guides/shore.html")
                assert "Из основной книги" in page(new,"article",p="guides/reed.html")
                before=props(cmd("status",s))
                compact=props(cmd("unindex",s))
                assert compact["search_index_compacted"]=="true" and int(compact["search_index_bytes"])<int(before["search_index_bytes"])
                assert props(cmd("status",s))["search_index"]=="missing"
                assert 'data-search-mode="scan"' in page(new,"/")
                assert "guides/shore.html" in keys(cmd("search",s,"08:30"))
                assert props(cmd("index",s))["search_index"]=="ready"
    print("PASS: optional opt-in, scan/index identical match sets, Unicode, literal queries, short queries, ranking pages, interrupted rebuild rollback, stale/deleted entries, simultaneous pinned editions, live mode switch, and article provenance.")

