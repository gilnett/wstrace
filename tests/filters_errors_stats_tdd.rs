// TDD tests for F-2/F-4 compound filter engine, F-3 TOML presets, ERR-1 --error-code,
// and STAT-1 --summary-stats (PR 0c -> PR 4..7).

use std::fs;
use std::path::PathBuf;

use wstrace::capture::{lookup_error_code, lookup_ntstatus};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn test_existing_error_code_table_covers_common_win32_and_ntstatus() {
    let denied = lookup_error_code(5).expect("ERROR_ACCESS_DENIED (5) must resolve");
    assert_eq!(denied.name, "ERROR_ACCESS_DENIED");
    let not_found = lookup_error_code(2).expect("ERROR_FILE_NOT_FOUND (2) must resolve");
    assert_eq!(not_found.name, "ERROR_FILE_NOT_FOUND");
    let nt_denied = lookup_ntstatus(0xC000_0022).expect("STATUS_ACCESS_DENIED must resolve");
    assert_eq!(nt_denied.name, "STATUS_ACCESS_DENIED");
}

#[test]
#[ignore = "TDD: enabled in PR 4 (feat/compound-filter-engine)"]
fn test_compound_filter_engine_module_exists() {
    let filter_mod = repo_root().join("src/filter/mod.rs");
    assert!(
        filter_mod.is_file(),
        "src/filter/mod.rs must implement F-2/F-4 compound filter engine"
    );
}

#[test]
#[ignore = "TDD: enabled in PR 5 (feat/toml-filter-presets)"]
fn test_toml_filter_presets_module_exists() {
    let presets_rs = repo_root().join("src/filter/presets.rs");
    assert!(
        presets_rs.is_file(),
        "src/filter/presets.rs must implement F-3 stdlib TOML filter presets"
    );
}

#[test]
#[ignore = "TDD: enabled in PR 6 (feat/error-code-filter)"]
fn test_cli_exposes_error_code_filter_flag() {
    let cli_rs = fs::read_to_string(repo_root().join("src/cli.rs")).expect("read src/cli.rs");
    assert!(
        cli_rs.contains("error-code"),
        "src/cli.rs must expose --error-code flag (ERR-1)"
    );
}

#[test]
#[ignore = "TDD: enabled in PR 7 (feat/summary-stats)"]
fn test_cli_exposes_summary_stats_flag() {
    let cli_rs = fs::read_to_string(repo_root().join("src/cli.rs")).expect("read src/cli.rs");
    assert!(
        cli_rs.contains("summary-stats"),
        "src/cli.rs must expose --summary-stats flag (STAT-1)"
    );
}
