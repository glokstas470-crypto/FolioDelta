#!/usr/bin/env python3
"""Build/verify portable release ZIPs; Python 3.11+, standard library only.

--source, --linux PATH, --windows PATH build independent assets.
Passing both binaries also builds source (the original one-command interface).
--verify-set verifies all three ZIPs, then writes the outer SHA256SUMS.txt.
Nothing is uploaded. Use a dedicated output directory.
"""
import argparse
import hashlib
import os
from pathlib import Path
import re
import stat
import struct
import tempfile
import tomllib
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[a-zA-Z0-9.-]+)?", VERSION):
    raise ValueError("unexpected Cargo package version")
PREFIX = f"FolioDelta-{VERSION}"
KINDS = ("source", "linux-x64", "windows-x64")
COMMON = ["README.md", "README.ru.md", "START-HERE-RU.txt", "CHANGELOG.md",
          "CONTRIBUTING.md", "SECURITY.md", "VERIFY.md", "LICENSE",
          "THIRD-PARTY", "docs", "demo", "fixtures/base.zim", "fixtures/LICENSE-CC0.txt"]
SOURCE = [".github", ".gitignore", "Cargo.toml", "Cargo.lock", "src", "scripts", "tests",
          "fixtures/update-1.zim", "fixtures/update-2.zim", "fixtures/legacy-v01"]
EXTRA = ["START-HERE.txt", "CODE_OF_CONDUCT.md", "SUPPORT.md", "NOTICE", "CITATION.cff"]
SOURCE_EXTRA = [".gitattributes", ".editorconfig", "rust-toolchain.toml", "rustfmt.toml",
                "build.rs", ".cargo/config.toml", "native", "crates", "vendor"]
LAUNCHERS = {"linux-x64": ["demo-linux.sh", "open-zim-linux.sh"],
             "windows-x64": ["demo-windows.cmd", "open-zim-windows.cmd"]}
VENDOR_NOTICES = ["vendor/zim-reader/" + n for n in ("LICENSE-MIT", "LICENSE-APACHE", "PROVENANCE.md")]
EXECUTABLE = {"linux-x64": "foliodelta", "windows-x64": "foliodelta.exe"}
REQUIRED_DOCS = {"docs/DEPENDENCIES.md", "docs/ADVISORIES.md", "docs/ARCHITECTURE.md", "docs/ROADMAP.md", "docs/RELEASE.md",
                 "docs/patch-v3.md", "THIRD-PARTY/README.md", "THIRD-PARTY/MUSL-COPYRIGHT.txt",
                 "THIRD-PARTY/RUST-STANDARD-LIBRARY.html", "demo/edition-1.fdp",
                 "demo/edition-2.fdp", "demo/edition-1.offer", "demo/edition-2.offer"}
STAMP = (1980, 1, 1, 0, 0, 0)


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def contents(paths):
    found = {}
    for rel in paths:
        p = ROOT / rel
        check(not p.is_symlink() and p.exists(), f"missing or symlinked packaging input: {rel}")
        for f in sorted(p.rglob("*")) if p.is_dir() else (p,):
            name = f.relative_to(ROOT)
            if any(x in {"__pycache__", ".DS_Store", "Thumbs.db"} for x in name.parts) or f.suffix == ".pyc":
                continue
            check(not f.is_symlink(), f"unexpected symlink in allowlist: {name}")
            if f.is_file():
                key = name.as_posix()
                check(key not in found, f"duplicate input: {key}")
                found[key] = f
    return found


def check_binary(kind, b):
    # Do not silently relabel a valid older executable with a newer Cargo version.
    # This is a stale-build guard, not an authenticity proof. CI also runs it.
    check(f"foliodelta {VERSION}\n".encode() in b, "wrong or absent FolioDelta binary version banner")
    if kind == "linux-x64":
        check(len(b) >= 64 and b[:6] == b"\x7fELF\x02\x01" and struct.unpack_from("<H", b, 18)[0] == 62,
              "expected little-endian Linux x86-64 ELF")
        phoff = struct.unpack_from("<Q", b, 32)[0]
        stride, count = struct.unpack_from("<HH", b, 54)
        check(stride >= 56 and 0 < count <= 512 and phoff + count * stride <= len(b), "invalid ELF headers")
        for i in range(count):
            pos = phoff + stride*i
            typ, _, off, _, _, size = struct.unpack_from("<IIQQQQ", b, pos)
            check(typ != 3, "Linux release must be static: PT_INTERP present")
            if typ == 2:  # Static PIE may have a dynamic table; it must have no DT_NEEDED.
                check(off + size <= len(b) and size % 16 == 0, "invalid ELF dynamic table")
                for j in range(off, off + size, 16):
                    tag = struct.unpack_from("<q", b, j)[0]
                    if tag == 0:
                        break
                    check(tag != 1, "Linux release must be static: DT_NEEDED present")
    elif kind == "windows-x64":
        check(len(b) >= 64 and b[:2] == b"MZ", "expected Windows PE")
        p = struct.unpack_from("<I", b, 60)[0]
        check(p + 26 <= len(b) and b[p:p+4] == b"PE\0\0" and
              struct.unpack_from("<H", b, p+4)[0] == 0x8664 and
              struct.unpack_from("<H", b, p+24)[0] == 0x20b, "expected x86-64 PE32+")


def validate_payload(kind, names):
    required = REQUIRED_DOCS | set(VENDOR_NOTICES) | {x for x in COMMON if (ROOT / x).is_file()}
    check(required <= names, "missing release material: " + ", ".join(sorted(required - names)))
    for prefix in ("docs/brand/", "THIRD-PARTY/licenses/", "THIRD-PARTY/rust-licenses/",
                   "THIRD-PARTY/mpl-sources/"):
        check(any(n.startswith(prefix) for n in names), f"missing {prefix}")
    if kind == "source":
        check({"Cargo.lock", "src/main.rs", "scripts/package.py", ".github/workflows/verify.yml",
               ".github/workflows/release.yml", "fixtures/update-1.zim", "fixtures/update-2.zim",
               "tests/e2e_reader.py", "vendor/zim-reader/Cargo.toml", "vendor/zim-reader/src/lib.rs"}.issubset(names), "incomplete source archive")
    else:
        check(set(LAUNCHERS[kind] + [EXECUTABLE[kind]]) <= names, f"missing launchers for {kind}")
        check("fixtures/update-1.zim" not in names and "fixtures/update-2.zim" not in names,
              "reader release should only carry the immutable base plus compact patches")


def write_member(z, name, data, executable=False):
    info = ZipInfo(name, STAMP)
    info.compress_type = ZIP_DEFLATED
    info.create_system = 3
    info.external_attr = (stat.S_IFREG | (0o755 if executable else 0o644)) << 16
    z.writestr(info, data, compress_type=ZIP_DEFLATED, compresslevel=8)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def check_notices(z, subdir, names):
    """Cross-check the shipped notice inventory and exact MPL source against this Cargo.lock."""
    locked = {p["name"] + "-" + p["version"]: p for p in
              tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))["package"]
              if p.get("source", "").startswith("registry+")}
    text = z.read(subdir + "THIRD-PARTY/README.md").decode("utf-8")
    listed = dict(re.findall(r"^\| ([^| ]+) \| (.*?) \| \[source\]\(", text, re.M))
    check(set(listed) == set(locked), "THIRD-PARTY/README.md does not match the locked crate inventory")
    license_dirs = {n.split("/")[2] for n in names if n.startswith("THIRD-PARTY/licenses/") and n.count("/") >= 3}
    check(set(locked) <= license_dirs, "missing license text for: " + ", ".join(sorted(set(locked) - license_dirs)))
    for tag, license_text in listed.items():
        if "MPL" in license_text:
            n = f"THIRD-PARTY/mpl-sources/{tag}.crate"
            check(n in names and sha(z.read(subdir + n)) == locked[tag]["checksum"],
                  f"missing or incorrect exact MPL source archive: {tag}")


def verify_one(archive, kind):
    subdir = f"{PREFIX}-{kind}/"
    with ZipFile(archive) as z:
        keys = z.namelist()
        check(len(keys) == len(set(keys)) and all(k.startswith(subdir) for k in keys), "bad ZIP root or duplicates")
        names = {k[len(subdir):] for k in keys}
        check(all(n and "\\" not in n and not any(p in {"", ".", ".."} for p in n.split("/")) for n in names),
              "unsafe ZIP member")
        names.remove("SHA256SUMS.txt")
        validate_payload(kind, names)
        check_notices(z, subdir, names)
        lines = []
        for n in sorted(names):
            data = z.read(subdir + n)  # reads to EOF and validates CRC
            if n == EXECUTABLE.get(kind):
                check_binary(kind, data)
            lines.append(f"{sha(data)}  {n}\n")
        check(z.read(subdir + "SHA256SUMS.txt") == "".join(lines).encode(), "bad per-file hashes")


def build(dest, kind, binary=None):
    rels = COMMON + [x for x in EXTRA if (ROOT/x).is_file()]
    if kind == "source":
        rels += SOURCE + [x for x in SOURCE_EXTRA if (ROOT/x).exists()] + sum(LAUNCHERS.values(), [])
    else:
        rels += LAUNCHERS[kind] + VENDOR_NOTICES
    found = contents(rels)
    if binary is not None:
        check(binary.is_file(), f"missing binary: {binary}")
        found[EXECUTABLE[kind]] = binary
    validate_payload(kind, set(found))
    folder = f"{PREFIX}-{kind}"
    with tempfile.TemporaryDirectory(dir=dest) as d:
        stage = Path(d) / (folder + ".zip")
        with ZipFile(stage, "w") as z:
            lines = []
            for name, path in sorted(found.items()):
                data = path.read_bytes()
                if name.endswith(".cmd"):
                    data = data.replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
                if name == EXECUTABLE.get(kind):
                    check_binary(kind, data)
                write_member(z, folder + "/" + name, data, name == "foliodelta" or name.endswith(".sh"))
                lines.append(f"{sha(data)}  {name}\n")
            write_member(z, folder + "/SHA256SUMS.txt", "".join(lines).encode())
        verify_one(stage, kind)
        stage.replace(dest / stage.name)
    print(f"Prepared {dest / (folder + '.zip')}")


def verify_set(dest):
    expected = [dest / f"{PREFIX}-{k}.zip" for k in KINDS]
    check(set(expected) == set(dest.glob("*.zip")), "expected exactly this version's three release ZIPs")
    for kind, path in zip(KINDS, expected):
        verify_one(path, kind)
    sums = "".join(f"{sha(p.read_bytes())}  {p.name}\n" for p in sorted(expected))
    with tempfile.NamedTemporaryFile(dir=dest, delete=False) as f:
        f.write(sums.encode("utf-8"))
        name = f.name
    os.replace(name, dest / "SHA256SUMS.txt")
    print(sums, end="")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--output", type=Path, required=True)
    p.add_argument("--linux", type=Path, help="static x86-64 ELF executable")
    p.add_argument("--windows", type=Path, help="PE32+ x86-64 executable")
    p.add_argument("--source", action="store_true")
    p.add_argument("--verify-set", action="store_true")
    a = p.parse_args()
    if not (a.linux or a.windows or a.source or a.verify_set):
        p.error("select --linux, --windows, --source, or --verify-set")
    a.output.mkdir(parents=True, exist_ok=True)
    both = bool(a.linux and a.windows)
    if a.source or both:
        build(a.output, "source")
    if a.linux:
        build(a.output, "linux-x64", a.linux)
    if a.windows:
        build(a.output, "windows-x64", a.windows)
    if a.verify_set or both:
        verify_set(a.output)


if __name__ == "__main__":
    main()
