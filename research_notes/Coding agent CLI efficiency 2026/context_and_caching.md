# Context management, compaction, prompt caching and tool-output truncation in coding-agent CLIs (as of Dec 2026)

Method note: ~17 tool calls (searches + fetches). Primary sources used: Claude Code docs, Anthropic API docs, OpenAI API/Codex docs, Google AI docs, Gemini CLI docs, Cline docs, OpenCode docs, Antigravity docs, Cursor blog, Amp blog. Third-party blogs are flagged. Where WebFetch summarised a long page, only the first ~100k chars were read (flagged below).

## 1. How does each CLI compact or summarize context (thresholds, what is kept, failure modes, measured impact)?

### Takeaway
Every CLI compacts by summarising or pruning once usage nears a window fraction, but thresholds, user control and fidelity differ a lot. Claude Code, Gemini CLI, Codex, OpenCode and Cline expose some knob; Antigravity exposes only manual `/compact`; Aider uses a small soft history cap. No source gives a clean measured token-saving number for compaction itself.

### Cited Findings
**Claude Code**
- Auto-compacts as the context nears the "auto-compact window". Overrides: `CLAUDE_CODE_AUTO_COMPACT_WINDOW` (tokens, min 100000), `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` (1-100), `CLAUDE_CODE_MAX_CONTEXT_TOKENS`, `CLAUDE_CODE_DISABLE_1M_CONTEXT`; `/autocompact 500k` in-session — [env vars](https://code.claude.com/docs/en/env-vars.md), [context window](https://code.claude.com/docs/en/context-window.md)
- Idle compaction exists: `CLAUDE_CODE_IDLE_COMPACT_MIN_TOKENS` (default 200000); a conversation left idle on the 1h TTL can be compacted; setting `idleCompaction: false` turns it off (v2.1.290+) — [env vars](https://code.claude.com/docs/en/env-vars.md), [prompt caching](https://code.claude.com/docs/en/prompt-caching.md)
- What survives: system prompt, output style, CLAUDE.md and unscoped rules (reloaded from disk), auto memory, skill descriptions, plan-mode plan, fresh git status; paths of up to 5 recently modified files (v2.1.345+); invoked skill bodies re-added up to per-skill and total caps (oldest dropped first, truncation keeps file start). Path-scoped rules and nested CLAUDE.md are loaded into history and can be summarised away — [context window](https://code.claude.com/docs/en/context-window.md)
- Docs' illustrative example: 22,225 tokens before `/compact`, 10,195 after (1,725-token summary) — illustrative only, not a measurement — [context window](https://code.claude.com/docs/en/context-window.md)
- Compaction invalidates the conversation-layer cache; the summarisation request reuses the warm prefix, so mid-session `/compact` is cheap, but after the cache TTL has lapsed it reprocesses the whole history uncached (most expensive when resuming an old session). `/rewind` truncates to an already-cached prefix and is cache-friendly — [prompt caching](https://code.claude.com/docs/en/prompt-caching.md)
- `/usage` shows a "Prompt cache (main)" line with hit ratio, misses, "expected rebuilds" (compaction or tool-result clearing) and warm/cold (v2.1.251+; likely-cause text v2.1.260+) — [costs](https://code.claude.com/docs/en/costs.md)
- Third-party: the "~33K token buffer" (≈83.5% trigger on 200K) is repeated by blogs, but sources conflict (13K vs 33K) and the official docs fetched did not state it — [search summary of third-party posts](https://github.com/anthropics/claude-code/issues/28728). Treat as unverified. The official page names a "Default auto-compact thresholds" section in model-config.md that I did not fetch.

**Codex CLI**
- `model_auto_compact_token_limit` (unset = model default); `model_auto_compact_token_limit_scope` = `total` (default) | `body_after_prefix`; `model_post_turn_compact_threshold_percent` (0-100, compacts after a final response; 0/omitted disables); `model_context_window`; `tool_output_token_limit` — [Codex config reference](https://learn.chatgpt.com/docs/config-file/config-reference.md)
- Third-party (danielvaughan.com, unofficial): threshold ≈ effective window − 13,000 (≈167K on a 200K model); compaction keeps an opaque encrypted blob plus up to 5 recently edited files re-read (5,000 tokens each, 50,000 total); v0.100.0+ silently clamps configured limit to 90% of window; v0.118 reportedly doubled compaction frequency vs v0.116 and doubled/tripled token use. Also contradictory defaults across blogs (80%, 200K, 64K) — [deep dive](https://codex.danielvaughan.com/2026/04/14/context-compaction-deep-dive-codex-cli-claude-code-opencode/), [search summary](https://github.com/openai/codex/issues/4106). Unverified against primary source.

**Gemini CLI**
- `model.compressionThreshold` default 0.5 (fraction of context); `contextManagement.historyWindow.maxTokens` default 150000, `retainedTokens` default 40000 — all require restart — [Gemini CLI config](https://geminicli.com/docs/reference/configuration.md)
- Conflict: an older config page lists `model.chatCompression.contextPercentageThreshold` default 0.7 — [older config doc](https://geminicli.com/docs/get-started/configuration). Version-dependent; verify on installed version.

**Antigravity CLI (`agy`)**
- Manual `/compact [message]` (v1.2.15+) summarises to a checkpoint; Esc/Ctrl+C cancels; works in headless resume unless `disableSlashCommands`; `/context` shows usage grid and checkpoint count; settings in `~/.gemini/antigravity-cli/settings.json` — [Antigravity compact docs](https://antigravity.google/docs/commands/compact/)
- No documented compaction-threshold key found. Forum posts complain about aggressive/automatic compaction and ask for a toggle, implying none exists — [forum](https://discuss.ai.google.dev/t/req-remove-antigravity-automatic-compact-let-us-do-it-instead/187572) (user reports, unverified).

**Aider**
- Repo-map budget `--map-tokens` (env `AIDER_MAP_TOKENS`), `--map-multiplier-no-files` default 2; `--max-chat-history-tokens` (env `AIDER_MAX_CHAT_HISTORY_TOKENS`) soft threshold, older turns summarised. Defaults conflict between third-party sources (1,024 vs scaled 1,024-4,096; history 8,000 vs capped 8,192) — [fast.io](https://fast.io/resources/aider-token-limit.md), [openoxide](https://openoxide.pages.dev/features/context/token-budgeting/). Not verified against Aider's own docs (the repomap page returned only nav).

**OpenCode**
- `compaction.auto`, `compaction.keep.tokens` (example 15000), `compaction.buffer` (example "15%"); provider-level native vs summary compaction; optional `warming` (keeps cache warm before expiry, up to 30 min), `settings.cache.ttl` — [OpenCode config](https://opencode.ai/docs/config/)
- Third-party: prunes only if >20K tokens can be freed, protects most recent 40K; skill outputs never pruned — [deep dive](https://codex.danielvaughan.com/2026/04/14/context-compaction-deep-dive-codex-cli-claude-code-opencode/) (unofficial)

**Cline**
- Auto Compact: summary replaces history, same task thread; summarisation is shown as a tool call with cost; depends on prompt cache, other models fall back to rule-based truncation; no numeric trigger documented — [Cline auto-compact](https://docs.cline.bot/features/auto-compact.md). Vendor claim: a 5M-token task fits in a 200K window — [search summary](https://cline.bot/blog/cline-v3-25) (vendor claim, unverified).

**Cursor**
- Writes full chat history to a file before summarising so the agent can grep for dropped details; long tool outputs and MCP tool descriptions written to files; A/B test cut total tokens 46.9% in runs that called MCP tools; separate post claims 7% token cost reduction — [Cursor dynamic context discovery](https://cursor.com/blog/dynamic-context-discovery), [Cursor token efficiency](https://cursor.com/blog/improved-token-efficiency). Applies to Cursor agent generally; no CLI-specific compaction doc found. ZenML notes the test measured tokens not quality — [ZenML](https://www.zenml.io/llmops-database/dynamic-context-discovery-for-production-coding-agents).

**Amp**
- Replaced compaction with "Handoff" (late 2025), later reversed: now auto-compacts at 90% full — [Amp, Rebuilt](https://ampcode.com/news/neo), [Handoff](https://ampcode.com/news/handoff). Context-management guide still describes Handoff, so docs and product may disagree.

### Inferences
- A wrapper cannot change a CLI's summarisation algorithm, but can pick when it fires (Claude Code env vars, Codex/Gemini/OpenCode config) and should avoid triggering it while the cache is cold.
- Codex's silent 90% clamp and the reported v0.118 regression suggest a monitor should read token usage from the CLI's own output rather than trust configured thresholds.

### Gaps
- Claude Code's per-model default compaction thresholds ("Default auto-compact thresholds" in model-config) not fetched; 13K vs 33K buffer unresolved.
- No primary source for Codex, Aider, OpenCode default thresholds; no CLI-specific Cursor CLI or Antigravity auto-compaction details.
- No measured token/cost impact of compaction itself (only vendor claims and illustrative numbers).

## 2. Prompt caching (Anthropic, OpenAI, Google) for agent loops, and what host-side behaviours silently destroy hits

### Takeaway
All three vendors cache exact prefixes; anything that changes tools, system prompt, model, reasoning/thinking settings or early messages invalidates the rest. Reads are ~0.1x (Anthropic newer models 0.05x/0.025x) so one silent cache break costs a full-price re-read. Claude Code exposes TTL and cache-hit telemetry, which a monitor can exploit.

### Cited Findings
**Anthropic API**
- 5-min TTL default (refreshed on use, measured from request start); 1h TTL via `ttl:"1h"`; write 1.25x (5m) / 2x (1h); read 0.1x, and 0.05x for Opus 5.5/Sonnet 5.5, 0.025x for Fable 5.x/Mythos 5.x — [Anthropic prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching)
- Minimums: 512 tokens (Fable 5.x, Opus/Sonnet/Haiku 5.x), 1,024-4,096 on older models. Hierarchy tools → system → messages; a change at one level invalidates it and everything after. Tool definition changes, `tool_choice`, images added/removed, thinking params and `effort` (model-specific) invalidate. Lookback is 20 blocks; max 4 breakpoints; automatic caching via a top-level `cache_control` field (not on Bedrock). Timestamps/per-request context in the cached region prevent matches. A mid-conversation `{"role":"system"}` message can change instructions without breaking the cache — [Anthropic prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching) (first 100k of 167k chars read)

**Claude Code specifics**
- Cache breakers: switching model (each model has its own cache), changing effort on most models (kept on Fable 5.1+, Opus 5.5, Sonnet 5.5, Haiku 5.5 with API key/subscription), toggling fast mode, adding/removing MCP tool definitions when tool search isn't deferring them, bare-tool deny rules without tool search, compaction, accumulating images (batch drops), upgrading Claude Code, `opusplan` plan-mode toggles, skills with a `model` frontmatter — [Claude Code prompt caching](https://code.claude.com/docs/en/prompt-caching.md)
- Cache-safe: editing repo files, editing CLAUDE.md mid-session (read at start), permission-mode changes, output-style changes, skills/commands, `/recap`, `/rewind`, subagent spawn from parent's view — [same](https://code.claude.com/docs/en/prompt-caching.md)
- With tool search (default on supported models) the first request's tool list is kept for the whole conversation, so MCP connect/disconnect doesn't invalidate — [same](https://code.claude.com/docs/en/prompt-caching.md)
- TTL defaults: 1h for main conversation only on a Claude subscription within plan usage; 5m on API key, cloud providers, or past-plan usage credits; subagents/compaction/titles get 5m. Controls: `CLAUDE_CODE_PROMPT_CACHE_TTL` / `promptCacheTtl` (`5m`|`1h`, v2.1.242+), `CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL`, `ENABLE_PROMPT_CACHING_1H=1`, `FORCE_PROMPT_CACHING_5M=1` (wins). Verify via `claude -p "hello" --output-format json` → `usage.cache_creation.ephemeral_1h_input_tokens` — [same](https://code.claude.com/docs/en/prompt-caching.md)
- Cache is effectively per machine+directory: system prompt embeds auto-memory paths; conversation opens with cwd/platform/shell/OS; sequential sessions share a prefix only if git-status snapshot matches. Parallel sessions in same dir can share — [same](https://code.claude.com/docs/en/prompt-caching.md)
- Gateways: if a gateway strips `cache_control` while returning success, whole history bills uncached every turn; 1h TTL needs the `anthropic-beta` header forwarded. `CLAUDE_CODE_ATTRIBUTION_HEADER=0` omits an attribution block from the system prompt (API caching unaffected, gateway caching can be) — [same](https://code.claude.com/docs/en/prompt-caching.md), [env vars](https://code.claude.com/docs/en/env-vars.md)
- `DISABLE_PROMPT_CACHING[_HAIKU|_SONNET|_OPUS|_FABLE]` exist for debugging only — [same](https://code.claude.com/docs/en/prompt-caching.md)
- Background cost sources even when idle: scheduled `/loop` tasks, background-command check-ins, cross-session messages (`crossSessionInbound: hold`), goal check-ins (`CLAUDE_CODE_GOAL_CHECKIN_MINUTES=0`), prompt suggestions, session recap — each sends full context — [costs](https://code.claude.com/docs/en/costs.md)

**OpenAI**
- GPT-5.6+: min 1,024 visible tokens; implicit breakpoint at end of latest eligible message, optional explicit `prompt_cache_breakpoint`; TTL `30m` default or `12h`; reads 0.1x (0.05x some models), writes 1.25x (30m) / 2.5x (12h). Earlier models: `prompt_cache_retention` `in_memory` (~5-10 min, up to 1h) or `24h`; non-ZDR orgs default to 24h. Breakers: model, tool definitions/order, `parallel_tool_calls`, `text.format`, `reasoning.effort`, `text.verbosity`, edits to earlier content, compaction/truncation. `prompt_cache_key` routes (≈15 req/min per key before overflow) — [OpenAI prompt caching](https://developers.openai.com/api/docs/guides/prompt-caching)

**Google Gemini**
- Implicit caching on all 2.5+ models, "opportunistic… no guaranteed" savings; explicit caching only Gemini 3 / 2.5 via generateContent. Minimums: 4,096 (Gemini 4/3), 2,048 (2.5). Read discounts 95% (Gemini 4), 90% (3.x Flash / 3.1 Pro standard). Best-effort retention up to 24h RAM; from 2027-01-12 Gemini 4 gets a 5-min minimum TTL and a 1.25x write charge (opt-out `cache_control={"mode":"off"}`). Avoid changing `thinking_level`, reordering tools, timestamps/UUIDs in system instruction; defer large tool libraries — [Gemini caching](https://aistudio.google.com/docs/caching)

### Inferences
- The biggest wrapper-controllable cache killers are: mid-session model/effort switches, spawning a different session/cwd instead of resuming, letting the 5-min TTL lapse on API-key sessions, and changing the MCP/tool set after session start.
- Setting `CLAUDE_CODE_PROMPT_CACHE_TTL=1h` for API-key sessions trades 2x write cost for fewer cold re-reads; it only pays if gaps of 5-60 min are common (breakeven is a judgement, not sourced).
- Cache-read ratio from `usage.cache_read_input_tokens` / the `/usage` "Prompt cache (main)" line is a ready-made health metric for a monitor.

### Gaps
- Did not read the remaining 67K chars of Anthropic's caching page (pricing table, workspace-level isolation details).
- No measured agent-loop hit-rate data from independent sources.
- Whether Codex CLI / Gemini CLI send OpenAI `prompt_cache_key` or Gemini explicit caches by default was not verified.

## 3. Tool-output truncation and large-file handling (numbers)

### Takeaway
Defaults are character- or token-capped per tool result (Claude Code Bash 30,000 chars; Gemini CLI 40,000 chars), with newer designs pushing big outputs to files or deferring tool schemas. All are tunable per session except where noted.

### Cited Findings
- Claude Code: `BASH_MAX_OUTPUT_LENGTH` default 30,000 chars, max 150,000; `CLAUDE_CODE_FILE_READ_MAX_OUTPUT_TOKENS` default at least 25,000 tokens — [env vars](https://code.claude.com/docs/en/env-vars.md) (first 100k chars of page)
- Claude Code docs' example config: `BASH_MAX_OUTPUT_LENGTH=15000`, `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE=70`, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`, `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1`, `CLAUDE_CODE_EFFORT_LEVEL=medium` — [env vars](https://code.claude.com/docs/en/env-vars.md)
- Claude Code: a PreToolUse hook can rewrite a Bash command (docs example pipes tests through `tail -n 100`); hooks can cut tens of thousands of tokens to hundreds — [costs](https://code.claude.com/docs/en/costs.md)
- Claude Code: MCP tool definitions deferred by default (names only until used); CLI tools (`gh`, `aws`) more context-efficient than MCP; CLAUDE.md target <200 lines; subagents keep verbose output out of the main context — [costs](https://code.claude.com/docs/en/costs.md)
- Gemini CLI: `tools.truncateToolOutputThreshold` default 40,000 chars (0 or negative disables); `model.summarizeToolOutput` (only `run_shell_command`, e.g. `{"tokenBudget":2000}`); experimental `contextManagement.tools.outputMasking` (protect 50,000 / min prunable 30,000 tokens; parent flag `experimental.contextManagement` default false); distillation `maxOutputTokens` 10,000 / threshold 20,000 — [Gemini CLI config](https://geminicli.com/docs/reference/configuration.md)
- Codex: `tool_output_token_limit` (per tool output stored in history, no default listed); per-MCP-tool `output_token_limit`; `mcp_servers.<id>.tool_input_schema_max_bytes` default 5,000; `project_doc_max_bytes` (AGENTS.md cap, no default listed); `skills.max_context_tokens` default 2% of window, capped 10,000; `web_search` default `cached` — [Codex config reference](https://learn.chatgpt.com/docs/config-file/config-reference.md) (first 100k of 157k chars)
- Cursor: long tool output and MCP descriptions written to files for grep; static-context tool descriptions cut 60% (Korean-language post summary) — [Cursor blog](https://cursor.com/blog/dynamic-context-discovery), [token efficiency](https://cursor.com/blog/improved-token-efficiency)
- Cursor forum thread reports a "20k-40k character loss zone" for the Shell tool (user report, unverified) — [Cursor forum](https://forum.cursor.com/t/the-20k-40k-character-loss-zone-for-the-shell-tool/163017.md)
- Aider: repo map ≈1-4K tokens default budget, doubled when no files in chat (third-party, see section 1).
- Fixed-overhead benchmark (first call, "reply OK", empty repo, 3-run median, 8 Oct 2026): Kiro 31,798; Claude Code 2.1.293 31,480 (34,161 with user config incl. CLAUDE.md, memory, 3 MCP servers); Copilot CLI 17,059; Codex 0.161 14,768; Qwen Code 13,677; OpenCode 1.18 13,437; Cursor CLI 13,174; Gemini CLI 0.59 9,290 (+828 routing call); Cline CLI 5,382; Aider ~2,500; Pi 1,894. Amp not measured. Different default models/tokenizers; ≤5-10% gaps are ties — [TestDino](https://testdino.com/blog/harness-overhead-benchmark)

### Inferences
- Claude Code's ~31K fixed prefix at 0.1x cache read costs little per turn once warm, but it is a large cold-start/after-invalidation write, so avoiding cache breaks matters more for Claude Code than for lean harnesses.
- Lowering `BASH_MAX_OUTPUT_LENGTH` is a straightforward wrapper-side lever; the risk is losing the failing-test tail. A hook that tails output is more targeted.

### Gaps
- Defaults for Codex `tool_output_token_limit`, `project_doc_max_bytes`, OpenCode/Cline/Aider truncation limits not found in primary sources.
- Claude Code `MAX_MCP_OUTPUT_TOKENS` / `ENABLE_TOOL_SEARCH` env names were not seen in the portion of the env-var page read (first 100k of 201k chars).

## 4. Settings/env vars/flags a wrapper can set per session without touching user config

### Takeaway
Claude Code has the richest per-session surface: `--settings '<json>'` (sits above user/project/local files, below managed), process env vars, and flags like `--model` and `--effort`. Codex and Gemini have config keys plus env/flag overrides. A wrapper can inject all of these in the child process environment without editing the user's files.

### Cited Findings
**Claude Code**
- `--settings <file-or-json>` applies above user/project/local settings for one session and writes nothing; `--model`, `--effort` flags; env vars (e.g. `ANTHROPIC_MODEL`) override settings keys; managed settings still win — [settings](https://code.claude.com/docs/en/settings.md)
- Telemetry/traffic: `DISABLE_TELEMETRY`, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` (presence-based; `0` still disables), `CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY`, `CLAUDE_CODE_DISABLE_FEATURE_FLAGS`, `DISABLE_AUTOUPDATER=1` — [env vars](https://code.claude.com/docs/en/env-vars.md), [prompt caching](https://code.claude.com/docs/en/prompt-caching.md)
- Thinking/effort: `CLAUDE_CODE_EFFORT_LEVEL` (low|medium|high|xhigh|max|auto), `MAX_THINKING_TOKENS` (0 disables; adaptive-reasoning models ignore nonzero budgets), `CLAUDE_CODE_DISABLE_THINKING`, `CLAUDE_CODE_DISABLE_ADAPTIVE_THINKING`. Thinking is billed as output; default budget can be tens of thousands of tokens — [env vars](https://code.claude.com/docs/en/env-vars.md), [costs](https://code.claude.com/docs/en/costs.md)
- Features that add tokens: `CLAUDE_CODE_DISABLE_AUTO_MEMORY`, `CLAUDE_CODE_DISABLE_CLAUDE_MDS`, `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS`, `CLAUDE_CODE_DISABLE_AGENT_PROGRESS_SUMMARIES`, `CLAUDE_CODE_DISABLE_EXPLORE_PLAN_AGENTS`, `CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS`, `CLAUDE_CODE_FORK_SUBAGENT=0`, `CLAUDE_CODE_DISABLE_FAST_MODE`, `CLAUDE_CODE_DISABLE_TERMINAL_TITLE` (skips title-generation request), `CLAUDE_CODE_DISABLE_CRON`, `CLAUDE_CODE_DISABLE_WEB_FETCH`, `CLAUDE_CODE_DISABLE_1M_CONTEXT` — [env vars](https://code.claude.com/docs/en/env-vars.md)
- Model split: `ANTHROPIC_DEFAULT_HAIKU_MODEL` (also background tasks), subagent `model: haiku` frontmatter — [env vars](https://code.claude.com/docs/en/env-vars.md), [costs](https://code.claude.com/docs/en/costs.md)
- Observability: `claude -p ... --output-format json` returns usage with cache creation split by TTL; status line gets `prompt_cache` object; OpenTelemetry exports cache read/creation tokens per session; `--max-budget-usd` exists — [prompt caching](https://code.claude.com/docs/en/prompt-caching.md), [costs](https://code.claude.com/docs/en/costs.md)
- Enterprise-average spend ≈ $13/dev/active day, $150-250/month — [costs](https://code.claude.com/docs/en/costs.md)

**Codex CLI** (config keys; per-session override mechanism such as `-c key=value` not verified in the pages read): `model_reasoning_effort`, `model_verbosity`, `analytics.enabled=false`, `otel.metrics_exporter="none"`, MCP `enabled_tools`/`disabled_tools`/`omit_tools_from`, `features.memories` (off by default), `memories.generate_memories/use_memories` (default true), `web_search` — [Codex config reference](https://learn.chatgpt.com/docs/config-file/config-reference.md)

**Gemini CLI**: `GEMINI_MODEL` env, `--model`, `privacy.usageStatisticsEnabled=false`, `GEMINI_TELEMETRY_ENABLED`, `tools.exclude`/`tools.core`, MCP `includeTools`/`excludeTools`, `context.includeDirectoryTree` (default true), `context.discoveryMaxDirs` 200, `gemini -e none` disables extensions, `model.maxSessionTurns` — [Gemini CLI config](https://geminicli.com/docs/reference/configuration.md)

**OpenCode**: `{env:VAR}` substitution, `OPENCODE_MODEL`, `instructions`, `compaction.*`, `warming` — [OpenCode config](https://opencode.ai/docs/config/). `small_model`, tool-disable, share/telemetry settings not covered by the page read.

**Aider**: flags/env `AIDER_MAP_TOKENS`, `AIDER_MAX_CHAT_HISTORY_TOKENS`, `.aider.conf.yml` — [fast.io](https://fast.io/resources/aider-token-limit/) (third-party).

**Antigravity**: settings JSON at `~/.gemini/antigravity-cli/settings.json`, `disableSlashCommands` — [Antigravity docs](https://antigravity.google/docs/commands/compact/). No documented token-saving knobs found.

**Cline / Cursor CLI / Amp**: no per-session token env vars found in sources read.

### Inferences
- For Claude Code, a wrapper can pass `--settings` JSON containing an `env` block, or set the env vars on the spawned process. Because env vars like `ANTHROPIC_MODEL` override settings, and `--settings` beats user files, user config is untouched either way.
- Safest low-regret defaults (no quality loss expected): disable telemetry/feedback/title generation/auto-update, cap concurrent subagents, disable agent progress summaries, set `CLAUDE_CODE_GOAL_CHECKIN_MINUTES=0`. Quality-affecting levers (effort, thinking budget, model, output caps, autocompact %) should be user-visible choices.
- Trade-off: setting `DISABLE_AUTOUPDATER=1` or pinning versions preserves caches across sessions but may block fixes (docs say upgrades only apply on next launch).

### Gaps
- Codex per-session override flags and env-based opt-outs not verified; Gemini CLI full env var list (last 3.5K chars unread).
- Nothing found for Cursor CLI, Amp, Cline CLI per-session token controls.

## 5. Published benchmarks / credible write-ups comparing token efficiency across CLIs

### Takeaway
No single independent, reproducible benchmark compares all nine CLIs on identical tasks. The best evidence is a fixed-overhead measurement (TestDino, Oct 2026) and a few task-level comparisons whose results conflict (Claude Code vs Codex gap from ~4x to ~1.2x).

### Cited Findings
- Harness overhead benchmark: see section 3 for full table; lean harnesses (Pi 1.9K, Aider ~2.5K, Cline CLI 5.4K) vs Claude Code ~31K — [TestDino](https://testdino.com/blog/harness-overhead-benchmark). Measures first-call prefix only; says nothing about accuracy or multi-turn.
- Composio Figma-clone test (Sept 2025): Claude Code ~6.2M tokens vs Codex ~1.5M; a rerun reported Aug 2026 over 47 workflows: ~277K (Claude Code with Fable 5) vs ~224K (Codex with GPT-5.6 Sol) per workflow, ≈1.2x — reported via [search summary of firecrawl/danilchenko](https://www.firecrawl.dev/blog/best-ai-coding-agents), [danilchenko.dev](https://www.danilchenko.dev/posts/claude-code-vs-codex-cli/). I did not open the primary Composio posts; unverified.
- One blog: Gemini CLI ~432K tokens/task vs Claude Code ~261K with near-identical SWE-bench Verified scores — [kissapi.ai](https://kissapi.ai/blog/claude-code-vs-codex-cli-vs-gemini-cli-cost-2026.html). Secondary, methodology not checked.
- Cursor vendor results: -46.9% tokens (MCP A/B), -7% token cost — [Cursor](https://cursor.com/blog/dynamic-context-discovery), [Cursor](https://cursor.com/blog/improved-token-efficiency). Cline vendor claim re 5M-token tasks in 200K window — [Cline](https://cline.bot/blog/cline-v3-25).
- Another comparison piece: [Tech Stackups harness comparison](https://medium.com/tech-stackups/coding-agent-harness-comparison-2026-claude-code-codex-amp-opencode-gemini-cli-pi-command-ba441d499bc3) — listed in search results but not opened.

### Inferences
- Total task tokens are dominated by agent behaviour (exploration, retries, subagents) and caching, not fixed prefix; the fixed-overhead numbers explain cold-start cost only.
- Treat any "Nx cheaper" claim as model-and-task specific; the narrowing from ~4x to ~1.2x across rounds suggests numbers go stale quickly.

### Gaps
- No independent benchmark for Amp, Antigravity CLI, Aider, Cline CLI in multi-turn token use; no cost-per-resolved-task benchmark found; primary Composio sources not read.

## Cross-cutting: what an external monitor/connector (not the agent) can influence or exploit

(Synthesis; each point rests on the cited findings above.)
- **Can set per spawn without touching user config:** Claude Code env vars and `--settings` JSON (telemetry off, effort, thinking budget, autocompact %, Bash output cap, TTL, disable auto-memory/background features, subagent caps); `--model`/`--effort` flags; Gemini `GEMINI_MODEL`/telemetry env; Codex/Gemini config keys if the wrapper can pass overrides or a separate config dir (`CLAUDE_CONFIG_DIR` exists for Claude Code, but would drop user config — [settings](https://code.claude.com/docs/en/settings.md)).
- **Can observe:** Claude Code `--output-format json` usage, status line `prompt_cache`, OTel metrics; cache-read ratio, TTL buckets, "likely cause" of a miss. Other CLIs' observability not verified.
- **Should avoid doing:** switching model/effort/fast mode mid-session, adding/removing MCP servers or deny rules without tool search, changing the system prompt/`--append-system-prompt` on resume, running from varying directories, injecting timestamps into prompts or instruction files, restarting after upgrades mid-task, routing through a gateway that strips `cache_control`.
- **Can exploit:** warm-cache timing (do `/compact`, model switches or session handoffs while cache is warm or right after a natural break; avoid resuming sessions older than TTL for large compactions); `/rewind` rather than re-prompting; keep the 1h TTL for subscription sessions; OpenCode `warming` shows the keep-warm pattern, but a wrapper pinging a session costs read tokens and was not evaluated.
- **Cannot influence:** the CLI's summarisation prompt/algorithm, built-in system prompt size (~31K for Claude Code), managed-settings overrides, server-side cache routing/eviction (OpenAI ~15 req/min per key routing, Google "best-effort").
- **Unverified/flagged:** third-party numbers for Codex/Aider/OpenCode defaults, Claude Code 33K buffer, compaction-token impact, cross-CLI task benchmarks.
