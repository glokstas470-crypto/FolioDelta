# FolioDelta transport v2 and state format (v0.1)

The v0.2 application also accepts v3 and migrates state on demand: see [the v3 extension](patch-v3.md). This page describes v2 itself.

An edition ID is the 32-byte SHA-256 of the complete original ZIM file. The viewer overlays changes to content-namespace entries. It does **not** reproduce a new ZIM file byte for byte or update other namespaces such as the source ZIM's full-text index.

## Wire layout

All integers are little-endian. There is no JSON or executable content in the envelope. Article bodies are opaque bytes.

| Field | Encoding |
|---|---|
| Magic/version | Eight literal ASCII bytes `FOLIOD02` |
| Source edition, target edition | Two 32-byte digests |
| Compressed stream | Exactly one Zstandard frame containing zero or more records in strictly increasing UTF-8 path order, then one zero byte |
| End | EOF immediately after that frame. Extra bytes/frames are rejected. |

A string is a `u32` byte length followed by that many UTF-8 bytes (max 1 MiB). Entry keys and redirect targets are nonempty and cannot contain NUL. Keys are archive identifiers, never interpreted as filesystem paths by the overlay. Path keys omit the ZIM namespace prefix.

* **1, remove:** path.
* **2, put item:** path, title, MIME type, then a `u32` length and that many raw body bytes. Empty bodies are valid. Per-entry body length is limited to 256 MiB.
* **3, put redirect:** path, title, destination path.

The publisher streams records directly into one Zstandard level-9 frame with a checksum and 8 MiB window. A single compression context can exploit shared HTML and markup *across articles*. The decoded record stream may be at most 64 GiB and contain at most four million records; the decoder caps the Zstandard window at 32 MiB. There is no intermediate uncompressed patch file. The consumer stores independent compressed blocks as described below, so article reads do not need to decompress the transport. This release rejects the experimental FOLIOD01 envelope.

Copies of unchanged items are not transmitted. A renamed item or a changed title/MIME on an item may carry the whole item. Similarity-based binary edits inside individual blobs and shared-blob deduplication are not implemented. Different ZIM bytes with identical visible entries produce a minimal no-record edition transition; two byte-identical archives are rejected as a no-op.

## Publisher and consumer

Supply immutable source archives for the duration of publishing. The publisher scans path metadata and compares article bytes; it does not depend on header UUIDs, modification timestamps or a libzim checksum. It stages a completed patch beside the destination then publishes it without overwriting existing output. Distribute the resulting SHA-256 value through a separately trusted channel. **A digest is not a publisher signature.**

The consumer attaches a base archive by absolute path; it does not copy it. Do not replace, edit or move the base or manually edit the state database. On reader open and on applying an applicable patch, the immutable base is rehashed. This has a deliberate linear startup/read cost for large ZIMs. A reader holds one SQLite snapshot. Reopen to see the next committed edition.

The consumer verifies the expected digest before opening a write transaction, checks the source edition, parses strictly ordered records, validates the single compressed frame and each decoded record, and verifies the digest of the bytes it actually consumed. Changed records and the new edition are committed together using SQLite WAL and FULL synchronous mode. A bad patch, interrupted transaction, wrong source or repeated target does not select a partial new edition. WAL may temporarily grow, particularly while an old reader is open. A subsequent reader can see the new edition while an existing reader keeps its original view.

The target edition identifier is asserted by the trusted patch producer: the consumer cannot independently reconstruct or hash the exact target ZIM container. It can compare the effective article corpus against the complete target file in offline verification. The optional CLI fetch command can resume an explicitly requested HTTPS patch download and verify its independently trusted SHA-256. There is no signing/key-management system, arbitrary backward-update command, binary-diff engine, or SQLite corruption repair in v0.1.

## Local overlay (SQLite schema 2)

During application, the consumer streams successive changed bodies into one aggregate of at most 512 KiB. An article larger than 512 KiB (up to the wire limit) is stored as its own block; an empty item has no block. Each block is stored independently as checksummed Zstandard level 9, or raw when compression would not save space. An item row stores a block ID and byte range; redirects and tombstones store no body. One reader caches at most one decoded regular block. An oversized item bypasses that cache. Random access decodes one block, not the entire overlay or transport.

On replacement or deletion, a block still needed by another article stays in place, even if some of its ranges are obsolete. Blocks with no live references are collected in the same transaction as the update. SQLite FULL auto-vacuum can reclaim unused pages after commit; older readers can keep a WAL snapshot alive. No full repack of partially live blocks is performed. The overlay is additional to the retained original archive; neither its final size nor its temporary disk footprint is guaranteed to be smaller than a new ZIM.

Earlier prototype state (schema 1) is rejected rather than silently reinterpreted. There is no in-place migration: create a new state directory against the original base and replay trusted v2 patches. Do not discard the old state before verifying the replacement.

## Resource profile

Memory is not constant in archive size: metadata indexes grow with entry counts. Payload operations are per entry, not per whole archive. A changed body may occupy multiple buffers during comparison/compression; high-entropy data may not compress. Resource use also depends on how the ZIM reader decompresses clusters. Do not infer throughput or RAM use on a full Wikipedia edition from the bundled synthetic fixture.
