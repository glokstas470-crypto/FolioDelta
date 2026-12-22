# Roadmap

FolioDelta 0.2 is a reader with a working update format, not a replacement for the full Kiwix toolchain. The items below are investigation priorities, **not scheduled features**. Each has a practical way to decide whether it belongs in a later release.

| Question | Next useful evidence |
|---|---|
| **Does the packaged reader work on a real Windows desktop?** | Run the [native Windows smoke workflow](../.github/workflows/verify.yml), then open the extracted portable bundle on Windows x64. Check drag-and-drop with spaces and non-ASCII paths, browser launch, reopening after moving the original ZIM, and two sequential updates. Keep cross-compilation separate from runtime evidence. |
| **Where do small patches stop paying off?** | Test larger, image-heavy and substantially rewritten editions. Record patch/full size, publish/apply time, peak RSS, peak additional disk and final overlay across more than one transition. Compare against both 0.1 and transferring the whole new file. Publish cases where the full file wins. |
| **Can apply use less CPU without trading away memory?** | Profile decompression and reconstruction separately. A larger cache already reduced apply time in one experiment but more than doubled its peak RSS; it did not ship. Keep the same patch output and compare reader bytes against libzim before accepting another trade-off. |
| **Can indexed search fit smaller disks?** | Try denser ways to store searchable text. Measure build time, additional bytes and all-page latency against the existing scan and index. Preserve the set of matching paths, including short queries, and ensure an obsolete index is never used after an update. |

The [current measurements and their limits](../VERIFY.md) are the starting point for these comparisons. A small reproducible pair of redistributable ZIMs, exact source/target digests and the failing path or command are more useful than a speed estimate without inputs. Do not send a private book or its contents just to report a bug.

## Scope for now

- Keep the original ZIM immutable. A patched library is **not** a newly exported full ZIM; no binary round-trip or official-client compatibility is promised.
- Keep updates explicit and local-first. An independently trusted checksum is still required; there is no official feed, automatic installation or signing service.
- Do not infer mobile support, full-Wikipedia-scale performance, multipart/legacy codec support or unrestricted HTML playback from the desktop fixtures.
