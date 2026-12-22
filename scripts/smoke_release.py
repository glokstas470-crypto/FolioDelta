#!/usr/bin/env python3
"""Verify and run this system's freshly built ZIP, using only its shipped fixtures."""
import argparse
import os
from pathlib import Path
import queue
import subprocess
import tempfile
import threading
import urllib.parse
import urllib.request
from zipfile import ZipFile

from package import PREFIX, VERSION, verify_one


def serve(argv, env):
    with subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env) as proc:
        try:
            line = queue.Queue()
            threading.Thread(target=lambda: line.put(proc.stdout.readline()), daemon=True).start()
            url = line.get(timeout=20).decode("utf-8").strip()
            parts = urllib.parse.urlsplit(url)
            assert parts.scheme == "http" and parts.hostname == "127.0.0.1" and parts.port, url
            client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            with client.open(url, timeout=10) as r:
                assert r.status == 200 and r.read(30), "empty reader"
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def smoke(archive):
    windows = os.name == "nt"
    kind = "windows-x64" if windows else "linux-x64"
    verify_one(archive, kind)
    with tempfile.TemporaryDirectory(prefix="folio-release-") as td:
        tmp = Path(td)
        with ZipFile(archive) as z:
            # Verification rejects unsafe/duplicate names before extraction.
            z.extractall(tmp)
            if not windows:
                for i in z.infolist():
                    (tmp / i.filename).chmod((i.external_attr >> 16) & 0o777)
        root = tmp / f"{PREFIX}-{kind}"
        binary = root / ("foliodelta.exe" if windows else "foliodelta")
        env = dict(os.environ, FOLIODELTA_HOME=str(tmp / "test-library"))
        def run(*args):
            return subprocess.run([str(binary), *map(str, args)], env=env, check=True,
                                  stdout=subprocess.PIPE, timeout=30).stdout.decode("utf-8")
        assert run("--version").strip() == f"foliodelta {VERSION}"
        state = tmp / "state"
        base = root / "fixtures/base.zim"
        run("init", base, state)
        for n in (1, 2):
            prefix = root / "demo" / f"edition-{n}"
            offer = prefix.with_suffix(".offer")
            run("plan", state, offer, Path(str(offer) + ".sha256").read_text().strip())
            run("apply", state, prefix.with_suffix(".fdp"), prefix.with_suffix(".sha256").read_text().strip())
        run("index", state)
        assert "09:00" in run("read", state, "guides/shore.html")
        assert "guides/shore.html" in run("search", state, "09:00")
        serve([binary, "serve", state, "0"], env)
        if not windows:
            serve([root / "open-zim-linux.sh", base, "--no-browser"], env)
    print("PASS: archive manifests, actual executable version, two shipped updates and offers, indexed search and HTTP reader.")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("archive", type=Path)
    smoke(p.parse_args().archive)
