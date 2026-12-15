// Packaging, workflow, and repository hygiene regression tests.

use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_repo_file(rel: &str) -> String {
    let path = repo_root().join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("Failed to read {}: {}", path.display(), e))
}

fn extract_cargo_version() -> String {
    let cargo_toml = read_repo_file("Cargo.toml");
    let mut in_package = false;
    for line in cargo_toml.lines() {
        let trimmed = line.trim();
        if trimmed == "[package]" {
            in_package = true;
        } else if trimmed.starts_with('[') {
            in_package = false;
        } else if in_package {
            if let Some(rest) = trimmed.strip_prefix("version = \"") {
                if let Some(ver) = rest.strip_suffix('"') {
                    return ver.to_string();
                }
            }
        }
    }
    panic!("Could not find package version under [package] in Cargo.toml");
}

#[test]
fn test_manifest_versions_match_cargo_toml() {
    let version = extract_cargo_version();

    let scoop = read_repo_file("packaging/scoop/wstrace.json");
    assert!(
        scoop.contains(&format!("\"version\": \"{}\"", version)),
        "Scoop manifest version must match Cargo.toml ({})",
        version
    );

    for manifest in [
        "packaging/winget/gilnett.wstrace.yaml",
        "packaging/winget/gilnett.wstrace.installer.yaml",
        "packaging/winget/gilnett.wstrace.locale.en-US.yaml",
    ] {
        let content = read_repo_file(manifest);
        assert!(
            content.contains(&format!("PackageVersion: {}", version)),
            "{} must match Cargo.toml version ({})",
            manifest,
            version
        );
    }
}

#[test]
fn test_winget_policy_files_and_schema_version() {
    assert!(
        repo_root().join("PRIVACY.md").is_file(),
        "PRIVACY.md must exist at repository root for Winget Policy 1.5.1"
    );
    assert!(
        repo_root().join("LICENSE").is_file(),
        "LICENSE must exist at repository root"
    );

    let locale = read_repo_file("packaging/winget/gilnett.wstrace.locale.en-US.yaml");
    assert!(
        locale.contains("PrivacyUrl: https://github.com/gilnett/wstrace/blob/main/PRIVACY.md"),
        "Winget locale manifest must declare HTTPS PrivacyUrl"
    );
    let manifest_version = locale
        .lines()
        .find_map(|line| line.trim().strip_prefix("ManifestVersion:"))
        .map(str::trim)
        .expect("ManifestVersion key missing from Winget locale manifest");
    let parts: Vec<u32> = manifest_version
        .split('.')
        .map(|p| {
            p.parse::<u32>().unwrap_or_else(|_| {
                panic!(
                    "Invalid numeric ManifestVersion component in '{}'",
                    manifest_version
                )
            })
        })
        .collect();
    assert_eq!(
        parts.len(),
        3,
        "ManifestVersion must have major.minor.patch format, got '{}'",
        manifest_version
    );
    assert!(
        (parts[0], parts[1], parts[2]) >= (1, 28, 0),
        "Winget manifests must use schema >= 1.28.0, found {}",
        manifest_version
    );
}

#[test]
fn test_winget_workflow_matches_release_asset_naming() {
    let winget_yml = read_repo_file(".github/workflows/winget.yml");
    let release_yml = read_repo_file(".github/workflows/release.yml");

    assert!(
        winget_yml.contains("workflow_dispatch:"),
        "winget.yml must support workflow_dispatch fallback"
    );
    assert!(
        winget_yml.contains("windows-x86_64\\.zip$"),
        "winget.yml installers-regex must match windows-x86_64.zip"
    );
    assert!(
        release_yml.contains("wstrace-$tag-windows-$env:ARCH_NAME.zip"),
        "release.yml must package wstrace-<tag>-windows-<arch>.zip"
    );
}

#[test]
#[ignore = "TDD: reproduces missing pre-flight verification in winget.yml (fixed in PR 1)"]
fn test_winget_workflow_has_preflight_release_and_asset_check() {
    let winget_yml = read_repo_file(".github/workflows/winget.yml");
    assert!(
        winget_yml.contains("gh release view"),
        "winget.yml must verify via 'gh release view' that the release is published and contains the x86_64 zip asset before invoking winget-releaser"
    );
    assert!(
        winget_yml.contains("isDraft"),
        "winget.yml pre-flight step must reject draft releases before submitting to Winget"
    );
}

#[test]
#[ignore = "TDD: reproduces missing SHA256SUMS.txt check and ARM64 support in install.ps1 (fixed in PR 1)"]
fn test_installer_script_verifies_sha256sums_and_supports_arm64() {
    let install_ps1 = read_repo_file("packaging/install.ps1");
    assert!(
        install_ps1.contains("SHA256SUMS.txt"),
        "packaging/install.ps1 must download and verify SHA256SUMS.txt before extracting the downloaded archive"
    );
    assert!(
        install_ps1.contains("Get-FileHash"),
        "packaging/install.ps1 must compute SHA-256 hash of downloaded zip via Get-FileHash"
    );
    assert!(
        install_ps1.contains("aarch64"),
        "packaging/install.ps1 must detect ARM64 hosts and select windows-aarch64.zip"
    );
}

#[test]
#[ignore = "TDD: reproduces ignored -Target parameter in build-release.ps1 (fixed in PR 1)"]
fn test_build_release_script_forwards_target_argument() {
    let build_ps1 = read_repo_file("scripts/build-release.ps1");
    assert!(
        build_ps1.contains("--target $Target") || build_ps1.contains("\"--target\", $Target"),
        "scripts/build-release.ps1 must pass --target $Target to cargo build --release"
    );
    assert!(
        build_ps1.contains("target\\$Target\\release\\wstrace.exe")
            || build_ps1.contains("Join-Path $Root \"target\\$Target\\release\\wstrace.exe\""),
        "scripts/build-release.ps1 must resolve binary from target\\$Target\\release\\wstrace.exe"
    );
}

#[test]
#[ignore = "TDD: reproduces missing winget.yml parity check and offline semver baseline in audit.ps1 (fixed in PR 1)"]
fn test_audit_script_validates_winget_workflow_and_offline_semver() {
    let audit_ps1 = read_repo_file("scripts/audit.ps1");
    assert!(
        audit_ps1.contains("winget.yml"),
        "scripts/audit.ps1 check 11 must validate .github/workflows/winget.yml parity"
    );
    assert!(
        audit_ps1.contains("--baseline-rev"),
        "scripts/audit.ps1 check 17 must support offline Git tag baseline via --baseline-rev"
    );
}

#[test]
#[ignore = "TDD: reproduces missing release/coverage/audit patterns in .gitignore (fixed in PR 1)"]
fn test_gitignore_covers_release_coverage_and_audit_artifacts() {
    let gitignore = read_repo_file(".gitignore");
    let lines: Vec<&str> = gitignore.lines().map(str::trim).collect();
    for required in [
        "/dist-*/",
        "/release-assets/",
        "/final-assets/",
        "SHA256SUMS.txt",
        "checksum.txt",
        "*.profraw",
        "*.profdata",
        "*.lcov",
        "lcov.info",
        "/coverage/",
        "*.sarif",
        "*.pftrace",
    ] {
        assert!(
            lines.contains(&required),
            ".gitignore must include '{}'",
            required
        );
    }
}
