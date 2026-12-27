// TDD tests for All-Users & Zero-UAC path resolution and namespace isolation (PR 0a -> PR 1).

use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn collect_rs_files(dir: &PathBuf, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }
}

#[test]
fn test_production_source_avoids_uac_only_default_paths_and_global_objects() {
    let mut files = Vec::new();
    collect_rs_files(&repo_root().join("src"), &mut files);
    assert!(!files.is_empty(), "src/ must contain Rust source files");

    let banned_tokens = [
        "C:\\Program Files",
        "C:\\ProgramData",
        "Global\\\\wstrace",
        "HKEY_LOCAL_MACHINE\\\\SOFTWARE\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Run",
    ];

    for file in files {
        let rel = file.strip_prefix(repo_root()).unwrap_or(&file);
        if rel.to_string_lossy().contains("tests.rs") {
            continue;
        }
        let content = fs::read_to_string(&file).expect("read source file");
        for token in banned_tokens {
            assert!(
                !content.contains(token),
                "Production file {} must not hardcode UAC-requiring path/object '{}'",
                rel.display(),
                token
            );
        }
    }
}

#[test]
#[ignore = "TDD: enabled in PR 1 (feat/all-users-paths) when src/paths.rs is implemented"]
fn test_paths_module_exists_with_zero_uac_resolution_and_sanitization() {
    let paths_rs = repo_root().join("src/paths.rs");
    assert!(
        paths_rs.is_file(),
        "src/paths.rs must implement all-users Zero-UAC path resolution"
    );
    let content = fs::read_to_string(&paths_rs).expect("read src/paths.rs");
    for required in [
        "resolve_config_dir",
        "resolve_filters_dir",
        "resolve_data_dir",
        "sanitize_preset_name",
        "WSTRACE_CONFIG_DIR",
        "WSTRACE_DATA_DIR",
        "wstrace.portable",
    ] {
        assert!(
            content.contains(required),
            "src/paths.rs must define '{}'",
            required
        );
    }
}
