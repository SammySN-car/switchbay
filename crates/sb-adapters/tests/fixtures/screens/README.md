# Generic preset screen goldens (G-01, 05 §5)

Plain-text screens for the generic heuristic (`sb_adapters::generic::heuristic`), one folder per
built-in preset. They are **hand-written** to the shapes the heuristic must handle (a prompt in the
bottom six rows, a prompt just above them, trailing spaces, an idle input box). None was recorded
from a real CLI: Switchbay tests never run third-party agent CLIs.

`goldens.json` lists every case: the screen, the preset's `prompt_patterns` (empty = the built-in
preset, which ships none), how long ago the last output was (`active` 0.5 s, `settling` 2 s,
`quiet` 5 s) and the expected claim (`working`, `needs_you` with the matched row, or `none`, which
the state engine turns into `Unknown` after its timeout, never `Idle`). The test
`g01_screen_goldens` fails if a screen file is not listed or a built-in preset has no screen.
