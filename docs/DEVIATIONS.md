# Switchbay Spec Deviations Log

Each entry records the task ID, normative spec reference, what was done instead, and why, following `DECISIONS.md` and `docs/00-README.md` non-negotiables.

## Entries

### X-01 — Checked-in `sb-codex-proto` types generated from `codex-cli 0.174.0` JSON schemas (no unpinned `typify` build-script dependency)

- **Spec reference:** [05-agent-adapters.md §3.5 G](05-agent-adapters.md#35-app-server-client) ("for pinned 0.174.0 → crate `sb-codex-proto` via `typify` at build time")
- **What we did:** Committed the full JSON schema bundle emitted by `codex app-server generate-json-schema` (`codex-cli 0.174.0` under a temporary `CODEX_HOME`) into `crates/sb-codex-proto/schema/`, implemented exact matching `serde` Rust types in `crates/sb-codex-proto/src/lib.rs`, and added `crates/sb-codex-proto/tests/schema_drift.rs` to assert required schema properties, enum variants, and wire serialization match the committed 0.174.0 schemas.
- **Why:** `typify` is not listed in the pinned dependency table of [13-repo-build-release.md §3](13-repo-build-release.md#3-pinned-dependencies) or `Cargo.lock`, and offline/locked workspace builds (`cargo build --offline`, `cargo deny check`) cannot fetch unpinned crates inside `build.rs`. Keeping the 0.174.0 schema bundle checked in preserves exact protocol fidelity and allows `.github/workflows/nightly-agents.yml` (`codex-schema-drift`) to diff upstream schema output directly against `crates/sb-codex-proto/schema/`.
