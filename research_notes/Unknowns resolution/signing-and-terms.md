# Unknowns resolution: code signing (U-21 / S-15) and vendor terms (U-24 / S-20)

Researched 2026-12-09 against primary sources. Quotes are kept to 15 words or fewer. Nothing in `docs/` was edited, and no accounts or applications were created. Section 6 lists the spec changes these findings call for.

---

## 1. U-21 / S-15: Authenticode signing

### 1.1 SignPath Foundation (free for open source)

**Verdict:** The program is available and fits Switchbay technically. Approval is **not likely for a brand-new project**, because SignPath wants evidence that the project has a public reputation. Apply after v0.2, not before v0.1.

**Evidence**

- Terms: https://signpath.org/terms
  - License: "OSI-approved Open Source license", with no commercial dual-licensing. MIT qualifies.
  - No "proprietary, non open-source component". System libraries are allowed. `conpty.dll` and `OpenConsole.exe` are Microsoft-signed redistributables that Switchbay ships but does not sign. They must be excluded from the signing request, and SignPath must be told about them in the application.
  - The project must be "actively maintained" and already released in the form that will be signed.
  - The certificate is issued to **SignPath Foundation**, which is shown as the publisher. "Switchbay" does not appear as the publisher.
  - Signed files must come from automated builds of the repository's source. Build scripts and CI configuration count as source and must be reviewed.
  - SignPath checks "project reputation and control" once at the start. Executables need "verifiable reputation".
  - The project must define Authors, Reviewers and Approvers. MFA is required on SignPath and GitHub. **Every release needs manual approval.**
  - Product name and version attributes must be set and must match the project.
  - The home page and the download page must have a section or link titled "Code signing policy". It must contain the statement "Free code signing provided by SignPath.io, certificate by SignPath Foundation", list the team roles, and include a privacy statement.
  - Privacy statement: the program "will not transfer any information to other networked systems" unless the user asks for it. The only exception allowed is a disclosed feature. Switchbay's update check must therefore be disclosed and switchable off (it already is, per D3 and ADR-016).
  - Prohibited: features that "circumvent execution-environment security", and silent system changes. Uninstallation must be provided.
- Origin verification: https://docs.signpath.io/origin-verification. Open Source Code Signing is "(required)".
- GitHub connector: https://docs.signpath.io/trusted-build-systems/github
  - For open-source projects, "All jobs of the GitHub worfklow leading up to the signing request were executed on GitHub-hosted agents." (the typo "worfklow" is SignPath's).
  - The action is `signpath/github-action-submit-signing-request@v3`. It takes the artifact ID from `actions/upload-artifact`.
  - Optional policies: `disallow_reruns`, and allowed branches enforced through GitHub branch rulesets.
- Applicant report, 2026-02: https://zenn.dev/shm_7ec/articles/signpath-oss-code-signing?locale=en
  - The form asked for the repo URL, the license, the download URL and a description.
  - A first reply came after about 10 days. The reviewers then asked for third-party mentions. The application was **declined** about 1.5 months after it was submitted, because the only coverage was a tweet and a brief blog post. The applicant was told to reapply once the project had grown.
- The certificate type (OV or EV) is not stated on signpath.org. It does not matter for SmartScreen, as the next point explains.
- SmartScreen: https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation (updated 2026-08-17)
  - "EV certificates no longer bypass SmartScreen."
  - A signed file shows the "verified publisher name" but is still flagged as unrecognized until it builds reputation.
  - "Unsigned files must build reputation anew with every update." With a signed build, reputation builds on the certificate. Because SignPath Foundation's certificate is shared across many projects, a new release starts with that certificate's existing reputation.
  - On Windows 11, Smart App Control "will block execution of unsigned files unless" the file already has a positive reputation. This is the strongest argument for signing.

### 1.2 Microsoft Artifact Signing (formerly Trusted Signing)

**Verdict:** This is a paid fallback, and only some people are eligible. Individual developers must be in the **US or Canada**. The certificate shows the legal name and the city, state and country from the Azure billing account. That is a privacy cost for a personal project.

**Evidence**

- Quickstart: https://learn.microsoft.com/azure/artifact-signing/quickstart (updated 2026-11-20)
  - "Individual developers must be located in the United States or Canada."
  - Organizations qualify in the US, CA, EU, UK, AU, NZ, JP, KR, SG, CH, NO and IL.
  - The billing account's legal name appears on the certificate. Identity validation takes 1 to 30 business days.
- Price: "Starts at $9.99/month" (the SmartScreen page above). The Basic tier covers 5,000 signatures per month.
- It integrates with GitHub Actions, and Tauri's `bundle.windows.signCommand` can drive it directly.

### 1.3 Certum Open Source Code Signing

**Verdict:** This is the cheapest paid fallback and is available worldwide.

**Evidence**

- Product page: https://shop.certum.eu/open-source-code-signing-on-simplysign.html
  - The cloud (SimplySign) option costs **€49**.
  - The certificate contains "natural person data prefixed with 'Open Source Developer' phrase". The maintainer's personal name becomes the publisher.
  - Access codes come from a mobile app, so CI automation is awkward. It needs a TOTP secret in CI, which Certum does not document.
- The card-based option costs €25 for the activation code, plus a card and reader. It cannot run on GitHub-hosted runners.
- Certificate lifetime is capped at about 459 days from 2026-02-27 (the CA/B Forum rule; see the Certum code-signing pages).

### 1.4 winget and unsigned installers

**Verdict:** winget does **not** require signed installers. The real risks are the validation checks listed below and the SmartScreen URL reputation check.

**Evidence:** https://learn.microsoft.com/windows/package-manager/package/repository (updated 2026-07-14)

- Expectations listed there:
  - "The installer supports non-interactive modes."
  - The application must install and uninstall correctly for both administrators and non-administrators.
  - "The installer comes directly from the publisher's website", meaning GitHub Releases, with no redirectors.
- Error labels to plan for:
  - `Validation-Unattended-Failed`: the installer did not run silently.
  - `Validation-Uninstall-Error`: the uninstall did not clean up.
  - `Binary-Validation-Error`: an antivirus or PUA flag.
  - `URL-Validation-Error`: includes a failed URL reputation check.
- "Microsoft reserves the right to refuse a submission for any reason."

### 1.5 Scoop

- Main bucket criteria: https://github.com/ScoopInstaller/Scoop/wiki/Criteria-for-including-apps-in-the-main-bucket
  - "non-GUI tool"
  - At least 500 stars and 150 forks.
- Switchbay therefore cannot go in Main. The plan in spec 13 §8 is an own bucket, which has no gatekeeping. Extras accepts GUI apps that "don't fit the Main criteria" (https://github.com/ScoopInstaller/Extras) and can be a later target.

### 1.6 DECISION for spec 13 §9 (signing)

1. **Primary:** SignPath Foundation. **Apply only once the project has public reputation.** That means v0.2 or later, at least 2 tagged releases, a public download page, and at least 2 independent write-ups or listings: for example a blog or news article, a winget listing, Hacker News or Reddit threads, or awesome-list entries.

   Prepare these before applying:
   - `CODE_SIGNING.md`, linked as "Code signing policy" from the README and from every release page.
   - Roles: the maintainer as Author and Approver. A Reviewer is needed once there are outside committers.
   - MFA on GitHub.
   - A GitHub ruleset on `main` and on `v*` tags.
   - An Artifact Configuration that signs only Switchbay's own PE files and lists Microsoft's `conpty.dll` and `OpenConsole.exe` as excluded.
2. **Interim, v0.1 until approval:** ship unsigned.
   - Publish `SHA256SUMS` and GitHub artifact attestations (`actions/attest-build-provenance`) with each release.
   - Keep the Tauri minisign updater signature. It is mandatory for every release.
   - Include the README text in §1.7.
   - winget submission can start at v0.2 even though the installers are unsigned.
3. **Paid fallback**, used only if SignPath declines twice or Smart App Control blocks too many users:
   - Microsoft Artifact Signing, if the maintainer is eligible (individual in US or CA, or a registered organization in a listed country).
   - Otherwise Certum Open Source cloud at €49 per year.
   - Both put the maintainer's name on the certificate. The maintainer must explicitly accept that before choosing either.
4. **Never** sign with a self-signed certificate. SmartScreen treats it the same as an unsigned file.

**GitHub Actions outline (`release.yml`, SignPath path)**

The ordering matters for three reasons:
- Tauri patches the main exe during bundling, so the exe must be signed after it is patched.
- Authenticode signing changes the file bytes.
- The minisign `.sig` and `SHA256SUMS` hash those bytes, so they must be computed from the final, signed files.

```yaml
# Release only. GitHub-hosted runners only (SignPath OSS rule).
# Do not use caches here (no Swatinem/rust-cache), and never use the self-hosted perf box.
on: { push: { tags: ['v*'] } }
permissions: { contents: write, id-token: write, attestations: write, actions: read }
jobs:
  build:            # windows-latest
    # 1. checkout; full test run (same steps as ci.yml)
    # 2. pnpm tauri build --no-bundle   -> Switchbay.exe, switchbay-daemon.exe, switchbay-hook.exe, switchbay-ctrl.exe
    # 3. actions/upload-artifact@v7 (id: unsigned-bins), containing ONLY our 4 exes (not conpty.dll / OpenConsole.exe)
  sign-bins:        # ubuntu-latest, needs: build, environment: release (required reviewer = manual approval)
    # signpath/github-action-submit-signing-request@v3
    #   signing-policy-slug: release-signing, artifact-configuration-slug: bins (<zip-file> root, sign *.exe)
    #   github-artifact-id: ${{ needs.build.outputs.artifact-id }}, output-artifact-directory: signed-bins
    # upload-artifact signed-bins
  bundle:           # windows-latest, needs: sign-bins
    # download the signed exes into target/release; pnpm tauri bundle --no-binary-patching (NSIS + MSI)
    #   (confirm that the flag exists in the pinned tauri-cli version: spike V-04)
    # upload-artifact unsigned-installers
  sign-installers:  # ubuntu-latest: SignPath again, artifact-configuration-slug: installers (sign the .exe and .msi)
  publish:          # windows-latest, needs: sign-installers
    # 1. Get-AuthenticodeSignature: each file must be Valid, with the publisher CN expected for SignPath Foundation
    # 2. tauri signer sign (TAURI_SIGNING_PRIVATE_KEY) on the SIGNED NSIS -> .sig; write latest.json
    # 3. SHA256SUMS over the final files; actions/attest-build-provenance
    # 4. create a draft GitHub Release; winget-releaser runs after the release is published
```

The interim unsigned path is the same pipeline with both `sign-*` jobs skipped. Gate them with `if: vars.SIGNPATH_ENABLED == 'true'`.

### 1.7 README text: installing unsigned builds (use until signing is live)

> **Windows SmartScreen / Smart App Control.** Switchbay releases are not yet Authenticode-signed (we have applied for free open-source signing through SignPath Foundation). Windows may show "Windows protected your PC". Before choosing **More info → Run anyway**, verify the download: `Get-FileHash .\Switchbay_X.Y.Z_x64-setup.exe -Algorithm SHA256` must match the line in `SHA256SUMS` on the same GitHub Release, and `gh attestation verify <file> --repo <owner>/switchbay` must succeed. If Smart App Control is on, Windows 11 may block unsigned apps outright; install via `winget install Switchbay.Switchbay` or wait for a signed release. Only download from this repository's Releases page.

### 1.8 Installer rules needed for winget (add to spec 13 §7)

- Under `/S` (silent mode), the NSIS uninstaller must **not prompt**:
  - It stops the daemon with `force:true` after the live sessions get their normal shutdown.
  - It keeps `%LOCALAPPDATA%\Switchbay` by default.
  - "Delete user data?" is asked only in interactive uninstalls.
- The installer must not start the app after a silent install.
- `InstallerUrl` must be the GitHub Releases asset URL. Do not use a vanity or redirect URL.

---

## 2. U-24 / S-20: vendor terms

### 2.1 Anthropic / Claude Code

**Verdict: allowed, with conditions.** Launching the **unmodified** `claude` binary that the user installed, signed in with the user's own account, inside a third-party terminal host is explicitly permitted. What is forbidden is a third party offering Claude.ai login itself, routing requests through subscription credentials, or collecting tokens. Switchbay does none of these, as long as it follows the rules in §2.5.

**Evidence** (Legal and compliance page: https://code.claude.com/docs/en/legal-and-compliance)

- **Which terms apply:** Consumer Terms cover "Free, Pro, Max, and Ultra users". Commercial Terms cover Team, Enterprise and API users.
- **Hosting is allowed:** the page says the rules do not "prevent an end user from signing in to the unmodified Claude Code binary". The same paragraph covers a platform that hosts Claude Code.
- **Forbidden:** "does not permit third-party developers to offer Claude.ai login into their own applications". Also forbidden: to "route requests through Free, Pro, Max, or Ultra plan credentials".
- **Forbidden:** "developers may not collect, store, or intermediate Claude.ai credentials or session tokens".
- **Login flow:** "sign-in to a Claude account must complete through Anthropic's own flow".
- **Commercial preinstalling (not our case):** "The Claude Code binary must not be modified." Products that preinstall or run Claude Code also "may not remove, disable, or restrict any authentication method". Switchbay is not a hosted product and does not preinstall or bundle Claude Code. Following these conditions anyway makes us safe.
- **Branding:** "can't use the Claude Code or Anthropic names or logos as part of" your product name. Saying the product "runs Claude Code" in plain text is allowed.
- **Usage limits:** limits "assume ordinary, individual usage of Claude Code and the Agent SDK".

**Evidence (other Anthropic sources)**

- Consumer Terms, effective 2025-10-08 (https://www.anthropic.com/legal/consumer-terms):
  - You "may not share your Account login information" and may not make your account "available to anyone else".
  - Prohibited: access "through automated or non-human means". There is an exception for API keys and for where Anthropic "explicitly permits it". Claude Code's documented hooks and statusline features are explicitly provided by Anthropic.
- Usage Policy, effective 2026-12-08 (https://www.anthropic.com/legal/aup):
  - Prohibited: "Resell, proxy, or otherwise provide access to Claude through unauthorized means".
  - Includes "services that route requests through consumer subscriptions". Also prohibited: creating "multiple accounts, to avoid detection, circumvent product guardrails".
- Commercial Terms, effective 2025-06-17 (https://www.anthropic.com/legal/commercial-terms):
  - Customers may not "access the Services to build a competing product". Reverse engineering and reselling are also prohibited.
  - These do not apply, because Switchbay does not access Anthropic's services.
- **Multiple accounts are documented:** the `CLAUDE_CONFIG_DIR` entry says "Useful for running multiple accounts side by side" (https://code.claude.com/docs/en/env-vars). The same page documents `CLAUDE_CODE_OAUTH_TOKEN` as an "Alternative to `/login` for SDK and automated environments". Switchbay must never set it.
- **Quota reading is documented:** the statusline input includes `rate_limits.five_hour.used_percentage` and `resets_at`. These appear "only for claude.ai Pro, Max, and Ultra subscribers" (https://code.claude.com/docs/en/statusline).
- **Package license:** npm `@anthropic-ai/claude-code` (2.1.337) is "SEE LICENSE IN README.md". The repo LICENSE says "All rights reserved. Use is subject to Anthropic's Commercial Terms". Claude Code is not open source.

### 2.2 OpenAI / Codex CLI

**Verdict: allowed.** Codex is Apache-2.0 (npm `@openai/codex` 0.174.0). Launching the user's own `codex`, including through `codex app-server`, and using `CODEX_HOME` per profile is unrestricted. What the terms prohibit is sharing credentials and circumventing rate limits. OpenAI also has an *official* way for open-source apps to use ChatGPT plan usage ("Sign in with ChatGPT" for open-source apps). That existence implies that reusing Codex's own tokens outside Codex is not a sanctioned path. Switchbay does neither.

**Evidence**

- Terms of Use (non-US/"ROW" edition), effective 2026-01-01: https://openai.com/policies/row-terms-of-use/
  - "You may not share your account credentials".
  - Prohibited: "Automatically or programmatically extract data or Output". Also prohibited: to "circumvent any rate limits or restrictions".
  - Switchbay reads only data that the local Codex process publishes to the user. It does not touch OpenAI's services.
- Codex auth docs: https://learn.chatgpt.com/docs/auth
  - Credentials are stored "in `auth.json` under `CODEX_HOME`" or in the OS keyring.
  - "treat `~/.codex/auth.json` like a password". For CI, "API keys are still the recommended default for automation".
- The official OSS sign-in program: https://developers.openai.com/siwc/token-sharing-open-source/sign-in
  - It requires the app's own registration and the `chatgpt.tokens.use.direct` scope. Switchbay does not use it, because Switchbay makes no inference calls.

### 2.3 Google / Gemini CLI

**Verdict: allowed to host, but the market has changed.**

- Hosting the user's own `gemini` is fine. The CLI is Apache-2.0 (npm `@google/gemini-cli` 0.72.1).
- Google explicitly bans third-party software that uses Gemini CLI's OAuth to reach Google's services. Switchbay does not do this.
- **Major finding:** since **2026-06-18**, Gemini CLI no longer serves free or individual users, nor Google AI Pro and Ultra users who log in with a Google account. It "will remain accessible via paid Gemini and Gemini Enterprise Agent Platform API keys" and through Code Assist Standard or Enterprise licenses. Consumer users are pointed to **Antigravity CLI**.

**Evidence**

- https://geminicli.com/docs/resources/tos-privacy
  - "Gemini CLI was replaced by Antigravity CLI on June 18th, 2026." This applies to unpaid tier and Google One users.
  - Using third-party software with Gemini CLI's OAuth, for example "using OpenClaw with Gemini CLI OAuth) is a violation of applicable terms and policies." This "may be grounds for suspension or termination".
- https://developers.google.com/gemini-code-assist/resources/privacy-notice-gemini-code-assist-individuals
  - "This also applies to usage of Gemini CLI."
- https://developers.googleblog.com/en/an-important-update-transitioning-gemini-cli-to-antigravity-cli/ (2026-05-19)
  - API-key access continues. Hooks carry over to Antigravity CLI.

### 2.4 Answers to the specific questions

| Question | Anthropic | OpenAI | Google |
|---|---|---|---|
| Running the official CLI inside a third-party terminal host | Allowed if the binary is unmodified and the user signs in through Anthropic's own flow | No restriction found | No restriction found. The ban covers third-party use of the CLI's OAuth |
| Multiple accounts, per-pane profiles | Documented (`CLAUDE_CONFIG_DIR`, "multiple accounts side by side"). Do not share accounts. Do not use multiple accounts to evade guardrails (AUP) | No sharing of credentials. No rule against several of your own accounts was found. Do not circumvent rate limits | Not addressed. Account type decides which terms apply |
| Automating approvals | No terms clause covers it. Hooks and permission modes are Anthropic's own features. Consumer Terms bar "automated or non-human means" except where Anthropic explicitly permits it. Using the documented hooks with a human click is fine | No clause found. app-server approval requests are a documented API | No clause found |
| Reading local session or quota data | Statusline `rate_limits` is documented for this purpose | `account/rateLimits/*` is documented in app-server | Not applicable (no data in interactive mode) |
| Third-party apps using subscription OAuth tokens | **Prohibited**. Switchbay does not do it | An official separate program exists. Reusing Codex's tokens is not sanctioned. Switchbay does not do it | **Prohibited** (the OpenClaw example). Switchbay does not do it |
| `--help` / `--version` in CI | No explicit permission. The license is proprietary, "use is subject to" the Commercial Terms. Low risk if the CLI never logs in and is never redistributed | Apache-2.0, fine | Apache-2.0, fine |

### 2.5 DECISION: policy rules the product must obey (add to 12 §5 and 05 adapters)

1. **Unmodified vendor binaries only.**
   - Switchbay never bundles, downloads, patches, wraps-by-replacement or preinstalls any vendor CLI.
   - It launches only the executable the user already has, resolved on PATH or set in config.
   - It uses only documented flags, environment variables and config files: `--settings`, `--plugin-dir`, `--session-id`, `-c`, `app-server`, `GEMINI_CLI_SYSTEM_DEFAULTS_PATH`, and the variables in rule 3.
2. **Never read, copy, parse, hash, back up or transmit credential stores.**
   - Covered: Claude `.credentials.json` and Windows Credential Manager entries; Codex `auth.json` and keyring entries; Gemini `oauth_creds.json` and `google_accounts.json`.
   - Covered: any `*_OAUTH_TOKEN` or `*_API_KEY` values.
   - The 11 §3.2 denylist is normative. Add a CI test asserting that no code path opens these names.
3. **Per-pane profiles set only the vendor's documented config-directory variable.**
   - The variables are `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `GEMINI_CLI_HOME`.
   - Switchbay never sets or injects `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_API_KEY`, `apiKeyHelper`, `OPENAI_API_KEY`, `CODEX_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY` or similar.
   - It passes the user's own environment through untouched. It never strips variables in a way that removes or disables an authentication method.
4. **Login happens only inside the vendor CLI.**
   - The profile **Log in** button opens a normal pane running the vendor CLI. The user completes that CLI's own flow, which may open the vendor's web page.
   - Label it "Open Claude Code to sign in", "Open Codex to sign in" and so on. **Never** label it "Sign in with Claude" or "Sign in with ChatGPT" or "Sign in with Google".
   - Switchbay never handles a login URL or code.
5. **Profiles are for the user's own accounts only.**
   - Docs and UI say profiles are for "separate accounts you own (e.g. personal and work)". Never offer account sharing.
   - **No automatic same-vendor account rotation:** Switchbay never switches a session or a handoff to another profile of the *same* vendor because of quota.
   - Quota-triggered handoff (11 §2) may only *suggest* a different agent or a profile the user picks. Every such handoff needs a user gesture.
   - The UI and README never describe profiles or handoff as a way to "get more usage", "bypass" or "avoid" limits.
6. **Approvals need a human.**
   - `approval.respond` keeps its requirement for a UI gesture (12 T6).
   - Switchbay adds no auto-approve rules of its own. Unattended approval is left to the CLI's own documented permission modes, which the user configures in that CLI.
7. **Quota sources are vendor-published only.**
   - Claude: the statusline JSON. Codex: app-server rate-limit messages. Gemini: none.
   - Switchbay never calls vendor usage endpoints (for example Anthropic's OAuth usage API) and never scrapes vendor web dashboards.
8. **No network calls to vendors.** Switchbay itself contacts only GitHub, for update checks. That is already in D3 and is now a hard rule.
9. **Naming and branding.**
   - Plain-text mentions such as "runs Claude Code, Codex CLI, Gemini CLI" are allowed.
   - Never use vendor logos, and never put vendor names in a product, feature or package name (for example, no "Claude Bay").
   - Agent icons are generic glyphs with text labels.
10. **CI probes (13 §5 `nightly-agents.yml`).**
    - Codex and Gemini: allowed as specified.
    - Claude Code: allowed with these limits:
      - install it from the official npm registry into an ephemeral GitHub-hosted runner;
      - run only `--version` and `--help`, with `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` and an empty temporary `CLAUDE_CONFIG_DIR`;
      - never log in, never pass secrets, and never upload the binary or `node_modules` as an artifact or cache;
      - keep only the help text diff.
    - If Anthropic objects, drop the Claude probe and rely on the manual release matrix.
11. **Gemini adapter scope (new):**
    - Tell users that Gemini CLI now needs a paid Gemini API key or a Code Assist Standard or Enterprise license. Consumer Google login stopped on 2026-06-18.
    - Add an **Antigravity CLI** adapter candidate to the roadmap (new spike). It has hooks per Google's post. Until then it can run as a generic agent.

### 2.6 README disclaimer: exact wording

> **Not affiliated with Anthropic, OpenAI or Google.** Switchbay is an independent, MIT-licensed terminal host. It launches the coding-agent CLIs **you** have installed (Claude Code, Codex CLI, Gemini CLI and others), unmodified, under your own accounts and plans. Switchbay never makes requests to any AI vendor, never sees, stores or forwards your passwords, API keys or login tokens, and never resells or shares access. You sign in inside each vendor's own CLI. Your use of each CLI remains governed by that vendor's terms (for example Anthropic's Consumer or Commercial Terms and Usage Policy, OpenAI's Terms of Use, Google's Gemini CLI terms). Profiles are for running separate accounts that you own, such as personal and work, side by side; they are not a way to share an account or exceed a plan's usage limits. Claude Code is a trademark of Anthropic PBC; Codex and ChatGPT are trademarks of OpenAI; Gemini is a trademark of Google LLC.

Short version for the in-app About and Profiles screens:

> Switchbay runs your own installed agent CLIs and never handles your credentials. Each CLI's vendor terms apply. Profiles are for your own separate accounts.

---

## 3. Name availability: "switchbay" (checked 2026-12-09)

| Registry | Result |
|---|---|
| crates.io `switchbay` (`/api/v1/crates/switchbay`) | **404: free** (`sb-protocol` is also free) |
| npm `switchbay` (`registry.npmjs.org/switchbay`) | **404: free** (npm org scope `@switchbay` not found, so probably free) |
| PyPI `switchbay` | 404: free |
| GitHub `switchbay` | **Taken.** It is an Organization **created 2026-11-30** with 0 public repos. If the user created it, fine. If not, use `switchbay-app` (404, free); `switchbay-dev`, `switchbayhq` and `getswitchbay` are also free. Spec 13 §8 references `switchbay/scoop-bucket` |
| GitHub repos | `benjsmith/switchbay` ("Local, single-user agentic workbench over your knowledge bases", 1 star, active 2026-11) is in an **adjacent domain**, which means a confusion risk. `genoventures-labs/Switchbay*` (0 stars, inactive since 2026-07) |
| Trademark | USPTO tmsearch and Justia could not be read automatically (JavaScript or 403). A web search found no "Switchbay" mark. The nearest marks are SWITCHBASE (pending 2025, event software), SwitchBee and SwitchBot. **Inconclusive.** Do a manual check on USPTO tmsearch, the WIPO Global Brand Database and EUIPO eSearch (classes 9 and 42) before v0.1 publicity |

**DECISION:**
- Reserve the crate names `switchbay` and `switchbay-hook` (placeholder publishes) and the npm name `switchbay` before announcing.
- Confirm who owns the `switchbay` GitHub org. If it is not the user's, standardize on `switchbay-app` everywhere, including the Scoop bucket and the winget `PackageIdentifier`, which stays `Switchbay.Switchbay`.

---

## 4. Sources

- https://signpath.org/terms
- https://signpath.org/apply
- https://docs.signpath.io/trusted-build-systems/github
- https://docs.signpath.io/origin-verification
- https://zenn.dev/shm_7ec/articles/signpath-oss-code-signing?locale=en
- https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation
- https://learn.microsoft.com/azure/artifact-signing/quickstart
- https://azure.microsoft.com/pricing/details/artifact-signing/
- https://shop.certum.eu/open-source-code-signing-on-simplysign.html
- https://shop.certum.eu/open-source-code-signing-code.html
- https://learn.microsoft.com/windows/package-manager/package/repository
- https://github.com/ScoopInstaller/Scoop/wiki/Criteria-for-including-apps-in-the-main-bucket
- https://github.com/ScoopInstaller/Extras
- https://v2.tauri.app/distribute/sign/windows/
- https://code.claude.com/docs/en/legal-and-compliance
- https://code.claude.com/docs/en/env-vars
- https://code.claude.com/docs/en/statusline
- https://www.anthropic.com/legal/consumer-terms
- https://www.anthropic.com/legal/aup
- https://www.anthropic.com/legal/commercial-terms
- https://openai.com/policies/row-terms-of-use/
- https://learn.chatgpt.com/docs/auth
- https://developers.openai.com/siwc/token-sharing-open-source/sign-in
- https://geminicli.com/docs/resources/tos-privacy
- https://developers.google.com/gemini-code-assist/resources/privacy-notice-gemini-code-assist-individuals
- https://developers.googleblog.com/en/an-important-update-transitioning-gemini-cli-to-antigravity-cli/
- Registries:
  - https://crates.io/api/v1/crates/switchbay
  - https://registry.npmjs.org/switchbay
  - https://api.github.com/users/switchbay

---

## 5. Open follow-ups

- **V-04 spike:**
  - Confirm `tauri bundle --no-binary-patching` exists in the pinned tauri-cli version.
  - Confirm SignPath can run two signing requests in one workflow run (one for the exes, one for the installers).
  - If not, sign only the installer after a `signCommand`-less bundle, and accept that the inner exes stay unsigned until SignPath supports deep signing of NSIS.
- Ask SignPath, in the application, whether shipping Microsoft-signed `conpty.dll` and `OpenConsole.exe` unchanged inside the installer counts as a system-library exception.
- New spike: Antigravity CLI adapter (hooks, config dir variable, terms).

## 6. Spec changes needed

| Spec location | Change |
|---|---|
| 13 §9 | Replace with the §1.6 decision, and add the `release.yml` outline |
| 13 §7 | Add the §1.8 rules for winget silent uninstall |
| 13 §5 | Replace "if the license allows" with the CI probe conditions in §2.5 rule 10 |
| 12 §5 | Add rules 1 to 9 from §2.5 |
| 11 §4 | Profiles: rules 3 to 5 from §2.5 (no automatic same-vendor rotation) |
| 05 / 01 | Gemini CLI now needs a paid API key or an enterprise license. Add an Antigravity CLI adapter candidate |
| 15 | Close U-21 as "decided: SignPath after reputation; unsigned interim". Close U-24 as "allowed with rules". Add a new risk: Gemini CLI consumer shutdown |
