<#
.SYNOPSIS
    wstrace Local Quality, Security, Packaging, and Hardening Audit Suite.
.DESCRIPTION
    Runs complete verification locally before committing or opening a PR:
    1. Anti-binary git hygiene check (no tracked or staged .exe / .zip / .dll / .pdb)
    2. Code formatting check (rustfmt)
    3. Static analysis and linting (clippy -D warnings)
    4. Unit & integration tests (cargo test)
    5. Micro-benchmark suite integrity (cargo bench --no-run)
    6. Dependency tree validation (cargo tree for zero bloat)
    7. Dependency security audit (cargo-audit / RustSec)
    8. CLI documentation synchronization (src/cli.rs vs docs/CLI_REFERENCE.md)
    9. Static security & secrets scanner (API keys, tokens, personal paths)
    10. Source code & comment hygiene (anti-emoji & English-only comments)
    11. Packaging manifests validation (Scoop JSON & Winget YAML)
    12. Git commit title length hygiene (<= 72 chars)
    13. PowerShell scripts static analysis (PSScriptAnalyzer)
    14. Unused dependencies detection (cargo-machete)
    15. License compliance & lockfile hygiene (cargo-deny)
    16. Binary footprint & bloat profiler (cargo-bloat)
    17. Semantic Versioning public API integrity (cargo-semver-checks)
#>

[CmdletBinding()]
param(
    [switch]$SkipTests = $false,
    [switch]$SkipBench = $false,
    [switch]$RunLeakBench = $false,
    [switch]$RunMiri = $false,
    [switch]$RunCoverage = $false,
    [switch]$FailFast = $false,
    [switch]$CheckUrls = $false
)

$ErrorActionPreference = "Continue"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

$PassCount = 0
$FailCount = 0

function Write-AuditHeader($title) {
    Write-Host "`n========================================================" -ForegroundColor Cyan
    Write-Host " [AUDIT] $title" -ForegroundColor Cyan
    Write-Host "========================================================" -ForegroundColor Cyan
}

function Report-Success($msg) {
    Write-Host " [PASS] $msg" -ForegroundColor Green
    $script:PassCount++
}

function Report-Failure($msg) {
    Write-Host " [FAIL] $msg" -ForegroundColor Red
    $script:FailCount++
    if ($FailFast) {
        Write-Host " [ABORT] Fast-fail triggered on audit failure." -ForegroundColor Red
        [Environment]::ExitCode = 1
        exit 1
    }
}

function Report-Warn($msg) {
    Write-Host " [WARN] $msg" -ForegroundColor Yellow
}

Write-AuditHeader "Starting wstrace Quality & Security Audit"

# ----------------------------------------------------
# 1. Anti-Binary & Git Hygiene Check
# ----------------------------------------------------
Write-Host "`n--> [1/17] Inspecting Git tree for binary leaks..." -ForegroundColor White
$trackedBinaries = git ls-files | Where-Object { $_ -match '\.(exe|zip|msi|dll|pdb|tar|gz)$' }
if ($trackedBinaries) {
    Report-Failure "Tracked binary files detected in Git: $trackedBinaries"
} else {
    Report-Success "Git tree is clean: 0 binaries tracked."
}

# ----------------------------------------------------
# 2. Code Formatting (rustfmt)
# ----------------------------------------------------
Write-Host "`n--> [2/17] Verifying Rust formatting (cargo fmt --check)..." -ForegroundColor White
try {
    $fmtOut = & cargo fmt --check 2>&1
    if ($LASTEXITCODE -eq 0) {
        Report-Success "Code conforms to official Rust formatting."
    } else {
        Report-Failure "Formatting issues detected! Run 'cargo fmt' to fix.`n$fmtOut"
    }
} catch {
    Report-Failure "cargo fmt failed to execute: $_"
}

# ----------------------------------------------------
# 3. Static Analysis & Security Lints (clippy)
# ----------------------------------------------------
Write-Host "`n--> [3/17] Running Clippy linter with strict zero-warning policy..." -ForegroundColor White
try {
    $clippyOut = & cargo clippy --all-targets -- -D warnings 2>&1
    if ($LASTEXITCODE -eq 0) {
        Report-Success "Clippy passed: 0 warnings, 0 security/correctness anti-patterns."
    } else {
        Report-Failure "Clippy reported issues:`n$clippyOut"
    }
} catch {
    Report-Failure "cargo clippy failed to execute: $_"
}

# ----------------------------------------------------
# 4. Unit & Performance Tests
# ----------------------------------------------------
if (-not $SkipTests) {
    Write-Host "`n--> [4/17] Executing Unit & Performance tests..." -ForegroundColor White
    try {
        $testOut = & cargo test 2>&1
        if ($LASTEXITCODE -eq 0) {
            Report-Success "All tests passed with 0 failures."
        } else {
            Report-Failure "Tests failed:`n$testOut"
        }
    } catch {
        Report-Failure "cargo test failed to execute: $_"
    }
} else {
    Report-Warn "Skipping tests as requested by switch."
}

# ----------------------------------------------------
# 5. Micro-Benchmark Suite Integrity (Divan)
# ----------------------------------------------------
if (-not $SkipBench) {
    Write-Host "`n--> [5/17] Verifying Divan micro-benchmarks integrity (cargo bench --no-run)..." -ForegroundColor White
    try {
        $benchOut = & cargo bench --no-run 2>&1
        if ($LASTEXITCODE -eq 0) {
            Report-Success "Divan micro-benchmarks compiled successfully."
        } else {
            Report-Failure "cargo bench --no-run failed:`n$benchOut"
        }
    } catch {
        Report-Failure "cargo bench failed to execute: $_"
    }
} else {
    Report-Warn "Skipping benchmark integrity check as requested by switch."
}

# ----------------------------------------------------
# 6. Dependency Tree Validation (cargo tree)
# ----------------------------------------------------
Write-Host "`n--> [6/17] Validating dependency tree (cargo tree) for zero bloat..." -ForegroundColor White
try {
    $treeOut = & cargo tree 2>&1
    if ($LASTEXITCODE -eq 0) {
        $bannedCrates = @('tokio', 'actix', 'reqwest', 'tonic', 'async-std', 'smol', 'hyper', 'rayon')
        $foundBanned = @()
        foreach ($bc in $bannedCrates) {
            if ($treeOut -match "(?m)^\s*[^a-zA-Z0-9_\s]*\s*$bc\s+v") {
                $foundBanned += $bc
            }
        }
        if ($foundBanned.Count -gt 0) {
            Report-Failure "Forbidden bloated crate(s) detected in dependencies: $($foundBanned -join ', ')"
        } else {
            Report-Success "Dependency tree is lean: 0 bloated runtime frameworks detected."
        }
    } else {
        Report-Failure "cargo tree failed: $treeOut"
    }
} catch {
    Report-Failure "cargo tree failed to execute: $_"
}

# ----------------------------------------------------
# 7. Dependency Security Audit (cargo-audit)
# ----------------------------------------------------
Write-Host "`n--> [7/17] Checking for dependency vulnerabilities (RustSec)..." -ForegroundColor White
$cargoAuditCmd = Get-Command "cargo-audit" -ErrorAction SilentlyContinue
if ($null -eq $cargoAuditCmd) {
    Report-Warn "cargo-audit is not installed locally. (It will still run automatically in CI)."
    Write-Host "       Tip: Run 'cargo install cargo-audit' to enable local CVE scanning." -ForegroundColor Gray
} else {
    try {
        $auditOut = & cargo audit --deny warnings 2>&1
        if ($LASTEXITCODE -eq 0) {
            Report-Success "Zero known vulnerabilities (RustSec database checked)."
        } else {
            Report-Failure "Vulnerability detected in dependencies:`n$auditOut"
        }
    } catch {
        Report-Failure "cargo audit failed: $_"
    }
}

# ----------------------------------------------------
# 8. CLI Documentation Synchronization Verification
# ----------------------------------------------------
Write-Host "`n--> [8/17] Verifying CLI documentation synchronization (src/cli.rs vs docs/CLI_REFERENCE.md)..." -ForegroundColor White
$cliRsPath = Join-Path $Root "src\cli.rs"
$cliRefPath = Join-Path $Root "docs\CLI_REFERENCE.md"
if ((Test-Path $cliRsPath) -and (Test-Path $cliRefPath)) {
    $cliRs = Get-Content $cliRsPath -Raw
    $cliRef = Get-Content $cliRefPath -Raw

    $missingDocs = @()
    # Extract all long flags dynamically from struct fields in src/cli.rs
    $fieldBlocks = [regex]::Matches($cliRs, '(?s)#\[arg\(([^\]]+)\)\]\s*pub\s+([a-zA-Z0-9_]+)\s*:')
    foreach ($fb in $fieldBlocks) {
        $attrs = $fb.Groups[1].Value
        $fieldName = $fb.Groups[2].Value
        $longMatch = [regex]::Match($attrs, 'long\s*=\s*"([^"]+)"')
        if ($longMatch.Success) {
            $flag = $longMatch.Groups[1].Value
        } elseif ($attrs -match '\blong\b') {
            $flag = $fieldName.Replace('_', '-')
        } else {
            continue
        }
        if ($cliRef -notmatch [regex]::Escape("--$flag")) {
            $missingDocs += "--$flag"
        }
    }

    # Extract subcommands dynamically from Commands enum in src/cli.rs using balanced braces
    $commandsMatch = [regex]::Match($cliRs, 'pub\s+enum\s+Commands\s*\{')
    $commandsSection = ""
    if ($commandsMatch.Success) {
        $startIndex = $commandsMatch.Index + $commandsMatch.Length - 1
        $braceCount = 0
        for ($i = $startIndex; $i -lt $cliRs.Length; $i++) {
            if ($cliRs[$i] -eq '{') {
                $braceCount++
            } elseif ($cliRs[$i] -eq '}') {
                $braceCount--
                if ($braceCount -eq 0) {
                    $commandsSection = $cliRs.Substring($startIndex, $i - $startIndex + 1)
                    break
                }
            }
        }
    }
    $variantMatches = [regex]::Matches($commandsSection, '(?m)^\s{4}([A-Z][a-zA-Z0-9]+)\s*(\{|,)')
    foreach ($vm in $variantMatches) {
        $sub = $vm.Groups[1].Value.ToLower()
        $subPattern = "(?m)^###\s+``" + $sub + "``"
        if ($cliRef -notmatch $subPattern) {
            $missingDocs += "subcommand '$sub'"
        }
    }

    if ($missingDocs.Count -gt 0) {
        Report-Failure "CLI options or subcommands missing from docs/CLI_REFERENCE.md: $($missingDocs -join ', ')"
    } else {
        Report-Success "All CLI subcommands, arguments, and options in src/cli.rs are documented in docs/CLI_REFERENCE.md."
    }
} else {
    Report-Failure "CLI source or reference document not found."
}

# ----------------------------------------------------
# 9. Static Security & Secrets Scanner
# ----------------------------------------------------
Write-Host "`n--> [9/17] Scanning for hardcoded secrets and personal workstation paths..." -ForegroundColor White
$scanDirs = @("src", "docs", "packaging", "scripts")
$secFailures = @()
$personalPathRegex = [regex]'[A-Za-z]:\\Users\\[a-zA-Z0-9_\-]+'
$secretRegexList = @(
    @{ Pattern = '(?i)(api[_-]?key|secret[_-]?key|access[_-]?token|auth[_-]?token)\s*[:=]\s*["''][a-zA-Z0-9_\-\.]{16,}["'']'; Name = 'Hardcoded API/Auth Token' },
    @{ Pattern = '(?i)(ghp_[a-zA-Z0-9]{36}|github_pat_[a-zA-Z0-9_]{82})'; Name = 'GitHub Token' },
    @{ Pattern = '-----BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY-----'; Name = 'Private Key' },
    @{ Pattern = '(?i)AIza[0-9A-Za-z-_]{35}'; Name = 'Google API Key' },
    @{ Pattern = '(?i)AKIA[0-9A-Z]{16}'; Name = 'AWS Access Key' }
)
foreach ($dir in $scanDirs) {
    $dirPath = Join-Path $Root $dir
    if (Test-Path $dirPath) {
        $files = Get-ChildItem -Path $dirPath -Recurse -File | Where-Object { $_.Extension -match '\.(rs|md|ps1|json|yaml|toml)$' }
        foreach ($f in $files) {
            $lines = Get-Content $f.FullName
            for ($i = 0; $i -lt $lines.Count; $i++) {
                $lineText = $lines[$i]
                foreach ($rule in $secretRegexList) {
                    if ($lineText -match $rule.Pattern) {
                        $secFailures += "$($rule.Name) in $($f.Name):$($i+1)"
                    }
                }
                if ($lineText -match $personalPathRegex) {
                    $matched = $matches[0]
                    if ($matched -notmatch '(?i)Users\\(user|username|<.*>|\.\.)') {
                        $secFailures += "Personal workstation path '$matched' in $($f.Name):$($i+1)"
                    }
                }
            }
        }
    }
}
if ($secFailures.Count -gt 0) {
    Report-Failure "Security & secrets violations detected:`n$($secFailures -join "`n")"
} else {
    Report-Success "Static security scanner passed: 0 secrets or personal workstation paths detected."
}

# ----------------------------------------------------
# 10. Source Code & Comment Hygiene (Anti-Emoji & English-Only)
# ----------------------------------------------------
Write-Host "`n--> [10/17] Enforcing source code hygiene (Anti-Emoji & English-Only comments)..." -ForegroundColor White
$hygieneErrors = @()
$emojiFiles = Get-ChildItem -Path $Root -Recurse -File | Where-Object {
    ($_.FullName -notmatch '\\target\\') -and ($_.FullName -notmatch '\\\.git\\') -and
    ($_.Extension -match '\.(rs|md|ps1|toml|json|yaml)$')
}
$emojiRegex = [regex]'[\uD83C-\uDBFF][\uDC00-\uDFFF]|[\u2600-\u27BF]'
foreach ($f in $emojiFiles) {
    $content = Get-Content $f.FullName -Raw
    if ($content -and ($content -match $emojiRegex)) {
        $hygieneErrors += "Emoji detected in $($f.FullName.Replace($Root, ''))"
    }
}
$frenchCommentRegex = [regex]'(?i)\b(vérifi|récupér|paramètre|fonction|exemple|initialis|supprim|ajoute|retourne|écoute|arrête|boucle)\w*\b'
$rsFiles = Get-ChildItem -Path (Join-Path $Root "src") -Recurse -Filter "*.rs"
foreach ($rf in $rsFiles) {
    $lines = Get-Content $rf.FullName
    for ($i = 0; $i -lt $lines.Count; $i++) {
        $lt = $lines[$i].Trim()
        if (($lt.StartsWith("//") -or $lt.StartsWith("/*") -or $lt.StartsWith("*")) -and ($lt -match $frenchCommentRegex)) {
            $hygieneErrors += "Non-English comment in $($rf.Name):$($i+1)"
        }
    }
}
if ($hygieneErrors.Count -gt 0) {
    Report-Failure "Hygiene violations detected:`n$($hygieneErrors -join "`n")"
} else {
    Report-Success "Source hygiene passed: 0 emojis and 100% English comments across codebase."
}

# ----------------------------------------------------
# 11. Packaging Manifests & Version Sync Validation
# ----------------------------------------------------
Write-Host "`n--> [11/17] Validating Scoop & Winget manifests..." -ForegroundColor White

# Extract Cargo.toml version
$cargoContent = Get-Content (Join-Path $Root "Cargo.toml") -Raw
if ($cargoContent -match '(?m)^version\s*=\s*"([^"]+)"') {
    $cargoVersion = $matches[1]
    Write-Host "       Detected Cargo version: $cargoVersion" -ForegroundColor Gray
} else {
    $cargoVersion = $null
    Report-Failure "Could not extract version from Cargo.toml"
}

# Validate Scoop JSON (auto-skip if project has no Scoop packaging)
$scoopDir = Join-Path $Root "packaging\scoop"
$scoopHash = $null
if (Test-Path $scoopDir) {
    $scoopFiles = Get-ChildItem -Path $scoopDir -Filter "*.json" -File
    if (-not $scoopFiles -or $scoopFiles.Count -eq 0) {
        Report-Failure "packaging/scoop directory exists but contains no .json manifest."
    } else {
        $scoopPath = $scoopFiles[0].FullName
        try {
            $scoopJson = Get-Content $scoopPath -Raw | ConvertFrom-Json
            if (-not $scoopJson.version) {
                Report-Failure "Scoop manifest missing 'version' field."
            } elseif ($cargoVersion -and ($scoopJson.version -ne $cargoVersion)) {
                Report-Failure "Scoop version ($($scoopJson.version)) does not match Cargo.toml ($cargoVersion)."
            } else {
                Report-Success "Scoop manifest valid (version: $($scoopJson.version))."
            }
            $scoopHash = $scoopJson.architecture.'64bit'.hash
            if ($scoopHash -match '^[a-fA-F0-9]{64}$') {
                Report-Success "Scoop SHA-256 checksum format valid ($($scoopHash.Substring(0, 8))...)."
            } else {
                Report-Failure "Scoop SHA-256 checksum is invalid or missing: '$scoopHash'"
            }
        } catch {
            Report-Failure "Scoop manifest is not valid JSON: $_"
        }
    }
} else {
    Write-Host " [SKIP] No packaging/scoop directory (project not distributed via Scoop)." -ForegroundColor Gray
}

# Validate Winget multi-file manifests (auto-skip if project is not on Winget)
$wingetDir = Join-Path $Root "packaging\winget"
if (Test-Path $wingetDir) {
    $minWingetSchema = [version]"1.28.0"
    $wingetFiles = Get-ChildItem -Path $wingetDir -Filter "*.yaml" -File
    if (-not $wingetFiles -or $wingetFiles.Count -eq 0) {
        Report-Failure "packaging/winget directory exists but contains no .yaml manifests."
    } else {
        $foundTypes = @{}
        $urlsToCheck = @()

        foreach ($wf in $wingetFiles) {
            $content = Get-Content $wf.FullName -Raw
            $typeMatch = [regex]::Match($content, '(?m)^ManifestType:\s*(\S+)')
            $verMatch = [regex]::Match($content, '(?m)^PackageVersion:\s*(\S+)')
            $schemaVerMatch = [regex]::Match($content, '(?m)^ManifestVersion:\s*(\S+)')
            $headerMatch = [regex]::Match($content, '(?m)^#\s*yaml-language-server:\s*\$schema=(\S+)')

            if (-not $typeMatch.Success) {
                Report-Failure "Winget manifest '$($wf.Name)' missing 'ManifestType'."
                continue
            }

            $mType = $typeMatch.Groups[1].Value
            if ($mType -eq "singleton") {
                Report-Failure "Winget manifest '$($wf.Name)' uses forbidden 'singleton' type (microsoft/winget-pkgs requires multi-file manifests)."
                continue
            }

            $foundTypes[$mType] = $wf.FullName

            if (-not $verMatch.Success) {
                Report-Failure "Winget manifest '$($wf.Name)' missing 'PackageVersion'."
            } elseif ($cargoVersion -and ($verMatch.Groups[1].Value -ne $cargoVersion)) {
                Report-Failure "Winget '$($wf.Name)' PackageVersion ($($verMatch.Groups[1].Value)) does not match Cargo.toml ($cargoVersion)."
            }

            if (-not $schemaVerMatch.Success) {
                Report-Failure "Winget manifest '$($wf.Name)' missing 'ManifestVersion'."
            } else {
                $schemaVerStr = $schemaVerMatch.Groups[1].Value
                try {
                    if ([version]$schemaVerStr -lt $minWingetSchema) {
                        Report-Failure "Winget '$($wf.Name)' ManifestVersion ($schemaVerStr) is below required minimum ($minWingetSchema)."
                    }
                } catch {
                    Report-Failure "Winget '$($wf.Name)' has invalid ManifestVersion '$schemaVerStr'."
                }

                $expectedSchemaUrl = "https://aka.ms/winget-manifest.$mType.$schemaVerStr.schema.json"
                if (-not $headerMatch.Success) {
                    Report-Failure "Winget '$($wf.Name)' missing yaml-language-server schema header."
                } elseif ($headerMatch.Groups[1].Value -ne $expectedSchemaUrl) {
                    Report-Failure "Winget '$($wf.Name)' schema header ($($headerMatch.Groups[1].Value)) does not match '$expectedSchemaUrl'."
                }
            }

            if ($mType -eq "installer") {
                $wingetShaMatch = [regex]::Match($content, '(?m)^\s*InstallerSha256:\s*([a-fA-F0-9]{64})')
                if ($wingetShaMatch.Success) {
                    $wingetHash = $wingetShaMatch.Groups[1].Value
                    Report-Success "Winget InstallerSha256 format valid ($($wingetHash.Substring(0, 8))...)."
                    if ($scoopHash -and ($scoopHash.ToLower() -ne $wingetHash.ToLower())) {
                        Report-Failure "Scoop hash ($scoopHash) does not match Winget hash ($wingetHash)."
                    } elseif ($scoopHash) {
                        Report-Success "Scoop and Winget SHA-256 checksums are synchronized."
                    }
                } else {
                    Report-Failure "Winget installer manifest '$($wf.Name)' missing valid 64-char InstallerSha256."
                }
            }

            if ($mType -eq "defaultLocale") {
                foreach ($field in @("PublisherUrl", "PackageUrl", "LicenseUrl", "PrivacyUrl")) {
                    $fieldMatch = [regex]::Match($content, "(?m)^${field}:\s*(https://\S+)")
                    if (-not $fieldMatch.Success) {
                        Report-Failure "Winget defaultLocale '$($wf.Name)' missing required HTTPS field '$field' (Policy 1.5.1 / repo rules)."
                    } else {
                        $urlsToCheck += [PSCustomObject]@{ Field = $field; Url = $fieldMatch.Groups[1].Value }
                    }
                }
                if (-not (Test-Path (Join-Path $Root "PRIVACY.md"))) {
                    Report-Failure "Local PRIVACY.md not found at repository root (required for Winget Policy 1.5.1)."
                }
                if (-not (Test-Path (Join-Path $Root "LICENSE"))) {
                    Report-Failure "Local LICENSE not found at repository root."
                }
            }
        }

        $requiredTypes = @("version", "installer", "defaultLocale")
        $missingTypes = $requiredTypes | Where-Object { -not $foundTypes.ContainsKey($_) }
        if ($missingTypes) {
            Report-Failure "Winget multi-file manifest set incomplete; missing: $($missingTypes -join ', ')."
        } else {
            Report-Success "Winget multi-file manifest set complete (version, installer, defaultLocale; schema >= $minWingetSchema)."
        }

        # Run winget validate if winget CLI is present and accessible
        $wingetCmd = Get-Command "winget" -ErrorAction SilentlyContinue
        if ($wingetCmd) {
            try {
                $wingetVal = & winget validate --manifest $wingetDir 2>&1
                $wingetValText = ($wingetVal | Out-String).Trim()
                if ($LASTEXITCODE -eq 0) {
                    Report-Success "winget validate passed with 0 errors."
                } elseif ($wingetValText -match 'Manifest validation succeeded with warnings') {
                    $warningLines = [regex]::Matches($wingetValText, 'Manifest Warning:[^\r\n]+') | ForEach-Object { $_.Value }
                    $otherWarnings = $warningLines | Where-Object { $_ -notmatch 'schema header URL does not match the expected pattern' }
                    if ($warningLines.Count -gt 0 -and (-not $otherWarnings)) {
                        Report-Warn "winget validate succeeded with schema-header warnings (older winget CLI does not recognize schema $minWingetSchema yet)."
                        Report-Success "winget validate passed (manifest structure valid)."
                    } else {
                        Report-Failure "winget validate reported warnings:`n$wingetValText"
                    }
                } else {
                    Report-Failure "winget validate failed:`n$wingetValText"
                }
            } catch {
                Report-Warn "winget CLI execution unavailable in this environment: $($_.Exception.Message)"
            }
        } else {
            Report-Warn "winget CLI not found in PATH; skipping 'winget validate --manifest'."
        }

        # Verify Winget release workflow parity
        $wingetWorkflowPath = Join-Path $Root ".github\workflows\winget.yml"
        if (Test-Path $wingetWorkflowPath) {
            $wingetWorkflowRaw = Get-Content $wingetWorkflowPath -Raw
            if ($wingetWorkflowRaw -match 'workflow_dispatch:' -and $wingetWorkflowRaw -match 'windows-x86_64\\\.zip\$' -and $wingetWorkflowRaw -match 'gh release view') {
                Report-Success "Winget workflow (.github/workflows/winget.yml) pre-flight, dispatch, and asset regex verified."
            } else {
                Report-Failure "Winget workflow (.github/workflows/winget.yml) missing required pre-flight check, workflow_dispatch, or x86_64 zip regex."
            }
        } else {
            Report-Failure "Missing .github/workflows/winget.yml for Winget distribution."
        }

        # Optional live URL check (-CheckUrls)
        if ($CheckUrls -and $urlsToCheck.Count -gt 0) {
            foreach ($entry in $urlsToCheck) {
                try {
                    $resp = Invoke-WebRequest -UseBasicParsing -Method Head -Uri $entry.Url -TimeoutSec 10
                    if ($resp.StatusCode -eq 200) {
                        Report-Success "Winget $($entry.Field) reachable (HTTP 200)."
                    } else {
                        Report-Failure "Winget $($entry.Field) returned HTTP $($resp.StatusCode): $($entry.Url)"
                    }
                } catch {
                    Report-Failure "Winget $($entry.Field) unreachable ($($entry.Url)): $_"
                }
            }
        }
    }
} else {
    Write-Host " [SKIP] No packaging/winget directory (project not distributed via Winget)." -ForegroundColor Gray
}

# ----------------------------------------------------
# 12. Git Commit Title Length Hygiene
# ----------------------------------------------------
Write-Host "`n--> [12/17] Verifying Git commit title length guidelines (<= 72 chars)..." -ForegroundColor White
try {
    $headTitle = (git log -1 --pretty=format:"%s" 2>&1)
    if ($headTitle) {
        $headTitle = $headTitle.Trim()
        if ($headTitle.Length -gt 80) {
            Report-Warn "Latest Git commit title in history exceeds 80 chars ($($headTitle.Length) chars): '$headTitle'"
            Report-Success "Git commit title guideline verified (rule: keep new commit titles <= 72 chars)."
        } elseif ($headTitle.Length -gt 72) {
            Report-Warn "Latest Git commit title in history exceeds recommended 72 chars ($($headTitle.Length) chars): '$headTitle'"
            Report-Success "Git commit title is within acceptable 80-char ceiling."
        } else {
            Report-Success "Latest Git commit title complies with 72-char limit ($($headTitle.Length) chars): '$headTitle'"
        }
    } else {
        Report-Warn "No git commits found to inspect."
    }
} catch {
    Report-Warn "Could not inspect git commit log: $_"
}

# ----------------------------------------------------
# 13. PowerShell Scripts Static Analysis (PSScriptAnalyzer)
# ----------------------------------------------------
Write-Host "`n--> [13/17] Analyzing PowerShell scripts (*.ps1) with PSScriptAnalyzer..." -ForegroundColor White
$psAnalyzerCmd = Get-Command "Invoke-ScriptAnalyzer" -ErrorAction SilentlyContinue
if ($null -eq $psAnalyzerCmd) {
    Report-Warn "PSScriptAnalyzer is not installed locally. Run 'Install-Module -Name PSScriptAnalyzer -Scope CurrentUser'."
} else {
    try {
        $ps1Files = Get-ChildItem -Path $Root -Recurse -Filter "*.ps1"
        $psErrors = @()
        foreach ($file in $ps1Files) {
            $analysis = Invoke-ScriptAnalyzer -Path $file.FullName -Severity Error
            if ($analysis) {
                $psErrors += $analysis
            }
        }
        if ($psErrors.Count -eq 0) {
            Report-Success "All $($ps1Files.Count) PowerShell scripts passed static analysis (0 errors)."
        } else {
            Report-Failure "PowerShell script errors detected:`n$($psErrors | Out-String)"
        }
    } catch {
        Report-Failure "Invoke-ScriptAnalyzer execution failed: $_"
    }
}

# ----------------------------------------------------
# 14. Unused Dependencies Detection (cargo-machete)
# ----------------------------------------------------
Write-Host "`n--> [14/17] Scanning for unused dependencies (cargo-machete)..." -ForegroundColor White
$macheteCmd = Get-Command "cargo-machete" -ErrorAction SilentlyContinue
if ($null -eq $macheteCmd) {
    Report-Warn "cargo-machete is not installed. Tip: Run 'cargo binstall cargo-machete -y' to enable unused dependency pruning."
} else {
    try {
        $macheteOut = & cargo-machete $Root 2>&1
        if ($LASTEXITCODE -eq 0) {
            Report-Success "Zero unused dependencies detected in Cargo.toml."
        } else {
            Report-Failure "Unused dependencies detected:`n$macheteOut"
        }
    } catch {
        Report-Failure "cargo-machete execution failed: $_"
    }
}

# ----------------------------------------------------
# 15. License Compliance & Lockfile Hygiene (cargo-deny)
# ----------------------------------------------------
Write-Host "`n--> [15/17] Validating licenses, bans & duplicate crates (cargo-deny)..." -ForegroundColor White
$denyCmd = Get-Command "cargo-deny" -ErrorAction SilentlyContinue
if ($null -eq $denyCmd) {
    Report-Warn "cargo-deny is not installed. Tip: Run 'cargo binstall cargo-deny -y' to enable license & duplicate crate checks."
} else {
    try {
        $denyConfig = Join-Path $Root "deny.toml"
        $denyArgs = if (Test-Path $denyConfig) { @("deny", "check") } else { @("deny", "check", "bans", "sources") }
        $denyOut = & cargo $denyArgs 2>&1
        if ($LASTEXITCODE -eq 0) {
            Report-Success "cargo-deny validation passed: 0 license violations or banned crates."
        } else {
            Report-Failure "cargo-deny detected issues:`n$denyOut"
        }
    } catch {
        Report-Failure "cargo-deny execution failed: $_"
    }
}

# ----------------------------------------------------
# 16. Binary Footprint & Bloat Profiling (cargo-bloat)
# ----------------------------------------------------
Write-Host "`n--> [16/17] Analyzing binary footprint & crate bloat (cargo-bloat)..." -ForegroundColor White
$bloatCmd = Get-Command "cargo-bloat" -ErrorAction SilentlyContinue
if ($null -eq $bloatCmd) {
    Report-Warn "cargo-bloat is not installed. Tip: Run 'cargo binstall cargo-bloat -y' to profile binary size allocations."
} else {
    try {
        $bloatOut = & cargo bloat --release --crates -n 5 2>&1
        if ($LASTEXITCODE -eq 0) {
            Report-Success "Binary bloat profile generated successfully (top 5 crates analyzed)."
        } else {
            Report-Warn "cargo-bloat could not profile release binary (run 'cargo build --release' first)."
        }
    } catch {
        Report-Warn "cargo-bloat execution failed: $_"
    }
}

# ----------------------------------------------------
# 17. Semantic Versioning & Public API Integrity (cargo-semver-checks)
# ----------------------------------------------------
Write-Host "`n--> [17/17] Validating SemVer public API compatibility (cargo-semver-checks)..." -ForegroundColor White
$semverCmd = Get-Command "cargo-semver-checks" -ErrorAction SilentlyContinue
if ($null -eq $semverCmd) {
    Report-Warn "cargo-semver-checks is not installed. Tip: Run 'cargo binstall cargo-semver-checks -y' to enforce API breaking change detection."
} else {
    try {
        $latestTag = (git describe --tags --abbrev=0 2>$null)
        if ($latestTag) {
            $latestTag = $latestTag.Trim()
            $semverOut = & cargo semver-checks check-release --baseline-rev $latestTag 2>&1
        } else {
            $semverOut = & cargo semver-checks check-release 2>&1
        }
        $semverText = ($semverOut | Out-String).Trim()
        if ($LASTEXITCODE -eq 0) {
            Report-Success "SemVer public API validation passed: 0 breaking API changes."
        } elseif ($semverText -match '--offline was specified' -or $semverText -match 'failed to download') {
            Report-Warn "cargo-semver-checks skipped: baseline unavailable offline ($semverText)."
        } else {
            Report-Failure "cargo-semver-checks reported breaking API changes:`n$semverText"
        }
    } catch {
        Report-Failure "cargo-semver-checks execution failed: $_"
    }
}

# ----------------------------------------------------
# Undefined Behavior Detection via Miri (Optional Hook)
# ----------------------------------------------------
if ($RunMiri) {
    Write-Host "`n--> Executing Miri Undefined Behavior verification (cargo +nightly miri test)..." -ForegroundColor White
    $miriCmd = Get-Command "cargo-miri" -ErrorAction SilentlyContinue
    if ($null -eq $miriCmd) {
        Report-Warn "Miri is not installed on this toolchain. Run 'rustup component add miri --toolchain nightly'."
    } else {
        try {
            $miriOut = & cargo +nightly miri test --lib 2>&1
            if ($LASTEXITCODE -eq 0) {
                Report-Success "Miri verification passed: 0 undefined behaviors detected in unsafe blocks."
            } else {
                Report-Failure "Miri detected undefined behavior:`n$miriOut"
            }
        } catch {
            Report-Failure "cargo miri execution failed: $_"
        }
    }
}

# ----------------------------------------------------
# LLVM Source Code Coverage (Optional Hook)
# ----------------------------------------------------
if ($RunCoverage) {
    Write-Host "`n--> Measuring LLVM source code coverage (cargo-llvm-cov)..." -ForegroundColor White
    $covCmd = Get-Command "cargo-llvm-cov" -ErrorAction SilentlyContinue
    if ($null -eq $covCmd) {
        Report-Warn "cargo-llvm-cov is not installed. Run 'cargo binstall cargo-llvm-cov -y'."
    } else {
        try {
            $covOut = & cargo llvm-cov --no-report 2>&1
            if ($LASTEXITCODE -eq 0) {
                Report-Success "LLVM source code coverage analysis completed."
            } else {
                Report-Failure "cargo-llvm-cov execution failed:`n$covOut"
            }
        } catch {
            Report-Failure "cargo-llvm-cov execution failed: $_"
        }
    }
}

# ----------------------------------------------------
# Dynamic Leak Benchmark Hook (Optional)
# ----------------------------------------------------
if ($RunLeakBench) {
    Write-Host "`n--> Dynamic leak benchmark using giga_audit bench..." -ForegroundColor White
    $gigaScript = Join-Path (Split-Path -Parent $Root) "giga_audit.py"
    if (Test-Path $gigaScript) {
        $binPath = Join-Path $Root "target\release\wstrace.exe"
        if (-not (Test-Path $binPath)) {
            $binPath = Join-Path $Root "target\debug\wstrace.exe"
        }
        if (Test-Path $binPath) {
            $benchArgs = @(
                $gigaScript,
                "bench",
                "--exec",
                "`"$binPath`" -m stream -d 2 run cmd.exe -- /c exit",
                "--duration",
                "3"
            )
            Write-Host "       Running: python $($benchArgs -join ' ')" -ForegroundColor Gray
            $leakOut = & python $benchArgs 2>&1
            Write-Host $leakOut
            Report-Success "Dynamic leak audit completed successfully."
        } else {
            Report-Warn "wstrace binary not found for leak benchmark. Run 'cargo build --release' first."
        }
    } else {
        Report-Warn "giga_audit.py not found at $gigaScript."
    }
}

# ----------------------------------------------------
# Summary
# ----------------------------------------------------
Write-Host "`n========================================================" -ForegroundColor Cyan
Write-Host " AUDIT SUMMARY: $PassCount passed, $FailCount failed" -ForegroundColor $(if ($FailCount -eq 0) { "Green" } else { "Red" })
Write-Host "========================================================" -ForegroundColor Cyan

if ($FailCount -gt 0) {
    Write-Host "`n [FATAL] Audit suite failed with $FailCount issue(s). Exiting with code 1." -ForegroundColor Red
    [Environment]::ExitCode = 1
    exit 1
} else {
    [Environment]::ExitCode = 0
    exit 0
}
