# Switchbay Spec Deviations Log

Each entry records the task ID, normative spec reference, what was done instead, and why, following `DECISIONS.md` and `docs/00-README.md` non-negotiables.

## Entries

### F-04 — NFR-020 batch write latency benchmark uses `std::time::Instant` (`harness = false` bench + `#[test] #[ignore]`) without `criterion`

- **Spec reference:** [14-implementation-plan.md §4.1 F-04](14-implementation-plan.md#41-foundation-f) (`NFR-020 bench`)
- **What we did:** Added `crates/sb-store/benches/nfr020_write_latency.rs` (`harness = false`) and `nfr020_batch_write_latency_under_5ms_p95` (`#[test] #[ignore]`) measuring WAL-mode 200-row batch flush latency (`p50`/`p95`/`p99`/`max` against the `<= 5 ms` p95 target) with `std::time::Instant` instead of pulling `criterion`.
- **Why:** `criterion` is not in the pinned dependency table of [13-repo-build-release.md §3](13-repo-build-release.md#3-pinned-dependencies) or `Cargo.lock`; native `Instant` timing in a `[[bench]]` binary plus an ignored test runs fully offline with zero extra dependencies.

### X-01 — Checked-in `sb-codex-proto` types generated from `codex-cli 0.174.0` JSON schemas (no unpinned `typify` build-script dependency)

- **Spec reference:** [05-agent-adapters.md §3.5 G](05-agent-adapters.md#35-app-server-client) ("for pinned 0.174.0 → crate `sb-codex-proto` via `typify` at build time")
- **What we did:** Committed the full JSON schema bundle emitted by `codex app-server generate-json-schema` (`codex-cli 0.174.0` under a temporary `CODEX_HOME`) into `crates/sb-codex-proto/schema/`, implemented exact matching `serde` Rust types in `crates/sb-codex-proto/src/lib.rs`, and added `crates/sb-codex-proto/tests/schema_drift.rs` to assert required schema properties, enum variants, and wire serialization match the committed 0.174.0 schemas.
- **Why:** `typify` is not listed in the pinned dependency table of [13-repo-build-release.md §3](13-repo-build-release.md#3-pinned-dependencies) or `Cargo.lock`, and offline/locked workspace builds (`cargo build --offline`, `cargo deny check`) cannot fetch unpinned crates inside `build.rs`. Keeping the 0.174.0 schema bundle checked in preserves exact protocol fidelity and allows `.github/workflows/nightly-agents.yml` (`codex-schema-drift`) to diff upstream schema output directly against `crates/sb-codex-proto/schema/`.

### C-12 — Hints (`priority < 50`) do not escalate over higher-priority `NeedsYou` sources via `§4.6`

- **Spec reference:** [06-state-machine.md §4.2, §4.6, and §8 V32](06-state-machine.md#46-needsyou-kinds)
- **What we did:** Applied `§4.6` (`auth > permission > question`) only when the candidate `NeedsYou` claim has `source_priority >= 50` (a first-class/structured signal, e.g. `V36` where `Osc7501` `auth` outranks `Hook` `permission`) or `source_priority >= best_priority`.
- **Why:** In `V32` (`3000 X NeedsYou{permission}; 4000 B NeedsYou{question}`), the spec states `NeedsYou{question}(B): bell (20) outranks heuristic (10)`, whereas unconditional `§4.6` across all priorities would let `Heuristic` (`permission`, priority `10`) override `Bell` (`question`, priority `20`), contradicting both `V32` and `§4.2` ("Hints never override a higher source"). Also added unit/YAML runner coverage in `crates/sb-state/tests/golden.rs` using `serde_json` + a zero-dependency §9 YAML subset parser instead of an unpinned YAML crate.
