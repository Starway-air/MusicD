# Embedded in the updater. All file paths arrive as data, never as script text.
$ErrorActionPreference = 'Stop'
$current = $env:MUSICDESK_REPLACE_CURRENT
$incoming = $env:MUSICDESK_REPLACE_INCOMING
$expected = $env:MUSICDESK_REPLACE_SHA256
$kind = $env:MUSICDESK_REPLACE_KIND
$version = $env:MUSICDESK_REPLACE_VERSION
$parentId = [int]$env:MUSICDESK_REPLACE_PID
$folder = [IO.Path]::GetDirectoryName($current)
$backup = $current + '.' + [Guid]::NewGuid().ToString('N') + '.old'
$staged = $backup + '.new'
$env:MUSICDESK_REPLACE_CURRENT = $env:MUSICDESK_REPLACE_INCOMING = $null
$env:MUSICDESK_REPLACE_PID = $env:MUSICDESK_REPLACE_KIND = $null
$env:MUSICDESK_REPLACE_SHA256 = $env:MUSICDESK_REPLACE_VERSION = $null
$env:MUSICDESK_UPDATE_ROLLBACK = $null
$moved = $false
$installed = $false

function Move-WithRetry($source, $destination) {
    for ($attempt = 0; $attempt -lt 30; $attempt++) {
        try {
            [IO.File]::Move($source, $destination)
            return
        } catch {
            if ($attempt -eq 29) { throw }
            Start-Sleep -Milliseconds 150
        }
    }
}

function Assert-ExpectedFile($path) {
    # Do not depend on the caller's PSModulePath or Get-FileHash availability.
    $hash = [Security.Cryptography.SHA256]::Create()
    $stream = $null
    try {
        $stream = [IO.File]::OpenRead($path)
        $actual = [BitConverter]::ToString($hash.ComputeHash($stream)).Replace('-', '')
        if (!$expected -or $actual -ne $expected) {
            throw 'Update file SHA-256 mismatch'
        }
    } finally {
        if ($stream) { $stream.Dispose() }
        $hash.Dispose()
    }
}

try {
    $parent = Get-Process -Id $parentId -ErrorAction SilentlyContinue
    if ($parent -and !$parent.WaitForExit(30000)) { throw 'MusicDesk is still running' }
    if ($kind -eq 'setup') {
        Assert-ExpectedFile $incoming
        $proc = Start-Process -FilePath $incoming -ArgumentList @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CLOSEAPPLICATIONS', '/UPDATE=1') -Wait -PassThru
        if ($proc.ExitCode -ne 0) { throw "Installer exited with code $($proc.ExitCode)" }
    } else {
        # A portable executable may be on a different volume from the download.
        [IO.File]::Copy($incoming, $staged, $false)
        Assert-ExpectedFile $staged
        Move-WithRetry $current $backup
        $moved = $true
        Move-WithRetry $staged $current
        $installed = $true
        $newApp = Start-Process -FilePath $current -WorkingDirectory $folder -PassThru
        # Keep the backup until the new process survives initial startup. A
        # normal quick close (exit 0) is not a failed installation.
        if ($newApp.WaitForExit(2500) -and $newApp.ExitCode -ne 0) {
            throw "MusicDesk exited during startup ($($newApp.ExitCode))"
        }
        if ($kind -eq 'installed-delta' -and $version) {
            # Only update the current user's matching Inno installation.
            $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{7B6E3D2F-5A4C-4F18-9E13-8C7D6B5A4E10}_is1'
            try {
                $location = (Get-ItemProperty -LiteralPath $key).InstallLocation
                if ($location -and [IO.Path]::GetFullPath($location).TrimEnd('\') -eq $folder.TrimEnd('\')) {
                    Set-ItemProperty -LiteralPath $key -Name DisplayVersion -Value $version
                }
            } catch {}
        }
        try { [IO.File]::Delete($backup) } catch {}
    }
    try { [IO.File]::Delete($incoming) } catch {}
} catch {
    try { [IO.File]::AppendAllText("$incoming.log", "$($_.Exception.Message)"+[Environment]::NewLine) } catch {}
    if ($installed) { [IO.File]::Delete($current) }
    if ($moved) { Move-WithRetry $backup $current }
    if ([IO.File]::Exists($current) -and (!$parent -or $parent.HasExited)) {
        $env:MUSICDESK_UPDATE_ROLLBACK = '1'
        Start-Process -FilePath $current -WorkingDirectory $folder
    }
    exit 1
} finally {
    if ([IO.File]::Exists($staged)) { [IO.File]::Delete($staged) }
}
