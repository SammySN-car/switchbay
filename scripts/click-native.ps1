# Opens the native window for real and uses it with real mouse and keyboard input, which the
# in-process tests cannot do. First with sample sessions, then with a daemon of its own: it opens
# the folder picker, starts a command prompt from the form and types a command into it. Needs a build with debug assertions
# and the daemon's payload beside it. Everything the daemon writes goes to a temporary folder.
param([Parameter(Mandatory)] [string] $Exe, [Parameter(Mandatory)] [string] $Shots)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Native {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr w, out Rect r);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref Point p);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point p);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr w, uint m, IntPtr a, IntPtr b);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr w);
    [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
}
'@
[Native]::SetProcessDPIAware() | Out-Null
New-Item -ItemType Directory -Force $Shots | Out-Null

function Save-Window([IntPtr] $Window, [string] $Name) {
    $rect = [Native+Rect]::new()
    $origin = [Native+Point]::new()
    [Native]::GetClientRect($Window, [ref] $rect) | Out-Null
    [Native]::ClientToScreen($Window, [ref] $origin) | Out-Null
    $image = [Drawing.Bitmap]::new($rect.Right, $rect.Bottom)
    $canvas = [Drawing.Graphics]::FromImage($image)
    $canvas.CopyFromScreen($origin.X, $origin.Y, 0, 0, $image.Size)
    $canvas.Dispose()
    $image.Save((Join-Path $Shots "$Name.png"))
    $image
}

function Invoke-Press([IntPtr] $Window, [double] $X, [double] $Y) {
    $scale = [Native]::GetDpiForWindow($Window) / 96
    $point = [Native+Point]@{ X = [int]($X * $scale); Y = [int]($Y * $scale) }
    [Native]::ClientToScreen($Window, [ref] $point) | Out-Null
    [Native]::SetCursorPos($point.X, $point.Y) | Out-Null
    Start-Sleep -Milliseconds 400
    $under = [Native]::WindowFromPoint($point)
    $place = [IntPtr](($point.Y -shl 16) -bor ($point.X -band 0xffff))
    $hit = [Native]::SendMessageW($under, 0x84, [IntPtr]::Zero, $place)
    Write-Host "press $X,$Y window=$Window under=$under hit-test=$hit"
    [Native]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [Native]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 900
}

function Open-Window([string[]] $Arguments) {
    $start = @{ FilePath = $Exe; PassThru = $true }
    if ($Arguments) { $start.ArgumentList = $Arguments }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $app = Start-Process @start
    for ($i = 0; $i -lt 300 -and $app.MainWindowTitle -ne 'Switchbay'; $i++) {
        Start-Sleep -Milliseconds 100
        $app.Refresh()
    }
    Write-Host "opened after $($clock.ElapsedMilliseconds) ms"
    Write-Host "title=$($app.MainWindowTitle) responding=$($app.Responding)"
    [Native]::SetForegroundWindow($app.MainWindowHandle) | Out-Null
    Start-Sleep -Seconds 2
    $app
}

function Send-Keys([string] $Keys) {
    [Windows.Forms.SendKeys]::SendWait($Keys)
    Start-Sleep -Milliseconds 700
}

$app = Open-Window '--scene', 'fleet-dark'
try {
    $window = $app.MainWindowHandle
    $before = Save-Window $window '0-start'
    # A session in the sidebar, then Fleet.
    Invoke-Press $window 100 456
    $session = Save-Window $window '1-session'
    Invoke-Press $window 100 188
    Save-Window $window '2-fleet' | Out-Null
    $changed = 0
    for ($x = 300; $x -lt $before.Width; $x += 7) {
        for ($y = 50; $y -lt $before.Height; $y += 7) {
            if ($before.GetPixel($x, $y) -ne $session.GetPixel($x, $y)) { $changed++ }
        }
    }
    Write-Host "changed=$changed"
    if ($changed -lt 200) { throw 'Pressing a session in a real window did not open it.' }
} finally {
    Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
}

$data = Join-Path ([IO.Path]::GetTempPath()) "switchbay-try-$PID"
$work = Join-Path $data 'work'
New-Item -ItemType Directory -Force $work | Out-Null
Set-Content (Join-Path $data 'config.toml') @'
schema = 1
[[generic.presets]]
id = "cmd"
display_name = "Command prompt"
command = "cmd.exe"
enabled = true
'@
$env:SWITCHBAY_DATA_DIR = $data
$env:SWITCHBAY_TEST_ALLOW_ELEVATED = '1'
$app = Open-Window
try {
    $window = $app.MainWindowHandle
    Start-Sleep -Seconds 8
    Save-Window $window '3-connected' | Out-Null
    Send-Keys '^+n'
    Send-Keys '{TAB}'
    # Browse opens the system's folder picker.
    Invoke-Press $window 840 373
    $picker = [IntPtr]::Zero
    for ($i = 0; $i -lt 150 -and $picker -eq [IntPtr]::Zero; $i++) {
        Start-Sleep -Milliseconds 100
        $picker = [Native]::FindWindowW('#32770', "Choose the session's folder")
    }
    if ($picker -eq [IntPtr]::Zero) {
        Save-Window $window 'no-picker' | Out-Null
        throw 'Browse did not open the folder picker.'
    }
    Send-Keys '{ESC}'
    # The click left the focus on Browse.
    Send-Keys '+{TAB}'
    # SendKeys reads some characters as commands. Braces make them plain.
    Send-Keys ($work -replace '[+^%~(){}\[\]]', '{$0}')
    Save-Window $window '4-form' | Out-Null
    Send-Keys '{ENTER}'
    Start-Sleep -Seconds 5
    Save-Window $window '5-started' | Out-Null
    Send-Keys 'echo typed in the window>typed.txt{ENTER}'
    Send-Keys 'dir{ENTER}'
    Start-Sleep -Seconds 2
    Save-Window $window '6-typed' | Out-Null
    $typed = Join-Path $work 'typed.txt'
    if (-not (Test-Path $typed)) { throw 'The command typed into the session did not run.' }
    Write-Host "typed.txt: $(Get-Content $typed)"
    $app.Refresh()
    Write-Host "memory: $([int]($app.PrivateMemorySize64 / 1MB)) MB private, $([int]($app.WorkingSet64 / 1MB)) MB working set"
} finally {
    Get-ChildItem $data -Recurse -Filter '*.log*' | ForEach-Object {
        Write-Host "--- $($_.Name)"
        Get-Content $_.FullName -Tail 30
    }
    Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
    Get-Process switchbayd -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -like "$data*" } | Stop-Process -Force
}
