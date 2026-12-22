# What is in FolioDelta 0.2.1?

The [MIT license](../LICENSE) applies to original FolioDelta code and documentation. It does **not** relicense third-party software, offline publications or toolchain runtimes. The shipped notices and source archives are part of the distribution; keep them with binary copies.

## Dependency inventory

The [registry table](../THIRD-PARTY/README.md) names every registry package and links to its exact upstream archive. [Machine-readable inventory](../THIRD-PARTY/locked-components.json) contains each original Cargo license declaration, version, archive SHA-256 and retained notice count. [RustSec review](ADVISORIES.md) is separate from this license inventory.

| Checked against the 0.2.1 source tree | Result |
|---|---|
| Cargo.lock SHA-256 | `c7b8e4c8507adeefed441bf52f64d953d2234ae59a4541b8620e8107440b9ce5` |
| Packages | 106: the app, 1 vendored library, and 104 crates.io packages |
| Registry verification | 104 original `.crate` digests match the lock; 201 retained crate notices compared with source or a pinned upstream supplement |
| Vendored library verification | All 11 Rust source files and 2 license files match published `zim-0.5.0.crate`. The manifest is intentionally different. |
| MPL covered source | 4 complete, unchanged upstream archives in [mpl-sources](../THIRD-PARTY/mpl-sources), each matching its registry digest |
| Local target graphs | 91 distinct packages for x86-64 Linux musl; 92 for x86-64 Windows MSVC or GNU-LLVM. Counts include the app, library, build dependencies and host procedural macros, not just linked runtime code. |

The local [ZIM reader](../vendor/zim-reader/PROVENANCE.md) is a library-only subset of [dignifiedquire/zim](https://github.com/dignifiedquire/zim/tree/82b897e479254601efdabc0f37c1cb9e7e20f7d3), MIT OR Apache-2.0. It is **not** openZIM’s C++ libzim. The new manifest omits upstream CLI dependencies and aliases `memmap2` under the previous import name; no upstream library source changed. Both [upstream license files](../vendor/zim-reader/) accompany binary packages as well. The source ZIP includes the library and changed manifest. It does not vendor every Cargo dependency: fetching locked dependencies once still requires network access unless the cache is populated.

## Terms worth noticing

* **MPL-2.0:** `cssparser 0.38.0`, `cssparser-macros 0.7.1`, `dtoa-short 0.3.5`, and `selectors 0.41.0`. Their complete exact source is included offline in all release ZIPs. The `.crate` files are gzip-compressed tar archives. Our project license does not replace the [MPL](https://www.mozilla.org/en-US/MPL/2.0/) for those files. Selectors embeds its notice in `lib.rs`.
* **License expressions are not all interchangeable:** `unicode-ident 1.0.27` has `(MIT OR Apache-2.0) AND Unicode-3.0`. `linux-raw-sys 0.12.1` and `rustix 1.1.7` each include an `Apache-2.0 WITH LLVM-exception` option alongside ordinary Apache-2.0 or MIT. `r-efi 7.2.0` offers MIT, Apache-2.0 or LGPL-2.1-or-later as alternatives. Its substantive license text is in `AUTHORS`. Historical `MIT/Apache-2.0` declarations are reproduced verbatim. An upstream choice, exception, or native-source notice is not a new license for the app.
* **SQLite:** `rusqlite 0.44.0` and the `libsqlite3-sys 0.41.0` wrapper are MIT. Cargo’s `bundled` feature selects the SQLite **3.55.0** amalgamation. Its header dedicates the C source to the public domain; see the [SQLite authors’ statement](https://sqlite.org/copyright.html). The Linux and Windows readers do not select SQLCipher or the optional WebAssembly implementation. The lock includes the latter’s dependencies anyway. The MIT text missing from the `rsqlite-vfs 0.2.0` tarball is retained from the [exact upstream revision](https://github.com/Spxg/sqlite-wasm-rs/blob/3d8318430bacd7d6a1aafdf5b5e54fb0fee8d451/LICENSE) recorded by Cargo.
* **Compression:** `zstd-sys 2.2.0+zstd.1.6.0` declares `BSD-3-Clause AND BSD-2-Clause`. Its upstream Zstandard 1.6.0 files offer BSD or GPLv2; FolioDelta relies on the BSD option, preserving BSD terms for legacy decoder code and the xxHash notice. `lzma-sys 0.1.20` declares MIT/Apache-2.0 for the wrapper and contains XZ Utils **5.2.5**. That release's [COPYING](../THIRD-PARTY/licenses/lzma-sys-0.1.20/xz-5.2/COPYING) identifies liblzma as public domain and separately describes scripts, tools and build files carrying different terms. The reader does not distribute XZ’s command-line tools. Upstream GPL/LGPL texts remain in the notices rather than being discarded.
* Other declarations include ISC (`ego-tree`, `scraper`), Zlib (`foldhash`), BSD-3-Clause and Unlicense OR MIT. The complete expressions and original notices, not this summary, are the reference.

## Runtimes, external tools and content

| Scope | What is and is not distributed |
|---|---|
| Rust 1.100.1 | The [standard-library copyright compilation](../THIRD-PARTY/RUST-STANDARD-LIBRARY.html) is copied from this compiler's installed documentation. [License texts](../THIRD-PARTY/rust-licenses) include LLVM/GCC exceptions. Compiler/tool binaries are not in the release ZIP. |
| Linux static release | The local Rust musl target's libc identifies itself as musl 1.2.5. [Original musl COPYRIGHT](../THIRD-PARTY/toolchains/musl-1.2.5-COPYRIGHT) (from the [upstream source archive in Debian](https://deb.debian.org/debian/pool/main/m/musl/musl_1.2.5.orig.tar.gz), SHA-256 `a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4`) includes per-file terms; [Debian's copyright compilation](../THIRD-PARTY/MUSL-COPYRIGHT.txt) is also retained. A developer’s native GNU/Linux build is not the static musl release. |
| Windows GNU-LLVM cross-build | The [LLVM notice](../THIRD-PARTY/WINDOWS-TOOLCHAIN-LICENSE.txt) and actual [MinGW-w64 notices](../THIRD-PARTY/toolchains/mingw-w64) were taken from the local LLVM-MinGW distribution. They cover different components; the LLVM notice alone is not the MinGW-w64 runtime notice. See [upstream licensing](https://www.mingw-w64.org/license/). These apply to this toolchain, not to an MSVC release. |
| Windows native release workflow | The [workflow](../.github/workflows/release.yml) instead requests `x86_64-pc-windows-msvc` and static CRT linkage on a Windows runner. A local GNU-LLVM binary and its notices do not verify or license a future MSVC artifact. Inspect the resulting executable/actual distribution before publishing. Do not add redistributable DLLs or installers on the strength of this inventory; [Microsoft’s distribution terms](https://learn.microsoft.com/en-us/cpp/windows/redistributing-visual-cpp-files) are separate. No standalone VS installer, CRT DLL or SDK is in the packaging allowlist. |
| QA, external programs | [python-libzim 4.1.0](https://pypi.org/project/libzim/4.1.0/) is a separately installed GPL-3.0-or-later fixture writer/test oracle, not a component of the Rust reader. Neither its wheel nor openZIM tools are packaged. The fetch command calls the user's HTTPS-capable curl; an optional browser opener uses the user's browser. No curl executable, browser, external fonts or real Wikimedia snapshots are included. |
| Demo and images | [Field Atlas generator](../scripts/fixtures.py) makes a fictional demonstration: text and a generated map. Its entries, demo patches and their fictional content are distributed with the [CC0 dedication](../fixtures/LICENSE-CC0.txt). Documentation screenshots show the reader with Field Atlas. [Project brand artwork](brand/README.md) is supplied under the project license. The banner, mark and social preview are not third-party logos. |

Names such as Kiwix, Wikimedia and openZIM identify software, publishers or formats; they do not imply affiliation, certification or endorsement. A real archive or patch may carry someone else’s content license; the transfer format does not grant rights to redistribute it. No trademark-availability search or legal certification is asserted here.

## Reproduce the checks

From an extracted **source** release, Python 3.11 or later:

```sh
python3 scripts/audit_licenses.py
# One-time network step, if the registry archive cache is not populated:
cargo fetch --locked
# All audit operations below are local/read-only unless --refresh is supplied:
python3 scripts/audit_licenses.py --registry-cache "${CARGO_HOME:-$HOME/.cargo}/registry/cache"
python3 scripts/audit_licenses.py --vendor-crate /path/to/zim-0.5.0.crate
python3 scripts/audit_licenses.py --zip /path/to/FolioDelta-0.2.1-linux-x64.zip
```

Obtain the optional original [zim archive](https://static.crates.io/crates/zim/zim-0.5.0.crate) separately: SHA-256 `63cffa116b0aaebeb94142acd0ad39c63ee9f6180a5729e5c02036b73b4b082e`. The default check needs no Cargo installation or network. It compares the vendored files against verified source digests, checks for stale or missing registry packages and validates the shipped notice tree, including all MPL archives. With the registry cache it additionally recalculates all registry digests and compares the original manifest declarations, notice names and bytes. Repeating `--zip` checks multiple release notice trees. To reproduce target counts, use `cargo tree --locked --offline --target TARGET -e normal,build --prefix none --format '{p}'` and count distinct package identities, ignoring the repeated-subtree marker.

After an intentional dependency change, review upstream declarations, retain new embedded or separately published notices, and run `python3 scripts/release_notices.py` with a populated Cargo cache. The refresh replaces the previous generated directories rather than accumulating obsolete notices. Inspect the diff, rerun the read-only checks and update this document. Checksums verify file identity; they neither prove legal clearance nor establish the authorship of every file or actual linkage of every target.
