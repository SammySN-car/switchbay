# Research handoff and resume summaries for coding-agent sessions

(Research date: 2026-12-21. Search-snippet based plus one full fetch (Factory). Many CLI storage details come from third-party sources and are flagged. No personal info included.)

## 1. What do Claude Code, Codex CLI, Gemini CLI, Antigravity CLI, Aider, OpenCode, Cline and Amp store, and how do resume/continue/fork work?

### Takeaway
Most CLIs persist per-session transcripts locally (JSONL for Claude Code and Codex; JSON/Markdown/SQLite elsewhere) and offer resume; only some offer fork or an explicit handoff. Formats are internal and unstable, so a cross-vendor tool should treat them as best-effort parsers, not contracts.

### Cited Findings
- Claude Code: transcripts at `~/.claude/projects/<project>/<session-id>.jsonl`; project folder name = working directory path with non-alphanumerics replaced by hyphens; one JSON object per line (message, tool use, metadata). Docs warn the entry format is internal and can change between versions. — [Claude Code sessions docs (ko)](https://code.claude.com/docs/ko/sessions), [en](https://code.claude.com/docs/en/sessions)
- Claude Code: `claude --continue` reopens the most recent session in the cwd; `claude --resume <transcript-path>` resumes from a .jsonl path; `--fork-session` with either creates a copy and leaves the original unchanged. Sessions from `claude -p` / Agent SDK are hidden from the picker and `--continue` but can be resumed by session ID. — [Claude Code sessions docs](https://code.claude.com/docs/en/sessions)
- Claude Code retention: a third-party blog claims auto-purge after 30 days unless `cleanupPeriodDays` is raised. Not confirmed in official docs here. — [dev.to](https://dev.to/nishilbhave/claude-code-save-conversation-find-export-transcripts-2g1b)
- Codex CLI: JSONL "rollout" files at `~/.codex/sessions/<YYYY>/<MM>/<DD>/rollout-<id>.jsonl`, plus a SQLite metadata index; `codex resume --last`, `/resume`, `/fork`, and a `codex fork` subcommand rebuild context by replaying the rollout. Moving/compressing rollouts breaks resume (ID is stored inside the file). Sources are third-party (unverified vs OpenAI docs). — [Codex session lifecycle blog](https://codex.danielvaughan.com/2026/04/11/codex-cli-session-lifecycle-resume-fork-rollouts), [openai/codex discussion #3827](https://github.com/openai/codex/discussions/3827)
- Gemini CLI: automatic session saving on by default since v0.20.0; `/resume` browser, `gemini --resume` (latest) or `--resume <index|UUID>`, `gemini --list-sessions`; stored in `~/.gemini/tmp/<project_hash>/chats/`, project-scoped. Retention reportedly 30 days (mirror source). Checkpointing (file rollback via `/restore`) is a separate feature configured in settings.json. Older `/chat save <tag>` commands appear in older sources; names changed over time. — [Google Developers Blog](https://developers.googleblog.com/en/pick-up-exactly-where-you-left-off-with-session-management-in-gemini-cli/), [Gemini CLI docs](https://geminicli.com/docs/cli/session-management/)
- Antigravity CLI: `/resume` picker, resume by conversation ID, `agy -c` for latest in current workspace; histories scoped to cwd. On-disk details conflict: SpecStory says SQLite at `~/.gemini/antigravity-cli/conversations/<id>.db`; another guide says JSONL transcript plus per-conversation SQLite; official docs mention `last_conversations.json` cache mapping workspace to latest conversation. Treat paths as unverified. A forum post reports session history loss after unclean shutdown. — [Antigravity docs](https://antigravity.google/docs/cli-conversations), [SpecStory](https://docs.specstory.com/integrations/antigravity-cli), [codeagentswarm](https://www.codeagentswarm.com/en/guides/antigravity-cli-conversation-history), [forum](https://discuss.ai.google.dev/t/data-loss-session-history-permanently-destroyed-after-unclean-shutdown-no-self-recovery-mechanism/141266)
- Aider: chat history is Markdown, default `.aider.chat.history.md` in project root (configurable via `--chat-history-file` / `AIDER_CHAT_HISTORY_FILE`); `--restore-chat-history` (default false) re-reads it and summarizes on start. Restore behavior only from secondary sources; one source claims a home-dir location (conflict). — [Aider options](https://aider.chat/docs/config/options.html), [i-self parser](https://docs.rs/crate/i-self/0.4.3/source/src/share/aider.rs)
- OpenCode: `opencode export` / `opencode import` (JSON; import only accepts files from export; `--sanitize` reportedly redacts sensitive data); share links import into a local copy; V2 docs say sharing not yet available. Storage conflicts: JSON under `~/.local/share/opencode/storage/` vs SQLite (one source is about a different project). — [OpenCode V2 sharing docs](https://opencode.ai/v2/docs/sharing/), [Mintlify mirror](https://www.mintlify.com/anomalyco/opencode/cli/commands/share), [oh-my-opencode ref](https://cdn.jsdelivr.net/npm/oh-my-opencode@4.18.2/dist/skills/coding-agent-sessions/references/opencode.md)
- Cline: `state/taskHistory.json` is only an index; each task folder under `tasks/` holds `api_conversation_history.json` (provider-format raw messages), `ui_messages.json` (UI messages incl. `api_req_started` usage entries) and `task_metadata.json`; recovery rebuilds the index from folders. Message-format detail for the split is from Roo Code (Cline fork) docs and third-party parsers. — [Cline task history recovery](https://docs.cline.bot/troubleshooting/task-history-recovery), [Roo Code deepwiki](https://deepwiki.com/RooCodeInc/Roo-Code/7.1-message-history-and-dual-storage), [codeburn](https://raw.githubusercontent.com/getagentseal/codeburn/main/docs/providers/cline.md)
- Amp: threads are server-side; compaction was removed in favor of `/handoff <goal>`, which moves relevant context into a new thread; agent can be asked in plain language to hand off; thread mentions pull context from other threads by URL; Thread Map shows handoff graph. — [Amp manual](https://ampcode.com/manual), [Amp context management guide](https://ampcode.com/guides/context-management), [Thread Map](https://ampcode.com/news/thread-map)

### Inferences
- Local-file readers exist for Claude Code, Codex, Gemini, Aider, Cline, OpenCode (and maybe Antigravity); Amp is server-side so cross-vendor handoff from it needs its export/API (not found).
- Cross-vendor "resume" is not possible natively; the practical path is: parse source transcript -> distill to structured brief -> start target CLI with brief as first prompt (or AGENTS.md-style file).
- Keying by cwd matters: Claude, Gemini, Antigravity all scope sessions to working directory/project hash, so wrong cwd silently hides sessions.

### Gaps
- No official OpenAI doc for Codex rollout format retrieved (only third-party).
- No authoritative Antigravity on-disk format; no Amp transcript export format found.
- Exact Claude Code JSONL schema fields not retrieved (docs say unstable).

## 2. Proven handoff-summary structures and evidence on context needed vs wasted

### Takeaway
Structured, section-anchored summaries (intent, files modified, decisions, next steps) retained more continuation-relevant information than opaque or regenerated summaries in the one quantitative comparison found (vendor-run, so biased). Long inputs degrade model reliability, so shorter, high-signal handoffs are favored; file/artifact tracking is the weakest dimension everywhere.

### Cited Findings
- Factory (Dec 2025, internal eval, 36k+ production messages, LLM judge GPT-5.2): overall scores Factory 3.70, Anthropic 3.44, OpenAI 3.35 (0-5). Artifact tracking scored only 2.19-2.45 for all ("unsolved"). Compression removed ~98.6-99.3% tokens. Factory merges new spans into one persistent summary with sections: session intent, file modifications, decisions, next steps; Anthropic regenerates the full 7-12k-char summary each time (drift risk). No significance tests; setups not fully equivalent. — [Factory](https://factory.com/news/evaluating-compression)
- Anthropic recommends compaction, structured note-taking (agent writes notes outside context, e.g., todo list), and the smallest set of high-signal tokens; compaction summary keeps architectural decisions, unresolved bugs, implementation details and drops redundant tool outputs (the last detail from secondary sources). Cookbook compaction trigger default 150K tokens. — [Anthropic engineering](https://anthropic.com/engineering/effective-context-engineering-for-ai-agents), [cookbook](https://platform.claude.com/cookbook/tool-use-context-engineering-context-engineering-tools)
- Lost in the Middle: performance is U-shaped, best when relevant info is at start or end of context, worse in the middle, even for long-context models. — [Liu et al., arXiv 2307.03172](https://arxiv.org/abs/2307.03172v3)
- Context Rot (Chroma, July 2025, 18 models): performance becomes less reliable as input grows, affected by needle-question similarity, distractors, haystack structure; NIAH underestimates real difficulty. Authors are a vector-DB company (possible bias toward RAG). — [Chroma](https://research.trychroma.com/context-rot), [repo](https://github.com/chroma-core/context-rot)
- Amp dropped compaction for handoff after repeated compression harmed continuity (reported secondhand by Tessl). — [Tessl](https://tessl.io/blog/factory-publishes-framework-for-evaluating-context-compression-in-ai-agents/)
- LoCoBench-Agent is a long-context SWE agent benchmark (not read in detail). — [arXiv 2511.13998](https://arxiv.org/pdf/2511.13998)

### Inferences
- Recommended handoff template (synthesis, not a cited standard): Goal/intent; Constraints & user preferences (verbatim); Current state (branch, cwd, uncommitted diff stat); Files touched with one-line reason each (paths, not contents); Decisions + rejected alternatives; Failing tests/commands with last error excerpt; Next step (single concrete action); Open questions. Put goal and next step at start and end (lost-in-middle).
- Because artifact tracking is weakest, derive file list mechanically (from tool calls / `git status` / `git diff --stat`) rather than asking an LLM to recall it.
- Prefer incremental merge over regeneration when repeating handoffs.

### Gaps
- No independent (non-vendor) benchmark comparing structured vs free-form handoff summaries found.
- No quantitative evidence found on how much of a transcript is "wasted"; only the Factory ratio data.

## 3. Handoff protocols and standards (AGENTS.md, A2A, MCP, ACP, export formats) for a local Windows tool

### Takeaway
AGENTS.md is the practical cross-tool static-context carrier; ACP has real session load/resume semantics but targets editor-agent integration; A2A is network-oriented and heavyweight for local handoff. No standard transcript interchange format found.

### Cited Findings
- AGENTS.md: open format for project instructions, now under the Agentic AI Foundation (Linux Foundation), co-founded by OpenAI, Anthropic, Block. Tool support lists in secondary sources conflict (Gemini CLI may need config; some tools use symlinks/compat files). — [OpenAI AAIF post](https://openai.com/blog/agentic-ai-foundation), [AAIF](https://aaif.io/blog/agents-md-speaks-unix-and-you-should-too)
- ACP: `session/load` (needs `loadSession` capability; agent replays history via `session/update`) and `session/resume` (capability `sessionCapabilities.resume`; no replay); resume stabilized April 22, 2026; clients should resend system prompt and full additional-roots list; v2 RFD proposes merging into one `session/resume` with `replayFrom` cursor. — [ACP session setup](https://agentclientprotocol.com/protocol/session-setup), [resume RFD](https://agentclientprotocol.com/rfds/session-resume), [stabilized announcement](https://agentclientprotocol.com/announcements/session-resume-stabilized), [v2 RFD](https://agentclientprotocol.com/rfds/v2/session-resume-replay)
- A2A v1.0: canonical data model (tasks, messages, parts, artifacts, Agent Cards), 11 abstract operations, bindings JSON-RPC/gRPC/HTTP+JSON; `contextId` groups related tasks/messages; `A2A-Version` header required. Details partly from third-party summaries; normative spec text not fetched. — [A2A what's new v1](https://raw.githubusercontent.com/a2aproject/A2A/main/docs/whats-new-v1.md), [MuleSoft](https://docs.mulesoft.com/agent-network/latest/agent-network-a2a)
- MCP: not researched in depth (no source retrieved).

### Inferences
- For a local Windows tool: file-based handoff (a brief written to a file + AGENTS.md pointer, or passed as first prompt/stdin) is simplest; ACP is useful only if targeting agents that expose an ACP server (stdio JSON-RPC, works on Windows); A2A adds HTTP server overhead with little benefit for same-machine handoff.
- ACP `session/resume` without replay mirrors the token-saving goal: restore state without re-sending history.

### Gaps
- MCP's role in handoff (e.g., exposing a handoff resource/tool) not sourced.
- Which CLIs ship ACP servers as of Dec 2026 not verified.

## 4. Token cost: transcript replay vs structured summary vs diff-based summary; sizing a handoff prompt

### Takeaway
No primary source gave direct per-method token costs for handoff; evidence is indirect: summaries compress ~98-99% in Factory's eval, Anthropic's summaries are ~7-12k characters (~2-3k tokens), and context-quality degrades with length.

### Cited Findings
- Factory compression ratios: OpenAI 99.3%, Anthropic 98.7%, Factory 98.6% tokens removed. — [Factory](https://factory.com/news/evaluating-compression)
- Anthropic SDK summaries ~7-12k characters. — [Factory](https://factory.com/news/evaluating-compression)
- Compression ratio alone misleading since lost details force re-fetching (re-reading files costs tokens). — [Factory](https://factory.com/news/evaluating-compression)
- ACP resume avoids history replay by spec. — [ACP RFD](https://agentclientprotocol.com/rfds/session-resume)

### Inferences (unverified; own estimates)
- 7-12k chars ≈ 2-3k tokens at ~4 chars/token. A budget of ~1.5-4k tokens for a handoff seems consistent with the cited data, with file paths + `git diff --stat` instead of file contents, and diffs only for in-flight hunks.
- Diff-based summaries (git diff of uncommitted work) are objective and cheap for "files touched" but omit intent/decisions; combine with a short LLM or heuristic narrative.
- Full transcript replay costs grow with session length and hit context-rot effects; prompt caching could offset cost only for same-vendor resume (not researched).

### Gaps
- No measured token counts for replay vs summary vs diff on real sessions; would need to be measured locally (e.g., tokenize local transcripts).
- Vendor pricing/caching specifics not retrieved.

## 5. Failure modes: secret leakage, stale summaries, wrong cwd, partial tool calls

### Takeaway
Transcripts are a major secret-leak vector (mostly via agent tool output), so handoffs must be redacted from source and built from allow-listed fields. Stale state and cwd mismatch are plausible failures supported by scoping behavior; partial tool calls lack direct sources.

### Cited Findings
- Backslash Security: 708 secrets in 255 of 2,504 public repos with agent chat logs (~10%); ~7 in 10 came from the agent's own actions, not user prompts; separate post: ~3 in 4 in local session history from agent work, ~1 in 10 typed by user. — [Backslash (GitHub logs)](https://backslash.security/blog/secrets-exposed-on-github-by-ai-coding-tools-chat-logs), [Backslash (session history)](https://www.backslash.security/blog/secrets-in-ai-agent-session-history)
- Shell output echoing env vars/credentials is durably stored in transcripts. — [shhh](https://github.com/trananhhh/shhh), [dev.to](https://dev.to/devrs_886/tool-stdout-is-a-secret-envelope-2pi6)
- Local redaction tools exist (shhh, AgentSweep with .bak originals, a redact script covering Claude/Codex/Gemini/Kimi); regex misses nonstandard formats; cloud scanning defeats the purpose. — [shhh](https://github.com/trananhhh/shhh), [AgentSweep](https://pypi.org/project/agentsweep/0.1.3/), [dev.to](https://dev.to/2nji/scanning-agent-transcripts-for-secrets-without-sending-them-anywhere-k0k)
- Request for built-in redaction at JSONL write-time in Claude Code. — [claudeissues.com #63593](https://claudeissues.com/issue/63593-security-built-in-secret-redaction-at-jsonl-write-time-in-claude-projects)
- NVIDIA: even with network redaction, secrets can reach the model via session history; policy must cover history in memory and on disk. — [NVIDIA OpenShell research](https://nvidia.github.io/OpenShell-Research/dev-notes/posts/2026-09-26-network-redaction-is-not-enough/)
- Wrong-cwd: Gemini, Antigravity and Claude scope sessions to project dir/hash; ACP requires resending roots on resume. — sources in sections 1 and 3.
- Stale/drifting summaries: repeated whole-summary regeneration causes drift (Factory's claim). — [Factory](https://factory.com/news/evaluating-compression)
- Fragile storage: moving/compressing Codex rollouts breaks resume; Antigravity session loss after unclean shutdown. — sources in section 1.

### Inferences
- Mitigations: redact before writing the brief and exclude tool outputs by default; stamp the brief with timestamp, cwd, git HEAD, and dirty-file hashes, and verify on load (mismatch -> warn/regenerate); drop trailing unmatched tool_use blocks (no result) and mark them as "interrupted, verify state" in the brief; use absolute paths and `Set-Location` validation on Windows.

### Gaps
- No sources found on partial/orphan tool-call handling in resume across CLIs.
- No primary data on staleness rates.
