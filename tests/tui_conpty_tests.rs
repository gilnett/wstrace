// Permanent Windows ConPTY interactive TUI integration tests for wstrace.
// Uses native kernel32 CreatePseudoConsole with zero external dependencies.

#![cfg(windows)]

use std::ffi::c_void;
use std::io::{Read, Write};
use std::mem::{size_of, zeroed};
use std::os::windows::io::FromRawHandle;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
const PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE: usize = 0x0002_0016;
const WAIT_OBJECT_0: u32 = 0;

#[repr(C)]
#[derive(Copy, Clone)]
struct Coord {
    x: i16,
    y: i16,
}

#[repr(C)]
struct StartupInfoW {
    cb: u32,
    lp_reserved: *mut u16,
    lp_desktop: *mut u16,
    lp_title: *mut u16,
    dw_x: u32,
    dw_y: u32,
    dw_x_size: u32,
    dw_y_size: u32,
    dw_x_count_chars: u32,
    dw_y_count_chars: u32,
    dw_fill_attribute: u32,
    dw_flags: u32,
    w_show_window: u16,
    cb_reserved2: u16,
    lp_reserved2: *mut u8,
    h_std_input: *mut c_void,
    h_std_output: *mut c_void,
    h_std_error: *mut c_void,
}

#[repr(C)]
struct StartupInfoExW {
    startup_info: StartupInfoW,
    lp_attribute_list: *mut c_void,
}

#[repr(C)]
struct ProcessInformation {
    h_process: *mut c_void,
    h_thread: *mut c_void,
    dw_process_id: u32,
    dw_thread_id: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreatePipe(
        h_read_pipe: *mut *mut c_void,
        h_write_pipe: *mut *mut c_void,
        lp_pipe_attributes: *mut c_void,
        n_size: u32,
    ) -> i32;
    fn CreatePseudoConsole(
        size: Coord,
        h_input: *mut c_void,
        h_output: *mut c_void,
        dw_flags: u32,
        ph_pc: *mut *mut c_void,
    ) -> i32;
    fn ClosePseudoConsole(h_pc: *mut c_void);
    fn InitializeProcThreadAttributeList(
        lp_attribute_list: *mut c_void,
        dw_attribute_count: u32,
        dw_flags: u32,
        lp_size: *mut usize,
    ) -> i32;
    fn UpdateProcThreadAttribute(
        lp_attribute_list: *mut c_void,
        dw_flags: u32,
        attribute: usize,
        lp_value: *mut c_void,
        cb_size: usize,
        lp_previous_value: *mut c_void,
        lp_return_size: *mut usize,
    ) -> i32;
    fn DeleteProcThreadAttributeList(lp_attribute_list: *mut c_void);
    fn CreateProcessW(
        lp_application_name: *const u16,
        lp_command_line: *mut u16,
        lp_process_attributes: *mut c_void,
        lp_thread_attributes: *mut c_void,
        b_inherit_handles: i32,
        dw_creation_flags: u32,
        lp_environment: *mut c_void,
        lp_current_directory: *const u16,
        lp_startup_info: *mut StartupInfoExW,
        lp_process_information: *mut ProcessInformation,
    ) -> i32;
    fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
    fn GetExitCodeProcess(h_process: *mut c_void, lp_exit_code: *mut u32) -> i32;
    fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;
    fn CloseHandle(h_object: *mut c_void) -> i32;
}

/// Strips ANSI CSI/OSC/ESC sequences from ConPTY output while converting
/// cursor-forward (`CSI n C`) sequences into spaces so rendered text stays readable.
fn strip_ansi(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1B {
            i += 1;
            if i >= bytes.len() {
                break;
            }
            if bytes[i] == b'[' {
                // CSI sequence: ends at byte in 0x40..=0x7E
                i += 1;
                while i < bytes.len() && !(0x40..=0x7E).contains(&bytes[i]) {
                    i += 1;
                }
                if i < bytes.len() {
                    if bytes[i] == b'C' {
                        out.push(' ');
                    }
                    i += 1;
                }
            } else if bytes[i] == b']' {
                // OSC sequence: ends at BEL (0x07) or ST (ESC \)
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == 0x07 {
                        i += 1;
                        break;
                    }
                    if bytes[i] == 0x1B && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
            } else {
                i += 1;
            }
        } else {
            let ch = input[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn run_in_conpty(args: &[&str], keystrokes: &[(&[u8], u64)], timeout_ms: u32) -> (u32, String) {
    let bin = env!("CARGO_BIN_EXE_wstrace");
    let mut cmdline = format!("\"{}\"", bin);
    for a in args {
        cmdline.push(' ');
        if a.contains(' ') {
            cmdline.push('"');
            cmdline.push_str(a);
            cmdline.push('"');
        } else {
            cmdline.push_str(a);
        }
    }
    let mut cmd_utf16: Vec<u16> = cmdline.encode_utf16().chain(std::iter::once(0)).collect();

    let (mut in_read, mut in_write) = (null_mut(), null_mut());
    let (mut out_read, mut out_write) = (null_mut(), null_mut());
    let mut h_pc: *mut c_void = null_mut();

    // SAFETY: Standard Win32 ConPTY creation and process launch with valid handles and cleanup.
    unsafe {
        assert_ne!(CreatePipe(&mut in_read, &mut in_write, null_mut(), 0), 0);
        assert_ne!(CreatePipe(&mut out_read, &mut out_write, null_mut(), 0), 0);
        let hr = CreatePseudoConsole(Coord { x: 120, y: 30 }, in_read, out_write, 0, &mut h_pc);
        assert_eq!(hr, 0, "CreatePseudoConsole failed with HRESULT {}", hr);
        CloseHandle(in_read);
        CloseHandle(out_write);

        let mut attr_size: usize = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut attr_size);
        let mut attr_buf = vec![0u8; attr_size];
        assert_ne!(
            InitializeProcThreadAttributeList(attr_buf.as_mut_ptr().cast(), 1, 0, &mut attr_size),
            0
        );
        assert_ne!(
            UpdateProcThreadAttribute(
                attr_buf.as_mut_ptr().cast(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                h_pc,
                size_of::<*mut c_void>(),
                null_mut(),
                null_mut(),
            ),
            0
        );

        let mut si: StartupInfoExW = zeroed();
        si.startup_info.cb = size_of::<StartupInfoExW>() as u32;
        si.startup_info.dw_flags = STARTF_USESTDHANDLES;
        si.lp_attribute_list = attr_buf.as_mut_ptr().cast();
        let mut pi: ProcessInformation = zeroed();

        assert_ne!(
            CreateProcessW(
                null(),
                cmd_utf16.as_mut_ptr(),
                null_mut(),
                null_mut(),
                0,
                EXTENDED_STARTUPINFO_PRESENT,
                null_mut(),
                null(),
                &mut si,
                &mut pi,
            ),
            0,
            "CreateProcessW failed for {}",
            cmdline
        );

        DeleteProcThreadAttributeList(attr_buf.as_mut_ptr().cast());

        let captured = Arc::new(Mutex::new(Vec::<u8>::new()));
        let cap_clone = Arc::clone(&captured);
        let mut reader = std::fs::File::from_raw_handle(out_read);
        let reader_thread = thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if let Ok(mut guard) = cap_clone.lock() {
                    guard.extend_from_slice(&buf[..n]);
                }
            }
        });

        let mut writer = std::fs::File::from_raw_handle(in_write);
        if !keystrokes.is_empty() {
            // Wait deterministically until the TUI renders its first frame (up to 3s)
            // so slow CI runners never drop the first shortcut keystroke.
            let ready_deadline = std::time::Instant::now() + Duration::from_secs(3);
            while std::time::Instant::now() < ready_deadline {
                let ready = captured
                    .lock()
                    .map(|g| strip_ansi(&String::from_utf8_lossy(&g)).contains("Event Stream"))
                    .unwrap_or(false);
                if ready {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        for (keys, delay_ms) in keystrokes {
            thread::sleep(Duration::from_millis(*delay_ms));
            let _ = writer.write_all(keys);
            let _ = writer.flush();
        }

        let wait = WaitForSingleObject(pi.h_process, timeout_ms);
        if wait != WAIT_OBJECT_0 {
            TerminateProcess(pi.h_process, 1);
        }
        let mut exit_code: u32 = 999;
        GetExitCodeProcess(pi.h_process, &mut exit_code);

        drop(writer);
        ClosePseudoConsole(h_pc);
        CloseHandle(pi.h_process);
        CloseHandle(pi.h_thread);
        let _ = reader_thread.join();

        let raw = captured
            .lock()
            .map(|g| String::from_utf8_lossy(&g).into_owned())
            .unwrap_or_default();
        (exit_code, strip_ansi(&raw))
    }
}

#[test]
fn test_tui_conpty_renders_panes_and_handles_all_shortcuts() {
    let keystrokes: &[(&[u8], u64)] = &[
        (b"\t", 200),   // Tab -> [CAT: FILE]
        (b"f", 200),    // f -> [FAILURES ONLY]
        (b" ", 200),    // Space -> [PAUSED]
        (b" ", 200),    // Space -> [LIVE]
        (b"j", 150),    // Down
        (b"k", 150),    // Up
        (b"\x18", 200), // Ctrl+X -> clear
        (b"q", 200),    // q -> quit
    ];
    let (exit_code, screen) = run_in_conpty(&["-m", "tui", "all"], keystrokes, 5000);
    assert_eq!(
        exit_code, 0,
        "TUI exited with non-zero status: {}",
        exit_code
    );
    assert!(
        screen.contains("wstrace"),
        "Missing wstrace header in TUI output"
    );
    assert!(screen.contains("Event Stream"), "Missing Event Stream pane");
    assert!(
        screen.contains("Event Inspector"),
        "Missing Event Inspector pane"
    );
    assert!(
        screen.contains("[CAT: FILE]") || screen.contains("FILE]"),
        "Tab shortcut did not switch category to FILE"
    );
    assert!(
        screen.contains("FAILURES ONLY"),
        "f shortcut did not toggle [FAILURES ONLY]"
    );
    assert!(
        screen.contains("PAUSED"),
        "Space shortcut did not toggle [PAUSED]"
    );
    assert!(
        screen.contains("LIVE"),
        "Space shortcut did not resume [LIVE]"
    );
}

#[test]
fn test_tui_conpty_category_duration_and_json_export() {
    let json_path =
        std::env::temp_dir().join(format!("wstrace_tui_cat_{}.json", std::process::id()));
    let json_str = json_path.to_str().expect("utf8 path").to_string();

    // No quit keystroke: -d 2 must terminate the TUI automatically
    let (exit_code, screen) = run_in_conpty(
        &[
            "-m",
            "tui",
            "-c",
            "net",
            "-d",
            "2",
            "--export-json",
            &json_str,
            "all",
        ],
        &[],
        6000,
    );
    assert_eq!(exit_code, 0, "TUI -d 2 did not exit cleanly");
    assert!(
        screen.contains("[CAT: NET]"),
        "TUI did not start with -c net category badge"
    );
    assert!(json_path.exists(), "TUI --export-json file was not created");

    let raw = std::fs::read_to_string(&json_path).expect("read exported json");
    let events: Vec<serde_json::Value> = serde_json::from_str(&raw).expect("valid JSON array");
    for ev in &events {
        assert_eq!(
            ev["category"].as_str(),
            Some("Network"),
            "Non-Network event leaked through -c net filter: {:?}",
            ev
        );
    }

    let _ = std::fs::remove_file(&json_path);
}

#[test]
fn test_tui_conpty_failures_only_and_ndjson_output() {
    let ndjson_path =
        std::env::temp_dir().join(format!("wstrace_tui_fail_{}.ndjson", std::process::id()));
    let ndjson_str = ndjson_path.to_str().expect("utf8 path").to_string();

    let (exit_code, screen) = run_in_conpty(
        &[
            "-m",
            "tui",
            "-f",
            "-d",
            "2",
            "-o",
            &ndjson_str,
            "run",
            "cmd.exe",
            "/C",
            "exit",
            "1",
        ],
        &[],
        6000,
    );
    assert_eq!(exit_code, 0, "TUI -f -o run did not exit cleanly");
    assert!(
        screen.contains("[FAILURES ONLY]"),
        "TUI did not display [FAILURES ONLY] badge"
    );
    assert!(ndjson_path.exists(), "TUI -o NDJSON file was not created");

    let raw = std::fs::read_to_string(&ndjson_path).expect("read ndjson");
    for line in raw.lines().filter(|l| !l.trim().is_empty()) {
        let ev: serde_json::Value = serde_json::from_str(line).expect("valid NDJSON line");
        assert_eq!(
            ev["is_failure"].as_bool(),
            Some(true),
            "Non-failure event written to -o NDJSON under -f: {:?}",
            ev
        );
    }

    let _ = std::fs::remove_file(&ndjson_path);
}
