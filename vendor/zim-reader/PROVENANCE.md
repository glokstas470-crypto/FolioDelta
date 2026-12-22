# Vendored zim reader

This directory is a **library-only subset** of the published Rust crate [`zim` 0.5.0](https://crates.io/crates/zim/0.5.0), copyright its upstream authors. It is not the C++ libzim project and is not a new parser written by FolioDelta.

- Source crate: [zim-0.5.0.crate](https://static.crates.io/crates/zim/zim-0.5.0.crate), SHA-256 `63cffa116b0aaebeb94142acd0ad39c63ee9f6180a5729e5c02036b73b4b082e`.
- Upstream repository: [dignifiedquire/zim at 82b897e](https://github.com/dignifiedquire/zim/tree/82b897e479254601efdabc0f37c1cb9e7e20f7d3).
- All 11 `src/*.rs` library modules and both upstream license files are copied verbatim. The upstream executable sources, tooling, and development fixtures are not included; this directory does not provide those commands or their tests.
- The manifest is FolioDelta's: it selects only library dependencies, replaces the unmaintained `memmap` package with the API-compatible `memmap2` package under the existing import name, and does not compile the upstream CLI-only `stopwatch` / `num` / `rustc-serialize` chain. Runtime tests in the parent project cover the supported ZIM subset.
- Redistribution: see the unmodified [MIT license](LICENSE-MIT) and [Apache 2.0 license](LICENSE-APACHE). The parent application's MIT license does not supersede third-party licenses.

To verify the subset, unpack the source crate with the SHA-256 above and compare the 11 top-level `src/*.rs` files and both license files byte for byte. The Cargo manifest is deliberately different.
