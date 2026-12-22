# Contributing

The goal is a usable offline book whose edition can change without replacing the whole archive. Correctness and bounded resource use come before impressive patch ratios. Please discuss large format or compatibility changes before submitting them.

## Local check

Use a current stable Rust toolchain, Cargo, a C compiler for native dependencies and Python 3 for the integration tests. The release checks used Rust **1.100.1**. Internet is needed to populate Cargo's cache, not to read the bundled demo. Use a writable project checkout in a path you control.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo build --locked --release
python3 tests/e2e_reader.py target/release/foliodelta
```

On Windows use `python tests/e2e_reader.py target\release\foliodelta.exe`. The end-to-end test starts a loopback server and checks the visible book, search and updates without a public web service. The optional external-corpus oracle is separate; see [verification](VERIFY.md). For demo and first-run instructions see the [README](README.md).

## What a useful change includes

- State which reader, publisher or compatibility problem the change solves. Add regression tests for the old failure, not only the happy path. Avoid changing shipped edition IDs or fixtures as a side effect.
- For a format change, explain what a 0.1 or 0.2 reader does with the new bytes. Preserve a working previous edition on failure. Separate publisher cost from reader cost.
- For performance claims, keep source editions identical, state the platform, distinguish bytes transferred from installed/temporary bytes and report regressions. Do not infer behavior on a full Wikipedia edition from small test collections.
- Use the original CC0 fixtures. Do not commit acquired ZIM archives, personal libraries, access tokens, large binaries or user data. Include source/license notices for any new redistributable asset.
- Write a concise changelog entry for a visible change. Use [SECURITY.md](SECURITY.md) for concerns that should not be public.

By contributing, you agree that your contribution may be distributed under the project's [MIT license](LICENSE), unless expressly identified as a separately licensed asset.
