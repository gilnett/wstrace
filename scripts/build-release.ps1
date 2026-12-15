<#
.SYNOPSIS
    Builds and packages wstrace release zip archives locally in a clean dist/ folder.
.DESCRIPTION
    1. Reads version from Cargo.toml.
    2. Builds release binary (cargo build --release).
    3. Packages wstrace.exe, README.md, and LICENSE into dist/wstrace-v<version>-windows-x86_64.zip.
    4. Computes SHA-256 hash and outputs it for Scoop/Winget manifest updating.
#>

[CmdletBinding()]
param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [switch]$UpdateManifests
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

# 1. Read Version
$cargoToml = Get-Content (Join-Path $Root "Cargo.toml") -Raw
if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $version = $matches[1]
} else {
    throw "Could not determine version from Cargo.toml"
}

$archName = if ($Target -match 'aarch64') { "aarch64" } else { "x86_64" }
$scoopArchKey = if ($archName -eq "aarch64") { "arm64" } else { "64bit" }
$wingetArchKey = if ($archName -eq "aarch64") { "arm64" } else { "x64" }

Write-Host "==> Packaging wstrace v$version for target $Target ($archName)..." -ForegroundColor Cyan

# 2. Compile Release
Write-Host "--> Compiling release binary..." -ForegroundColor White
cargo build --release --target $Target

$binPath = Join-Path $Root "target\$Target\release\wstrace.exe"
if (-not (Test-Path $binPath)) {
    throw "Binary not found at $binPath"
}

# 3. Create dist directory
$distDir = Join-Path $Root "dist"
if (Test-Path $distDir) {
    Remove-Item -Path $distDir -Recurse -Force
}
New-Item -ItemType Directory -Path $distDir -Force | Out-Null

$zipName = "wstrace-v$version-windows-$archName.zip"
$zipPath = Join-Path $distDir $zipName
$stagingDir = Join-Path $distDir "staging"
New-Item -ItemType Directory -Path $stagingDir -Force | Out-Null

Copy-Item $binPath (Join-Path $stagingDir "wstrace.exe")
Copy-Item (Join-Path $Root "README.md") (Join-Path $stagingDir "README.md")
Copy-Item (Join-Path $Root "LICENSE") (Join-Path $stagingDir "LICENSE")

Compress-Archive -Path "$stagingDir\*" -DestinationPath $zipPath -Force
Remove-Item -Path $stagingDir -Recurse -Force

# 4. Compute Hash
$hash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLower()

if ($UpdateManifests) {
    Write-Host "--> Synchronizing packaging manifests with SHA-256 hash ($archName)..." -ForegroundColor White
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    $releaseUrl = "https://github.com/gilnett/wstrace/releases/download/v$version/$zipName"
    $scoopPath = Join-Path $Root "packaging\scoop\wstrace.json"
    if (Test-Path $scoopPath) {
        $scoopJson = Get-Content $scoopPath -Raw | ConvertFrom-Json
        $scoopJson.version = $version
        $scoopJson.architecture.$scoopArchKey.hash = $hash
        $scoopJson.architecture.$scoopArchKey.url = $releaseUrl
        [System.IO.File]::WriteAllText($scoopPath, (($scoopJson | ConvertTo-Json -Depth 5) + "`n"), $utf8NoBom)
    }

    $wingetDir = Join-Path $Root "packaging\winget"
    if (Test-Path $wingetDir) {
        $wingetFiles = Get-ChildItem -Path $wingetDir -Filter "*.yaml" -File
        foreach ($wf in $wingetFiles) {
            $wingetRaw = Get-Content $wf.FullName -Raw
            $wingetRaw = $wingetRaw -replace '(?m)^PackageVersion:\s*\S+', "PackageVersion: $version"
            if ($wingetRaw -match '(?m)^ManifestType:\s*installer\b') {
                $archPattern = "(?s)(- Architecture:\s*$wingetArchKey\b.*?)(?=\r?\n\s*- Architecture:|\z)"
                $wingetRaw = [regex]::Replace($wingetRaw, $archPattern, [System.Text.RegularExpressions.MatchEvaluator] {
                    param($m)
                    $block = $m.Groups[1].Value
                    $block = $block -replace '(?m)^(\s*InstallerUrl:\s*)\S+', "`${1}$releaseUrl"
                    $block = $block -replace '(?m)^(\s*InstallerSha256:\s*)\S+', "`${1}$hash"
                    return $block
                })
            }
            [System.IO.File]::WriteAllText($wf.FullName, $wingetRaw, $utf8NoBom)
        }
    }
}

Write-Host "`n========================================================" -ForegroundColor Green
Write-Host " RELEASE ARTIFACT CREATED" -ForegroundColor Green
Write-Host "========================================================" -ForegroundColor Green
Write-Host " Archive : dist\$zipName" -ForegroundColor White
Write-Host " SHA-256 : $hash" -ForegroundColor Yellow
Write-Host "========================================================" -ForegroundColor Green
