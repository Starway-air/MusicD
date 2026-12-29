# Pass BaseExe and BaseVersion to generate a patch without using GitHub.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$Generator,
    [Parameter(Mandatory)] [string]$OutputDir,
    [Parameter(Mandatory)] [string]$StageDir,
    [Parameter(Mandatory)] [string]$Tag,
    [Parameter(Mandatory)] [string]$Repository,
    [string]$BaseExe,
    [string]$BaseVersion
)
$ErrorActionPreference = 'Stop'
if ($Tag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$') {
    throw 'Expected a release tag'
}
$version = $Tag.Substring(1).Split('+')[0]
$root = (Resolve-Path -LiteralPath $OutputDir).Path
$generatorPath = (Resolve-Path -LiteralPath $Generator).Path
$target = Get-Item -LiteralPath (Join-Path $root 'musicdesk.exe')
$setup = Get-Item -LiteralPath (Join-Path $root "MusicDesk-$version-windows-x64-setup.exe")
$limit = [Math]::Min($target.Length, $setup.Length)
$targetHash = (Get-FileHash -LiteralPath $target.FullName -Algorithm SHA256).Hash
$baseUrl = "https://github.com/$Repository/releases/download/$([uri]::EscapeDataString($Tag))"

function New-VerifiedDelta([string]$PreviousExe, [string]$FromVersion, [string]$Stage) {
    $name = "MusicDesk-$FromVersion-to-$version-delta.wbd"
    $file = Join-Path $Stage $name
    $raw = & $generatorPath $PreviousExe $target.FullName $file
    if ($LASTEXITCODE -ne 0) { throw 'Patch generation or roundtrip failed' }
    $meta = $raw | ConvertFrom-Json
    if ($meta.size -ne (Get-Item -LiteralPath $file).Length -or
        $meta.sha256 -ne (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -or
        $meta.base_sha256 -ne (Get-FileHash -LiteralPath $PreviousExe -Algorithm SHA256).Hash -or
        $meta.target_sha256 -ne $targetHash) {
        throw 'Patch metadata does not match the release files'
    }
    if ($meta.size -ge $limit) {
        Write-Host "Skipping $name because a full package is smaller"
        return
    }
    Copy-Item -LiteralPath $file -Destination (Join-Path $root $name)
    [ordered]@{
        from_version = $FromVersion
        url = "$baseUrl/$name"
        size = $meta.size
        sha256 = $meta.sha256
        base_sha256 = $meta.base_sha256
        target_sha256 = $meta.target_sha256
    }
}

$tags = @()
if ($BaseExe) {
    $tags = @("v$BaseVersion")
} else {
    try {
        $releases = gh release list --repo $Repository --exclude-drafts --exclude-pre-releases --limit 5 --json tagName
        if ($LASTEXITCODE -ne 0) { throw 'Could not list previous releases' }
        $tags = @($releases | ConvertFrom-Json | ForEach-Object { $_.tagName } |
            Where-Object { $_ -cmatch '^v[0-9]+\.[0-9]+\.[0-9]+$' -and $_ -ne "v$version" } |
            Select-Object -First 3)
    } catch {
        Write-Warning "Using full updates only. $($_.Exception.Message)"
    }
}
$deltas = @()
foreach ($previous in $tags) {
    if ($previous -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$' -or $previous -eq "v$version") {
        throw "Invalid base version $previous"
    }
    $stage = (New-Item -ItemType Directory -Path (Join-Path $StageDir "$previous-$([guid]::NewGuid().ToString('N'))")).FullName
    try {
        if ($BaseExe) {
            $old = (Resolve-Path -LiteralPath $BaseExe).Path
        } else {
            gh release download $previous --repo $Repository --pattern 'musicdesk.exe' --dir $stage
            if ($LASTEXITCODE -ne 0) { throw 'No previous Windows executable' }
            $old = Join-Path $stage 'musicdesk.exe'
        }
        $entry = New-VerifiedDelta $old $previous.Substring(1) $stage
        if ($entry) { $deltas += $entry }
    } catch {
        if ($BaseExe) { throw }
        Write-Warning "Skipping patch from $previous. $($_.Exception.Message)"
    }
}
ConvertTo-Json -InputObject @($deltas) -Depth 4 | Set-Content -Encoding utf8NoBOM -LiteralPath (Join-Path $root 'deltas-windows-x64.json')
Write-Host "Generated $($deltas.Count) verified patch(es)"
