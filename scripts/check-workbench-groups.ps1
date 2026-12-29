# Run via verify-ui-layout.ps1 -Pages workbench-mixed -Size 1104x778 -SidebarWidth 232
param($Process, $Bounds, $LayoutPath)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
if (-not ('MusicDeskGroupProbe' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MusicDeskGroupProbe {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
}
'@
}
$Process.Refresh()
$hwnd = $Process.MainWindowHandle
$scale = [MusicDeskGroupProbe]::GetDpiForWindow($hwnd) / 96.0
$list = $Bounds.'workbench-assets-viewport'
if ($scale -le 0 -or $list.height -lt 480) { throw 'Expected a viewport fitting the 12 remaining rows. Use 1104x778.' }

function Send-GroupMessage([uint32]$Message, [int]$Key, [int]$Position) {
    [uint32]$owner = 0
    $null = [MusicDeskGroupProbe]::GetWindowThreadProcessId($hwnd,[ref]$owner)
    if ($Process.HasExited -or $owner -ne $Process.Id) { throw 'Lost the isolated fixture window.' }
    if (-not [MusicDeskGroupProbe]::PostMessage($hwnd,$Message,[IntPtr]$Key,[IntPtr]$Position)) { throw 'Cannot post input.' }
}

function Invoke-FolderClick {
    $position = [int](($list.x + 36) * $scale) + ([int](($list.y + 20) * $scale) -shl 16)
    Send-GroupMessage 0x200 0 $position
    Send-GroupMessage 0x201 1 $position
    Send-GroupMessage 0x202 0 $position
    Start-Sleep -Milliseconds 450
}

# Read both heading labels without moving the mouse. A hover event can flush a stale overlay.
function Get-HeadingPixels {
    $bitmap = [Drawing.Bitmap]::new([int]($Bounds.window.width * $scale), [int]($Bounds.window.height * $scale))
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $dc = $graphics.GetHdc()
        try {
            if (-not [MusicDeskGroupProbe]::PrintWindow($hwnd, $dc, 3)) { throw 'Cannot capture the fixture.' }
        } finally { $graphics.ReleaseHdc($dc) }
        foreach ($row in 0,1) {
            for ($y=7; $y -lt 33; $y++) {
                for ($x=56; $x -lt 132; $x++) {
                    $bitmap.GetPixel([int](($list.x+$x)*$scale), [int](($list.y+40*$row+$y)*$scale)).G
                }
            }
        }
    } finally { $graphics.Dispose(); $bitmap.Dispose() }
}

# A regular collapse at the top is the reference for the same action on the pinned heading.
Invoke-FolderClick
$reference = @(Get-HeadingPixels)
$half = $reference.Count / 2
$difference = 0
for ($i=0; $i -lt $half; $i++) {
    if ([Math]::Abs([int]$reference[$i] - $reference[$i+$half]) -gt 40) { $difference++ }
}
if ($difference -lt 40) { throw 'Expected two distinct titles in the unscrolled fixture.' }
Invoke-FolderClick
$point = New-Object MusicDeskGroupProbe+Point
$point.X = [int](($list.x + 100)*$scale)
$point.Y = [int](($list.y + 150)*$scale)
Send-GroupMessage 0x200 0 ($point.X + ($point.Y -shl 16))
Start-Sleep -Milliseconds 120
if (-not [MusicDeskGroupProbe]::ClientToScreen($hwnd, [ref]$point)) { throw 'Cannot locate the file list.' }
Send-GroupMessage 0x20A (-120 -shl 16) (($point.X -band 65535) + ($point.Y -shl 16))
# Wait for an actual pinned row so slow rendering cannot turn this into two clicks at rest.
$deadline = (Get-Date).AddSeconds(5)
do {
    Start-Sleep -Milliseconds 150
    $afterWheel = $null
    try { $afterWheel = Get-Content -Raw -Encoding UTF8 -LiteralPath $LayoutPath | ConvertFrom-Json }
    catch { continue }
} while (-not $afterWheel.'workbench-sticky-group' -and (Get-Date) -lt $deadline)
if (-not $afterWheel.'workbench-sticky-group') { throw 'The directory did not become pinned.' }
Start-Sleep -Milliseconds 400
Invoke-FolderClick
$actual = @(Get-HeadingPixels)
$changed = 0
for ($i=0; $i -lt $reference.Count; $i++) {
    if ([Math]::Abs([int]$reference[$i] - $actual[$i]) -gt 40) { $changed++ }
}
if ($changed -gt 30) { throw "Pinned collapse changed the first two headings ($changed pixels)." }
