# FolioDelta 0.2.1: release verification

0.2.1 retains the 0.2 patch formats and upgrades dependency implementations. Historical speed and space measurements are in [VERIFY.md](../VERIFY.md); do not mistake them for newly measured 0.2.1 performance. See the [dependency advisory check](ADVISORIES.md) for the pinned RustSec snapshot, and [release procedure](RELEASE.md) for independent post-build gates.

## What was actually run

| Release gate | Result in the local Linux build environment |
|---|---|
| Code and Rust tests | Rust 1.100.1 release build, format check, strict Clippy, 27 ordinary tests passed. The separate optional openZIM climate corpus passed: all 20,551 content entries matched its independently generated libzim reference. |
| Real edition transitions | Six genuine snapshots from the three pairs below. An independent Python libzim 4.1.0 reader and test-only Rust projector compared every displayed path/title, entry kind, MIME or direct redirect target, and resolved-content digest. All matched; approximately 50 public CLI reads per archive were also compared. Rejected wrong digest, truncated and repeated/out-of-sequence updates; base files stayed unchanged. |
| Upgrade | An actual 0.2.0-created updated library **and its existing SQLite full-text index** opened in 0.2.1. An old patch applied, old search results disappeared and the freshly built index found the new text. An actual 0.1 binary supplied separate legacy-state and patch tests. |
| Reader in Chromium | On Linux, `09:00` → article → internal link worked in a genuine browser, with source labels, added/deleted paths, a working raster image and expected 404. All 43 observed page requests went to that session's loopback origin; no page errors. No horizontal overflow at 360/768/1100 CSS pixels. All three 1440×900 original UI screenshots were reproduced pixel for pixel. This is a demonstration on the included fixture, not proof of safety of arbitrary files. |
| CLI, index and transport | Real CLI/HTTP tests exercised search and updates, scan↔index match sets, stale index fallback, current-edition scoping, private-library first run/reopen after moving a ZIM, and interrupted download. The local HTTPS test observed Range `bytes=253-` and 206, recovered all 507 original bytes and checked the digest. |
| Linux portable package | The actual built x64 ELF is static PIE (no interpreter or shared-library dependency), and ran after a clean ZIP extraction with the launcher and demo updates, index, article and HTTP tests. The separate GNU executable was used for the six-archive comparison. |
| Windows portable package | Cross-compiled x64 PE32+ target `x86_64-pc-windows-gnullvm`; inspected imports showed Windows system/UCRT libraries. A native desktop Windows launch **was not performed**. The GitHub release workflow is configured for a distinct native MSVC build, which must be executed and checked separately. These executables are unsigned. |
| Distribution | `actionlint 1.7.9` checked both Actions workflows locally. Source and binary ZIPs have per-file checksums; the public-release ZIP set gets an additional outer manifest. GitHub-hosted jobs and remote publication were not executed in this preparation. |
| Dependencies | Both original vulnerability matches and all three maintenance warnings are absent in the final lockfile against the dated snapshot. 104 registry source archives were checked against their locked digests. Exact MPL packages and notices are retained. See [advisories](ADVISORIES.md) and [notices](DEPENDENCIES.md). |

## What happened on the identical real inputs

These are **fresh 0.2.1 patch-size and functional checks**, not new CPU, disk or speed benchmarks. The byte counts match the three previously measured 0.2.0 patch sizes. Archive hashes and dates are recorded in the [historical input table](../VERIFY.md).

| Old → new book | Old paths → new paths checked | New ZIM bytes | Generated patch bytes |
|---|---:|---:|---:|
| Afrikaans Wikibooks, July → October 2026 | 295 → 357 | 746,064 | 339,596 |
| Bulgarian Wikibooks, July → October 2026 | 1,304 → 882 | 4,288,326 | 486,831 |
| Azerbaijani Wikiquote, April → July 2026 | 6,073 → 5,986 | 19,235,504 | 358,637 |

These are 14,897 entry observations across six snapshots, **not** 14,897 unique articles. A full English Wikipedia book, Android, native macOS and a native Windows desktop were not tested. A real power-off or independent security audit was not performed.

## Reproduce

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --release --all-targets
cargo build --locked --release
python3 tests/e2e_reader.py target/release/foliodelta
python3 tests/reader_index.py target/release/foliodelta
python3 tests/e2e_fetch.py target/release/foliodelta
python3 scripts/check_repository.py
```

Optional: install the independent test-only Python dependency `libzim==4.1.0`, supply the two exact ZIMs from the historical input table and run:

```sh
python3 tests/build_qa_projector.py
python3 tests/e2e_projection.py target/release/foliodelta OLD.zim NEW.zim --projector target/release/fd-qa-projector
python3 tests/e2e_021_upgrade.py /path/to/actual-0.2.0-binary target/release/foliodelta
```

The three public wiki pairs and the optional climate dataset are **not** included in the distribution. No account, patch server, analytics or paid service is needed for the bundled demo.
