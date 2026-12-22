#!/usr/bin/env python3
"""End-to-end first run, update plan and reopening on Linux; no browser or network outside localhost.
Usage: python3 tests/e2e_library.py /path/to/foliodelta
Requires only Python 3.8+, the bundled fixtures and /bin/sh.
"""
import argparse
import hashlib
import os
from pathlib import Path
import selectors
import shutil
import subprocess
import tempfile
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parents[1]

def check(condition, msg):
    if not condition: raise AssertionError(msg)

def run(binary):
    with tempfile.TemporaryDirectory(prefix="foliodelta-personal-") as tmp:
        d = Path(tmp)
        bundle = d / "portable app & test"
        bundle.mkdir()
        cli = bundle / "foliodelta"
        shutil.copy2(binary, cli)
        launcher = bundle / "open-zim-linux.sh"
        shutil.copy2(ROOT / launcher.name, launcher)
        library = d / "моя библиотека & notes"
        env = dict(os.environ, FOLIODELTA_HOME=str(library))
        def cmd(*args, good=True):
            p = subprocess.run(list(map(str,args)), capture_output=True, text=True, env=env, timeout=30)
            check((p.returncode == 0) == good, f"{args}: {p.returncode} {p.stderr}")
            return p
        def serve(path):
            p = subprocess.Popen(["sh", launcher, path, "--no-browser"], env=env, stdout=subprocess.PIPE,
                                 stderr=subprocess.PIPE, text=True)
            try:
                with selectors.DefaultSelector() as sel:
                    sel.register(p.stdout, selectors.EVENT_READ)
                    check(sel.select(20), "timed out waiting for the local reader")
                address=p.stdout.readline().strip()
                check(urllib.parse.urlparse(address).hostname=="127.0.0.1",address)
                reader=urllib.request.build_opener(urllib.request.ProxyHandler({}))
                with reader.open(address,timeout=10) as page:
                    check(page.status==200 and page.read(), "empty local library")
            finally:
                p.terminate()
                try:p.communicate(timeout=5)
                except subprocess.TimeoutExpired:p.kill();p.communicate()

        cmd("sh",launcher,good=False)
        cmd("sh",launcher,"missing.zim","unsupported",good=False)
        cmd("sh",launcher,"missing.zim","--no-browser",good=False)
        check(not library.exists(), "invalid paths should not initialize a library")
        book = d / "Мой атлас & coast.zim"
        shutil.copy2(ROOT/"fixtures/base.zim",book)
        original = hashlib.sha256(book.read_bytes()).hexdigest()
        serve(book)
        located=cmd(cli,"library-state",book)
        state=Path(located.stdout.strip())
        check(state.name==original, "state not actually keyed by full source digest")
        check("SHA-256" not in located.stderr, "repeat lookup unnecessarily fingerprinted source")
        patch, offer = d/"summer.patch", d/"summer.offer"
        digest=cmd(cli,"offer",book,ROOT/"fixtures/update-1.zim",patch,offer).stdout.strip()
        check(digest==hashlib.sha256(offer.read_bytes()).hexdigest(),"incorrect offer digest")
        before=cmd(cli,"plan",state,offer,digest).stdout
        check("status=ready\n" in before and "removed=1\n" in before,before)
        trusted_patch=next(x.partition("=")[2] for x in before.splitlines() if x.startswith("patch_sha256="))
        check(trusted_patch==hashlib.sha256(patch.read_bytes()).hexdigest(),"offer/patch mismatch")
        cmd(cli,"apply",state,patch,trusted_patch)
        actual=cmd(cli,"read",state,"guides/shore.html").stdout
        check("08:30" in actual,"expected updated article")
        check("status=already-installed\n" in cmd(cli,"plan",state,offer,digest).stdout,"expected current edition")
        renamed=d/"renamed 100% & old archive.ZIM"
        book.rename(renamed)
        serve(renamed)
        check(cmd(cli,"library-state",renamed).stdout.strip()==str(state),"lost library after move")
        check(cmd(cli,"read",state,"guides/shore.html").stdout==actual,"lost update after move")
        check(hashlib.sha256(renamed.read_bytes()).hexdigest()==original,"source modified")
        print("PASS: authentic delta/offer, cold + warm library, path with spaces/&/Unicode, "
              "HTTP 200 on loopback, invalid args refused, update survives archive move, source unchanged.")
        print("\nSample reader plan:\n"+before)

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__,formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("binary",type=Path,help="path to the built executable")
    run(parser.parse_args().binary.resolve())
