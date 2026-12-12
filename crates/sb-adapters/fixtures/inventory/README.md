# Recorded inventory outputs (I-01 parser goldens)

Recorded on 2026-12-13 from the real CLIs in `VERSIONS.txt`. Each CLI ran against a throwaway
home (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME` in a temp dir that was deleted
afterwards), from an untrusted empty folder, so no MCP server was started. The demo servers are
`cmd /c echo` and `http://127.0.0.1:9/mcp`, added with `codex mcp add` and `claude mcp add --scope
user`, or written to the throwaway Gemini `settings.json`. The username in paths is replaced with
`user`. agy is not installed, so it has no recordings.
