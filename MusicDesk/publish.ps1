param(
    [ValidateSet("win-x64", "win-arm64")]
    [string]$RuntimeIdentifier = "win-x64"
)

$ErrorActionPreference = "Stop"
$localSdk = Join-Path $env:LOCALAPPDATA "Programs/dotnet-sdk-10/dotnet.exe"
$dotnetCommand = Get-Command dotnet -ErrorAction SilentlyContinue
$dotnetExe = if (Test-Path $localSdk) { $localSdk } elseif ($dotnetCommand) { $dotnetCommand.Source } else { throw "Install the .NET 10 SDK first." }
$appProject = Join-Path $PSScriptRoot "src/MusicDesk.App/MusicDesk.App.csproj"
$publishDirectory = Join-Path $PSScriptRoot "src/MusicDesk.App/bin/Release/net10.0/$RuntimeIdentifier/publish"
$setupProject = Join-Path $PSScriptRoot "installer/MusicDesk.Setup.wixproj"
$bundleProject = Join-Path $PSScriptRoot "bootstrapper/MusicDesk.Bundle.wixproj"

& $dotnetExe publish $appProject -c Release -r $RuntimeIdentifier --self-contained true `
    -p:PublishSingleFile=true `
    -p:IncludeNativeLibrariesForSelfExtract=true `
    -p:IncludeAllContentForSelfExtract=true
if ($LASTEXITCODE -ne 0) { throw "Application publish failed." }

if ($RuntimeIdentifier -eq "win-x64") {
    & $dotnetExe build $setupProject -c Release -p:Platform=x64
    if ($LASTEXITCODE -ne 0) { throw "MSI build failed." }

    & $dotnetExe build $bundleProject -c Release -p:Platform=x64
    if ($LASTEXITCODE -ne 0) { throw "EXE installer build failed." }
}

Write-Output "Published app: $publishDirectory\MusicDesk.exe"
if ($RuntimeIdentifier -eq "win-x64") {
    Write-Output "MSI installer: $PSScriptRoot\installer\bin\x64\Release\en-us\MusicDesk-Setup.msi"
    Write-Output "EXE installer: $PSScriptRoot\bootstrapper\bin\x64\Release\MusicDesk-Installer.exe"
}
