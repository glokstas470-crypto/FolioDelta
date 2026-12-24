![FolioDelta: one archive, many editions](docs/brand/readme-banner.svg)

# An offline ZIM reader with incremental updates

**English** · [Русский](README.ru.md) · [Architecture](docs/ARCHITECTURE.md) · [Changelog](CHANGELOG.md)

Keep the ZIM you already have. When its publisher makes a new edition, FolioDelta can apply a small update alongside the original file. The reader sees the revised articles, images and redirects without downloading a second full archive. If the full archive is a better choice, the update plan tells you how the two downloads compare.

FolioDelta is written in Rust. Its reading interface is in Russian and runs in your browser at `127.0.0.1`. Reading and searching work offline; no account or hosted service is required.

> **0.2.1 dependency check:** The 0.2.1 lockfile had **0 vulnerability matches and 0 warnings** in the recorded RustSec snapshot (1,683 advisories). The 0.2.0 lockfile had 2 matches and 3 maintenance warnings. This checks known dependency advisories; it does not certify the application or an arbitrary ZIM. [Audit details and release checks](docs/ADVISORIES.md)

## Try it

**Starting from this source repository?** With a current stable Rust toolchain and a C compiler, run this from the repository root. Cargo may need internet access for dependencies on the first build.

```sh
cargo run --release --locked -- open-zim fixtures/base.zim --open
```

This builds the reader, opens the included *Field Atlas* and prints the local URL. The source tree is **not** a prebuilt application. You can use the same command with the path to your own supported ZIM. Press Ctrl+C in the terminal to stop the reader.

**Already evaluating a supplied portable x64 bundle?** Extract the **entire** bundle first; you do not need Rust.

| | Run the included two-update demo | Open your own ZIM |
|---|---|---|
| Windows | Double-click `demo-windows.cmd` | Drop the file onto `open-zim-windows.cmd` |
| Linux | `bash demo-linux.sh` | `bash open-zim-linux.sh "/path/to/book.zim"` |

The Windows instructions describe the bundle workflow; no native Windows desktop run has been verified for 0.2.1.

In the demo, search for `09:00`. It finds the new start time in the **body** of *Shore walk*. The article used to say `08:00`; the first update changed it to `08:30`, the second to `09:00`. *Old pier* is gone, but the map still opens locally. [Building and packaging](docs/RELEASE.md) · [What was tested](docs/RELEASE-CHECKS.md)

![The local search interface: “blue bridge” matches an article title and a sentence in another article](docs/reader-search.png)

*Captured on 0.2.0. The same demo search rendered identically in Linux Chromium with the 0.2.1 executable.*

## How an update reaches a reader

1. **The publisher compares two complete ZIMs.** `foliodelta offer old.zim new.zim update.fdp update.offer` creates a patch and a small description of it. The command prints the SHA-256 of the **offer**.
2. **The reader checks the offer first.** `foliodelta plan STATE update.offer TRUSTED_OFFER_SHA256` compares editions and download sizes. Get the expected offer digest through an independent trusted channel. A digest next to an untrusted file does not identify its publisher.
3. **Transfer only what you choose.** Bring the patch on removable storage, or explicitly run `foliodelta fetch HTTPS_URL update.fdp TRUSTED_PATCH_SHA256`. HTTPS fetching uses system curl and can resume when the server supports ranges. Use the **patch** digest from the verified plan, not the offer digest. Fetching never applies an update.
4. **Apply, then reopen.** `foliodelta apply STATE update.fdp TRUSTED_PATCH_SHA256` verifies the file and updates the local SQLite overlay in a transaction. A reader that is already open stays pinned to its old edition. Restart it to see the new one.

`STATE` is the local state directory, not the ZIM file. `foliodelta library-state book.zim` prints its path. The base ZIM remains necessary: the overlay presents updated content to FolioDelta; it does **not** export a byte-identical replacement ZIM for other readers.

## When a patch helps

These are measurements from the original **0.2.0**, not fresh benchmarks of 0.2.1 or an estimate for an arbitrary book. Sizes are bytes; the percentage is **patch ÷ complete new ZIM**, not disk space saved.

| Edition pair (2026) | Complete new ZIM | FolioDelta 0.2.0 patch | Share sent |
|---|---:|---:|---:|
| Afrikaans Wikibooks, Jul → Oct | 746,064 | 339,596 | 45.5% |
| Bulgarian Wikibooks, Jul → Oct | 4,288,326 | 486,831 | 11.4% |
| Azerbaijani Wikiquote, Apr → Jul | 19,235,504 | 358,637 | 1.9% |

Smaller transfers can take more CPU time to build and apply. Changed media, renamed entries and extensive rewrites can erase the advantage of a patch. Leave room for the base, the downloaded patch and the SQLite transaction, not just the final overlay. [Test inputs, timings, peak-space observations and reproduction steps](VERIFY.md)

## Search, storage and limits

**In this source version (not the 0.2.1 download): know part of the title?** In the local reader, tick **Только заголовки** (titles only), or run `foliodelta search STATE "blue bridge" --titles`. This checks article and redirect titles, not article bodies, and needs no search index. It follows the edition you opened; reopen the reader after an update. Leave the box unchecked to search full text.


- **Search works without an index.** Scan the current edition, or run `foliodelta index STATE` for ranked results with a count and highlighted matches. In the 0.2.0 benchmark, the optional index for a 4.29 MB Bulgarian Wikibooks archive occupied 19.79 MB. After an edition change, the reader falls back to a scan until you rebuild it. `foliodelta unindex STATE` removes the search data, not the book.
- **The reader renders articles, not arbitrary sites.** Text, tables, internal links and local PNG/JPEG/GIF/WebP images are supported; archive scripts and external assets are not loaded. [Catalogue](docs/reader-home.png) · [Article view](docs/reader-article.png)
- **Check compatibility before a large download.** The 0.2 series supports modern single-file ZIM 6.1+ with the C content namespace and uncompressed or Zstandard clusters, up to two million content entries subject to memory and size limits. A full English Wikipedia archive and Android are not validated targets. When upgrading a 0.1 library, back up the closed state directory before applying a 0.2 patch that migrates it.

## Project guide

[Architecture](docs/ARCHITECTURE.md) · [Patch format](docs/patch-v3.md) · [Release guide](docs/RELEASE.md) · [Roadmap](docs/ROADMAP.md) · [Changelog](CHANGELOG.md)  
[Reader guide (RU)](docs/READER.md) · [Personal library and update offers (RU)](docs/LIBRARY-RU.md)

Independent project; not an official Kiwix or Wikimedia client. FolioDelta’s own code is [MIT licensed](LICENSE); the original demo atlas is [CC0](fixtures/LICENSE-CC0.txt). See [third-party notices](THIRD-PARTY/README.md). External wiki archives are not included.
