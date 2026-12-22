# Gemini CLI unknowns: resolution (U-04, U-05, U-06, U-07, U-08, U-27, U-28, title status)

Date: 2026-12-09. Target: **@google/gemini-cli 0.55.1**.

**Sources (read only, nothing executed except `gemini --help` and `gemini mcp --help`):**

- **Installed bundle:** `%APPDATA%\npm\node_modules\@google\gemini-cli\bundle\` (package.json `"version": "0.55.1"`). The bundle ships several copies of each chunk. The live chain is `gemini.js` → `gemini-63IMHOLI.js` → `interactiveCli-4CVVH6KY.js`, plus core in `chunk-32XQ54AJ.js` and settings in `chunk-ODKPTNXF.js`. Bundle line numbers below are `file:line` in these live files.
- **Source:** `google-gemini/gemini-cli`, tag **v0.55.1**, commit `41327e407da58aa01c409ef6685b7b5d379f295e` (2026-08-11), shallow clone at `C:\Users\dummy\AppData\Local\Temp\claude\s\941811401693\scratchpad\gemini-src`. Source paths below are relative to that repo. Every behaviour cited from source was cross-checked against a matching string in the installed bundle.
- **Local measurements:** on this machine (Windows 11, Node v22.23.2, pwsh 7 at `C:\Program Files\PowerShell\7\pwsh.exe`, `ComSpec=C:\WINDOWS\system32\cmd.exe`).

---

## Summary of verdicts

| ID | Question | Verdict |
|---|---|---|
| U-04 | `GEMINI_CLI_HOME` relocates the whole `.gemini` dir, including the OAuth cache | **PARTIAL.** The file-based state is relocated. Two things are not: the Windows Credential Manager (keytar) entries, and auth env vars / `.env` files. Fixed with the env rules in §1.4. |
| U-05 | `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` hooks fire in interactive mode and CONCAT with user hooks | **PARTIAL.** Env name, precedence and CONCAT are confirmed. But **every** settings hook, including ours and the user's, runs only when the folder is **trusted** and `hooksConfig.enabled` is true. |
| U-06 / S-21 | Hook events and payloads; can a hook grant permissions? | **CONFIRMED** for events and payloads. **REFUTED** for answering: no hook can *allow*. `BeforeTool` can only deny or force a prompt. `Notification` is observe-only. |
| U-07 / S-12 | OSC 9/777 bodies tell permission apart from completion | **CONFIRMED.** Exact strings are in §4. Caveat: nothing is emitted while the pane is focused, and there is a 20 s cooldown. |
| U-08 / S-18 | `--worktree` with `experimental.worktrees` injected | **CONFIRMED.** Path `<root>\.gemini\worktrees\<name>`, branch `worktree-<name>`. An explicit user `false` wins and causes a hard exit, so a fallback is needed. |
| U-27 | Hook relay startup cost | **MEASURED.** Gemini always wraps hooks in PowerShell, and on this machine it picks pwsh 7: about 327 ms per hook for the shell alone (~367 ms with a node relay). |
| U-28 | `gemini mcp list` connects to servers | **CONFIRMED.** It spawns stdio servers and connects to remote ones, one at a time with a 5 s timeout each, but only in a trusted cwd. |
| Title | Window-title status | **CONFIRMED and strongly recommended.** OSC 0 titles: `✋  Action Required`, `◇  Ready`, `✦  …`, `⏲  Working…`. On by default. |
| OSC 7501 | — | **CONFIRMED absent.** The only "7501" in the bundle is unrelated data tables (`chunk-32XQ54AJ.js:104501`, `:117928`). |

---

## 1. U-04: `GEMINI_CLI_HOME`

### 1.1 Evidence

- `packages/core/src/utils/paths.ts:22-28` (bundle `chunk-32XQ54AJ.js:251979`):
  ```ts
  export function homedir(): string {
    const envHome = process.env['GEMINI_CLI_HOME'];
    if (envHome) { return envHome; }
    return os.homedir();
  }
  ```
- `packages/core/src/config/storage.ts:54-60` (bundle `chunk-32XQ54AJ.js:253083`): `getGlobalGeminiDir()` is `path.join(homedir(), '.gemini')`. **`GEMINI_CLI_HOME` is the parent of `.gemini`, not the `.gemini` dir itself.** The docs agree (`docs/reference/configuration.md:2626-2633`, `docs/cli/enterprise.md:224-241`: "The CLI will create a `.gemini` folder inside this directory").
- Everything below derives from `getGlobalGeminiDir()` and so is relocated (`storage.ts:70-160, 206-280`):
  - `settings.json`, `oauth_creds.json` (`getOAuthCredsPath`, `storage.ts:206`), `google_accounts.json`, `installation_id`, `trustedFolders.json`
  - `commands\`, `skills\`, `policies\`, `agents\`, `keybindings.json`, `mcp-oauth-tokens.json`, `a2a-oauth-tokens.json`, `policy_integrity.json`, `projects.json`
  - `history\`, `tmp\` (chat recordings and session files)
- The encrypted-file keychain fallback is also relocated: `packages/core/src/services/fileKeychain.ts:19-20` → `<home>\.gemini\gemini-credentials.json`. Its key is derived from `hostname-username` (line 25), not from the path.
- `~/.agents` moves too: `Storage.getGlobalAgentsDir()` uses `homedir()`.
- Home `.env` files move: `packages/cli/src/config/settings.ts:583, 588` → `<home>\.gemini\.env`, `<home>\.env`.

### 1.2 Not isolated by `GEMINI_CLI_HOME`

1. **Windows Credential Manager via `@github/keytar`.** It is present and built for Windows: `node_modules/@github/keytar/build/Release/keytar.node`. `KeychainService` uses it whenever it works, unless `GEMINI_FORCE_FILE_STORAGE=true` (`packages/core/src/services/keychainService.ts:22`, `initializeKeychain`). Credential Manager entries are per Windows user, **not** per `GEMINI_CLI_HOME`. Affected entries:
   - **API key** saved through the auth dialog: service `gemini-cli-api-key`, account `default-api-key` (`packages/core/src/core/apiKeyCredentialStorage.ts:12-15`). This always goes through `HybridTokenStorage`, so it uses the keychain.
   - **Google OAuth** only when `GEMINI_FORCE_ENCRYPTED_FILE_STORAGE=true`: service `gemini-cli-oauth`, account `main-account` (`packages/core/src/code_assist/oauth-credential-storage.ts:16-17`; switch in `oauth2.ts:112-114`, `fetchCachedCredentialsList`, `cacheCredentials`). By default, OAuth goes to the per-home file `oauth_creds.json`, which **is** isolated.
   - MCP OAuth tokens when `GEMINI_FORCE_ENCRYPTED_FILE_STORAGE=true` (`packages/core/src/mcp/oauth-token-storage.ts:31-39`).
   - Extension secret settings (`packages/cli/src/config/extensions/extensionSettings.ts:81, 180, 258`, `KeychainTokenStorage`).
2. **Auth env vars** inherited from the launching environment: `GEMINI_API_KEY`, `GOOGLE_API_KEY`, `GOOGLE_CLOUD_PROJECT`, `GOOGLE_CLOUD_PROJECT_ID`, `GOOGLE_CLOUD_LOCATION` (`packages/core/src/core/contentGenerator.ts:173-181`), and `GOOGLE_APPLICATION_CREDENTIALS`, which is read as an extra credential file (`oauth2.ts` `fetchCachedCredentialsList`, `pathsToTry`).
3. **Workspace `.env` files:** `<cwd-or-ancestor>\.gemini\.env` and `.env` (`settings.ts:561-590`).
4. **gcloud ADC** in `%APPDATA%\gcloud` (COMPUTE_ADC / Vertex auth).
5. **Paths hard-coded to `os.homedir()`**:
   - `packages/core/src/policy/sandboxPolicyManager.ts:104` (`~\.gemini\policies\sandbox.toml`; sandbox only)
   - `packages/cli/src/acp/acpFileSystemService.ts:16` (ACP only)
   - `packages/cli/index.ts:55-57` treats `GEMINI_CLI_HOME` as the `.gemini` dir itself, a bug. It only reads `advanced.autoConfigureMemory` from `<GEMINI_CLI_HOME>\settings.json`, so it is harmless.
6. **Shared on purpose:** `C:\ProgramData\gemini-cli\{settings.json, system-defaults.json, policies\}` (`storage.ts:133-152`).
7. **Workspace-settings edge case:** if the cwd equals `GEMINI_CLI_HOME`, workspace settings are skipped (`Storage.isWorkspaceHomeDir`, `storage.ts:170-175`; bundle `chunk-ODKPTNXF.js:16589`).

### 1.3 Consequences

- `--resume <uuid>` only finds sessions under the **same** `GEMINI_CLI_HOME`, because chats live in `<home>\.gemini\tmp\…`. A session's profile is fixed for its lifetime.
- `trustedFolders.json` is per home. A fresh profile starts with nothing trusted, which disables all hooks (§2).

### 1.4 Design decision (normative)

**Profile panes.** These are panes whose profile is not "Default". Build the child env as follows:

| Env var | Value |
|---|---|
| `GEMINI_CLI_HOME` | `<profileRoot>`, the **parent** dir. Gemini creates `<profileRoot>\.gemini\`. Switchbay never creates or writes inside it. |
| `GEMINI_FORCE_FILE_STORAGE` | `true`. Sends the API key, MCP OAuth and extension secrets to the per-profile `<profileRoot>\.gemini\gemini-credentials.json` instead of the shared Credential Manager. |
| `GEMINI_FORCE_ENCRYPTED_FILE_STORAGE` | **removed** from the env. This keeps Google OAuth in the per-profile `oauth_creds.json`. |
| `GEMINI_API_KEY`, `GOOGLE_API_KEY`, `GOOGLE_APPLICATION_CREDENTIALS`, `GOOGLE_CLOUD_PROJECT`, `GOOGLE_CLOUD_PROJECT_ID`, `GOOGLE_CLOUD_LOCATION`, `GOOGLE_GENAI_USE_VERTEXAI`, `GOOGLE_GENAI_USE_GCA` | **removed**, unless the profile's own env map sets them |
| `GEMINI_CLI_TRUSTED_FOLDERS_PATH` | `%USERPROFILE%\.gemini\trustedFolders.json` (the Default profile's trust file; env honoured at `storage.ts:90-94`). Folder trust is a machine decision, not an account decision, so all profiles share it. Gemini writes to it only when the user picks a trust option in the pane. Profile setting "Share folder trust with Default", default **on**. |

**Default profile.** Leave `GEMINI_CLI_HOME` unset and do not touch the auth env vars.

**Profile editor caveats** (replace the "S-04" text in 11 §4/§5):

- "Gemini stores Google login per profile in `<root>\.gemini\oauth_creds.json`."
- "API keys entered in Gemini's auth dialog are stored per profile, because Switchbay sets `GEMINI_FORCE_FILE_STORAGE`."
- "`.env` files in the repo, and gcloud ADC, are shared by all profiles."
- "Resume works only in the profile that created the session."

**Runtime self-check** (after each profile pane's first `AfterAgent`, or on demand from the profile editor): read `<profileRoot>\.gemini\google_accounts.json`. The shape is `{"active": "<email>", "old": [...]}`; `userAccountManager` writes it on login. Show `active` as the profile's account, and warn if two profiles report the same `active`.

**Fallback:** if `<profileRoot>\.gemini\oauth_creds.json` is missing after a successful turn, show "auth not stored per profile (env-based or ADC auth)" on the profile. Isolation is then reported as "env-based" rather than "isolated".

---

## 2. U-05: system defaults injection, precedence, hook merge, enablement

### 2.1 Evidence

- **Env names.** Both are exact and both are in the bundle:
  - `packages/cli/src/config/settings.ts:104-124` (bundle `chunk-ODKPTNXF.js:16137-16138`)
  - `GEMINI_CLI_SYSTEM_SETTINGS_PATH`: an override file. Default `C:\ProgramData\gemini-cli\settings.json`.
  - `GEMINI_CLI_SYSTEM_DEFAULTS_PATH`: a defaults file. Default `<dirname(system settings path)>\system-defaults.json`. **Note:** when only `GEMINI_CLI_SYSTEM_SETTINGS_PATH` is set, the default defaults path follows its dir.
- **Loading** (`settings.ts:779-848`): each file is read only `if (fs.existsSync(filePath))`, then put through `JSON.parse(stripJsonComments(content))` and `resolveEnvVarsInObject` (**`$VAR`, `${VAR}` and `${VAR:-default}` are expanded in every string value, hook commands included**; `packages/cli/src/utils/envVarResolver.ts`). Zod validation failures are warnings only.
- **Precedence** (`settings.ts:253-283`, bundle `chunk-ODKPTNXF.js:16192-16203`), lowest to highest:
  1. schema defaults
  2. **system defaults**
  3. user `<home>\.gemini\settings.json`
  4. workspace `.gemini\settings.json` (**only if trusted**)
  5. system settings (overrides)

  Remote admin settings then replace `admin.*` (`settings.ts:396-410`).
- **Hook merge.** Every `hooks.<Event>` uses `mergeStrategy: MergeStrategy.CONCAT` (`settingsSchema.ts:2595-2720`; bundle `chunk-ODKPTNXF.js:13620`, `:14723`). `customDeepMerge` concatenates in precedence order (`packages/cli/src/utils/deepMerge.ts`): system-defaults entries first, then user, then workspace, then system. `hooksConfig.disabled` uses UNION.
- **Enablement and trust.** This is the part that was missed before.
  - `hooksConfig.enabled` (default `true`, "When disabled, no hooks will be executed", `settingsSchema.ts:2548-2570`) → `enableHooks` (`packages/cli/src/config/config.ts:1110`). With it off, no `HookSystem` is created (`packages/core/src/config/config.ts:1554-1555`).
  - The **merged** `settings.hooks` (all scopes) is passed as `hooks` (`cli/src/config/config.ts:1112`). `HookRegistry.processHooksFromConfig` registers it **only if `config.isTrustedFolder()`**; otherwise it logs `'Project hooks disabled because the folder is not trusted.'` (`packages/core/src/hooks/hookRegistry.ts:172-186`; bundle `chunk-32XQ54AJ.js:361070`). Despite the label "Project", this covers system-defaults **and** user hooks.
  - `isTrustedFolder()` = IDE trust if present, else `folderTrust ? (trustedFolder ?? false) : true` (`packages/core/src/config/config.ts:3161-3169`). `security.folderTrust.enabled` defaults to **true** (`settingsSchema.ts:1906-1921`).
  - Trust overrides: env `GEMINI_CLI_TRUST_WORKSPACE=true` (`packages/core/src/utils/trust.ts:47`), or the CLI flag `--skip-trust`, which sets that env (`cli/src/config/config.ts:515-516`).
  - When the user grants trust in the interactive dialog, Gemini **relaunches** in the same PTY with the same argv: "Gemini CLI is restarting to apply the trust changes..." (`packages/cli/src/ui/components/FolderTrustDialog.tsx:56-63, 299-304`; `processUtils.ts:25-31` exits with `RELAUNCH_EXIT_CODE` and the parent respawns). Hooks are active after the relaunch.
  - No extra consent is needed for system-defaults hooks. The "new project hooks" warning (`TrustedHooksManager`) applies only to **workspace** hooks (`projectHooks = settings.workspace.settings.hooks`, `packages/cli/src/gemini.tsx:500, 629`).
  - A hook is skipped if its `name` (or command) is in `hooksConfig.disabled` (`hookRegistry.ts` `processHookDefinition`).
- **Interactive mode.**
  - `SessionStart`: `packages/cli/src/ui/AppContainer.tsx:489-495`
  - `SessionEnd`: `AppContainer.tsx:530`, and on `/clear` (`ui/commands/clearCommand.ts:31, 62`)
  - `BeforeAgent` / `AfterAgent`: `packages/core/src/core/client.ts:192, 246, 975`
  - `Notification`: `packages/core/src/scheduler/confirmation.ts:153`. The interactive UI uses `Scheduler` (`ui/hooks/useToolScheduler.ts`).
  - **All fire in interactive mode.**

### 2.2 Design decision (normative)

**Launch env** (every Gemini pane):

| Env var | Rule |
|---|---|
| `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` | `<ses>\gemini-system-defaults.json` |
| `GEMINI_CLI_SYSTEM_SETTINGS_PATH` | **never set by Switchbay; removed if inherited.** If it was inherited, read that file and use its dir for the admin defaults lookup below. |
| `GEMINI_CLI_WORKTREE_HANDLED` | **removed** (see §5) |
| `GEMINI_CLI_TRUST_WORKSPACE` | **not set** by Switchbay. An inherited value is left as is. |

**Admin defaults merge.** Read (read-only) `C:\ProgramData\gemini-cli\system-defaults.json`, or `<dir of inherited GEMINI_CLI_SYSTEM_SETTINGS_PATH>\system-defaults.json`. Parse it with JSON-with-comments rules, then deep-merge it under our keys:

- objects merge recursively
- arrays under `hooks.*` concatenate, admin entries first
- for scalars, **the admin value wins**; ours fill gaps

Do **not** expand `$VAR` when merging; Gemini does that itself.

**Exact file** (normative template). `<RELAY>` and `<CFG>` are absolute paths. JSON escaping doubles each backslash. The PowerShell literal uses single quotes, with any `'` doubled.

```json
{
  "general": { "enableNotifications": true, "notificationMethod": "osc9" },
  "ui": { "dynamicWindowTitle": true, "showStatusInTitle": true },
  "experimental": { "worktrees": true },
  "hooks": {
    "SessionStart": [ { "hooks": [ { "type": "command", "name": "switchbay-session-start", "command": "& '<RELAY>' gemini SessionStart --cfg '<CFG>'", "timeout": 10000 } ] } ],
    "BeforeAgent":  [ { "hooks": [ { "type": "command", "name": "switchbay-before-agent",  "command": "& '<RELAY>' gemini BeforeAgent --cfg '<CFG>'",  "timeout": 10000 } ] } ],
    "AfterAgent":   [ { "hooks": [ { "type": "command", "name": "switchbay-after-agent",   "command": "& '<RELAY>' gemini AfterAgent --cfg '<CFG>'",   "timeout": 10000 } ] } ],
    "Notification": [ { "hooks": [ { "type": "command", "name": "switchbay-notification",  "command": "& '<RELAY>' gemini Notification --cfg '<CFG>'", "timeout": 10000 } ] } ],
    "PreCompress":  [ { "hooks": [ { "type": "command", "name": "switchbay-pre-compress",  "command": "& '<RELAY>' gemini PreCompress --cfg '<CFG>'",  "timeout": 10000 } ] } ],
    "SessionEnd":   [ { "hooks": [ { "type": "command", "name": "switchbay-session-end",   "command": "& '<RELAY>' gemini SessionEnd --cfg '<CFG>'",   "timeout": 10000 } ] } ]
  }
}
```

Concrete example of one command value as it appears in the JSON file:

```
"command": "& 'C:\\Users\\maya\\AppData\\Local\\Switchbay\\bin\\0.1.0\\switchbay-hook.exe' gemini SessionStart --cfg 'C:\\Users\\maya\\AppData\\Local\\Switchbay\\run\\sessions\\ses_01JF3ZA0M1N2P3Q4R5S6T7V8W9\\hook.json'"
```

**Changes from the current 05 §4.5:**

- `Notification` drops `"matcher": "ToolPermission"`. Notification events carry no matcher context, so the matcher is ignored (`hookPlanner.ts:78-80`; `fireNotificationEvent` passes no context). The relay filters on `notification_type`.
- Timeouts go to 10000 ms. A cold pwsh start measured **2813 ms** here (§7). The relay bounds its own work to 1000 ms (§3.4), so the long timeout only matters if PowerShell itself hangs.
- `ui.showStatusInTitle: true` is added. It puts the model's current thought subject into the title (§6). Because it is a defaults-file value, a user's explicit choice wins.
- `ui.dynamicWindowTitle: true` repeats the schema default. It is harmless and documents the dependency.

**Path rules** (validated before writing the file):

1. `<RELAY>` and `<CFG>` must not contain `$`, a backtick, `"`, or a control char.
   - `$` would be expanded by Gemini's settings loader at load time, whatever the quotes.
   - Backtick and `"` are PowerShell-significant.
   - Spaces, `'` (doubled), `[ ]` and non-ASCII were **tested OK** with both pwsh 7 and powershell 5.1 (§7.2).
2. If rule 1 fails, replace the path with its 8.3 short form (`GetShortPathNameW`) and re-check. If it still fails, launch **without** hooks (leave the `hooks` key out). Set the pane's capability to `status=title+osc` and log `gemini.hooks.path_unsafe`.
3. **Relay retention.** Never delete or move a `switchbay-hook.exe` version dir while any live session's defaults file references it. A missing relay makes PowerShell print "is not recognized…" on stderr with exit code 0. Gemini then turns that stderr into a visible `systemMessage` (`hookRunner.ts:455-475`, `convertPlainTextToHookOutput`).

**Trust handling:**

- **Pre-launch.** Compute Gemini trust for the cwd with the same inputs Gemini uses:
  - env `GEMINI_CLI_TRUST_WORKSPACE`
  - effective `security.folderTrust.enabled` (system > workspace(n/a) > user > defaults)
  - the trust file (`GEMINI_CLI_TRUSTED_FOLDERS_PATH`, or `<home>\.gemini\trustedFolders.json`): longest-prefix rule, `TRUST_FOLDER`, `TRUST_PARENT`, `DO_NOT_TRUST`

  If the folder is untrusted, the launch dialog shows the hint "Gemini will ask to trust this folder; Switchbay status hooks start after you trust it." Switchbay **never** passes `--skip-trust` on its own. The user may add it through extraArgs, which are already allowed.
- **Relaunch after trust.** The daemon must expect `SessionEnd{reason:"exit"}` followed by a second `SessionStart{source:"startup"}` with the **same** `session_id` and **no** PTY exit. `SessionEnd` is a timeline event only. Session end is decided by PTY process exit.

**Runtime self-check and fallback:**

| Condition | Action |
|---|---|
| A matching `SessionStart` (`session_id` = the `--session-id`/`--resume` UUID) arrives within 20 s of the first OSC 0 title | `hooks=active` |
| No `SessionStart` within 20 s | `hooks=inactive`. Reason, in order: "folder untrusted" if pre-launch trust was false; else "hooks disabled in Gemini settings" if effective `hooksConfig.enabled === false`, or if any `switchbay-*` name is in `hooksConfig.disabled`; else "hook relay failed". Status comes from the title (primary), OSC 9 (secondary) and heuristic. |
| A `SessionStart` arrives later (e.g. after a trust relaunch) | Upgrade to `hooks=active` at any time. |

**Inventory commands:** run with `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` unset (unchanged).

---

## 3. U-06 / S-21: hook events, payloads, decision power

### 3.1 Event names (exact)

`packages/core/src/hooks/types.ts:43-55`: `BeforeTool`, `AfterTool`, `BeforeAgent`, `Notification`, `AfterAgent`, `SessionStart`, `SessionEnd`, `PreCompress`, `BeforeModel`, `AfterModel`, `BeforeToolSelection`.

An invalid event name in config gives the warning "Invalid hook event name" and is skipped. Only `type: "command"` is valid in settings (`runtime` is programmatic).

### 3.2 stdin payloads

Every payload carries the common fields from `hookEventHandler.ts` `createBaseInput`:

```json
{"session_id":"<Config.getSessionId()>","transcript_path":"<chat file path or \"\">","cwd":"<Config.getWorkingDir()>","hook_event_name":"<Event>","timestamp":"<ISO-8601>"}
```

The stdin JSON is written once and then stdin is closed (`hookRunner.ts:401-420`). Extra fields per event (`types.ts:498-720`):

| Event | Extra fields |
|---|---|
| SessionStart | `source`: `"startup" \| "resume" \| "clear"` |
| SessionEnd | `reason`: `"exit" \| "clear" \| "logout" \| "prompt_input_exit" \| "other"` |
| BeforeAgent | `prompt` (string) |
| AfterAgent | `prompt`, `prompt_response` (string; `"[no response text]"` if empty), `stop_hook_active` (bool) |
| Notification | `notification_type`: `"ToolPermission"` (only value); `message`; `details` |
| PreCompress | `trigger`: `"manual" \| "auto"` |
| BeforeTool | `tool_name`, `tool_input`, `mcp_context?` (`server_name`, `tool_name`, `command`, `args`, `cwd`, `url`, `tcp`), `original_request_name?` |
| AfterTool | as BeforeTool + `tool_response` |
| BeforeModel / AfterModel / BeforeToolSelection | `llm_request` (+ `llm_response`) |

**Notification `message`** (`hookSystem.ts:134-149`; bundle `chunk-32XQ54AJ.js:362194`) is exactly one of:

- `Tool <title> requires editing`
- `Tool <title> requires execution`
- `Tool <title> requires MCP`
- `Tool <title> requires information`
- `Tool requires confirmation` (every other type, e.g. `ask_user`, `exit_plan_mode`)

**Notification `details`** (`hookSystem.ts:88-133` `toSerializableDetails`) is `{type, title}` plus:

| `type` | Extra keys |
|---|---|
| `edit` | `fileName`, `filePath`, `fileDiff`, `originalContent`, `newContent`, `isModifying` |
| `exec` | `command`, `rootCommand` |
| `mcp` | `serverName`, `toolName`, `toolDisplayName`, … |

**Hook process env** (`hookRunner.ts:348-356`): the parent env, sanitized only if `security.environmentVariableRedaction.enabled`. Names starting `GEMINI_CLI_` are never redacted (`environmentSanitization.ts:153`). Gemini adds `GEMINI_PROJECT_DIR`, `GEMINI_CWD`, `GEMINI_PLANS_DIR`, `GEMINI_SESSION_ID` and `CLAUDE_PROJECT_DIR`. The hook's cwd is `input.cwd`.

### 3.3 Decision power

- **Notification:** the output type `NotificationOutput` is `{suppressOutput, systemMessage}` (`types.ts:579-583`). The hook is awaited **before** the prompt appears: `await notifyHooks(deps, details)` at `confirmation.ts:153`, then `updateStatus(...AwaitingApproval)` at `:162` (bundle `chunk-32XQ54AJ.js:340165`). Its result is discarded. The confirmation is resolved only by a `TOOL_CONFIRMATION_RESPONSE` on the in-process message bus (`confirmation.ts` `awaitConfirmation`). **It cannot answer.**
- **BeforeTool** runs **before** the policy check (`scheduler.ts:617-660`; `hook-utils.ts:28-100`). Possible results:
  - `decision: "deny"` or `"block"`, or exit code ≥ 2: the tool fails with `Tool execution blocked: <reason>` (POLICY_VIOLATION).
  - `continue: false`: the agent stops.
  - `decision: "ask"`: policy is forced to ASK_USER (`scheduler.ts:655-657`; bundle `chunk-32XQ54AJ.js:346208`).
  - `decision: "allow"`: **ignored**. It does not skip the confirmation; `hookDecision` is only `'ask' | 'block' | undefined`.
- **Policy safety checkers:** can return only DENY or ASK_USER, never ALLOW (`policy-engine.ts:705-755`).

**Conclusion:** in interactive mode, nothing outside the process can *grant* a Gemini permission. ACP (`--acp`, `session/request_permission`) remains the only structured answer channel. Gemini stays **alert-only** in native panes, as already specified in 07 §5.

A "Deny from inbox" via a blocking `BeforeTool` hook is technically possible. It is **rejected**:

- It would run (and block) on every tool call, including ones the policy auto-allows.
- It costs a PowerShell start per tool.
- It would duplicate the in-pane prompt.

### 3.4 Relay contract (normative, `switchbay-hook.exe gemini <Event> --cfg <path>`)

1. Read stdin to EOF as UTF-8, with a 1 MiB cap; truncate beyond it. Parse the JSON. If parsing fails, still send `{raw_len, parse_error}`.
2. Connect to the daemon pipe named in `<cfg>` and send `{agent:"gemini", event:<Event>, payload}`. The whole IO has a **1000 ms deadline**.
3. **Always** write exactly `{}` to stdout, write **nothing** to stderr, and exit **0**. Exit 2 would block tools or turns (hooks reference; `hookRunner.ts:547-559`). Any text on stdout or stderr becomes a user-visible `systemMessage`.
4. The daemon drops events whose `session_id` differs from the bound session (nested `gemini` processes inherit `GEMINI_CLI_SYSTEM_DEFAULTS_PATH`).

### 3.5 Status mapping additions (05 §4.4)

- `AfterAgent` does **not** fire when a turn is cancelled (Esc) or throws. It is called only after `processTurn` completes (`client.ts:964-976`), and only when no tool calls are pending (`client.ts:232-234`). **Do not wait for `AfterAgent` to leave `Working`.** Use the title `◇  Ready` (§6) as the authoritative idle signal.
- `Notification` fires for subagent tool confirmations too (same `session_id`). Treat it as `NeedsYou{permission}` regardless.

---

## 4. U-07 / S-12: OSC 9 / OSC 777 notifications

### 4.1 Evidence

- **Settings** (`settingsSchema.ts:274-297`; bundle `chunk-ODKPTNXF.js:12509`):
  - `general.enableNotifications` (boolean, default `false`): "Enable terminal run-event notifications for action-required prompts and session completion."
  - `general.notificationMethod` (enum `auto | osc9 | osc777 | bell`, default `auto`). With `auto` on Windows Terminal or VS Code, Gemini rings the **bell**. Hence the explicit `osc9`.
- **Emission** (`packages/cli/src/utils/terminalNotifications.ts`; bundle `interactiveCli-4CVVH6KY.js:32255-32290`):
  - OSC 9: `ESC ] 9 ; <title> | <subtitle> | <body> BEL`. Separator `" | "`. Empty parts are dropped.
  - OSC 777: `ESC ] 777 ; notify ; <title> ; <subtitle> | <body> BEL`, with `;` replaced by `:` inside the parts.
  - Each part goes through `sanitizeForDisplay`: unsafe chars stripped, whitespace runs collapsed to one space, truncated to 48 / 64 / 180 chars with a `...` ending.
  - Inside tmux or screen the sequence is DCS-wrapped (not relevant for Switchbay's own PTY).
- **Contents** (`packages/cli/src/ui/utils/pendingAttentionNotification.ts`; `terminalNotifications.ts:55-71`; `useRunEventNotifications.ts:140-170`). Title, subtitle and body are exact:

| Trigger | title | subtitle | body |
|---|---|---|---|
| Tool approval | `Gemini CLI needs your attention` | `Approval required` | `Approve tool action: <tool title>` or `Approve a pending tool action to continue.` |
| `ask_user` tool | same | `Answer requested by agent` | `<first question header>` or `The agent needs your response to continue.` |
| Slash-command confirm | same | `Confirmation required` | `A command is waiting for your confirmation.` |
| Auth consent | same | `Authentication confirmation required` | `Authentication is waiting for your confirmation.` |
| FS permission | same | `Filesystem permission required` | `Read-only path access is waiting for your confirmation.` |
| Extension update | same | `Extension update confirmation required` | `An extension update is waiting for your confirmation.` |
| Loop detection | same | `Loop detection confirmation required` | `A loop detection prompt is waiting for your response.` |
| Turn finished (Responding → Idle) | `Gemini CLI session complete` | `Run finished` | `Gemini CLI finished responding.` |

- **Suppression rules** (`useRunEventNotifications.ts`):
  - Gemini enables focus reporting (`ESC[?1004h`, `ui/hooks/useFocus.ts:12`). Once any focus event has been received and the pane **is focused**, nothing is emitted (lines 98, 151).
  - The same attention key is not repeated within **20 s** (line 21).
  - "complete" is not sent while an action is still pending.
  - Interactive mode only.

### 4.2 Design decision: OSC 9 parse rules (normative)

1. Accept only an OSC 9 payload that starts with `Gemini CLI ` and does not match `^4;` (ConEmu / Windows Terminal progress). Split on the **first two** occurrences of `" | "` → `title`, `subtitle`, `body`. The body may itself contain `" | "`, so keep the remainder.
2. If `title == "Gemini CLI needs your attention"`:
   - `subtitle == "Approval required"` → `NeedsYou{permission}`. The card text is the body with any leading `Approve tool action: ` stripped. If the body ends in `...`, it was truncated; show it as is.
   - `subtitle == "Answer requested by agent"` → `NeedsYou{question}`.
   - Any other subtitle → `NeedsYou{question}` with the subtitle as the card label.
3. If `title == "Gemini CLI session complete"` → `Done`.
4. Anything else starting with `Gemini CLI` → generic `NeedsYou{question}`, at osc priority.
5. **OSC 777** (only if the user forced `osc777`): payload `notify;<title>;<rest>`. Split `rest` on the first `" | "` → subtitle, body, then apply the same rules. `;` inside the parts arrives as `:`.
6. Precedence: hooks > title > OSC 9 > heuristic (§6.3). Because OSC is suppressed for the focused pane, it is **never** required for correctness.

**Self-check.** If the user's settings explicitly set `general.enableNotifications: false`, or a `notificationMethod` other than `osc9`/`auto`, mark `osc=off`. The user's value wins over defaults, so no OSC will come. No other action is needed.

---

## 5. U-08 / S-18: `--worktree`

### 5.1 Evidence

- **Flag.** `gemini --help` (0.55.1): `-w, --worktree  Start Gemini in a new git worktree. If no name is provided, one is generated automatically.  [string]`.
- **Gate.** `experimental.worktrees` (boolean, default `false`, `requiresRestart`; `settingsSchema.ts:2234-2242`; `settings.ts:747-749`).
  - If the flag is given while the setting is off: a yargs check fails with `The --worktree flag is only available when experimental.worktrees is enabled in your settings.` (`cli/src/config/config.ts:268-269`; bundle `gemini-63IMHOLI.js:8041`). This is a **hard exit**.
  - The setting is read from merged settings, so our defaults file enables it **unless** the user, workspace or system settings say `false`.
- **Setup** (`packages/cli/src/utils/worktreeSetup.ts`; `gemini.tsx:380-389`). It runs before config load. If env `GEMINI_CLI_WORKTREE_HANDLED === '1'`, setup is **skipped silently**. Otherwise it:
  1. computes `projectRoot = dirname(git rev-parse --git-common-dir)`, which is the **main** worktree even when launched from a linked worktree
  2. computes `baseSha = git rev-parse HEAD` in projectRoot
  3. runs `git worktree add <projectRoot>\.gemini\worktrees\<name> -b worktree-<name>` (cwd = projectRoot)
  4. calls `process.chdir()` and sets `GEMINI_CLI_WORKTREE_HANDLED=1`

  Failure prints `Failed to create or switch to worktree: <msg>` and exits 1 (`packages/core/src/services/worktreeService.ts:28-55, 94-129`; bundle `chunk-32XQ54AJ.js:394591-394605`).
- **Auto name.** `YYYY-MM-DD-HH-MM-SS-mmm-xxxx`: ISO UTC with `:` and `.` turned into `-`, `T` turned into `-`, `Z` dropped, plus 4 base36 chars (`worktreeService.ts:31-40`).
- **No automatic cleanup.** `maybeCleanup` exists but has no callers. On exit Gemini prints `To resume work in this worktree: cd <path> && gemini --resume <id>` and `To remove manually: git worktree remove <path>` (`SessionSummaryDisplay.tsx:39-42`).
- **Git status.** The nested worktree lives inside the main repo at `.gemini\worktrees\`, so main-repo `git status` will list `.gemini/` as untracked unless it is ignored.

### 5.2 Design decision (normative)

1. Always pass an explicit name validated by `^[a-z0-9][a-z0-9._-]{0,62}$` (11 §6, unchanged). Pre-check `git check-ref-format --branch worktree-<name>`, and check that `<root>\.gemini\worktrees\<name>` does not exist.
2. **Launch env.** Always **remove** `GEMINI_CLI_WORKTREE_HANDLED`. If it is inherited, Gemini silently ignores `-w`.
3. **Pre-check the gate.** Read `experimental.worktrees` from, in precedence order:
   - system settings (`C:\ProgramData\gemini-cli\settings.json`)
   - workspace `<cwd>\.gemini\settings.json` (only if trusted)
   - user `<home>\.gemini\settings.json`

   If any *effective* value is `false` → **Mode B**. Otherwise → **Mode A**.
   - **Mode A (agent flag):** argv `--session-id <uuid> --worktree <name> …`, cwd = the repo dir.
   - **Mode B (Switchbay-created, same layout):** run `git -C <projectRoot> worktree add "<projectRoot>\.gemini\worktrees\<name>" -b "worktree-<name>"` (where `projectRoot = dirname(git rev-parse --path-format=absolute --git-common-dir)`). Then launch as "Existing worktree" (cwd = that path, no `-w`). Branch, path and badge are identical to Mode A.
4. **Runtime self-check (Mode A):**
   - If the PTY exits within 15 s and its output contains `The --worktree flag is only available when experimental.worktrees` → relaunch automatically in Mode B (the session UUID was never used) and show a note.
   - If the output contains `Failed to create or switch to worktree:` → surface the git message; no retry.
   - On `SessionStart`, check `payload.cwd` equals `<projectRoot>\.gemini\worktrees\<name>`, compared case-insensitively after path normalisation. On mismatch → mark the session "worktree not applied" and stop showing the worktree badge.
5. **UI notes:**
   - "Gemini worktrees are created under the main repository root, branched from the main worktree's HEAD."
   - Offer "Add `.gemini/worktrees/` to `.git/info/exclude`". This is a one-click, user-initiated action; it is never automatic.

---

## 6. Window-title status (new, recommended primary non-hook signal)

### 6.1 Evidence

- **Settings** (`settingsSchema.ts:547-588`; bundle `chunk-ODKPTNXF.js:12798`):
  - `ui.hideWindowTitle`: default `false`
  - `ui.dynamicWindowTitle`: default **`true`**, "Update the terminal window title with current status icons (Ready: ◇, Action Required: ✋, Working: ✦)"
  - `ui.showStatusInTitle`: default `false`, "Show Gemini CLI model thoughts in the terminal window title during the working phase"
- **Emission.** Always OSC 0 with BEL: `` `\x1b]0;${paddedTitle}\x07` ``.
  - On every state change: `AppContainer.tsx:2076-2094` (bundle `interactiveCli-4CVVH6KY.js:34100`), written only when the title changes.
  - At startup, before React renders, as `Idle`: `interactiveCli.tsx:258-273` (bundle `:34903`).
  - On process exit, an empty title `ESC]0;BEL` (bundle `:34905`).
- **Format.** `computeTerminalTitle` (`packages/cli/src/utils/windowTitle.ts`; bundle `interactiveCli-4CVVH6KY.js:26623-26672`). Context = `process.env.CLI_TITLE || basename(targetDir)`. The result is **right-padded with spaces to exactly 80 chars**, with control chars removed:

| State | Title (before padding) |
|---|---|
| Tool awaiting approval (`streamingState == waiting_for_confirmation`), a slash-command confirmation, or an interactive shell silent for 30 s after producing output (`useShellInactivityStatus.ts`) | `✋  Action Required (<ctx>)` (U+270B, two spaces) |
| Interactive shell silent with no output (60 s), or redirected (2 min) | `⏲  Working… (<ctx>)` (U+23F2, U+2026) |
| Idle | `◇  Ready (<ctx>)` (U+25C7) |
| Responding / running tools | `✦  Working… (<ctx>)` or, with `showStatusInTitle`, `✦  <thought subject> (<ctx>)`. The suffix is dropped if the subject is long; the subject is truncated with `…`. (U+2726) |
| `dynamicWindowTitle=false` | `Gemini CLI (<ctx>)` (static) |
| `hideWindowTitle=true` | no title at all |

- **Streaming state.** `useGeminiStream.ts` `calculateStreamingState` returns `WaitingForConfirmation` iff some tool call has status `AwaitingApproval`. That includes `ask_user` and `exit_plan_mode`.
- The ✋ title does **not** appear for auth consent, FS permission, extension update, loop detection or the trust dialog. Those are covered by OSC 9 (§4) when the pane is unfocused, and by the heuristic otherwise.

### 6.2 Design decision: title parse rules (normative)

Apply to OSC 0 and OSC 2 titles from Gemini panes:

1. `t = title.trimEnd()` (strip the 80-col space padding).
2. `t == ""` → timeline "title cleared" (process exiting). No state change.
3. `t.startsWith("\u270B  Action Required")` → `NeedsYou{permission}` (source `title`). If a Notification hook arrived in the last 2 s, merge with it.
4. `t.startsWith("\u25C7  Ready")`:
   - If the session was previously `Working` or `NeedsYou` → `Done`, then `Idle`. If no `AfterAgent` arrives within 1500 ms, emit `Done` without `LastMessage`.
   - Otherwise (startup) → `Idle`.
5. `t.startsWith("\u2726  ")` → `Working`. `activity = t.slice(3)` with a trailing ` (<ctx>)` removed if present (strip one final `" (" … ")"` group). Show `activity` as the pane's sub-status (it holds the thought subject when `showStatusInTitle` is on).
6. `t.startsWith("\u23F2  Working")` → `Working` (sub-status "shell running silently").
7. `t.startsWith("Gemini CLI (")` → `titleSignal = unavailable` (dynamic titles disabled). Ignore further titles.
8. Match by **prefix only**. Never parse `<ctx>`: folder names can contain parentheses. Do **not** set `CLI_TITLE`.

**Self-check.** If no title matching rules 3-6 arrives within 20 s of PTY start, or rule 7 fires → `titleSignal = unavailable`. Status then comes from hooks + OSC 9 + heuristic. The "Pane title" display should show `◇/✋/✦` as Switchbay chips, not raw text.

### 6.3 Signal precedence for Gemini (replaces 05 §4.4 ordering)

Hook events (authoritative for `session_id`, prompt and response text) > title (authoritative for state transitions, including idle-after-cancel) > OSC 9 > heuristic. The title arrives about 300 ms **after** the Notification hook. `notifyHooks` is awaited before `AwaitingApproval` is set, so expect hook-then-title ordering.

---

## 7. U-27: hook relay cost

### 7.1 Evidence: Gemini always uses PowerShell on Windows

`packages/core/src/utils/shell-utils.ts:658-698` (bundle `chunk-32XQ54AJ.js:254449`), `getShellConfiguration()` on Windows:

1. If `ComSpec` ends with `powershell.exe` or `pwsh.exe` → that exe with `-NoProfile -NonInteractive -Command`.
2. Else if `pwsh.exe` is on PATH → pwsh with `-NoProfile -Command`.
3. Else `powershell.exe -NoProfile -NonInteractive -Command`.

`hookRunner.ts:335-366` spawns `[exe, ...prefix, command + "; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }"]` with `shell:false` (bundle `chunk-32XQ54AJ.js:361361`). The default hook timeout is 60000 ms (`hookRunner.ts:36`).

There is **no way to avoid the PowerShell hop**. Pointing `ComSpec` at a fake `pwsh.exe` is rejected: the same function also drives the agent's shell tool.

**On this machine `ComSpec` = cmd.exe and pwsh 7 is installed, so Gemini hooks run under pwsh 7.**

### 7.2 Measurements (10 runs each, median, after one warm-up; ms)

| Command | Median | Min | Max |
|---|---|---|---|
| `cmd /c exit` | **15.1** | 13.4 | 18.1 |
| `node -e 0` | **46.8** | 45.1 | 53.7 |
| `powershell.exe -NoProfile -Command exit` | **156.5** | 141.1 | 172.7 |
| `pwsh.exe -NoProfile -Command exit` | **271.9** | 245.8 | 290.3 |
| powershell.exe, Gemini hook shape (`& '<exe>' …; if ($LASTEXITCODE…)`) | 224.9 | 208.4 | 237.3 |
| pwsh.exe, Gemini hook shape | 326.6 | 308.2 | 358.3 |

**End-to-end emulation** of Gemini's exact spawn: Node `spawn(exe, [...prefix, cmd], {shell:false})`, 191-byte UTF-8 stdin JSON, relay = node.exe copied to `…\it's a dir\relay stub.exe`, cfg path with a space and `'`.

| Shell | Median | Min | Max | First (cold) run |
|---|---|---|---|---|
| pwsh 7 | **366.5** | 327 | 440 | **2813** |
| powershell 5.1 | **273.5** | 268 | 324 | 357 |

In both shells, stdin was passed through to the native child intact ("✋ ünï" round-tripped), and argv was intact (`--cfg C:\Users\x y\it's\hook.json`). A path with `[1]` also worked with both shells.

Harness: `C:\Users\dummy\AppData\Local\Temp\claude\s\941811401693\scratchpad\hooktest\harness.mjs`.

### 7.3 Design decision

- The relay is the **native** `switchbay-hook.exe` (Rust, static CRT, no console allocation beyond the inherited one, no runtime). Its own cost is about the `cmd /c exit` class (~15 ms), compared with ~47 ms for node. Total per hook is roughly 290-340 ms with pwsh 7, or 200-240 ms with powershell 5.1, which the native relay barely reduces. This **resolves R-09 / U-27 as "about 0.3 s per hook, dominated by PowerShell"**.
- **Hooks are awaited synchronously by Gemini:**
  - `BeforeAgent` delays the start of each turn by ~0.3 s.
  - `Notification` delays the appearance of the approval prompt by ~0.3 s.
  - `AfterAgent` delays the final idle by ~0.3 s.
  - The first `SessionStart` can take ~3 s when pwsh is cold.

  This is acceptable for the six low-frequency events. **Never** register `BeforeTool`, `AfterTool`, `BeforeModel`, `AfterModel` or `BeforeToolSelection` by default. `gemini.tool_hooks` stays opt-in, with the UI warning "adds ~0.3 s per tool call".
- **Exact hook command line** (a PowerShell string, before Gemini appends its exit-code suffix):
  ```
  & '<RELAY>' gemini <Event> --cfg '<CFG>'
  ```
  `<RELAY>` = `%LOCALAPPDATA%\Switchbay\bin\<ver>\switchbay-hook.exe`. Inside each path, `'` is doubled. The path rules are in §2.2.
- **Do not** reference `$GEMINI_SESSION_ID` or other `$` tokens in the command. The settings loader would expand them at load time. `session_id` comes from stdin.

---

## 8. U-28: `gemini mcp list`

### 8.1 Evidence

`packages/cli/src/commands/mcp/list.ts` (bundle `gemini-63IMHOLI.js:5389` `mcp-test-client`):

- For each configured server, **sequentially** (`for … await getServerStatus`, lines 240-247):
  - If it is blocked by admin, allowlist or excludelist → `Blocked`, no connect.
  - If disabled by enablement, or **the cwd is untrusted** → `Disabled`, no connect (lines 181-188).
  - Otherwise `testMCPConnection`: `createTransport(...)`, which **spawns the stdio server process** or opens an HTTP/SSE/WS connection, then `client.connect(transport, {timeout})` and `client.ping()`. The timeout is the server's `timeout` or **5000 ms** (`MCP_LIST_DEFAULT_TIMEOUT_MSEC`, line 70). Lines 72-150.
- In an untrusted folder it prints `Warning: MCP servers are configured but disabled because this folder is untrusted.` and connects to nothing.
- Output lines: `<✓|…|⛔|○|✗> <name>[ (from <ext>)]: <url> (http|sse|…) | <command args> (stdio) - Connected|Connecting|Blocked|Disabled|Disconnected`. These go through `debugLogger.log` to the console. Capture **both** stdout and stderr and parse the union.

### 8.2 Design decision

- Keep 11 §3: run only on the explicit **Check MCP servers** click, with a notice: "Gemini will start each stdio MCP server and connect to each remote server."
- **Runtime limit:** `10 s + 6 s × N`, capped at 120 s, where N is the number of `mcpServers` parsed from the files. This replaces the flat 20 s for this command only.
- The cwd must be the repo, otherwise trust differs. Run with `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` unset and the profile env applied.
- **Parse** each line with `^(\S+)\s+(.+?)(?: \(from (.+?)\))?: (.*) - (Connected|Connecting|Blocked|Disabled|Disconnected)$`. If the output contains `disabled because this folder is untrusted`, report "not checked (folder untrusted)".
- **Default inventory:** file scan only (05 §4.8). The status column shows "not checked".

---

## 9. Spec edits implied (for the spec owner; docs/ not modified here)

1. **05 §4.2.** Add the trust and `hooksConfig.enabled` gating (§2.1). Add the `$VAR` expansion hazard. Add that `GEMINI_CLI_SYSTEM_SETTINGS_PATH` is removed from the launch env and `GEMINI_CLI_WORKTREE_HANDLED` is stripped.
2. **05 §4.3.** `GEMINI_CLI_HOME` = the parent of `.gemini` (confirmed). Add the profile env table from §1.4. Add worktree Modes A and B from §5.2.
3. **05 §4.4.**
   - Notification is awaited before the prompt shows.
   - `AfterAgent` is skipped on cancel.
   - Add the title mapping (§6) as a second-priority signal.
   - Hooks always run through PowerShell (pwsh preferred).
   - Cost is about 0.3 s, and about 2.8 s cold.
   - OSC 7501 is confirmed absent.
4. **05 §4.5.** Replace the template with §2.2: timeouts 10000, no Notification matcher, `ui.*` keys added.
5. **05 §4.10.** Update status: hooks injection confirmed (source + bundle, with trust gating); OSC format confirmed; title status added; worktree confirmed; login isolation is "file-isolated; keychain isolated via `GEMINI_FORCE_FILE_STORAGE`".
6. **07 §5.** Gemini stays alert-only. Add the reason: no hook can allow (§3.3).
7. **11 §4/§5.** New profile caveats (§1.4). Shared trust file option. Resume is bound to the profile.
8. **15.** U-04 → resolved with design (env rules). U-05 → resolved, with a new risk: "hooks inactive in untrusted folders" (mitigated by title + OSC). U-06, U-07, U-08, U-27 and U-28 → resolved. R-09 → likelihood "certain", impact "low" (~0.3 s on six events).
9. **14.** S-04 still needs a two-account login run for live confirmation. S-12, S-18 and S-21 are reduced to a 15-minute live smoke test of §4.2, §5.2 and §6.2 against a real pane, since the code paths are confirmed.
