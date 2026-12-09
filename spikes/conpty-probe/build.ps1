# Builds conpty-probe.exe with the .NET Framework 4.x C# compiler that ships with Windows (no SDK, no downloads).
$ErrorActionPreference = 'Stop'
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
& $csc /nologo /optimize+ /platform:x64 /out:"$PSScriptRoot\conpty-probe.exe" "$PSScriptRoot\ConptyProbe.cs"
if ($LASTEXITCODE -ne 0) { throw "csc failed" }
