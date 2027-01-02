// wstrace - CLI Integration Test Suite

use clap::Parser;
use wstrace::cli::{Cli, Commands, OutputMode};
use wstrace::event::{EventCategory, TraceEvent};
use wstrace::output::json::export_json;

#[test]
fn test_cli_integration_run_subcommand() {
    let args = vec![
        "wstrace", "-m", "stream", "-C", "run", "cmd.exe", "--", "/c", "echo", "test",
    ];
    let parsed = Cli::try_parse_from(args).expect("CLI parsing failed");

    assert_eq!(parsed.mode, OutputMode::Stream);
    assert!(parsed.track_children);
    match parsed.command {
        Commands::Run { command, args } => {
            assert_eq!(command, "cmd.exe");
            assert_eq!(args, vec!["/c", "echo", "test"]);
        }
        _ => panic!("Expected Commands::Run"),
    }
}

#[test]
fn test_cli_integration_attach_subcommand() {
    let args = vec!["wstrace", "-f", "attach", "-n", "notepad.exe"];
    let parsed = Cli::try_parse_from(args).expect("CLI parsing failed");

    assert!(parsed.only_failures);
    match parsed.command {
        Commands::Attach { pid, name } => {
            assert_eq!(pid, None);
            assert_eq!(name, Some("notepad.exe".to_string()));
        }
        _ => panic!("Expected Commands::Attach"),
    }
}

#[test]
fn test_cli_integration_all_subcommand() {
    let args = vec!["wstrace", "-m", "stream", "-d", "10", "all"];
    let parsed = Cli::try_parse_from(args).expect("CLI parsing failed");

    assert_eq!(parsed.mode, OutputMode::Stream);
    assert_eq!(parsed.duration, Some(10));
    assert_eq!(parsed.command, Commands::All);
}

#[test]
fn test_output_json_integration() {
    let temp_dir = std::env::temp_dir();
    let temp_file = temp_dir.join("wstrace_test_export.json");

    let event = TraceEvent::new(
        1,
        1000,
        1,
        EventCategory::Process,
        "ProcessSpawn",
        "cmd.exe",
        "STATUS_SUCCESS",
        false,
    );

    let res = export_json(&temp_file, &[event]);
    assert!(res.is_ok());
    assert!(temp_file.exists());

    let _ = std::fs::remove_file(temp_file);
}

#[test]
fn test_cli_integration_buffer_size_and_output() {
    // Arrange
    let args = vec![
        "wstrace",
        "--buffer-size",
        "10000",
        "-o",
        "stream.ndjson",
        "run",
        "myapp.exe",
    ];

    // Act
    let parsed = Cli::try_parse_from(args).expect("CLI parsing failed");

    // Assert
    assert_eq!(parsed.buffer_size, 10_000);
    assert_eq!(parsed.output, Some("stream.ndjson".to_string()));
    match parsed.command {
        Commands::Run { command, args } => {
            assert_eq!(command, "myapp.exe");
            assert!(args.is_empty());
        }
        _ => panic!("Expected Commands::Run"),
    }
}

#[test]
fn test_cli_integration_buffer_size_with_attach() {
    // Arrange
    let args = vec![
        "wstrace",
        "--buffer-size",
        "25000",
        "-o",
        "attach.ndjson",
        "attach",
        "-p",
        "9876",
    ];

    // Act
    let parsed = Cli::try_parse_from(args).expect("CLI parsing failed");

    // Assert
    assert_eq!(parsed.buffer_size, 25_000);
    assert_eq!(parsed.output, Some("attach.ndjson".to_string()));
    match parsed.command {
        Commands::Attach { pid, name } => {
            assert_eq!(pid, Some(9876));
            assert_eq!(name, None);
        }
        _ => panic!("Expected Commands::Attach"),
    }
}

#[test]
fn test_cli_integration_buffer_size_with_all() {
    // Arrange
    let args = vec!["wstrace", "-m", "stream", "--buffer-size", "5000", "all"];

    // Act
    let parsed = Cli::try_parse_from(args).expect("CLI parsing failed");

    // Assert
    assert_eq!(parsed.buffer_size, 5_000);
    assert_eq!(parsed.mode, OutputMode::Stream);
    assert_eq!(parsed.command, Commands::All);
}

#[test]
fn test_cli_integration_invalid_buffer_size_fails() {
    // Arrange
    let args = vec!["wstrace", "--buffer-size", "invalid_number", "all"];

    // Act
    let result = Cli::try_parse_from(args);

    // Assert
    assert!(result.is_err());
}

#[test]
fn test_e2e_stream_export_json_and_ndjson_output() {
    let bin = env!("CARGO_BIN_EXE_wstrace");
    let pid = std::process::id();
    let json_path = std::env::temp_dir().join(format!("wstrace_e2e_{}.json", pid));
    let ndjson_path = std::env::temp_dir().join(format!("wstrace_e2e_{}.ndjson", pid));

    let output = std::process::Command::new(bin)
        .args([
            "-m",
            "stream",
            "-d",
            "2",
            "--export-json",
            json_path.to_str().expect("utf8 json path"),
            "-o",
            ndjson_path.to_str().expect("utf8 ndjson path"),
            "run",
            "cmd.exe",
            "/C",
            "exit",
            "0",
        ])
        .output()
        .expect("execute wstrace binary");

    assert!(
        output.status.success(),
        "wstrace stream run failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(json_path.exists(), "JSON export file was not created");
    assert!(ndjson_path.exists(), "NDJSON output file was not created");

    let json_raw = std::fs::read_to_string(&json_path).expect("read json export");
    let parsed: serde_json::Value = serde_json::from_str(&json_raw).expect("valid JSON array");
    assert!(parsed.is_array());

    let ndjson_raw = std::fs::read_to_string(&ndjson_path).expect("read ndjson");
    for line in ndjson_raw.lines().filter(|l| !l.trim().is_empty()) {
        let _: serde_json::Value = serde_json::from_str(line).expect("valid NDJSON line");
    }

    let _ = std::fs::remove_file(&json_path);
    let _ = std::fs::remove_file(&ndjson_path);
}

#[test]
fn test_e2e_missing_binary_exits_nonzero() {
    let bin = env!("CARGO_BIN_EXE_wstrace");
    let output = std::process::Command::new(bin)
        .args(["-m", "stream", "run", "wstrace_missing_binary_xyz_999.exe"])
        .output()
        .expect("execute wstrace binary");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Failed to spawn process"),
        "Expected descriptive spawn error, got: {}",
        stderr
    );
}

#[test]
fn test_e2e_invalid_category_rejected() {
    let bin = env!("CARGO_BIN_EXE_wstrace");
    let output = std::process::Command::new(bin)
        .args(["-m", "stream", "-c", "invalid_category_xyz", "all"])
        .output()
        .expect("execute wstrace binary");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Invalid category"),
        "Expected Invalid category error, got: {}",
        stderr
    );
}

#[test]
fn test_e2e_stream_category_filter_enforced() {
    let bin = env!("CARGO_BIN_EXE_wstrace");
    let json_path =
        std::env::temp_dir().join(format!("wstrace_e2e_cat_{}.json", std::process::id()));

    let output = std::process::Command::new(bin)
        .args([
            "-m",
            "stream",
            "-c",
            "net",
            "-d",
            "2",
            "--export-json",
            json_path.to_str().expect("utf8 json path"),
            "run",
            "cmd.exe",
            "/C",
            "exit",
            "0",
        ])
        .output()
        .expect("execute wstrace binary");

    assert!(output.status.success());
    let raw = std::fs::read_to_string(&json_path).expect("read json");
    let events: Vec<serde_json::Value> = serde_json::from_str(&raw).expect("valid JSON");
    for ev in &events {
        assert_eq!(
            ev["category"].as_str(),
            Some("Network"),
            "Non-Network event leaked through -c net in stream mode: {:?}",
            ev
        );
    }
    let _ = std::fs::remove_file(&json_path);
}

#[test]
#[ignore = "TDD: enabled when --error-code is implemented"]
fn test_cli_exposes_error_code_filter_flag() {
    use clap::Parser;
    use wstrace::cli::Cli;

    let parsed = Cli::try_parse_from(["wstrace", "--error-code", "5", "all"]);
    assert!(
        parsed.is_ok(),
        "--error-code flag must be supported by CLI parser"
    );
}

#[test]
#[ignore = "TDD: enabled when --summary-stats is implemented"]
fn test_cli_exposes_summary_stats_flag() {
    use clap::Parser;
    use wstrace::cli::Cli;

    let parsed = Cli::try_parse_from(["wstrace", "--summary-stats", "all"]);
    assert!(
        parsed.is_ok(),
        "--summary-stats flag must be supported by CLI parser"
    );
}
