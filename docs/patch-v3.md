# FolioDelta 0.2: adaptive wire formats and immutable-base reconstruction

The 0.2 reader accepts both `FOLIOD02` ([v2 specification](patch-v2.md)) and `FOLIOD03`. It attaches an unchanged ZIM, not a full copy of the target container. SHA-256 of the **whole** immutable source and target ZIMs identifies each transition. The consumer verifies an independently trusted SHA-256 of the patch; this is not a signature.

## Wire v3

V3 differs from v2 in the eight-byte magic and one additional record type. Header lengths, sorted path order, UTF-8 string encoding, the single bounded/checksummed Zstandard frame and strict EOF are unchanged. Operations 1 (remove), 2 (put item) and 3 (put redirect) are unchanged. Operation **4** means: put a new item reconstructed from the **previous edition's direct item at exactly the same path**. Redirects and missing entries cannot serve as sources.

After the opcode, encode the path, title and MIME strings just as for an item. Next comes a little-endian u32 recipe length and that many bytes. Each recipe contains:

1. Little-endian u32 **result length**, then 32 raw bytes of SHA-256 of the **complete reconstructed article**.
2. A sequence of instructions. Type 0: u32 source offset, u32 byte count, copy the specified range from the previous article. Type 1: u32 byte count, followed by that many literal bytes. Instructions produce bytes in order and cannot reference partially reconstructed output.
3. No terminal instruction. All provided recipe bytes must be consumed, all counts must be positive, and the exact output length **and digest** must match. All integers are little-endian.

Source, result and recipe are each limited to 8 MiB. No more than 65,536 instructions are accepted for one item. The entire patch is limited to four million sorted records, 64 GiB of decoded transport and independently 64 GiB cumulatively restored body bytes. Larger ordinary items can still travel using op 2 (up to 256 MiB, subject to archive-reader limits). Wrong source edition, a missing source item, invalid spans, incorrect output digest, trailing data or interrupted application cannot commit a partially updated edition.

## How the producer chooses

For common paths with different bytes or metadata, the producer finds identical prefixes/suffixes and matching 16-byte anchors indexed every 32 bytes in the old item. Long matches are emitted as copies; other bytes remain literals. It does not try to describe edits to packed media semantically. The index and output recipe belong to a single item, not to the archive. Small or unsuitable candidates remain whole bodies. Deleted/renamed paths are not cross-path deduplicated.

A single traversal of the old/new catalogs feeds two temporary transport files on the **publisher**: the original v2 whole-body stream, and v3 with accepted recipes. Both are fully compressed before choosing the smaller *complete file*, favoring v2 on ties. This prevents regressions in wire size versus the same v2 encoder; it does not guarantee beating a full ZIM. The publisher spends additional CPU, compression memory and temporary disk to make that decision. The **client** only downloads one patch.

## Reader storage and compatibility

Fresh and existing v0.1 schema-2 states remain readable. On the first successful v3 application the transaction adds a default-false `base_delta` flag to item records. No existing ZIM or whole payload table is copied. If migration or validation fails, the prior schema and edition remain intact. A migrated state requires v0.2; v0.1 cannot read schema 3. V2 updates can be applied both before and after migration.

A base-relative row contains a recipe sliced from the same independently compressed 512 KiB group storage used for other payloads. Reading that item loads the original same-key item from the **immutable base ZIM**, expands the recipe once and verifies the result digest. For a second or later update the consumer first expands against the *actual previous visible item*, then recompiles a single recipe against the original base if worthwhile. If the item does not exist as a direct item in the immutable base, or base-relative storage is unsuitable, the consumer stores the materialized result instead. On-disk recipes never refer to other overlay rows. No intermediate target ZIM is needed.

A reader stays pinned to its previously committed edition. Overlays can retain partially live compressed blocks; completely unreferenced blocks are reclaimed transactionally. `Reader::origin` reports the direct catalog row as `base`, `overlay`, or `base-delta`; a redirect's own location may differ from its destination's. WAL and patches occupy temporary disk in addition to the immutable base and final overlay. No fixed peak-space or throughput claim applies to other archives.
