# Usage and quota tracking for coding-agent CLIs (as of Dec 2026)

## 1. How can usage, rate limits and quota windows be read per vendor CLI and plan?

### Takeaway
Claude Code and Antigravity have official, supported surfaces for plan-window data (statusline JSON `rate_limits`; `agy usage --json`). Codex exposes it via the app-server JSON-RPC (`account/rateLimits/read`). Gemini CLI reports only per-day request counts via `/stats model`. OpenCode, Aider, Cline and Amp have no official quota readout found; third-party tools read their local files.

### Cited Findings
**Claude Code**
- The statusline script receives JSON on stdin, including `transcript_path`, `cost.total_cost_usd`, `context_window.used_percentage`, and `context_window.current_usage` (input_tokens, output_tokens, cache_creation_input_tokens, cache_read_input_tokens) — [Statusline docs](https://code.claude.com/docs/en/statusline)
- `rate_limits.five_hour.used_percentage` / `.resets_at` and `rate_limits.seven_day.used_percentage` / `.resets_at` (0–100; Unix epoch seconds). `rate_limits` appears only for claude.ai Pro/Max/Ultra subscribers (or behind a Claude apps gateway with a spend limit), only after the first API response in a session, and each window may be independently absent. Claude Code drops a window once its `resets_at` passes — [Statusline docs](https://code.claude.com/docs/en/statusline)
- A `rate_limits.spend_limit` object (used_percentage, resets_at, optionally used_usd/limit_usd/period daily|weekly|monthly) exists behind a Claude apps gateway; the USD fields can lag about 5 minutes — [Statusline docs](https://code.claude.com/docs/en/statusline)
- `prompt_cache` object (warm, hit_ratio, etc.) in statusline JSON from v2.1.251; excludes subagent requests — [Statusline docs](https://code.claude.com/docs/en/statusline)
- `total_cost_usd` is a client-side list-price estimate (unless `modelPricing` is set), may differ from the bill, and resets on `/clear` — [Statusline docs](https://code.claude.com/docs/en/statusline); [Costs docs](https://code.claude.com/docs/en/costs)
- `/usage` shows plan usage bars on Pro/Max/Ultra/Team/Enterprise, plus an attribution breakdown (skills, subagents, plugins, MCP servers), recommendations, and `/loop` task rows. Its figures are computed from local session history on this machine, so usage from other devices or claude.ai is not included. If the plan-limits request fails it shows "last-known usage" saved within 60 minutes and the usage endpoint can be rate limited ("rate limited until …") — [Costs docs](https://code.claude.com/docs/en/costs)
- Third-party summaries say 5-hour and weekly limits are shared between claude.ai chat and Claude Code; the 5-hour window is rolling; `/clear` does not reset it. Sourced from secondary sites quoting the help center (I did not fetch the help-center article itself) — [DataCamp](https://www.datacamp.com/tutorial/claude-code-usage-limits); [allthings.how](https://allthings.how/claude-code-usage-limits-explained-pro-max-and-weekly-caps/)
- Same secondary sources claim May 2026 limit increases and a 25% permanently-higher weekly limit; weekly limits began Aug 28, 2025. **Unverified against Anthropic primary pages.** Weekly multiples for Max/Ultra are not published (sources conflict) — [allthings.how](https://allthings.how/claude-code-usage-limits-explained-pro-max-and-weekly-caps/)
- Usage-limit messages: "session limit"/"weekly limit" are shared across all models; model-specific "Opus/Sonnet limit" messages allow switching family. `/rate-limit-options` and `autoContinueAtUsageLimit` (v2.1.234+) can wait and auto-continue after reset — [Costs docs](https://code.claude.com/docs/en/costs)
- API/Console and Team/Enterprise: Console Cost page, Claude Code Analytics API (Admin key), Enterprise Analytics API, OpenTelemetry export — [Costs docs](https://code.claude.com/docs/en/costs)

**Codex CLI**
- Official app-server methods: `account/rateLimits/read` (fetch ChatGPT rate limits), notification `account/rateLimits/updated`, `thread/tokenUsage/updated` (per-thread token usage), `account/usage/read` (token-activity summaries and daily buckets), `account/rateLimitResetCredit/consume`; `planType` appears in `account/read`/`account/updated`. Field-level schema was in a truncated part of the page and was NOT confirmed — [Codex App Server docs](https://learn.chatgpt.com/docs/app-server) (redirected from developers.openai.com/codex/app-server)
- The method was added by an Oct 2025 PR to the Codex repo — [openai/codex PR #5302](https://github.com/openai/codex/pull/5302) (known only from a search snippet)
- Third-party codexusage calls `GET https://chatgpt.com/backend-api/wham/usage` with the access token from `~/.codex/auth.json` (a private backend endpoint, not the app-server), parsing `primary`/`secondary` windows with `used_percent`, `window_duration_mins`, `resets_at`; 300 min = 5-hour, 10,080 min = weekly; unsupported for API-key auth — [codexusage source](https://docs.rs/crate/codexusage/0.4.0/source/src/app/codex_limits.rs)
- Third-party notes say a weekly-only plan can return a null primary window, so window durations must be matched by length, not by name — [codexusage source](https://docs.rs/crate/codexusage/0.4.0/source/src/app/codex_limits.rs); [codex-lb docs](https://mintlify.com/Soju06/codex-lb/api/codex-usage)

**Gemini CLI**
- Max requests per user per day: Google account Code Assist Individual 1,000; Google AI Pro 1,500; AI Ultra 2,000; Gemini API key free tier 250; Workspace Standard 1,500, Enterprise/Workspace Ultra 2,000; also per-minute limits. Limits count model *requests*, not prompts, and one prompt can use several — [Gemini CLI quotas](https://geminicli.com/docs/resources/quota-and-pricing)
- Usage visible via `/stats model` (session tokens and quota limits) and a summary on exit — [Gemini CLI quotas](https://geminicli.com/docs/resources/quota-and-pricing)
- An older doc version lists 1,500/day for individuals; check the live page — [Google Code Assist quotas](https://developers.google.com/gemini-code-assist/resources/quotas)

**Antigravity CLI (`agy`)**
- `agy usage` (v1.5.22+) prints one row per quota limit: model group, limit, remaining (percent or count), reset time. `--json` or `--output-format text|json|stream-json`. Models in the same group share a weekly limit and a five-hour limit; groups are Gemini (Flash/Pro) and Claude+GPT models. Unavailable when signed in with a Gemini API key (use AI Studio). In-CLI `/usage` (alias `/quota`) refreshes quota; statusline can show remaining quota/reset via `/config` Usage Indicators — [Antigravity usage docs](https://antigravity.google/docs/cli/commands/usage.md)
- Users report `/usage` stale or wrong (only updates after restart; shows 100% when near zero) — [Google AI forum](https://discuss.ai.google.dev/t/gemini-cli-antigravity-cli-day-1-impressions-only-updates-usage-after-quit-and-reload/146374); [forum](https://discuss.ai.google.dev/t/antigravitys-usage-quota-is-very-restrictive/146716)
- Claim that `--agent` custom-agent sessions burn ~4x quota per token is a third-party measurement, **unverified** — [Apidog](https://apidog.com/blog/antigravity-acp-custom-agent-quota/)

**OpenCode, Aider, Cline, Amp**
- I found no official quota/limit readout for these. Third-party trackers read local data: Amp thread files in `~/.local/share/amp/threads/` (credits), Cline `ui_messages.json` `api_req_started` entries and VS Code globalStorage; ccusage has OpenCode and Amp analyzers — [tokscale](https://github.com/junhoyeo/tokscale); [CodeBurn](https://github.com/Ardakilic/codeburn); [ccusage](https://github.com/ryoppippi/ccusage)
- OpenCode recorded cost is computed from normalized usage and model metadata, not a provider invoice (plugin author's note) — [opencode-tokenscope](https://github.com/ramtinJ95/opencode-tokenscope)

### Inferences
- The only accurate, cheap, supported plan-window feeds are: Claude statusline JSON, `agy usage --json`, and Codex app-server `account/rateLimits/read`. All are push/pull from the vendor's own binary, so a monitor needs no credentials.
- For Gemini CLI with Google login, usage can only be estimated by counting requests locally against a published daily cap.
- Match windows by duration/name, and treat absent windows as normal (Claude and Codex both allow it).

### Gaps
- Exact field schema of Codex `account/rateLimits/read` (docs truncated in fetch).
- Aider, OpenCode, Cline, Amp official usage commands (not found).
- Primary-source Anthropic help-center text on shared chat/CLI limits and current weekly multiples.
- Whether Gemini CLI writes machine-readable usage logs locally (not found).

## 2. Accuracy problems: double counting, subagents, cache pricing, shared limits

### Takeaway
Raw transcript sums overcount (same response written per content block, resumed sessions copy earlier lines). Dedupe by message ID (+ request ID), take final output_tokens, count subagents separately, and price cache read/write distinctly. Local data can never see web-chat usage that shares the same limit.

### Cited Findings
- Claude Agent SDK docs: messages from one turn share an ID; deduplicate by ID. Per-step `output_tokens` is a placeholder (value at `message_start`); read real output from the result message. Input/cache values are accurate when deduped — [Agent SDK cost tracking](https://code.claude.com/docs/en/agent-sdk/cost-tracking)
- Result-level `usage` excludes subagents; `total_cost_usd` and `modelUsage` include them. A resumed session's results already include earlier spend, so summing results double-counts; before v2.1.277 resumed totals started at zero — [Agent SDK cost tracking](https://code.claude.com/docs/en/agent-sdk/cost-tracking)
- `cache_creation_input_tokens` billed higher than input; `cache_read_input_tokens` billed lower; 1-hour TTL writes cost more than 5-minute; on subscriptions Claude Code gets 1-hour TTL within included usage but drops to 5 minutes when drawing on usage credits — [Agent SDK cost tracking](https://code.claude.com/docs/en/agent-sdk/cost-tracking)
- Forum post: local JSONL in `~/.claude/projects` repeats the same API response once per content block with identical `usage`; naive sum was 2.97x on a sample. A continued session can copy earlier lines into a new file, so duplicates cross files. Suggested dedupe: key on `message.id` + request ID across all files; take max `output_tokens` — [DeepLearning.AI community](https://community.deeplearning.ai/t/claude-codes-local-logs-repeat-each-response-so-naive-token-counts-run-high/896355) (single user post; not a vendor source)
- Anthropic issue where ccusage showed ~652K output tokens / $342.74 for one session, reporter suspected a bug; not established as double counting — [claude-code #38029](https://github.com/anthropics/claude-code/issues/38029)
- ccgauge changelog: Codex sub-agent rollouts were double-counted because they replayed parent history (fixed) — [ccgauge changelog](https://cdn.jsdelivr.net/npm/ccgauge@1.4.4/CHANGELOG.md)
- Claude `/usage` figures are local to the machine and exclude other devices and claude.ai; `/insights` itself consumes plan tokens — [Costs docs](https://code.claude.com/docs/en/costs)
- Dollar estimates are list-price and "may differ from your actual bill"; subscription "Estimated cost" is not the bill — [Costs docs](https://code.claude.com/docs/en/costs)
- ccusage tracks cache creation and cache read separately, prices via LiteLLM data, supports `--offline` and per-model price overrides. Its README does not document dedup — [ccusage README](https://github.com/ryoppippi/ccusage)

### Inferences
- A correct local accountant should: (1) key every record by message.id+requestId globally across files; (2) keep max output_tokens; (3) attribute sidechain/subagent transcripts once; (4) price four token classes separately; (5) never sum per-session `total_cost_usd` for resumed sessions.
- Because limits are shared across devices and claude.ai, the authoritative percent should come from the vendor feed (`rate_limits`), with local token sums used only for attribution and burn-rate.

### Gaps
- No confirmation of ccusage's actual dedup behavior for resumed/subagent sessions (README silent; issue tracker not searched in depth).
- No vendor-published conversion from tokens to plan-limit percent (limits are opaque).

## 3. Existing trackers: approach, accuracy, known issues

### Takeaway
Most trackers parse local logs and price with LiteLLM tables (ccusage, tokscale, CodeBurn); a smaller set call vendor usage endpoints with the user's stored OAuth token (codexusage, codex-cli-usage, CodexBar). Log-parsers are cost estimates; endpoint-based ones are accurate for percent but sit in a policy gray zone.

### Cited Findings
- ccusage: reads local data from ~20 agent CLIs; daily/weekly/monthly/session reports; `ccusage blocks` for Claude 5-hour windows with live monitoring; Codex and OpenCode subcommands; statusline in Beta, Codex statusline experimental — [ccusage](https://github.com/ryoppippi/ccusage)
- tokscale and CodeBurn: multi-agent local-file readers including Amp and Cline — [tokscale](https://github.com/junhoyeo/tokscale); [CodeBurn](https://github.com/Ardakilic/codeburn)
- codexusage, burnrate, codex-switch, codex-cli-usage (PyPI): Codex trackers, some via spawning `codex app-server` and JSON-RPC (burnrate), others via the private `wham/usage` endpoint with the auth.json token — [burnrate source](https://docs.rs/crate/burnrate/0.1.1/source/src/providers/codex.rs); [codex-cli-usage](https://pypi.org/project/codex-cli-usage/)
- `ag-quota` crate exists for Antigravity quota — [ag-quota](https://docs.rs/crate/ag-quota/0.1.0) (not inspected)
- Claude Code's own `/usage` attribution already covers skills, subagents, MCP servers and loops — [Costs docs](https://code.claude.com/docs/en/costs)

### Inferences
- A free-quota monitor can differentiate by reading the official statusline/`agy usage --json`/app-server feeds rather than private endpoints.

### Gaps
- Per-tracker accuracy benchmarks: none found. Issue-tracker review of ccusage, CodexBar etc. was not done.

## 4. Forecasting time-to-limit, warning thresholds, avoiding waste

### Takeaway
No vendor publishes a forecasting method. Given percent-used plus `resets_at`, burn-rate extrapolation is straightforward; waste signals are long contexts, cache misses, idle scheduled tasks and subagent fan-out, all documented by Anthropic.

### Cited Findings
- Anthropic's documented causes of fast usage: long context re-sent every request, cache misses after idle longer than cache lifetime, session-scoped `/loop` tasks firing while idle, background-command and goal check-ins (max 3 idle check-ins per goal since v2.1.246), cross-session messages, subagents/agent teams (about 7x tokens in plan mode), compaction on a large context — [Costs docs](https://code.claude.com/docs/en/costs)
- `/usage` surfaces recommendations for behaviors behind 10%+ of recent usage and per-loop token totals — [Costs docs](https://code.claude.com/docs/en/costs)
- Statusline `context_window.used_percentage` is measured against the auto-compact window (since v2.1.336); use `total_input_tokens*100/context_window_size` for true window fill — [Statusline docs](https://code.claude.com/docs/en/statusline)
- `prompt_cache.hit_ratio`/`warm` plus `/usage` "misses" line identify cache invalidation (e.g., tool definitions changed) — [Costs docs](https://code.claude.com/docs/en/costs)
- Guidance: `/clear` between tasks, smaller model for subagents, lower effort, delegate verbose output, specific prompts, plan mode — [Costs docs](https://code.claude.com/docs/en/costs)
- Gemini: "many small calls" can cost more on API key billing; limits count requests — [Gemini CLI quotas](https://geminicli.com/docs/resources/quota-and-pricing)

### Inferences (mine, not sourced)
- Time-to-limit ≈ (100 − used%) / (rolling slope of used% over last 15–30 min), capped by `resets_at`; warn if projected exhaustion < reset time. Suggested thresholds 70/85/95%.
- Runaway-loop heuristics: same tool call repeated N times, token slope far above baseline, `/loop` rows, context > ~80% of window without compaction, cache hit ratio dropping.
- Use the lower of the five-hour and weekly projections; treat other devices/web chat as unobserved burn, visible only as percent jumps not explained by local tokens.

### Gaps
- No published research on forecasting accuracy or recommended thresholds.

## 5. Official guidance on scraping private endpoints/credentials; supported data sources

### Takeaway
Anthropic explicitly forbids third parties from routing requests through, collecting, storing or intermediating consumer plan OAuth credentials. Reading data the CLI itself exposes (statusline JSON, local transcripts, `/usage`, OpenTelemetry, Admin/Analytics APIs) is the supported path. Equivalent official statements for OpenAI/Google were not found.

### Cited Findings
- Claude Code legal page: OAuth is for subscribers' ordinary use of Claude Code and native apps. Third-party developers may not offer Claude.ai login or route requests through Free/Pro/Max/Ultra credentials; developers may not "collect, store, or intermediate Claude.ai credentials or session tokens." Developers should use API keys. Advertised limits assume ordinary individual usage. Anthropic may enforce without notice — [Claude Code legal and compliance](https://code.claude.com/docs/en/legal-and-compliance)
- Press coverage: enforcement against third-party use of Max OAuth began Jan 9, 2026; docs clarified Feb 19, 2026; consumer terms had banned third-party harnesses earlier. Secondary sources — [The Register](https://www.theregister.com/2026/02/20/anthropic_clarifies_ban_third_party_claude_access); [Winbuzzer](https://winbuzzer.com/2026/02/19/anthropic-bans-claude-subscription-oauth-in-third-party-apps-xcxwbn/). Dates in one other source (April/June 2026) unverified.
- Supported Anthropic sources: statusline JSON, `/usage`, local transcripts (`transcript_path`), Agent SDK result messages, OpenTelemetry (`monitoring-usage`), Console Cost/Usage, Claude Code Analytics API, Enterprise Analytics API — [Costs docs](https://code.claude.com/docs/en/costs)
- Codex: `wham/usage` is a private ChatGPT backend path that third-party tools call with the stored token; app-server `account/rateLimits/read` is the documented route — [codexusage source](https://docs.rs/crate/codexusage/0.4.0/source/src/app/codex_limits.rs); [Codex App Server docs](https://learn.chatgpt.com/docs/app-server)
- Antigravity: `agy usage` is documented, and works only with Google login, not API key — [Antigravity usage docs](https://antigravity.google/docs/cli/commands/usage.md)

### Inferences
- A monitor should never read or store `~/.claude/.credentials.json`, `~/.codex/auth.json` tokens, or call private endpoints; instead spawn/hook the vendor binary and consume its own output.
- Whether launching `codex app-server` or `agy usage` from a third-party tool is acceptable to OpenAI/Google is not stated; likely fine since they are documented interfaces, but unconfirmed.

### Gaps
- No OpenAI or Google official statement on third parties using stored CLI OAuth tokens found.
- Whether Enterprise/Team seats are governed differently for the OAuth restriction: Anthropic's page lists OAuth as intended for Team/Enterprise purchasers too; a GitHub discussion questioned this with no authoritative answer.
