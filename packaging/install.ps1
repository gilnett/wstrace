#Requires -Version 5.1
<#
.SYNOPSIS
    install.ps1 - Automated local installer for wstrace on Windows
.DESCRIPTION
    Installs wstrace.exe to the user binary directory ($HOME\.local\bin)
    and persists the directory in the User PATH environment variable.
#>
[CmdletBinding()]
param(
    [string]$SourceExe = "",
    [string]$InstallDir = "$HOME\.local\bin"
)

$ErrorActionPreference = "Stop"

Write-Host "[INFO] Starting wstrace installation..." -ForegroundColor Cyan

$candidates = @()
if ($SourceExe) {
    $candidates += $SourceExe
} elseif ($PSScriptRoot) {
    # Only probe sibling local build outputs when executed from a local clone on disk.
    # Zero-clone invocations (irm ... | iex) have an empty $PSScriptRoot and must never
    # search drive-root (\target\...) or untrusted CWD-relative paths.
    $candidates += @(
        (Join-Path $PSScriptRoot "..\target\release\wstrace.exe"),
        (Join-Path $PSScriptRoot "target\release\wstrace.exe"),
        (Join-Path $PSScriptRoot "..\target\debug\wstrace.exe"),
        (Join-Path $PSScriptRoot "target\debug\wstrace.exe")
    )
}

$found = $null
foreach ($c in $candidates) {
    if ($c -and (Test-Path $c)) {
        $found = (Resolve-Path $c).Path
        break
    }
}

$tempCleanupDir = $null

if (-not $found) {
    Write-Host "[INFO] Local binary not found. Fetching latest release from GitHub..." -ForegroundColor Cyan
    $repo = "gilnett/wstrace"
    $releasesApiUrl = "https://api.github.com/repos/$repo/releases/latest"
    $tempCleanupDir = Join-Path ([System.IO.Path]::GetTempPath()) "wstrace_install_$([System.Guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory -Path $tempCleanupDir -Force | Out-Null
    $zipPath = Join-Path $tempCleanupDir "wstrace.zip"

    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        Write-Host "       Querying GitHub releases for $repo..." -ForegroundColor Gray
        $release = Invoke-RestMethod -Uri $releasesApiUrl -Headers @{ "User-Agent" = "wstrace-installer" } -ErrorAction Stop
        
        $isArm64 = ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") -or ($env:PROCESSOR_ARCHITEW6432 -eq "ARM64")
        $archName = if ($isArm64) { "aarch64" } else { "x86_64" }
        $expectedFileName = "wstrace-$($release.tag_name)-windows-$archName.zip"

        $asset = $release.assets | Where-Object { $_.name -eq $expectedFileName } | Select-Object -First 1
        if (-not $asset) {
            $asset = $release.assets | Where-Object { $_.name -like "*windows-$archName.zip" } | Select-Object -First 1
        }
        if (-not $asset) {
            $downloadUrl = "https://github.com/$repo/releases/latest/download/$expectedFileName"
            $assetName = $expectedFileName
        } else {
            $downloadUrl = $asset.browser_download_url
            $assetName = $asset.name
        }

        Write-Host "       Downloading release artifact ($archName): $downloadUrl..." -ForegroundColor Gray
        Invoke-WebRequest -Uri $downloadUrl -OutFile $zipPath -ErrorAction Stop

        # Verify SHA-256 checksum against published SHA256SUMS.txt
        $checksumAsset = $release.assets | Where-Object { $_.name -eq "SHA256SUMS.txt" } | Select-Object -First 1
        if (-not $checksumAsset) {
            throw "Release $($release.tag_name) is missing SHA256SUMS.txt; refusing unverified installation."
        }
        $checksumPath = Join-Path $tempCleanupDir "SHA256SUMS.txt"
        Invoke-WebRequest -Uri $checksumAsset.browser_download_url -OutFile $checksumPath -ErrorAction Stop
        $checksumLine = Get-Content -Path $checksumPath | Where-Object { $_ -match ("\b" + [regex]::Escape($assetName) + "\s*$") } | Select-Object -First 1
        if (-not $checksumLine) {
            throw "SHA256SUMS.txt does not contain an entry for '$assetName'."
        }
        $expectedHash = ($checksumLine.Trim() -split '\s+')[0].ToLower()
        $actualHash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLower()
        if ($actualHash -ne $expectedHash) {
            throw "SHA-256 verification failed for '$assetName' (expected $expectedHash, got $actualHash)."
        }
        Write-Host "       SHA-256 verified ($($actualHash.Substring(0, 12))...)." -ForegroundColor Green

        $extractDir = Join-Path $tempCleanupDir "extracted"
        Expand-Archive -Path $zipPath -DestinationPath $extractDir -Force
        
        $extractedExe = Get-ChildItem -Path $extractDir -Recurse -Filter "wstrace.exe" | Select-Object -First 1
        if (-not $extractedExe) {
            throw "wstrace.exe not found inside the downloaded archive."
        }
        $found = $extractedExe.FullName
    } catch {
        Write-Host "[ERROR] Failed to download wstrace from GitHub releases: $_" -ForegroundColor Red
        Write-Host "        You can compile from source: 'cargo build --release'" -ForegroundColor Yellow
        if ($tempCleanupDir -and (Test-Path $tempCleanupDir)) {
            Remove-Item -Path $tempCleanupDir -Recurse -Force -ErrorAction SilentlyContinue
        }
        exit 1
    }
}

$SourceExe = $found

# 1. Create target installation directory if missing
if (-not (Test-Path $InstallDir)) {
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    Write-Host "[OK] Created directory: $InstallDir" -ForegroundColor Green
}

# 2. Copy binary
$targetPath = Join-Path $InstallDir "wstrace.exe"
Copy-Item -Path $SourceExe -Destination $targetPath -Force
Write-Host "[OK] Binary installed to: $targetPath" -ForegroundColor Green

# Clean up temp files if created
if ($tempCleanupDir -and (Test-Path $tempCleanupDir)) {
    Remove-Item -Path $tempCleanupDir -Recurse -Force -ErrorAction SilentlyContinue
}

# 3. Persist User PATH environment variable
$pathsToAdd = @($InstallDir)
$cargoBin = "$HOME\.cargo\bin"
if (Test-Path $cargoBin) {
    $pathsToAdd += $cargoBin
}

$userPath = [Environment]::GetEnvironmentVariable("Path", [EnvironmentVariableTarget]::User)
if (-not $userPath) { $userPath = "" }
$userPathSegments = $userPath -split ';'

foreach ($p in $pathsToAdd) {
    if ($userPathSegments -notcontains $p) {
        $userPath = if ($userPath) { "$userPath;$p" } else { $p }
        [Environment]::SetEnvironmentVariable("Path", $userPath, [EnvironmentVariableTarget]::User)
        $env:Path = "$env:Path;$p"
        Write-Host "[OK] Added $p to User PATH." -ForegroundColor Green
    } else {
        Write-Host "[OK] $p is already present in User PATH." -ForegroundColor Gray
    }
}

# 4. Verification test
$ver = & "$targetPath" --version
Write-Host "[OK] Verification complete: $ver is ready to use." -ForegroundColor Cyan
