# Opens the native window for real and presses it with real mouse input, which the in-process
# tests cannot do. Saves a screenshot before and after each press and fails if nothing changed.
param([Parameter(Mandatory)] [string] $Exe, [Parameter(Mandatory)] [string] $Shots)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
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

$app = Start-Process $Exe -ArgumentList '--scene', 'fleet-dark' -PassThru
try {
    for ($i = 0; $i -lt 60 -and $app.MainWindowTitle -ne 'Switchbay'; $i++) {
        Start-Sleep -Milliseconds 500
        $app.Refresh()
    }
    $window = $app.MainWindowHandle
    Write-Host "title=$($app.MainWindowTitle) responding=$($app.Responding)"
    [Native]::SetForegroundWindow($window) | Out-Null
    Start-Sleep -Seconds 2
    $before = Save-Window $window '0-start'
    # A session in the sidebar, then the first item, Fleet.
    Invoke-Press $window 100 320
    $session = Save-Window $window '1-session'
    Invoke-Press $window 100 72
    Save-Window $window '2-fleet'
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
