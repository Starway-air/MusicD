# Real-input acceptance: drives the running window with OS key/mouse events.
#   - Escape pressed three times must close three modal layers, top first.
#   - Dragging the sidebar edge must widen the sidebar and persist the width.
param(
    [string]$Exe = 'D:\Code\Agent\MusicD\target\debug\musicdesk.exe',
    [string]$Size = '900x650',
    [string]$DataDir = 'D:\Code\Agent\MusicD\target\ui-interaction',
    [string]$Out = 'D:\Code\Agent\MusicD\target\ui-interaction\interaction.json'
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
$trace = Join-Path $DataDir 'esc-trace.jsonl'
Remove-Item -LiteralPath $trace -ErrorAction SilentlyContinue
Remove-Item -LiteralPath (Join-Path $DataDir 'layout-bounds.json') -ErrorAction SilentlyContinue
Remove-Item -LiteralPath (Join-Path $DataDir 'settings.json') -ErrorAction SilentlyContinue
Get-Process musicdesk -ErrorAction SilentlyContinue | Stop-Process -Force

$env:MUSICDESK_TEST_DATA_DIR = $DataDir
$env:MUSICDESK_TEST_PAGE = 'overlay-stack'
$env:MUSICDESK_TEST_WINDOW_SIZE = $Size
$env:MUSICDESK_TEST_SIDEBAR_WIDTH = '240'
$env:MUSICDESK_TEST_INTERACTION_LOG = $trace

Add-Type -Namespace Native -Name Input -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
'@

function Send-Escape {
    [Native.Input]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero)
    [Native.Input]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 250
}

function Send-Mouse([uint32]$flags) {
    [Native.Input]::mouse_event($flags, 0, 0, 0, [UIntPtr]::Zero)
}

$app = Start-Process -FilePath $Exe -PassThru
try {
    $boundsPath = Join-Path $DataDir 'layout-bounds.json'
    $deadline = (Get-Date).AddSeconds(20)
    $bounds = $null
    do {
        Start-Sleep -Milliseconds 400
        if (Test-Path -LiteralPath $boundsPath) {
            try { $bounds = Get-Content -LiteralPath $boundsPath -Raw | ConvertFrom-Json } catch {}
        }
    } while (($null -eq $bounds -or $null -eq $bounds.'match-report-dialog') -and -not $app.HasExited -and (Get-Date) -lt $deadline)
    if ($null -eq $bounds) { throw 'App never reported its overlay layout' }
    Start-Sleep -Milliseconds 600

    $app.Refresh()
    if ($app.HasExited) { throw "App exited before input: $($app.ExitCode)" }
    $handle = $app.MainWindowHandle
    if ($handle -eq [IntPtr]::Zero) { throw 'No main window handle' }
    $null = [Native.Input]::SetForegroundWindow($handle)
    Start-Sleep -Milliseconds 400

    # --- three Escape presses, top layer first ---
    Send-Escape
    Send-Escape
    Send-Escape
    Start-Sleep -Milliseconds 300

    $tops = @()
    if (Test-Path -LiteralPath $trace) {
        $tops = @(Get-Content -LiteralPath $trace | Where-Object { $_.Trim() } | ForEach-Object { ($_ | ConvertFrom-Json).top })
    }
    $expected = @('match-picker', 'library-folders', 'none')
    if (($tops -join ',') -ne ($expected -join ',')) {
        throw "Escape order mismatch: got [$($tops -join ',')] expected [$($expected -join ',')]"
    }

    # --- drag the sidebar edge 80 logical pixels to the right ---
    $rect = New-Object Native.Input+RECT
    $null = [Native.Input]::GetWindowRect($handle, [ref]$rect)
    $windowWidth = [double]$bounds.window.width
    if ($windowWidth -le 0) { throw 'Missing window width probe' }
    $scale = ($rect.Right - $rect.Left) / $windowWidth
    $handleBox = $bounds.'sidebar-resize'
    if ($null -eq $handleBox) { throw 'Missing sidebar-resize probe' }
    $startX = [int]($rect.Left + ($handleBox.x + $handleBox.width / 2) * $scale)
    $startY = [int]($rect.Top + ($handleBox.y + $handleBox.height / 2) * $scale)
    $null = [Native.Input]::SetCursorPos($startX, $startY)
    Start-Sleep -Milliseconds 200
    Send-Mouse 0x0002
    Start-Sleep -Milliseconds 150
    foreach ($step in 1..8) {
        $null = [Native.Input]::SetCursorPos($startX + [int](10 * $step * $scale), $startY)
        Start-Sleep -Milliseconds 40
    }
    Send-Mouse 0x0004
    Start-Sleep -Milliseconds 500

    $settingsPath = Join-Path $DataDir 'settings.json'
    $width = $null
    if (Test-Path -LiteralPath $settingsPath) {
        $settings = Get-Content -LiteralPath $settingsPath -Raw | ConvertFrom-Json
        $width = $settings.sidebar_width
    }
    if ($null -eq $width -or [double]$width -lt 280) {
        throw "Sidebar drag did not persist a wider sidebar (sidebar_width=$width)"
    }

    $result = [pscustomobject]@{
        escapeOrder = $tops
        sidebarWidth = [double]$width
        scale = [math]::Round($scale, 3)
        passed = $true
    }
    $result | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Out -Encoding utf8
    Write-Output ($result | ConvertTo-Json -Depth 4 -Compress)
} finally {
    $app.Refresh()
    if (-not $app.HasExited) { Stop-Process -Id $app.Id -Force; $null = $app.WaitForExit(10000) }
    foreach ($name in @('MUSICDESK_TEST_DATA_DIR','MUSICDESK_TEST_PAGE','MUSICDESK_TEST_WINDOW_SIZE','MUSICDESK_TEST_SIDEBAR_WIDTH','MUSICDESK_TEST_INTERACTION_LOG')) {
        Remove-Item -LiteralPath "env:$name" -ErrorAction SilentlyContinue
    }
}
