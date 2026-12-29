# Windows debug fixture. Target only the HWND owned by the child process.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\debug\musicdesk.exe'
$directory = Join-Path $root ("target\sort-menu-" + [Guid]::NewGuid().ToString('N'))
if (-not (Test-Path -LiteralPath $exe)) { throw 'Build the debug musicdesk binary first.' }
if (-not ('MusicDeskSortProbe' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MusicDeskSortProbe {
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);
}
'@
}

function Send-SortMessage([uint32]$message, [int]$key, [int]$position) {
    [uint32]$owner = 0
    $null = [MusicDeskSortProbe]::GetWindowThreadProcessId($window, [ref]$owner)
    if ($app.HasExited -or $owner -ne $app.Id) { throw 'Lost the isolated MusicDesk window.' }
    if (-not [MusicDeskSortProbe]::PostMessage($window, $message, [IntPtr]$key, [IntPtr]$position)) {
        throw 'Failed to post window message.'
    }
}

function Invoke-SortClick([int]$x, [int]$y) {
    $point = [int]($x * $scale) + ([int]($y * $scale) -shl 16)
    Send-SortMessage 0x200 0 $point
    Send-SortMessage 0x201 1 $point
    Send-SortMessage 0x202 0 $point
    Start-Sleep -Milliseconds 350
}

function Assert-SortState([string]$sort, [bool]$descending) {
    $deadline = (Get-Date).AddSeconds(5)
    do {
        $cfg = Get-Content -Raw -Encoding UTF8 -LiteralPath $settings | ConvertFrom-Json
        if ($cfg.library_sort -eq $sort -and $cfg.library_sort_descending -eq $descending) { return }
        Start-Sleep -Milliseconds 100
    } while (-not $app.HasExited -and (Get-Date) -lt $deadline)
    throw "Expected sort=$sort, descending=$descending, got $($cfg.library_sort), $($cfg.library_sort_descending)"
}

$null = New-Item -ItemType Directory -Path $directory
$settings = Join-Path $directory 'settings.json'
$layout = Join-Path $directory 'layout-bounds.json'
$initial = '{"close_to_tray":false,"auto_update":false,"animations_enabled":false,"library_sort":"filename","library_sort_descending":false}'
[IO.File]::WriteAllText($settings, $initial)
$start = New-Object Diagnostics.ProcessStartInfo
$start.FileName = $exe
$start.UseShellExecute = $false
$start.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
$start.EnvironmentVariables['MUSICDESK_TEST_DATA_DIR'] = $directory
$start.EnvironmentVariables['MUSICDESK_TEST_PAGE'] = 'library-list'
$start.EnvironmentVariables['MUSICDESK_TEST_WINDOW_SIZE'] = '820x560'
$start.EnvironmentVariables['MUSICDESK_TEST_SIDEBAR_WIDTH'] = '320'
$start.EnvironmentVariables['MUSICDESK_PROFILE'] = '0'
$app = [Diagnostics.Process]::Start($start)
try {
    $deadline = (Get-Date).AddSeconds(25)
    do {
        Start-Sleep -Milliseconds 150
        $app.Refresh()
        if ($app.HasExited) { throw 'The test process exited before creating its window.' }
        $window = $app.MainWindowHandle
        $bounds = $null
        if (Test-Path -LiteralPath $layout) {
            try { $bounds = Get-Content -Raw -Encoding UTF8 -LiteralPath $layout | ConvertFrom-Json } catch { continue }
        }
    } while (($window -eq [IntPtr]::Zero -or -not $bounds.'library-footer') -and (Get-Date) -lt $deadline)
    if ($window -eq [IntPtr]::Zero -or $bounds.window.width -ne 820 -or $bounds.'library-footer'.width -ne 499) {
        throw 'The 820x560 library fixture with a 320px sidebar is required.'
    }
    $scale = [MusicDeskSortProbe]::GetDpiForWindow($window) / 96.0
    Invoke-SortClick 704 148
    Invoke-SortClick 731 210
    Assert-SortState title $false
    # This second selection fails if choosing the first item left the popup open.
    Invoke-SortClick 704 148
    Invoke-SortClick 731 414
    Assert-SortState title $true
    Invoke-SortClick 704 148
    Send-SortMessage 0x100 27 65537
    Send-SortMessage 0x101 27 -1073676287
    Start-Sleep -Milliseconds 300
    Invoke-SortClick 704 148
    Invoke-SortClick 731 386
    Assert-SortState title $false
    Send-SortMessage 0x10 0 0
    if (-not $app.WaitForExit(10000) -or $app.ExitCode -ne 0) { throw 'Failed to exit cleanly.' }
    Write-Output 'Passed library sort selection, automatic dismissal, descending, Escape and ascending.'
} finally {
    if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(10000) }
    $app.Dispose()
    $parent = [IO.Path]::GetFullPath((Join-Path $root 'target'))
    $resolved = (Resolve-Path -LiteralPath $directory).ProviderPath
    if ([IO.Path]::GetDirectoryName($resolved) -eq $parent -and [IO.Path]::GetFileName($resolved) -match '^sort-menu-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
