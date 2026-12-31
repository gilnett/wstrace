// TDD tests for All-Users & Zero-UAC path resolution and namespace isolation (PR 0a -> PR 1).

use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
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

fn contains_drive_letter_path(line: &str) -> bool {
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b':' && i > 0 && i + 1 < bytes.len() {
            let drive = bytes[i - 1];
            let next = bytes[i + 1];
            if drive.is_ascii_alphabetic() && (next == b'\\' || next == b'/') {
                let prev_is_ident =
                    i >= 2 && (bytes[i - 2].is_ascii_alphanumeric() || bytes[i - 2] == b'_');
                if !prev_is_ident {
                    return true;
                }
            }
        }
    }
    false
}

fn find_banned_path_violations(source: &str) -> Vec<(usize, String)> {
    const BANNED_EXACT: [&str; 4] = [
        "Global\\wstrace",
        "Global\\\\wstrace",
        "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
        "HKEY_LOCAL_MACHINE\\\\SOFTWARE\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Run",
    ];

    let mut violations = Vec::new();
    for (idx, line) in source.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[cfg(test)]") {
            break;
        }
        if trimmed.starts_with("//") {
            continue;
        }

        let line_no = idx + 1;
        if contains_drive_letter_path(line) {
            violations.push((line_no, "hardcoded drive-letter path".to_string()));
        }

        let lower = line.to_ascii_lowercase();
        if lower.contains("program files") {
            violations.push((line_no, "Program Files".to_string()));
        }
        if lower.contains("programdata") {
            violations.push((line_no, "ProgramData".to_string()));
        }

        for pattern in BANNED_EXACT {
            if line.contains(pattern) {
                violations.push((line_no, pattern.to_string()));
            }
        }
    }
    violations
}

#[test]
fn test_production_source_avoids_uac_only_default_paths_and_global_objects() {
    let mut files = Vec::new();
    collect_rs_files(&repo_root().join("src"), &mut files);
    assert!(!files.is_empty(), "src/ must contain Rust source files");

    for file in files {
        let rel = file.strip_prefix(repo_root()).unwrap_or(&file);
        if rel.to_string_lossy().contains("tests.rs") {
            continue;
        }
        let content = fs::read_to_string(&file).expect("read source file");
        let violations = find_banned_path_violations(&content);
        assert!(
            violations.is_empty(),
            "Production file {} must not hardcode drive-letter paths or UAC-requiring objects: {:?}",
            rel.display(),
            violations
        );
    }
}

#[test]
fn test_banned_path_scanner_detects_drive_letters_and_escaped_literals() {
    let bad_samples = [
        r#"let p = "C:\\Program Files\\wstrace";"#,
        r#"let p = r"C:\Program Files\wstrace";"#,
        r#"let p = "D:\\wstrace\\config.toml";"#,
        r#"let p = "e:/data/wstrace";"#,
        r#"let p = "\\ProgramData\\wstrace";"#,
        r#"let ipc = "Global\\wstrace-daemon";"#,
        r#"let ipc = r"Global\wstrace-daemon";"#,
        r#"let reg = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run";"#,
        r#"let reg = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Run";"#,
    ];

    for sample in bad_samples {
        let violations = find_banned_path_violations(sample);
        assert!(
            !violations.is_empty(),
            "Scanner must detect banned pattern in: {}",
            sample
        );
    }

    let safe_samples = [
        r#"let url = "https://github.com/gilnett/wstrace";"#,
        r#"let url = "http://localhost:8080/health";"#,
        r#"let uri = "file:///docs/index.html";"#,
        r#"let ipc = "Local\\wstrace-daemon-1";"#,
        r#"let cfg = "%APPDATA%\\wstrace";"#,
        "/// Doc comment mentioning never Global\\wstrace",
        "#[cfg(test)]\nmod tests {\n    const MOCK: &str = \"C:\\\\Windows\\\\win.ini\";\n}",
    ];

    for sample in safe_samples {
        let violations = find_banned_path_violations(sample);
        assert!(
            violations.is_empty(),
            "Scanner must allow safe pattern '{}', but flagged: {:?}",
            sample,
            violations
        );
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
