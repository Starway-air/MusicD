[CmdletBinding()]
param(
    [string]$Version = '',
    [string]$BinaryPath = '',
    [string]$OutputDir = '',
    [switch]$SkipInstaller,
    [string]$IsccPath = ''
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

if ([string]::IsNullOrWhiteSpace($Version)) {
    $cargoToml = Get-Content -LiteralPath (Join-Path $repoRoot 'Cargo.toml') -Raw -Encoding UTF8
    if ($cargoToml -match '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    }
    else {
        throw 'Unable to determine version from Cargo.toml; pass -Version explicitly.'
    }
}
$Version = $Version.Trim().TrimStart('v')

if ([string]::IsNullOrWhiteSpace($BinaryPath)) {
    $candidates = @(
        (Join-Path $repoRoot 'target\x86_64-pc-windows-msvc\release\musicdesk.exe'),
        (Join-Path $repoRoot 'target\release\musicdesk.exe')
    )
    $BinaryPath = $candidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if (-not $BinaryPath) {
        throw "Release executable not found. Checked: $($candidates -join ', ')"
    }
}
$resolvedBinary = (Resolve-Path -LiteralPath $BinaryPath).Path

if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $repoRoot 'dist'
}
New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
$resolvedOutput = (Resolve-Path -LiteralPath $OutputDir).Path

function Write-Utf8NoBom {
    param([string]$Path, [string]$Content)
    [System.IO.File]::WriteAllText($Path, $Content, [System.Text.UTF8Encoding]::new($false))
}

function Find-Iscc {
    param([string]$Preferred)
    if (-not [string]::IsNullOrWhiteSpace($Preferred)) {
        if (-not (Test-Path -LiteralPath $Preferred)) {
            throw "Specified ISCC.exe not found: $Preferred"
        }
        return (Resolve-Path -LiteralPath $Preferred).Path
    }
    $cmd = Get-Command 'ISCC.exe' -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $candidates = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    )
    foreach ($candidate in $candidates) {
        if (-not [string]::IsNullOrWhiteSpace($candidate) -and (Test-Path -LiteralPath $candidate)) {
            return $candidate
        }
    }
    return $null
}

# 1. Standalone portable executable & sidecar SHA-256 (required by update.rs)
$portableExe = Join-Path $resolvedOutput 'musicdesk.exe'
if ($resolvedBinary -ne $portableExe) {
    Copy-Item -LiteralPath $resolvedBinary -Destination $portableExe -Force
}
$exeSha = (Get-FileHash -LiteralPath $portableExe -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Utf8NoBom -Path (Join-Path $resolvedOutput 'musicdesk.exe.sha256') -Content "$exeSha  musicdesk.exe`n"

# 2. Portable ZIP archive
$stagingRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("musicdesk-win-pkg-" + [guid]::NewGuid().ToString('N'))
try {
    $bundleDir = Join-Path $stagingRoot 'MusicDesk'
    New-Item -ItemType Directory -Path $bundleDir -Force | Out-Null
    Copy-Item -LiteralPath $resolvedBinary -Destination (Join-Path $bundleDir 'musicdesk.exe') -Force
    foreach ($doc in @('README.md', 'LICENSE')) {
        $docPath = Join-Path $repoRoot $doc
        if (Test-Path -LiteralPath $docPath) {
            Copy-Item -LiteralPath $docPath -Destination (Join-Path $bundleDir $doc) -Force
        }
    }
    $licensesDir = Join-Path $repoRoot 'licenses'
    if (Test-Path -LiteralPath $licensesDir) {
        Copy-Item -LiteralPath $licensesDir -Destination (Join-Path $bundleDir 'licenses') -Recurse -Force
    }
    $portableZip = Join-Path $resolvedOutput "MusicDesk-$Version-windows-x64-portable.zip"
    if (Test-Path -LiteralPath $portableZip) {
        Remove-Item -LiteralPath $portableZip -Force
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [System.IO.Compression.ZipFile]::CreateFromDirectory(
        $stagingRoot,
        $portableZip,
        [System.IO.Compression.CompressionLevel]::Optimal,
        $false
    )
}
finally {
    if (Test-Path -LiteralPath $stagingRoot) {
        Remove-Item -LiteralPath $stagingRoot -Recurse -Force
    }
}

# 3. Inno Setup installer (.exe)
$installerBase = "MusicDesk-$Version-windows-x64-setup"
$installerPath = $null
if (-not $SkipInstaller) {
    $iscc = Find-Iscc -Preferred $IsccPath
    if (-not $iscc) {
        throw 'Inno Setup 6 (ISCC.exe) was not found. Install Inno Setup 6 or pass -SkipInstaller.'
    }
    $issPath = Join-Path $PSScriptRoot 'musicdesk.iss'
    & $iscc `
        "/DAppVersion=$Version" `
        "/DSourceExe=$resolvedBinary" `
        "/DRepoRoot=$repoRoot" `
        "/DOutputDir=$resolvedOutput" `
        "/DOutputBaseFilename=$installerBase" `
        $issPath
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC.exe failed with exit code $LASTEXITCODE"
    }
    $installerPath = Join-Path $resolvedOutput "$installerBase.exe"
    if (-not (Test-Path -LiteralPath $installerPath)) {
        throw "Expected installer was not created: $installerPath"
    }
}

Write-Output "Windows packaging complete in $resolvedOutput"
Get-ChildItem -LiteralPath $resolvedOutput -File |
    Where-Object { $_.Name -in @('musicdesk.exe', 'musicdesk.exe.sha256', "MusicDesk-$Version-windows-x64-portable.zip", "$installerBase.exe") } |
    ForEach-Object {
        $hash = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        Write-Output ("  {0} ({1} bytes) sha256={2}" -f $_.Name, $_.Length, $hash)
    }
