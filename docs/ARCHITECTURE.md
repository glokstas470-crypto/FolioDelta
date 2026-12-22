# How FolioDelta reads an updated book

FolioDelta keeps the original `.zim` and stores what changed beside it. The question the reader answers is **“What does this path contain in the current edition?”**, not “How do I recreate the publisher's new ZIM byte for byte?” A client can follow several updates without obtaining a second full container. A publisher still needs **both** full editions to create each update.

```text
PUBLISHER                                       READER
old.zim + new.zim                        original.zim (read only)
        |                                         |
  publish / offer                         verified base + overlay.sqlite3
        |                                         |
        +-- patch.fdp ------- file / fetch ---> apply (one transaction)
        |                                         |
        +-- edition.offer ---------------> plan   +--> committed edition
              ^                                          |
              |                              list / read / search / serve
        trusted offer SHA-256                       optional search index
        via a separate channel
```

The arrows are file transfers, not connections to a FolioDelta service. You can move the offer and patch on a USB drive. `plan` neither fetches nor applies; `fetch` does not install.

## One transition, from producer to reader

1. **Identify the editions.** SHA-256 of each *complete* ZIM names the source and target. [The archive adapter](../src/archive.rs) reads content-namespace entries: path, title, item/MIME or redirect target. It supports modern single-file ZIMs with raw or Zstandard clusters. Examples of enforced limits are 64 MiB per decoded compressed cluster, 256 MiB per item and two million content entries. Multipart archives and older codecs are outside this reader's scope.
2. **Choose the smaller patch.** [The publisher](../src/core.rs) compares the path-sorted catalogs, omits unchanged entries, records deletions explicitly and emits changed items or redirects. It compresses two complete candidate streams: v2 whole items, and v3 with optional same-path copy/literal recipes. It keeps whichever file is smaller (v2 on a tie). A recipe references the previous item's bytes, never an unrelated article; reconstruction checks the result length and digest. See the exact [v2](patch-v2.md) and [v3](patch-v3.md) formats.
3. **Decide whether to transfer it.** [An offer](../src/offers.rs) describes both edition IDs, the patch digest, file sizes and change counts. Given a separately trusted offer digest, `plan` reports whether the current edition matches, how many bytes would be transferred, and the available space on the **state** volume. This is not a reservation or a guarantee that SQLite's write journal will fit. Optional [HTTPS fetch](../src/transfer.rs) uses system curl to resume a partial file, verifies its digest and refuses to overwrite an existing final file.
4. **Commit or stay on the old edition.** `apply` verifies the patch digest, current edition and immutable base. The records, edition history and new head are written in one SQLite transaction; a failed check before commit leaves the old head intact. Changed bodies can be stored in compressed blocks or as recipes against the **original base**. Recipes are not left dependent on an unbounded chain of older overlays. A deletion hides the old path; it does not remove it from the source ZIM.
5. **Read a consistent snapshot.** The effective reader checks the overlay first and falls back to the base. Existing reader sessions remain on the edition they opened; restart the local server after updating to see the new one. This is why a check against the complete target verifies **paths, metadata, redirects and returned bytes**, rather than comparing two containers.

## Local storage and the browser

| Component | What it owns |
|---|---|
| [Library lookup](../src/library.rs) | Private, per-user state named by the base's full digest. Path/stat hints help find existing state after launch; a hint is not accepted as proof of the archive bytes for a reading session. |
| [Search](../src/search.rs) | A separate, optional SQLite FTS5 trigram index of reader-visible text. The index is tied to the source edition and search format. If it is missing or stale, search scans instead. `unindex` removes derived data only. |
| [Local HTTP reader](../src/web.rs) and [article projection](../src/reader_text.rs) | A server bound to `127.0.0.1`. It renders its own pages from archive content, not the archive's active website: no archive scripts, remote subresources or arbitrary styles. `read` remains the way to get an item's raw bytes. |

There is no account, telemetry endpoint, automatic update feed or publisher-signing infrastructure in this release. A hash sent beside an untrusted download can detect accidental damage; it does not establish who supplied it. Aside from explicitly requested HTTPS fetches, reading and updating require no external connection. The local browser interface does use loopback HTTP.

For measured costs and independent archive comparisons, see the [verification record](../VERIFY.md). For operating a personal library, see the [reader guide (Russian)](LIBRARY-RU.md).
