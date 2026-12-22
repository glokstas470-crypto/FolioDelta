#!/usr/bin/env python3
"""Exercise real HTTPS transfer interruption, HTTP Range resume and integrity checks.

Usage (from source): cargo build --release && python3 tests/e2e_fetch.py
Use a packaged CLI: python3 tests/e2e_fetch.py /path/to/foliodelta
Requires Python 3.8+, OpenSSL CLI 1.1.1+, system curl supporting CURL_CA_BUNDLE,
and the bundled base.zim/update-1.zim fixtures. No pip packages are needed.
Opens a loopback-only ephemeral port, generates a private temporary CA and leaf,
and passes the CA to this test's curl subprocess only. No outside network or
system trust-store changes. All generated keys, downloads and logs are temporary.
"""
import argparse
import hashlib
import http.server
import os
from pathlib import Path
import shutil
import socket
import ssl
import subprocess
import tempfile
import threading

ROOT = Path(__file__).resolve().parents[1]


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def make_tls(d):
    ca, key, leaf = d / "ca.pem", d / "leaf.key", d / "leaf.pem"
    ext = d / "extensions.cnf"
    ext.write_text("subjectAltName=IP:127.0.0.1,DNS:localhost\n"
                   "basicConstraints=critical,CA:FALSE\n"
                   "keyUsage=critical,digitalSignature,keyEncipherment\n"
                   "extendedKeyUsage=serverAuth\n", encoding="ascii")

    def openssl(*args):
        cmd = ["openssl", *map(str, args)]
        proc = subprocess.run(cmd, cwd=d, capture_output=True, text=True, timeout=45)
        require(proc.returncode == 0, "OpenSSL failed: " + proc.stderr[-1000:])

    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
            "-sha256", "-keyout", "ca.key", "-out", ca, "-subj", "/CN=FolioDelta test CA",
            "-addext", "basicConstraints=critical,CA:TRUE",
            "-addext", "keyUsage=critical,keyCertSign")
    openssl("req", "-newkey", "rsa:2048", "-nodes", "-keyout", key, "-out", "leaf.csr",
            "-subj", "/CN=localhost")
    openssl("x509", "-req", "-in", "leaf.csr", "-CA", ca, "-CAkey", "ca.key",
            "-set_serial", "2", "-days", "1", "-sha256", "-extfile", ext, "-out", leaf)
    return ca, key, leaf


def run_test(binary):
    for tool in ("openssl", "curl"):
        require(shutil.which(tool), "Missing executable on PATH: " + tool)
    require(binary.is_file(), f"Missing CLI: {binary}. Build it first or pass a path.")
    with tempfile.TemporaryDirectory(prefix="foliodelta-fetch-") as tmp:
        d = Path(tmp)
        # Test copies: the original immutable fixtures are not exposed for writing.
        base = d / "base.zim"
        shutil.copyfile(ROOT / "fixtures/base.zim", base)
        base_hash = hashlib.sha256(base.read_bytes()).digest()
        published, received = d / "published.fdp", d / "received.fdp"
        partial = d / "received.fdp.part"
        marker = d / "received.fdp.part.info"
        proc = subprocess.run([str(binary), "publish", str(base),
                               str(ROOT / "fixtures/update-1.zim"), str(published)],
                              capture_output=True, text=True, timeout=90)
        require(proc.returncode == 0, proc.stderr)
        payload = published.read_bytes()
        trusted = hashlib.sha256(payload).hexdigest()
        cut = len(payload) // 2
        require(0 < cut < len(payload), "fixture patch is too short")
        ca, key, leaf = make_tls(d)
        requests = []

        class Origin(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                if self.path != "/update.fdp":
                    self.send_error(404)
                    return
                requested = self.headers.get("Range")
                requests.append(requested)
                if len(requests) == 1 and requested is None:
                    self.send_response(200)
                    self.send_header("Content-Length", str(len(payload)))
                    self.send_header("Connection", "close")
                    self.end_headers()
                    self.wfile.write(payload[:cut])
                    self.wfile.flush()
                    self.close_connection = True
                    self.connection.shutdown(socket.SHUT_WR)
                elif len(requests) == 2 and requested == f"bytes={cut}-":
                    self.send_response(206)
                    self.send_header("Content-Range", f"bytes {cut}-{len(payload)-1}/{len(payload)}")
                    self.send_header("Content-Length", str(len(payload) - cut))
                    self.end_headers()
                    self.wfile.write(payload[cut:])
                else:
                    self.send_error(416, "unexpected range")

            def log_message(self, *args):
                pass

        with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Origin) as origin:
            tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            tls.load_cert_chain(str(leaf), str(key))
            origin.socket = tls.wrap_socket(origin.socket, server_side=True)
            worker = threading.Thread(target=origin.serve_forever, daemon=True)
            worker.start()
            try:
                # No proxy, ~/.curlrc (ignored by the CLI), or trust-store modification.
                env = {k: v for k, v in os.environ.items()
                       if k.lower() not in ("https_proxy", "http_proxy", "all_proxy", "sslkeylogfile")}
                env.update(CURL_CA_BUNDLE=str(ca), NO_PROXY="*", no_proxy="*")
                url = f"https://127.0.0.1:{origin.server_port}/update.fdp"

                def download():
                    return subprocess.run([str(binary), "fetch", url, str(received), trusted],
                                          env=env, capture_output=True, text=True, timeout=30)

                first = download()
                require(first.returncode != 0 and not received.exists(), first.stderr)
                require(partial.is_file() and partial.read_bytes() == payload[:cut],
                        "expected partial not preserved: " + first.stderr)
                second = download()
                require(second.returncode == 0, second.stderr)
                require(requests == [None, f"bytes={cut}-"], f"unexpected ranges: {requests}")
                require(received.read_bytes() == payload, "resumed file differs")
                require(not partial.exists() and not marker.exists(), "leftover partial or metadata")
                require(hashlib.sha256(base.read_bytes()).digest() == base_hash, "base changed")
            finally:
                origin.shutdown()
                worker.join()
        print(f"PASS: interrupted {cut}/{len(payload)}; sent Range: bytes={cut}-; "
              "HTTP 206; verified identical patch, cleaned partials, base unchanged.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    default = ROOT / "target/release" / ("foliodelta.exe" if os.name == "nt" else "foliodelta")
    parser.add_argument("binary", nargs="?", type=Path, default=default, help="optional explicit path to compiled CLI")
    run_test(parser.parse_args().binary.resolve())
