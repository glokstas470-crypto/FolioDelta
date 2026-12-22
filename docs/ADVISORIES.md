# Dependency advisory checks

The GitHub release candidate is a separate maintenance revision. **Do not substitute the original 0.2.0 binaries for a 0.2.1 package.** Their lockfile and binary contents differ.

## 0.2.1 result (2026-12-22)

**0 vulnerability matches, 0 warnings.** The same official RustSec database and cargo-audit version examined the final 106 lockfile records (104 registry packages, the application and one vendored library). No ignored IDs, target filters or exemptions. The second run using the normal yanked-package check also exited successfully with no warnings. Specifically:

- `rusqlite 0.44.0` now uses `libsqlite3-sys 0.41.0` and bundled SQLite 3.55.0.
- The [library-only ZIM manifest](../vendor/zim-reader/Cargo.toml) uses the original, unmodified upstream 0.5.0 reader module files and their original licenses. It no longer pulls in optional-for-this-product upstream command-line utilities' timer and old serialization chain. The retained reader uses `memmap2 0.9.12` in place of the obsolete `memmap` crate.
- `scraper 0.29.0` replaces the earlier parser dependency graph. The previous `fxhash`, `memmap` and `rustc-serialize` records are absent. See the [license inventory](DEPENDENCIES.md) and [functional verification](VERIFICATION-0.2.1.md).

To reproduce the **same** snapshot: check out the public advisory DB at the commit below into a local directory, use cargo-audit 0.23.0, then run `cargo audit --no-fetch --db /path/to/advisory-db --file Cargo.lock` from the extracted source. In contrast, release-time maintenance should normally check the newest database. Verification of registry checksums and source notices is a separate operation.

## What the original 0.2.0 lockfile contained

A real Cargo Audit 0.23.0 check against [RustSec's advisory database at commit 29d9e4e8](https://github.com/RustSec/advisory-db/tree/29d9e4e844651b31bd6068413007e75158cdb6e4) on 2026-12-22 examined 176 lockfile records, including the application, against 1,683 advisories. No advisory was ignored. The original lockfile had two matches:

| Dependency in 0.2.0 | Cargo dependency path | What to do |
|---|---|---|
| `libsqlite3-sys 0.30.1` | Direct dependency on `rusqlite 0.32.1`, with bundled SQLite | Move to a version bundling fixed SQLite (`libsqlite3-sys >=0.39.0`). Never obtain private reader state/SQLite databases from untrusted publishers. [RUSTSEC-2026-0459](https://rustsec.org/advisories/RUSTSEC-2026-0459.html) |
| `rustc-serialize 0.3.25` | `zim 0.5.0 → stopwatch → num` and its older numeric dependencies | Remove the unused CLI-only timer dependency path rather than suppressing the advisory. The lockfile match is real; exposure of the affected JSON parser in the original reader has not been established. [RUSTSEC-2022-0004](https://rustsec.org/advisories/RUSTSEC-2022-0004.html) |

RustSec also flagged three unmaintained crates in that original lockfile: `fxhash`, `memmap`, and `rustc-serialize`. These maintenance signals are not three additional confirmed exploitable flaws. The original 0.2.0 release and its measurements are preserved separately; they should not be described as patched.

## Recheck before a future release

Use the current [official cargo-audit release](https://github.com/RustSec/rustsec/tree/main/cargo-audit) with a freshly updated official advisory database. Preserve the inspected lockfile and database commit; review maintenance warnings rather than hiding them. Also inspect native code/toolchain notices, reader limits and the actual release artifacts. This is a lockfile advisory check, not an audit of every line in an archive, the application, SQLite, codecs, compiler or operating system. New advisories may be published at any time.
