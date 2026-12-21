# Rigorous testing of a Rust daemon hosting coding-agent CLIs in ConPTY (Dec 2026)

Scope note: ~15 tool calls. Direct primary-source reads of Windows Terminal / WezTerm / Zed / VS Code test suites were NOT achieved (search surfaced no usable pages); the most concrete test-suite evidence comes from third-party Rust crate `conpty-oxide` (a single-vendor, young crate — treat as one informed opinion, not consensus) and LLVM lldb. Unfetched or snippet-only claims are labelled.

## 1. Known ConPTY problems and how others test around them

### Takeaway
ConPTY's failure modes are mostly lifecycle/drain problems (close deadlocks, EOF never arriving pre-24H2, last output lost on close, cursor-query handshake stalls, resize races). The best available concrete regression tests are deterministic cmd.exe-driven tests with generous timeouts, uniquely marked output lines, a continuously draining reader, and `mode con` to verify size from the child's side.

### Cited Findings
- **Close can block forever**: `ClosePseudoConsole` waits for the console host to exit; if conout is full and unread, it never returns, and deadlocks if called on the reader thread. Test: child writes ~280 KiB into an unread session, then session is destroyed in four drop orders, each must finish <5 s. — [conpty-oxide pitfalls](https://docs.rs/crate/conpty-oxide/0.1.2/source/docs/conpty-pitfalls.md)
- **Microsoft docs**: from Windows 11 24H2 (build 26100) `ClosePseudoConsole` returns immediately; earlier versions wait indefinitely. Guidance: keep reading output pipe until it closes, or close output pipe first; calling close on the reader thread can deadlock pre-24H2. `ReleasePseudoConsole` (24H2+) lets the console exit when clients disconnect, but `ClosePseudoConsole` is still required. — [ClosePseudoConsole](https://learn.microsoft.com/windows/console/closepseudoconsole), [Creating a pseudoconsole session](https://learn.microsoft.com/en-us/windows/console/creating-a-pseudoconsole-session) (docs warn single-thread servicing of both pipes can deadlock)
- **EOF pre-24H2**: reader waiting for conout EOF after child exit waits forever, because host stays alive until HPCON closed; conpty-oxide feature-detects `ReleasePseudoConsole` via `GetProcAddress` (not build number) and runs CI on both pre-26100 and current Windows. A legacy path uses a ~1 s grace then close. — [conpty-oxide pitfalls](https://docs.rs/crate/conpty-oxide/0.1.2/source/docs/conpty-pitfalls.md)
- **Output-before-exit survives shutdown test**: child prints 15 uniquely-marked lines (`for /l`, fitting the 24-row viewport so none scroll off); assert every marker present so a truncated tail shows as a specific missing line; BUDGET 30 s per test, 2 s for `wait` on immediate-exit child; EOF must be sticky (`Ok(0)` twice). Run in both lifecycle modes via CI matrix. — [eof_semantics.rs](https://docs.rs/crate/conpty-oxide/0.1.2/source/tests/eof_semantics.rs)
- **lldb ConPTY close race** (PR #182302): reproduction program (modified EchoPTY sample) uses `Sleep(1000)` after child exit "wait for output to catch up" and after close; fix described only as "does fix the race". Sleeps are in the repro, not necessarily the PR. — [lldb-commits](https://lists.llvm.org/pipermail/lldb-commits/Week-of-Mon-20260216/162910.html)
- **lldb test policy**: lldb's Windows suite sets `LLDB_LAUNCH_FLAG_USE_PIPES` globally "to avoid ConPTY VT-sequence pollution in unrelated tests"; ConPTY-specific tests clear it. (Page does not claim flakiness as the reason.) — [lldb-commits PR #192657](https://lists.llvm.org/pipermail/lldb-commits/Week-of-Mon-20260413/167872.html)
- **Closing input pipe ≠ closing stdin**: host treats conin EOF as terminal close, sends close event; clients not handling it die with `0xC000013A` and lose unflushed output. Keep write half alive for session life; send EOF as data (`^Z`). — [conpty-oxide pitfalls](https://docs.rs/crate/conpty-oxide/0.1.2/source/docs/conpty-pitfalls.md). Related Vim PR "Don't immediately close the input handle to conpty on EOF" — [vim_dev](https://groups.google.com/g/vim_dev/c/ddUxtxSQdEQ) (snippet-level)
- **Startup cursor-position hang**: `PSEUDOCONSOLE_INHERIT_CURSOR` makes host emit ESC[6n and suspend input until reply arrives on conin; non-draining caller deadlocks. conpty-oxide disables the flag unconditionally. LLVM source confirms the flag causes the query. Cygwin disabled pseudo console where CSI6n unsupported. — [conpty-oxide pitfalls](https://docs.rs/crate/conpty-oxide/0.1.2/source/docs/conpty-pitfalls.md), [lldb PseudoConsole.cpp](https://llvm.googlesource.com/llvm-project/+/cd9864892553166300a6ac8fec6d2445d30fa513/lldb/source/Host/windows/PseudoConsole.cpp)
- **DA1 sentinel 60 s delay**: an issue report (claudeissues.com #36328) describes a 60 s startup delay in ConPTY (via portable-pty) when a DA1 query response never arrives; **not fetched (DNS failure) — snippet only, resolution unverified**. — [issue](https://claudeissues.com/issue/36328-60s-startup-delay-in-conpty-da1-sentinel-never-receives-response). Relevant to a host that wraps CLIs which emit DA1/DSR queries.
- **Resize tests** (best concrete model): `mode con` in cmd.exe reports size from child side (swapped COORD "still succeeds", so API return is not proof); wait for `>` prompt before typing; 12 rounds with fresh dimensions each so stale replies can't pass; two threads resize concurrently released by a 3-party `Barrier`; assert controller size ∈ submitted sizes AND child-reported size == controller size; racer thread resizing every 2 ms until close must observe `NotConnected`, never panic. — [resize.rs](https://docs.rs/crate/conpty-oxide/0.1.2/source/tests/resize.rs)
- **Resize after exit**: rmux-pty logs and ignores resize after child exit, and retries pseudoconsole creation without passthrough flag if it fails. — [rmux-pty windows/pty.rs](https://docs.rs/crate/rmux-pty/0.5.0/source/src/backend/windows/pty.rs) (snippet-level)
- **Process-tree kill**: `GetExitCodeProcess` returns STILL_ACTIVE(259) ambiguity; root kill leaves descendants. Fix: job object via `PROC_THREAD_ATTRIBUTE_JOB_LIST` at CreateProcess. Test: cmd.exe spawns `ping -t` grandchild, kill, grandchild must vanish. — [conpty-oxide pitfalls](https://docs.rs/crate/conpty-oxide/0.1.2/source/docs/conpty-pitfalls.md)
- **Ctrl+C**: ConPTY converts 0x03 on input into CTRL_C_EVENT; `GenerateConsoleCtrlEvent` CTRL+C cannot target a specific group; CTRL_BREAK works with CREATE_NEW_PROCESS_GROUP but ConPTY gives no way to set that on the pseudoconsole process (forum answer, low confidence). Turbo (Vercel) shipped graceful shutdown by writing `\x03` to ConPTY input. — [Microsoft ConPTY intro](https://devblogs.microsoft.com/commandline/windows-command-line-introducing-the-windows-pseudo-console-conpty/), [GenerateConsoleCtrlEvent](https://learn.microsoft.com/windows/console/generateconsolectrlevent), [Turbo commit](https://app.semanticdiff.com/gh/vercel/turbo/commit/ca712abac7b3ab966a149bc16f0483542beb4417)
- **UTF-8/VT**: conout is UTF-8 interleaved with VT; chunk reads can split multibyte chars/escape sequences; resize triggers repaint. Decode across reads. No chunk-boundary test is named in conpty-oxide. — [pitfalls](https://docs.rs/crate/conpty-oxide/0.1.2/source/docs/conpty-pitfalls.md)
- **OpenConsole vs inbox**: bundled `conpty.dll` must match its `OpenConsole.exe` (versions can exceed 16 bits e.g. 1.24.260710001; parse as u64); test refuses mismatched pair `1.24.260710001` vs `1.24.260303001`. — [pitfalls](https://docs.rs/crate/conpty-oxide/0.1.2/source/docs/conpty-pitfalls.md)
- **Sync handles**: ConPTY wants synchronous handles; anonymous pipes can't register with IOCP; tokio drop of NamedPipeServer defers handle close until next poll. — same source.

### Inferences
- For Switchbay: build a `conpty-contract` test suite run on both an inbox (<26100) and 24H2+ runner, covering: drain-then-close ordering, marker-survival after exit, sticky EOF, close-with-unread-output, concurrent resize + close race, tree kill, ETX→Ctrl+C.
- Tests should issue a DSR/DA1 query from a fake agent and assert the host answers within a bound (hook relay must not stall on startup).
- Use child-side truth (`mode con`, or a fake agent that prints its size) rather than API return values.

### Gaps
- No primary reads of Windows Terminal, WezTerm, Alacritty (ConPTY via its own backend), Zed, VS Code, or portable-pty test suites/issue trackers; claims about "how they test" come only from conpty-oxide and lldb. WezTerm issues #1396/#2779 and node-pty #375 appeared in search but were not read.
- Whether 24H2 loses trailing output specifically: no authoritative source; needs test on real machine.
- OpenConsole vs conhost behavioural differences beyond version-pairing: not found.

## 2. Deterministic testing: fakes, replay, fuzz, property, mutation, snapshot

### Takeaway
Concrete adoptable pattern: a scripted fake-agent binary (cmd.exe or own Rust bin) emitting marker lines/VT/DSR queries, with all assertions on marker presence within budgets. For concurrency, loom (exhaustive, small) vs shuttle (randomized, larger); cargo-mutants for test-suite adequacy; cargo-fuzz for untrusted input.

### Cited Findings
- Loom: exhaustive permutation under C11 model; own docs say can miss bugs, clean ≠ proof. Shuttle (AWS): randomized, scales to larger tests, swap `std` imports for `shuttle`, `check_random`. cargo-fuzz = libFuzzer front-end. cargo-mutants injects synthetic bugs, flags code changeable without test failure; slower than coverage tools. — [shuttle](https://github.com/awslabs/shuttle), [loom](https://docs.rs/crate/loom/^0.5.3), [cargo-mutants](https://www.github.com/sourcefrog/cargo-mutants), [Thoughtworks radar](https://www.thoughtworks.com/de/radar/tools/cargo-mutants)
- vte (Alacritty parser): Paul Williams state machine, semantics in `Perform` trait, UTF-8 supported, OSC may end with BEL — [vte](https://github.com/alacritty/vte). Search found no evidence of vte's own fuzz/proptest setup (unverified either way).
- One example project (panasyn) lists differential fuzzing against Alacritty as a TODO — [FUZZING.md](https://docs.rs/crate/panasyn/latest/source/docs/FUZZING.md); low relevance.

### Inferences
- Fuzz targets: (a) VT chunker feeding arbitrary byte splits and asserting same parse as unsplit (property: chunk-invariance), (b) JSON-RPC/line framing with arbitrary fragmentation, (c) hook payload parser.
- Model session state machine with shuttle (many sessions, random interleavings), loom only for the small lock-free primitives.
- Record/replay: capture raw conout bytes from real agent CLIs into fixtures; replay through parser at random chunk boundaries; snapshot state (insta — not researched/verified here).

### Gaps
- proptest, insta, and record/replay-specific docs were not retrieved. No Rust JSON-RPC framing fuzz example found.

## 3. Flaky-test handling on Windows CI

### Takeaway
nextest provides retries with backoff/jitter, `flaky-result = "fail"` to keep flakiness visible, per-test overrides, test groups with `max-threads=1` for shared resources, slow-timeout and leak-timeout (leak detection of handles held by child processes).

### Cited Findings
- `--retries N`/`NEXTEST_RETRIES`/config; flaky = failed then passed; default counts as pass (exit 0); `flaky-result = "fail"` (or `NEXTEST_FLAKY_RESULT=fail`) makes flaky fail, retries still must be enabled; backoff fixed/exponential with `max-delay`, jitter 0.5×–1× (not a stable interface); CLI `--retries` overrides per-test settings; JUnit emits `<flakyFailure>`/`<rerunFailure>`. Stress-test feature suggested for reproducing nondeterminism. — [nextest retries](https://nexte.st/book/retries)
- Reference: `slow-timeout` default 60 s, object keys `period`, `terminate-after`, `grace-period` (10 s), `on-timeout`; `leak-timeout` (default config 200 ms; script-level 100 ms); `test-threads` default num-cpus (negative = relative); `threads-required` default 1 (can reserve slots for heavy tests); `test-groups.<name>.max-threads`; `retries` default 0. — [nextest config reference](https://nexte.st/docs/configuration/reference/)
- Caveat: third-party guides mix up `max-threads` vs `test-threads` — [search results, e.g. qaskills](https://qaskills.sh/blog/cargo-nextest-rust-testing-guide); use official docs.
- conpty-oxide uses very generous budgets (30–60 s) for tests that normally take <1 s, with tighter budgets (2 s) only on specific latency contracts; resize test uses fresh dimensions per round to avoid stale-output false passes. — sources above.
- lldb: global avoidance of ConPTY in unrelated tests to limit VT pollution — [lldb-commits](https://lists.llvm.org/pipermail/lldb-commits/Week-of-Mon-20260413/167872.html)

### Inferences
- Policy: retries=2 with `flaky-result="fail"` on `main`/nightly (surfaces flakes), retries pass-through on PRs with a flaky report; put ConPTY tests in a test-group with `max-threads` small (e.g. 2–4) and `threads-required` >1 for heavy ones; use `leak-timeout` + a post-test assertion enumerating child processes/handles (job object count) to detect leaks.
- Prefer event/marker waits over sleeps; reserve wall-clock assertions for a separate perf job.

### Gaps
- No source found for GitHub Windows runner timing variance specifically (CodSpeed cites 2.66% CV on GH-hosted runners for general benchmarks, vendor claim). Handle-leak detection tooling for Rust tests on Windows: not researched.

## 4. Performance testing

### Takeaway
On shared runners, gate on deterministic metrics (instruction counts) and report wall-time without gating; keep latency/CPU/memory budgets in a separate scheduled job on a stable machine.

### Cited Findings
- A (pre-v1, unreviewed) tool reports Cachegrind instruction counts varied ~0.008–0.027% (quiet) and 0.011–0.021% (contended) while wall-clock medians moved ~150% — [tak.jdx.dev](https://tak.jdx.dev/guide/methodology) (low confidence, unverified; note Cachegrind/iai-callgrind are Linux/Valgrind-based and not available on Windows — my own knowledge, unverified here).
- CodSpeed: CV 2.66% on GH-hosted runners; their bare-metal runners cut variance ~5× (vendor claim) — [CodSpeed](https://codspeed.io/blog/benchmarks-in-ci-without-noise)
- MongoDB paper: static 10% threshold yields many alerts on noisy tests, supporting statistical thresholds — [arXiv 2003.00584](https://arxiv.org/pdf/2003.00584v1.pdf)
- iai-callgrind recommended for per-PR counting — [Kinda Technical](https://kindatechnical.com/performance-engineering/performance-regression-detection-in-ci.html) (secondary)

### Inferences
- Hook relay latency: measure end-to-end in-process (hook event → state update) as p50/p99 over N events in the integration test with a loose absolute ceiling (e.g. 10× expected) for CI, tight budget in scheduled bench. Idle CPU: spawn K idle sessions, sample process CPU time via `GetProcessTimes` over a fixed window, assert near-zero (ensures no polling loops). Memory: working-set per session slope as sessions scale 1→N.
- Run Linux CI job with iai-callgrind for pure logic (parser, state machine) and a Windows scheduled job for ConPTY-bound numbers.

### Gaps
- Criterion vs divan CI gating guidance not found; no source on Windows instruction-count tooling.

## 5. Security testing

### Takeaway
cargo-deny (advisories + licenses + bans + sources) is the baseline; cargo-audit adds live advisory checks; cargo-vet is for strict audit trails. Env-scrub and secret-scan specifics were not sourced.

### Cited Findings
- cargo-audit: RustSec known-bad check; plain run can pass with unmaintained crates unless warnings denied. cargo-deny: advisories + license/ban/source policy; recommended as first tool. cargo-vet (Mozilla): fails closed on unreviewed crates; Microsoft guide suggests deny suffices for most teams. CI cost cited ~40 s on mid-size workspace. — [safeguard.sh](https://safeguard.sh/resources/blog/cargo-audit-vs-cargo-deny-comparison), [Microsoft RustTraining](https://microsoft.github.io/RustTraining/engineering-book/ch06-dependency-management-and-supply-chain-s.html), [cargo-vet](https://www.github.com/mozilla/cargo-vet), [cargo-deny](https://github.com/emilk/cargo-deny) (vendor/blog, indicative)

### Inferences
- Env-scrub test: spawn a fake agent that dumps its environment as JSON; assert allowlist-only keys, and that sentinel secrets (e.g. `AWS_SECRET_ACCESS_KEY=canary`, tokens) set in the daemon env are absent; also assert they never appear in logs/relayed hook payloads/state files (grep for canary). Run on Windows where env names are case-insensitive (test `Path`/`PATH`, `token` vs `TOKEN` variants).
- Fixture-secret leak tests double as gitleaks negative tests (canary patterns committed only in allowlisted fixtures).

### Gaps
- gitleaks: no results returned; nothing sourced. Env-scrubbing test precedents in other projects: not found.
