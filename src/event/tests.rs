use super::*;

#[test]
fn test_event_category_string_mapping() {
    assert_eq!(EventCategory::FileSystem.as_str(), "FILE");
    assert_eq!(EventCategory::Registry.as_str(), "REG");
    assert_eq!(EventCategory::Network.as_str(), "NET");
    assert_eq!(EventCategory::Process.as_str(), "PROC");
    assert_eq!(EventCategory::Memory.as_str(), "MEM");
    assert_eq!(EventCategory::Error.as_str(), "ERR");
}

#[test]
fn test_event_lifecycle_and_serialization() {
    let event = TraceEvent::new(
        1,
        4096,
        12,
        EventCategory::FileSystem,
        "NtCreateFile",
        "\\Device\\HarddiskVolume3\\Windows\\System32\\ntdll.dll",
        "STATUS_SUCCESS",
        false,
    );

    assert_eq!(event.id, 1);
    assert_eq!(event.pid, 4096);
    assert_eq!(event.tid, 12);
    assert_eq!(event.category, EventCategory::FileSystem);
    assert!(!event.is_failure);

    let serialized = serde_json::to_string(&event).expect("Serialization must succeed");
    let deserialized: TraceEvent =
        serde_json::from_str(&serialized).expect("Deserialization must succeed");

    assert_eq!(deserialized.id, event.id);
    assert_eq!(deserialized.pid, event.pid);
    assert_eq!(deserialized.operation, event.operation);
    assert_eq!(deserialized.target, event.target);
    assert_eq!(deserialized.result, event.result);
    assert_eq!(deserialized.is_failure, event.is_failure);
}

#[test]
fn test_event_builder_methods() {
    let event = TraceEvent::new(
        2,
        1000,
        1,
        EventCategory::FileSystem,
        "NtOpenFile",
        "C:\\secret.txt",
        "",
        false,
    )
    .with_duration(150)
    .with_details("handle=0x123")
    .with_status_code(5); // ERROR_ACCESS_DENIED

    assert_eq!(event.duration_us, 150);
    assert_eq!(event.details, "handle=0x123");
    assert_eq!(event.result, "ERROR_ACCESS_DENIED (0x00000005)");
    assert!(event.is_failure);

    let event_unmapped = TraceEvent::new(
        3,
        1000,
        1,
        EventCategory::FileSystem,
        "NtOpenFile",
        "C:\\file.txt",
        "",
        false,
    )
    .with_status_code(0xC000_0999);

    assert_eq!(event_unmapped.result, "0xC0000999");
    assert!(event_unmapped.is_failure);

    let event_zero_nt = TraceEvent::new(
        4,
        1000,
        1,
        EventCategory::FileSystem,
        "NtOpenFile",
        "C:\\file.txt",
        "",
        false,
    )
    .with_status_code(0);

    assert_eq!(event_zero_nt.result, "STATUS_SUCCESS (0x00000000)");
    assert!(!event_zero_nt.is_failure);

    let event_zero_win32 = TraceEvent::new(
        5,
        1000,
        1,
        EventCategory::FileSystem,
        "CreateFileW",
        "C:\\file.txt",
        "",
        false,
    )
    .with_status_code(0);

    assert_eq!(event_zero_win32.result, "ERROR_SUCCESS (0x00000000)");
    assert!(!event_zero_win32.is_failure);

    let event_explicit_nt = TraceEvent::new(
        6,
        1000,
        1,
        EventCategory::FileSystem,
        "CustomFileOp",
        "C:\\file.txt",
        "",
        false,
    )
    .with_ntstatus(0);

    assert_eq!(event_explicit_nt.result, "STATUS_SUCCESS (0x00000000)");
    assert!(!event_explicit_nt.is_failure);

    let event_unmapped_nt_info = TraceEvent::new(
        7,
        1000,
        1,
        EventCategory::FileSystem,
        "NtQueryInformationFile",
        "C:\\file.txt",
        "",
        false,
    )
    .with_status_code(0x4000_0999);

    assert_eq!(event_unmapped_nt_info.result, "0x40000999");
    assert!(!event_unmapped_nt_info.is_failure);

    let event_unmapped_nt_warn = TraceEvent::new(
        8,
        1000,
        1,
        EventCategory::FileSystem,
        "NtReadFile",
        "C:\\file.txt",
        "",
        false,
    )
    .with_status_code(0x8000_0999);

    assert_eq!(event_unmapped_nt_warn.result, "0x80000999");
    assert!(event_unmapped_nt_warn.is_failure);
}

#[test]
fn test_current_timestamp_format_and_bounds() {
    let ts = current_timestamp();
    assert_eq!(ts.len(), 12, "Expected HH:MM:SS.mmm format, got '{}'", ts);
    assert_eq!(&ts[2..3], ":");
    assert_eq!(&ts[5..6], ":");
    assert_eq!(&ts[8..9], ".");
    let hh: u32 = ts[0..2].parse().expect("valid hour");
    let mm: u32 = ts[3..5].parse().expect("valid minute");
    let ss: u32 = ts[6..8].parse().expect("valid second");
    let ms: u32 = ts[9..12].parse().expect("valid millisecond");
    assert!(hh <= 23);
    assert!(mm <= 59);
    assert!(ss <= 59);
    assert!(ms <= 999);
}

#[test]
fn test_sanitize_terminal_text_strips_ansi_c0_c1_and_bidi() {
    assert_eq!(
        sanitize_terminal_text("C:\\Windows\\notepad.exe"),
        "C:\\Windows\\notepad.exe"
    );
    assert_eq!(
        sanitize_terminal_text("\x1b[31mfake\x1b[0m"),
        "?[31mfake?[0m"
    );
    assert_eq!(
        sanitize_terminal_text("line1\r\nline2\t\x00\x7f"),
        "line1??line2???"
    );
    assert_eq!(
        sanitize_terminal_text("a\u{009B}2Jb\u{009D}52;c;X"),
        "a?2Jb?52;c;X"
    );
    assert_eq!(sanitize_terminal_text("doc\u{202E}gpj.exe"), "doc?gpj.exe");
}

#[test]
fn test_trace_event_json_roundtrip_and_categories() {
    let categories = [
        (EventCategory::FileSystem, "FILE"),
        (EventCategory::Registry, "REG"),
        (EventCategory::Network, "NET"),
        (EventCategory::Process, "PROC"),
        (EventCategory::Memory, "MEM"),
        (EventCategory::Error, "ERR"),
    ];
    for (cat, label) in categories {
        assert_eq!(cat.as_str(), label);
    }

    let ev = TraceEvent::new(
        42,
        1234,
        5678,
        EventCategory::Network,
        "TcpConnect",
        "127.0.0.1:443",
        "STATUS_SUCCESS",
        false,
    );
    let json = serde_json::to_string(&ev).expect("serialize TraceEvent");
    let decoded: TraceEvent = serde_json::from_str(&json).expect("deserialize TraceEvent");
    assert_eq!(decoded.id, 42);
    assert_eq!(decoded.pid, 1234);
    assert_eq!(decoded.tid, 5678);
    assert_eq!(decoded.category, EventCategory::Network);
    assert_eq!(decoded.target, "127.0.0.1:443");
}

#[test]
fn test_sanitize_terminal_text_cow_borrows_clean_text() {
    let clean = "C:\\Windows\\System32\\ntdll.dll";
    let res = sanitize_terminal_text_cow(clean);
    assert!(matches!(res, std::borrow::Cow::Borrowed(_)));
    assert_eq!(res.as_ref(), clean);

    let dirty = "bad\x1b[31mseq";
    let res_dirty = sanitize_terminal_text_cow(dirty);
    assert!(matches!(res_dirty, std::borrow::Cow::Owned(_)));
    assert_eq!(res_dirty.as_ref(), "bad?[31mseq");
}

#[test]
fn test_trace_event_is_send_sync_static() {
    fn assert_send_sync_static<T: Send + Sync + 'static>() {}
    assert_send_sync_static::<TraceEvent>();
    assert_send_sync_static::<EventCategory>();
}

#[test]
fn test_trace_event_ndjson_field_stability() {
    let ev = TraceEvent::new(
        99,
        2048,
        77,
        EventCategory::Registry,
        "RegOpenKeyExW",
        "HKLM\\SOFTWARE\\Microsoft",
        "ERROR_SUCCESS (0x00000000)",
        false,
    )
    .with_duration(42)
    .with_details("key=test");

    let value: serde_json::Value =
        serde_json::to_value(&ev).expect("TraceEvent must serialize to JSON object");
    let obj = value.as_object().expect("must be JSON object");
    for field in [
        "id",
        "timestamp",
        "pid",
        "tid",
        "category",
        "operation",
        "target",
        "result",
        "duration_us",
        "is_failure",
        "details",
    ] {
        assert!(
            obj.contains_key(field),
            "Serialized TraceEvent must retain field '{}'",
            field
        );
    }
}
