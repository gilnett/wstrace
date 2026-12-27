// TDD tests for E-2 ProcessMetadata LRU cache and F-1 non-destructive Capture-All store (PR 0b).

use std::fs;
use std::path::PathBuf;

use wstrace::event::{EventCategory, TraceEvent};
use wstrace::tui::app::App;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn test_capture_all_switching_filters_preserves_underlying_events() {
    let mut app = App::new(100, "demo.exe".to_string(), false, None, None, 1_000);
    app.push_event(TraceEvent::new(
        1,
        100,
        1,
        EventCategory::FileSystem,
        "NtCreateFile",
        "C:\\ok.txt",
        "STATUS_SUCCESS",
        false,
    ));
    app.push_event(TraceEvent::new(
        2,
        100,
        1,
        EventCategory::Registry,
        "RegOpenKeyExW",
        "HKCU\\Software\\Test",
        "ERROR_ACCESS_DENIED (0x00000005)",
        true,
    ));
    app.push_event(TraceEvent::new(
        3,
        100,
        1,
        EventCategory::Network,
        "TcpConnect",
        "127.0.0.1:443",
        "STATUS_SUCCESS",
        false,
    ));

    assert_eq!(app.events.len(), 3);
    assert_eq!(app.filtered_count(), 3);

    // Narrow to failures only: underlying store must keep all 3 events.
    app.toggle_failures_only();
    assert_eq!(app.events.len(), 3);
    assert_eq!(app.filtered_count(), 1);

    // Cycle category to FileSystem while failures-only is active: 0 shown, 3 stored.
    app.cycle_category();
    assert_eq!(app.events.len(), 3);
    assert_eq!(app.filtered_count(), 0);

    // Restore filters: all 3 events must reappear intact.
    app.toggle_failures_only();
    app.filter_category = None;
    assert_eq!(app.events.len(), 3);
    assert_eq!(app.filtered_count(), 3);
}

#[test]
#[ignore = "TDD: enabled in PR 2 (feat/process-metadata-cache) when src/capture/process_meta.rs is implemented"]
fn test_process_metadata_cache_module_exists_with_unprivileged_fallback() {
    let meta_rs = repo_root().join("src/capture/process_meta.rs");
    assert!(
        meta_rs.is_file(),
        "src/capture/process_meta.rs must implement E-2 ProcessMetadata LRU cache"
    );
    let content = fs::read_to_string(&meta_rs).expect("read process_meta.rs");
    for required in [
        "ProcessMetadata",
        "ProcessMetadataCache",
        "PROCESS_QUERY_LIMITED_INFORMATION",
        "QueryFullProcessImageNameW",
    ] {
        assert!(
            content.contains(required),
            "src/capture/process_meta.rs must reference '{}'",
            required
        );
    }
}
