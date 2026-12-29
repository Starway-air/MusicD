# Exercise the embedded replacement script without running MusicDesk or
# modifying any installation. Each run writes only to its new target folder.
[CmdletBinding()]
param([string]$DebugExecutablePath)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$path = Join-Path $repo 'apps/musicdesk/src/update/install_windows.ps1'
$script = Get-Content -LiteralPath $path -Encoding UTF8 -Raw
$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($script))
$root = (New-Item -ItemType Directory -Path (Join-Path $repo ("target/update-smoke-" + [guid]::NewGuid().ToString('N')))).FullName
Write-Output "Test files: $root"
$source = Join-Path $root 'fixture.rs'
@"
#![windows_subsystem = "windows"]
fn main() {
    let dir = std::env::current_exe().unwrap().parent().unwrap().to_owned();
    let outcome = std::env::var("MUSICDESK_UPDATE_ROLLBACK").unwrap_or_default();
    let status = if cfg!(old) { "old" } else { "new" };
    if cfg!(broken) { std::process::exit(29); }
    std::fs::write(dir.join("opened.txt"), format!("{status}/{outcome}")).unwrap();
}
"@ | Set-Content -LiteralPath $source -Encoding UTF8
foreach ($mode in @('old','new','broken')) {
    & rustc --edition 2024 --cfg $mode -C debuginfo=0 $source -o (Join-Path $root "$mode.exe")
    if ($LASTEXITCODE) { throw "Fixture compilation failed: $mode" }
}
$old = Join-Path $root 'old.exe'
$cases = @(
    @{name='success'; incoming='new'; expected='new/'; exit=0},
    @{name='digest'; incoming='new'; expected='old/1'; exit=1},
    @{name='crash'; incoming='broken'; expected='old/1'; exit=1}
)
foreach ($case in $cases) {
    $dir = (New-Item -ItemType Directory -Path (Join-Path $root $case.name)).FullName
    $marker = Join-Path $dir 'opened.txt'
    $current = Join-Path $dir 'renamed [portable] app.exe'
    $incoming = Join-Path $dir 'download.exe'
    $next = Join-Path $root ($case.incoming + '.exe')
    Copy-Item -LiteralPath $old -Destination $current
    Copy-Item -LiteralPath $next -Destination $incoming
    $start = [Diagnostics.ProcessStartInfo]::new('powershell.exe', "-NoLogo -NoProfile -NonInteractive -EncodedCommand $encoded")
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.EnvironmentVariables['MUSICDESK_REPLACE_PID'] = '2147483647'
    $start.EnvironmentVariables['MUSICDESK_REPLACE_CURRENT'] = $current
    $start.EnvironmentVariables['MUSICDESK_REPLACE_INCOMING'] = $incoming
    $start.EnvironmentVariables['MUSICDESK_REPLACE_SHA256'] = if ($case.name -eq 'digest') { '0' * 64 } else { (Get-FileHash -Algorithm SHA256 -LiteralPath $incoming).Hash }
    $start.EnvironmentVariables['MUSICDESK_REPLACE_KIND'] = 'portable'
    $start.EnvironmentVariables['MUSICDESK_REPLACE_VERSION'] = '2.0.0'
    $process = [Diagnostics.Process]::Start($start)
    if (!$process.WaitForExit(30000)) { throw 'Replacement timed out' }
    $end = (Get-Date).AddSeconds(6)
    while (!(Test-Path -LiteralPath $marker) -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 60 }
    $expected = if ($case.exit) { $old } else { $next }
    $digest = (Get-FileHash -Algorithm SHA256 -LiteralPath $expected).Hash
    $remaining = @(Get-ChildItem -LiteralPath $dir -File | Where-Object { $_.Name -match '\.old(?:\.new)?$' })
    if ($process.ExitCode -ne $case.exit -or !(Test-Path -LiteralPath $marker) -or
        (Get-Content -Raw -LiteralPath $marker) -ne $case.expected -or
        (Get-FileHash -Algorithm SHA256 -LiteralPath $current).Hash -ne $digest -or $remaining.Count) {
        if (Test-Path -LiteralPath "$incoming.log") { Get-Content -LiteralPath "$incoming.log" }
        throw "Update replacement failed: $($case.name) (exit $($process.ExitCode))"
    }
    Write-Output "PASS $($case.name) ($($case.expected))"
}

# Optional app check. Serve only the locally compiled fixture on a loopback
# port. No installation or actual application restart is requested.
if ($DebugExecutablePath) {
    $debugPath = (Resolve-Path -LiteralPath $DebugExecutablePath).Path
    $expectedDebug = (Resolve-Path -LiteralPath (Join-Path $repo 'target/debug/musicdesk.exe')).Path
    if ($debugPath -ne $expectedDebug) { throw 'Expected the workspace debug build' }
    $data = (New-Item -ItemType Directory -Path (Join-Path $root 'profile')).FullName
    $fixture = Join-Path $root 'new.exe'
    $payload = [IO.File]::ReadAllBytes($fixture)
    $sha = (Get-FileHash -LiteralPath $fixture -Algorithm SHA256).Hash
    $manifest = [Text.Encoding]::UTF8.GetBytes((@{
        version='999.0.0-test'; url='fixture.exe'; size=$payload.Length; sha256=$sha; deltas=@()
    } | ConvertTo-Json -Compress))
    $server = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
    $server.Start()
    $app = $null
    try {
        $start = [Diagnostics.ProcessStartInfo]::new($debugPath)
        $start.UseShellExecute = $false
        $start.WindowStyle = 'Hidden'
        $start.EnvironmentVariables['MUSICDESK_TEST_DATA_DIR'] = $data
        $start.EnvironmentVariables['MUSICDESK_TEST_PAGE'] = 'update-transfer'
        $start.EnvironmentVariables['MUSICDESK_TEST_WINDOW_SIZE'] = '820x560'
        $start.EnvironmentVariables['MUSICDESK_TEST_SIDEBAR_WIDTH'] = '320'
        $start.EnvironmentVariables['MUSICDESK_UPDATE_URL'] = "http://127.0.0.1:$($server.LocalEndpoint.Port)/manifest.json"
        $app = [Diagnostics.Process]::Start($start)
        $manifestCount = 0
        $downloads = 0
        $marker = Join-Path $data 'transfer-result.json'
        $end = (Get-Date).AddSeconds(32)
        while (!$app.HasExited -and (Get-Date) -lt $end -and !(Test-Path -LiteralPath $marker)) {
            if (!$server.Pending()) { Start-Sleep -Milliseconds 40; continue }
            $client = $server.AcceptTcpClient()
            try {
                $client.ReceiveTimeout = 2500
                $client.SendTimeout = 2500
                $stream = $client.GetStream()
                $reader = [IO.StreamReader]::new($stream)
                $request = $reader.ReadLine()
                while ($reader.ReadLine()) {}
                if ($request -like 'GET /manifest.json *') {
                    $manifestCount++
                    $bytes = $manifest
                } elseif ($request -like 'GET /fixture.exe *') {
                    $downloads++
                    $bytes = $payload
                } else { throw "Unexpected transfer request $request" }
                $header = "HTTP/1.1 200 OK`r`nContent-Length: $($bytes.Length)`r`nConnection: close`r`n`r`n"
                $stream.Write([Text.Encoding]::ASCII.GetBytes($header))
                if ($request -like 'GET /fixture.exe *' -and $downloads -eq 1) {
                    # Deliver enough data for a progress notification, then wait
                    # for the client to cancel before sending anything else.
                    for ($i = 0; $i -lt 12; $i++) {
                        Start-Sleep -Milliseconds 160
                        $stream.Write($bytes, 4096 * $i, 4096)
                        if ($server.Pending()) { break }
                    }
                } else {
                    $stream.Write($bytes, 0, $bytes.Length)
                }
            } catch [System.IO.IOException] {
                if ($downloads -ne 1) { throw }
            } finally {
                $client.Dispose()
            }
        }
        if (!(Test-Path -LiteralPath $marker)) {
            if (Test-Path -LiteralPath "$data/crash.log") { Get-Content "$data/crash.log" -TotalCount 6 }
            throw "Did not finish the update probe ($manifestCount checks, $downloads transfers)"
        }
        $result = Get-Content -LiteralPath $marker -Raw | ConvertFrom-Json
        if (!$result.passed) { throw "Update UI probe failed: $($result.reason) ($manifestCount checks, $downloads transfers)" }
        $files = @(Get-ChildItem -LiteralPath (Join-Path $data 'updates') -File)
        if (!$result.passed -or $manifestCount -ne 1 -or $downloads -ne 2 -or $files.Count -ne 1 -or
            $files[0].Extension -ne '.exe' -or (Get-FileHash -LiteralPath $files[0].FullName -Algorithm SHA256).Hash -ne $sha) {
            throw 'Expected one checked download and no abandoned partial files'
        }
        Write-Output "PASS cancel at $($result.cancelled_at) bytes and retry ($($result.size) bytes)"
    } finally {
        $server.Stop()
        if ($app -and !$app.HasExited) { Stop-Process -InputObject $app; $null=$app.WaitForExit(5000) }
    }
}
