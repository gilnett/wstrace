// TDD baseline tests for compound filter engine, TOML presets, error-code filtering,
// and summary statistics.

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
#[ignore = "TDD: enabled when compound filter engine is implemented"]
fn test_compound_filter_engine_module_exists() {
    let filter_mod = repo_root().join("src/filter/mod.rs");
    assert!(
        filter_mod.is_file(),
        "src/filter/mod.rs must implement compound filter engine"
    );
}

#[test]
#[ignore = "TDD: enabled when TOML filter presets are implemented"]
fn test_toml_filter_presets_module_exists() {
    let presets_rs = repo_root().join("src/filter/presets.rs");
    assert!(
        presets_rs.is_file(),
        "src/filter/presets.rs must implement stdlib TOML filter presets"
    );
}
