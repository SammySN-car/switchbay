# Fuzz targets (V-03)

| Target | What it feeds | Checks |
|---|---|---|
| `frame_codec` | raw bytes to `sb_ipc::frame::decode_frame` | no panic; every decoded frame re-encodes and decodes to itself |
| `osc_parser` | terminal output, split at an input-chosen point, to the VT scanner, `parse_7501` and the full `VtPipeline` (inbox and OpenConsole hosts) | no panic |
| `hook_bodies` | any JSON body to the Claude and Gemini hook mappers for an input-chosen event | no panic |
| `title_json` | agy title-relay JSON, Gemini window titles, OSC 9 and OSC 777 payloads | no panic |

Requirements: `rustup toolchain install nightly`, `cargo +nightly install cargo-fuzz --locked`, and the MSVC AddressSanitizer runtime (`clang_rt.asan_dynamic-x86_64.dll`, in VS Build Tools `VC\Tools\MSVC\<ver>\bin\Hostx64\x64`) on `PATH`.

```powershell
cargo +nightly fuzz run osc_parser corpus/osc_parser seeds/osc_parser -- -max_total_time=60
./run-all.ps1 -Seconds 3600   # release gate: one hour per target, in parallel
```

`seeds/` holds small hand-written starting inputs; `corpus/`, `artifacts/` and `logs/` are generated and ignored. CI: `.github/workflows/fuzz.yml` (weekly, 900 s per target; dispatch with `seconds=3600` for the release gate).
