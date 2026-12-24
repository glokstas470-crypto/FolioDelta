# Changelog

## Unreleased

- Search article and redirect titles without building a disk index. Tick **Только заголовки** in the reader, or use `search STATE QUERY --titles`. Default full-text search, existing indexes and update formats are unchanged.

## 0.2.1 — dependency maintenance and repository release kit

- Updated bundled SQLite to 3.55.0, replaced the obsolete memory-map dependency, and removed an unused upstream CLI timer and its old JSON chain without changing the ZIM reader's 11 upstream module files.
- A check of the same 1,683-advisory RustSec snapshot changed from **2 matches and 3 warnings** on the original 0.2.0 lockfile to **0 and 0** on 0.2.1; the lock went from 176 to 106 records. No advisories were ignored. See [scope, versions and caveats](docs/ADVISORIES.md).
- Added English/Russian onboarding, original branding and real UI screenshots, a scoped roadmap, reproducible notices and Linux/Windows CI and release-asset workflows. The release workflow prepares checked ZIPs; it does not publish a release or sign binaries.
- This is not a new patch format or a claim of faster I/O. The historical 0.2.0 benchmarks below remain labeled. See [0.2.1 verification](docs/VERIFICATION-0.2.1.md) and [publisher checklist](docs/RELEASE.md).


## 0.2.0

### Changed since 0.1.0

- **Smaller transfers for edits inside an article.** The publisher now compares two fully compressed candidates and emits the smaller one: the 0.1 whole-item format (`FOLIOD02`) or a format that can reuse bytes from the previous item at the same path (`FOLIOD03`). The client checks each reconstructed item's size and digest. Renaming an article is still a deletion and an addition, not a cross-path copy.
- **A decision before download.** `offer OLD.zim NEW.zim PATCH OFFER` creates both files and prints the **offer** digest. `plan STATE OFFER TRUSTED_OFFER_SHA256` works without the patch: it shows edition compatibility, additions/changes/deletions, actual transfer sizes and a disk-space advisory. Use the **patch** digest from the trusted plan for `fetch` or `apply`. Neither planning nor downloading installs an update.
- **An optional index for repeated searches.** `index STATE` builds it; a missing or outdated index falls back to scanning. Rebuild after switching editions, or run `unindex STATE` to reclaim space. The index is not needed to read or update books.
- **A personal-library launcher.** Open your own ZIM via the Linux script or by dropping it onto the Windows launcher. State is separate from the archive and keyed by its full SHA-256. Reopening the same bytes from a new location keeps the existing overlay.

### What the measurements show

Wire bytes for real transitions, compared with the **released 0.1.0** implementation:

| Edition pair | 0.1 patch | 0.2 patch | Full new ZIM |
|---|---:|---:|---:|
| Afrikaans Wikibooks, Jul → Oct 2026 | 489,458 | 339,596 | 746,064 |
| Bulgarian Wikibooks, Jul → Oct 2026 | 1,915,347 | 486,831 | 4,288,326 |
| Azerbaijani Wikiquote, Apr → Jul 2026 | 7,820,350 | 358,637 | 19,235,504 |

On the Wikiquote pair, saving 95.4% of the **old patch's** bytes had a cost: publication took 17.56 → 28.47 s and application 1.41 → 13.46 s in one Linux x64 GNU release run. On the smaller Afrikaans pair the observed additional peak space, including the patch and transaction files, **still exceeded the new ZIM's size**. Do not infer install space or CPU time from download size.

For the query `Perl` on Bulgarian Wikibooks, all results from the warm local reader took a median 2,068 ms with 0.1's scan and 4.02 ms with 0.2's index. The index took 2.20 s to build and occupied 19,787,776 additional bytes for a 4,288,326-byte book. Results depend strongly on the query. [All four queries, test conditions, archive digests and reproduction commands](VERIFY.md).

### Try it, or upgrade

- **First demo:** extract the whole platform ZIP. Run `bash demo-linux.sh` on Linux x64 or open `demo-windows.cmd` on Windows x64. The demo applies both bundled patches to the original sample in a temporary library. Search for `09:00` and open **Shore walk** to see the revised article. No account, network download or system curl is needed for the demo.
- **Existing 0.1 library:** stop its reader and keep the original ZIM. Back up the entire state directory while nothing is writing. Use the 0.2 binary with that **same** directory: `foliodelta status STATE` then `foliodelta serve STATE 0 --open`. Do **not** run `init` over it. Both untouched and already-patched 0.1 states, plus genuine 0.1-generated patches, were tested moving **forward**. Do not use 0.1 to read v3 patches or depend on downgrading a modified state. To revert, restore the backup with its matching base.
- **Platform evidence:** the static musl Linux x64 download was run and tested. The Windows x64 executable was cross-built; native Windows runtime/GUI validation was **not** completed for this release. The archives are unsigned. Obtain binaries through a trusted channel or build from reviewed source if your environment requires it; do not disable OS protections. A checksum inside a ZIP is not a publisher signature.

## 0.1.0

First usable release: a read-only modern ZIM base, a transactional SQLite overlay, per-entry add/replace/delete and redirects, explicit HTTPS patch fetch with resume, and a loopback reader with scan-based text search. `FOLIOD02` carries the full contents of each changed item, even when only a small part was edited. The two original tiny atlas patches are retained under [legacy fixtures](fixtures/legacy-v01/) to test forward compatibility.
