# VT-15 grep lint: vendor-terms static rules (docs/12-security-privacy.md §7.1,
# NFR-021, NFR-023, NFR-026, NFR-027). Companion to `cargo test -p sb-daemon policy`.
# Read-only: it scans Switchbay's own sources and workflows and exits 1 on any violation.

[CmdletBinding()]
param([string]$Root = (Split-Path -Parent $PSScriptRoot))

$ErrorActionPreference = 'Stop'
$violations = [System.Collections.Generic.List[string]]::new()

function Get-RepoFiles([string[]]$Dirs, [string[]]$Extensions) {
    foreach ($dir in $Dirs) {
        $full = Join-Path $Root $dir
        if (-not (Test-Path -LiteralPath $full)) { continue }
        Get-ChildItem -LiteralPath $full -Recurse -File |
            Where-Object {
                $Extensions -contains $_.Extension.ToLowerInvariant() -and
                $_.FullName -notmatch '[\\/](target|node_modules|gen|dist)[\\/]'
            }
    }
}

function Get-RelPath([string]$Path) {
    $Path.Substring($Root.Length).TrimStart('\', '/').Replace('\', '/')
}

function Test-IsTestPath([string]$Rel) {
    $Rel -match '(^|/)(tests|fixtures|e2e)/' -or $Rel -match '(_tests|\.test|\.spec)\.(rs|ts|mjs)$' -or
        $Rel -match '/tests\.rs$' -or $Rel -like 'crates/sb-testkit/*'
}

# Shipped sources: lines after a trailing `#[cfg(test)]` are test code.
function Get-ShippedLines([System.IO.FileInfo]$File) {
    $lines = Get-Content -LiteralPath $File.FullName
    $out = @()
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i].Trim() -eq '#[cfg(test)]') { break }
        $out += [pscustomobject]@{ Number = $i + 1; Text = $lines[$i] }
    }
    $out
}

$shipped = @(Get-RepoFiles @('crates', 'app/src-tauri/src', 'app/src') @('.rs', '.ts', '.svelte') |
    Where-Object { -not (Test-IsTestPath (Get-RelPath $_.FullName)) })

# Rule 2 / NFR-021: credential store names only in the denylist and existence checks.
$neverOpen = '\.credentials\.json|\bauth\.json|oauth_creds\.json|google_accounts\.json|gemini-credentials\.json|jetski-standalone-oauth-token'
$nameAllowed = @(
    'crates/sb-daemon/src/footprint.rs',
    'crates/sb-daemon/src/profiles.rs',
    'crates/sb-daemon/src/session/gemini.rs'
)
foreach ($file in $shipped) {
    $rel = Get-RelPath $file.FullName
    foreach ($line in Get-ShippedLines $file) {
        if ($line.Text -notmatch $neverOpen) { continue }
        if ($line.Text -match '^\s*(//|///|\*)') { continue }
        if ($nameAllowed -notcontains $rel) {
            $violations.Add("${rel}:$($line.Number): credential store name ($($Matches[0]))")
        }
    }
}

# Rule 6 / NFR-025: bypass flags only inside the forbidden-argument validators.
$bypass = '--dangerously-skip-permissions|--dangerously-bypass-approvals-and-sandbox|--yolo\b|--full-auto|--approve-for-me'
# sb-config holds the normative list; the launch dialog mirrors it for inline errors.
$bypassAllowed = @('crates/sb-config/src/lib.rs', 'app/src/lib/launch/validation.ts')
foreach ($file in $shipped) {
    $rel = Get-RelPath $file.FullName
    foreach ($line in Get-ShippedLines $file) {
        if ($line.Text -match $bypass -and $line.Text -notmatch '^\s*(//|///|\*)' -and $bypassAllowed -notcontains $rel) {
            $violations.Add("${rel}:$($line.Number): bypass flag outside the forbidden list ($($Matches[0]))")
        }
    }
}

# NFR-023: login wording.
foreach ($file in @(Get-RepoFiles @('app/src') @('.svelte', '.ts'))) {
    $hits = Select-String -LiteralPath $file.FullName -Pattern 'sign in with|log in with' -AllMatches
    foreach ($hit in $hits) {
        $violations.Add("$(Get-RelPath $file.FullName):$($hit.LineNumber): vendor sign-in wording")
    }
}

# NFR-026: no vendor names in product or package names.
$vendor = 'claude|anthropic|openai|codex|chatgpt|gemini|google|antigravity'
$manifests = @(Get-RepoFiles @('crates', 'app') @('.toml', '.json') |
    Where-Object { $_.Name -in @('Cargo.toml', 'package.json', 'tauri.conf.json') -and -not (Test-IsTestPath (Get-RelPath $_.FullName)) })
foreach ($file in $manifests) {
    $rel = Get-RelPath $file.FullName
    if ($rel -like 'crates/sb-testkit/*') { continue }
    $text = Get-Content -Raw -LiteralPath $file.FullName
    # Internal workspace crates are never published (`publish = false`); only shipped and
    # published names count.
    if ($file.Name -eq 'Cargo.toml' -and $text -match '(?m)^publish\s*=\s*false') { continue }
    foreach ($m in [regex]::Matches($text, '(?m)^\s*"?(name|productName)"?\s*[:=]\s*"([^"]+)"')) {
        if ($m.Groups[2].Value -match $vendor) {
            $violations.Add("${rel}: vendor name in $($m.Groups[1].Value) '$($m.Groups[2].Value)'")
        }
    }
}

# Rule 10 / NFR-027: nightly vendor probe never uploads or caches vendor binaries and
# only runs --help / --version (plus the Codex schema generator).
$nightly = Join-Path $Root '.github/workflows/nightly-agents.yml'
if (Test-Path -LiteralPath $nightly) {
    $lines = Get-Content -LiteralPath $nightly
    for ($i = 0; $i -lt $lines.Count; $i++) {
        $text = $lines[$i]
        if ($text -match 'upload-artifact|actions/cache|cache:') {
            $violations.Add(".github/workflows/nightly-agents.yml:$($i + 1): uploads or caches artifacts")
        }
        if ($text -match '\\(claude|codex|gemini|agy)(\.cmd|\.exe)?"\s+(.*)$') {
            $args = $Matches[3]
            if ($args -notmatch '^(--help|--version|app-server generate-json-schema)\b') {
                $violations.Add(".github/workflows/nightly-agents.yml:$($i + 1): vendor CLI run with '$args'")
            }
        }
        if ($text -match '(?i)login|auth\s|secrets\.') {
            $violations.Add(".github/workflows/nightly-agents.yml:$($i + 1): login or secret use")
        }
    }
}

if ($violations.Count -gt 0) {
    Write-Output "policy-lint: $($violations.Count) violation(s)"
    $violations | ForEach-Object { Write-Output "  $_" }
    exit 1
}
Write-Output 'policy-lint: ok'
