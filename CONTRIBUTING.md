# Contributing to Switchbay

Thank you for contributing to Switchbay!

## Standards

- Read [docs/00-README.md](docs/00-README.md) and [docs/13-repo-build-release.md](docs/13-repo-build-release.md) before making changes.
- Rust: `#![forbid(unsafe_code)]` everywhere except `sb-pty`, `sb-ipc`, `sb-hook`, and `sb-ctrl` (every `unsafe` block requires a `// SAFETY:` comment). No `unwrap()` outside tests.
- The window (`app/native`) follows [DESIGN.md](DESIGN.md). Look at it with `cargo run -p switchbay-native -- --scene fleet-dark`, on Linux too.
- Commits follow Conventional Commits. Behavior changes must update the corresponding `docs/` spec in the same PR.
- Respect the zero-footprint guarantee and vendor-terms policy in [docs/12-security-privacy.md](docs/12-security-privacy.md).
