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

const CONPTY_WIDTH: usize = 120;
const CONPTY_HEIGHT: usize = 30;
const MAX_REP_COUNT: usize = CONPTY_WIDTH * CONPTY_HEIGHT * 2;

struct ConPtyOutput {
    exit_code: u32,
    snapshots: Vec<String>,
    screen: String,
}

/// Stateful ECMA-48 / ConPTY virtual terminal screen reconstructor.
/// Preserves untouched cells across cursor-forward (`CSI n C`) diffs and
/// flushes dirty rows chronologically before erases, screen switches,
/// row changes, or backward horizontal cursor moves.
struct VirtualTerminal {
    width: usize,
    height: usize,
    primary: Vec<char>,
    alternate: Vec<char>,
    in_alt: bool,
    dirty_rows: Vec<bool>,
    row: usize,
    col: usize,
    saved_cursor: (usize, usize),
    alt_saved_cursor: (usize, usize),
    pending_wrap: bool,
    last_char: Option<char>,
    snapshots: Vec<String>,
}

impl VirtualTerminal {
    fn new() -> Self {
        let size = CONPTY_WIDTH * CONPTY_HEIGHT;
        Self {
            width: CONPTY_WIDTH,
            height: CONPTY_HEIGHT,
            primary: vec![' '; size],
            alternate: vec![' '; size],
            in_alt: false,
            dirty_rows: vec![false; CONPTY_HEIGHT],
            row: 0,
            col: 0,
            saved_cursor: (0, 0),
            alt_saved_cursor: (0, 0),
            pending_wrap: false,
            last_char: None,
            snapshots: Vec::new(),
        }
    }

    fn from_bytes(bytes: &[u8]) -> Self {
        let mut vt = Self::new();
        vt.feed_bytes(bytes);
        vt
    }

    fn active_grid(&self) -> &[char] {
        if self.in_alt {
            &self.alternate
        } else {
            &self.primary
        }
    }

    fn active_grid_mut(&mut self) -> &mut [char] {
        if self.in_alt {
            &mut self.alternate
        } else {
            &mut self.primary
        }
    }

    fn row_trimmed(&self, r: usize) -> String {
        let start = r * self.width;
        let end = start + self.width;
        let raw: String = self.active_grid()[start..end].iter().collect();
        raw.trim_end_matches(' ').to_string()
    }

    fn flush_dirty_rows(&mut self) {
        for r in 0..self.height {
            if self.dirty_rows[r] {
                let line = self.row_trimmed(r);
                if !line.is_empty() {
                    self.snapshots.push(line);
                }
                self.dirty_rows[r] = false;
            }
        }
    }

    fn enter_alt_screen(&mut self, save_cursor: bool, clear_alt: bool) {
        if !self.in_alt {
            if save_cursor {
                self.alt_saved_cursor = (self.row, self.col);
            }
            self.in_alt = true;
            if clear_alt {
                self.alternate.fill(' ');
                self.row = 0;
                self.col = 0;
            }
            self.dirty_rows.fill(false);
            self.pending_wrap = false;
            self.last_char = None;
        }
    }

    fn leave_alt_screen(&mut self, restore_cursor: bool) {
        if self.in_alt {
            self.in_alt = false;
            if restore_cursor {
                self.row = self.alt_saved_cursor.0.min(self.height - 1);
                self.col = self.alt_saved_cursor.1.min(self.width - 1);
            }
            self.dirty_rows.fill(false);
            self.pending_wrap = false;
            self.last_char = None;
        }
    }

    fn scroll_up_one(&mut self) {
        let w = self.width;
        let h = self.height;
        let grid = self.active_grid_mut();
        grid.copy_within(w.., 0);
        grid[(h - 1) * w..].fill(' ');
    }

    fn scroll_down_one(&mut self) {
        let w = self.width;
        let h = self.height;
        let grid = self.active_grid_mut();
        grid.copy_within(0..(h - 1) * w, w);
        grid[..w].fill(' ');
    }

    fn line_feed(&mut self) {
        self.flush_dirty_rows();
        if self.row + 1 < self.height {
            self.row += 1;
        } else {
            self.scroll_up_one();
        }
        self.pending_wrap = false;
    }

    fn reverse_index(&mut self) {
        self.flush_dirty_rows();
        if self.row > 0 {
            self.row -= 1;
        } else {
            self.scroll_down_one();
        }
        self.pending_wrap = false;
    }

    fn put_char(&mut self, ch: char) {
        if self.pending_wrap {
            self.col = 0;
            self.line_feed();
        }
        let idx = self.row * self.width + self.col;
        self.active_grid_mut()[idx] = ch;
        self.dirty_rows[self.row] = true;
        self.last_char = Some(ch);
        if self.col + 1 < self.width {
            self.col += 1;
            self.pending_wrap = false;
        } else {
            self.pending_wrap = true;
        }
    }

    fn feed_bytes(&mut self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        self.feed_str(&text);
    }

    fn feed_str(&mut self, input: &str) {
        let bytes = input.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                0x1B => {
                    i = self.handle_esc(bytes, i);
                }
                b'\r' => {
                    if self.col > 0 {
                        self.flush_dirty_rows();
                    }
                    self.col = 0;
                    self.pending_wrap = false;
                    i += 1;
                }
                b'\n' | 0x0B | 0x0C => {
                    self.line_feed();
                    i += 1;
                }
                0x08 => {
                    self.flush_dirty_rows();
                    self.col = self.col.saturating_sub(1);
                    self.pending_wrap = false;
                    i += 1;
                }
                b'\t' => {
                    self.col = ((self.col / 8 + 1) * 8).min(self.width - 1);
                    self.pending_wrap = false;
                    i += 1;
                }
                b if b < 0x20 || b == 0x7F => {
                    i += 1;
                }
                b if b < 0x80 => {
                    self.put_char(b as char);
                    i += 1;
                }
                _ => {
                    if let Some(ch) = input[i..].chars().next() {
                        self.put_char(ch);
                        i += ch.len_utf8();
                    } else {
                        i += 1;
                    }
                }
            }
        }
    }

    fn handle_esc(&mut self, bytes: &[u8], start: usize) -> usize {
        let mut i = start + 1;
        if i >= bytes.len() {
            return i;
        }
        match bytes[i] {
            b'[' => self.handle_csi(bytes, i + 1),
            b']' => {
                // OSC: terminated by BEL (0x07) or ST (ESC \)
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == 0x07 {
                        return i + 1;
                    }
                    if bytes[i] == 0x1B && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                        return i + 2;
                    }
                    i += 1;
                }
                i
            }
            b'P' | b'^' | b'_' => {
                // DCS / PM / APC: terminated by ST (ESC \)
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == 0x1B && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                        return i + 2;
                    }
                    i += 1;
                }
                i
            }
            b'7' => {
                self.saved_cursor = (self.row, self.col);
                i + 1
            }
            b'8' => {
                let target_row = self.saved_cursor.0.min(self.height - 1);
                let target_col = self.saved_cursor.1.min(self.width - 1);
                if target_row != self.row || target_col < self.col {
                    self.flush_dirty_rows();
                }
                self.row = target_row;
                self.col = target_col;
                self.pending_wrap = false;
                i + 1
            }
            b'M' => {
                self.reverse_index();
                i + 1
            }
            _ => {
                // Generic ECMA-48 ESC + intermediate bytes (0x20..=0x2F) + final byte (0x30..=0x7E)
                while i < bytes.len() && (0x20..=0x2F).contains(&bytes[i]) {
                    i += 1;
                }
                if i < bytes.len() && (0x30..=0x7E).contains(&bytes[i]) {
                    i += 1;
                }
                i
            }
        }
    }

    fn handle_csi(&mut self, bytes: &[u8], mut i: usize) -> usize {
        if i >= bytes.len() {
            return i;
        }
        let mut private_prefix: Option<u8> = None;
        if matches!(bytes[i], b'?' | b'>' | b'<' | b'=' | b'!') {
            private_prefix = Some(bytes[i]);
            i += 1;
        }

        let param_start = i;
        while i < bytes.len() && (0x30..=0x3F).contains(&bytes[i]) {
            if matches!(bytes[i], b'<'..=b'?') {
                private_prefix = Some(bytes[i]);
            }
            i += 1;
        }
        let param_bytes = &bytes[param_start..i];

        let inter_start = i;
        while i < bytes.len() && (0x20..=0x2F).contains(&bytes[i]) {
            i += 1;
        }
        let has_intermediates = i > inter_start;

        if i >= bytes.len() || !(0x40..=0x7E).contains(&bytes[i]) {
            return i;
        }
        let final_byte = bytes[i];
        i += 1;

        let params: Vec<Option<usize>> = if param_bytes.is_empty() {
            Vec::new()
        } else {
            let raw = String::from_utf8_lossy(param_bytes);
            raw.split(';')
                .map(|part| {
                    let head = part.split(':').next().unwrap_or("");
                    if head.is_empty() {
                        None
                    } else {
                        head.parse::<usize>().ok()
                    }
                })
                .collect()
        };

        if private_prefix.is_some() || has_intermediates {
            if private_prefix == Some(b'?')
                && !has_intermediates
                && matches!(final_byte, b'h' | b'l')
            {
                for p in params.iter().flatten() {
                    if matches!(*p, 1049 | 47 | 1047) {
                        self.flush_dirty_rows();
                        if final_byte == b'h' {
                            self.enter_alt_screen(*p == 1049, *p == 1049 || *p == 1047);
                        } else {
                            self.leave_alt_screen(*p == 1049);
                        }
                    }
                }
            }
            return i;
        }

        let param_1 = |idx: usize| -> usize {
            params
                .get(idx)
                .copied()
                .flatten()
                .filter(|&v| v > 0)
                .unwrap_or(1)
        };
        let param_0 = |idx: usize| -> usize { params.get(idx).copied().flatten().unwrap_or(0) };

        match final_byte {
            b'H' | b'f' => {
                let target_row = param_1(0).saturating_sub(1).min(self.height - 1);
                let target_col = param_1(1).saturating_sub(1).min(self.width - 1);
                if target_row != self.row || target_col < self.col {
                    self.flush_dirty_rows();
                }
                self.row = target_row;
                self.col = target_col;
                self.pending_wrap = false;
            }
            b'A' => {
                let target_row = self.row.saturating_sub(param_1(0));
                if target_row != self.row {
                    self.flush_dirty_rows();
                }
                self.row = target_row;
                self.pending_wrap = false;
            }
            b'B' => {
                let target_row = self.row.saturating_add(param_1(0)).min(self.height - 1);
                if target_row != self.row {
                    self.flush_dirty_rows();
                }
                self.row = target_row;
                self.pending_wrap = false;
            }
            b'C' => {
                self.col = self.col.saturating_add(param_1(0)).min(self.width - 1);
                self.pending_wrap = false;
            }
            b'D' => {
                self.flush_dirty_rows();
                self.col = self.col.saturating_sub(param_1(0));
                self.pending_wrap = false;
            }
            b'E' => {
                self.flush_dirty_rows();
                self.row = self.row.saturating_add(param_1(0)).min(self.height - 1);
                self.col = 0;
                self.pending_wrap = false;
            }
            b'F' => {
                self.flush_dirty_rows();
                self.row = self.row.saturating_sub(param_1(0));
                self.col = 0;
                self.pending_wrap = false;
            }
            b'G' => {
                let target_col = param_1(0).saturating_sub(1).min(self.width - 1);
                if target_col < self.col {
                    self.flush_dirty_rows();
                }
                self.col = target_col;
                self.pending_wrap = false;
            }
            b'd' => {
                let target_row = param_1(0).saturating_sub(1).min(self.height - 1);
                if target_row != self.row {
                    self.flush_dirty_rows();
                }
                self.row = target_row;
                self.pending_wrap = false;
            }
            b'b' => {
                let n = param_1(0).min(MAX_REP_COUNT);
                if let Some(ch) = self.last_char {
                    for _ in 0..n {
                        self.put_char(ch);
                    }
                }
            }
            b'@' => {
                self.flush_dirty_rows();
                let n = param_1(0).min(self.width - self.col);
                let row_start = self.row * self.width;
                let col = self.col;
                let w = self.width;
                let grid = self.active_grid_mut();
                if col + n < w {
                    grid.copy_within(row_start + col..row_start + w - n, row_start + col + n);
                }
                grid[row_start + col..row_start + col + n].fill(' ');
                self.dirty_rows[self.row] = true;
                self.pending_wrap = false;
            }
            b'P' => {
                self.flush_dirty_rows();
                let n = param_1(0).min(self.width - self.col);
                let row_start = self.row * self.width;
                let col = self.col;
                let w = self.width;
                let grid = self.active_grid_mut();
                if col + n < w {
                    grid.copy_within(row_start + col + n..row_start + w, row_start + col);
                }
                grid[row_start + w - n..row_start + w].fill(' ');
                self.dirty_rows[self.row] = true;
                self.pending_wrap = false;
            }
            b'X' => {
                self.flush_dirty_rows();
                let n = param_1(0).min(self.width - self.col);
                let start = self.row * self.width + self.col;
                self.active_grid_mut()[start..start + n].fill(' ');
                self.dirty_rows[self.row] = true;
                self.pending_wrap = false;
            }
            b'K' => {
                self.flush_dirty_rows();
                let mode = param_0(0);
                let row_start = self.row * self.width;
                let col = self.col;
                let w = self.width;
                let grid = self.active_grid_mut();
                match mode {
                    0 => grid[row_start + col..row_start + w].fill(' '),
                    1 => grid[row_start..=row_start + col].fill(' '),
                    2 => grid[row_start..row_start + w].fill(' '),
                    _ => {}
                }
                self.dirty_rows[self.row] = true;
                self.pending_wrap = false;
            }
            b'J' => {
                self.flush_dirty_rows();
                let mode = param_0(0);
                let cursor_idx = self.row * self.width + self.col;
                let total = self.width * self.height;
                let grid = self.active_grid_mut();
                match mode {
                    0 => grid[cursor_idx..total].fill(' '),
                    1 => grid[..=cursor_idx].fill(' '),
                    2 | 3 => grid[..total].fill(' '),
                    _ => {}
                }
                self.pending_wrap = false;
            }
            b's' => {
                self.saved_cursor = (self.row, self.col);
            }
            b'u' => {
                let target_row = self.saved_cursor.0.min(self.height - 1);
                let target_col = self.saved_cursor.1.min(self.width - 1);
                if target_row != self.row || target_col < self.col {
                    self.flush_dirty_rows();
                }
                self.row = target_row;
                self.col = target_col;
                self.pending_wrap = false;
            }
            _ => {}
        }

        i
    }

    fn finish(mut self) -> Vec<String> {
        for r in 0..self.height {
            let line = self.row_trimmed(r);
            if !line.is_empty() {
                self.snapshots.push(line);
            }
            self.dirty_rows[r] = false;
        }
        self.snapshots
    }
}

fn run_in_conpty(args: &[&str], keystrokes: &[(&[u8], u64)], timeout_ms: u32) -> (u32, String) {
    let out = run_in_conpty_output(args, keystrokes, timeout_ms);
    (out.exit_code, out.screen)
}

fn run_in_conpty_output(
    args: &[&str],
    keystrokes: &[(&[u8], u64)],
    timeout_ms: u32,
) -> ConPtyOutput {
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
                    .map(|g| {
                        let screen = VirtualTerminal::from_bytes(&g).finish().join("\n");
                        screen.contains("Event Stream")
                    })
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

        let raw = captured.lock().map(|g| g.clone()).unwrap_or_default();
        let snapshots = VirtualTerminal::from_bytes(&raw).finish();
        let screen = snapshots.join("\n");
        ConPtyOutput {
            exit_code,
            snapshots,
            screen,
        }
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
    let output = run_in_conpty_output(&["-m", "tui", "all"], keystrokes, 5000);
    assert_eq!(
        output.exit_code, 0,
        "TUI exited with non-zero status: {}",
        output.exit_code
    );
    assert!(
        output.screen.contains("wstrace"),
        "Missing wstrace header in TUI output"
    );
    assert!(
        output.screen.contains("Event Stream"),
        "Missing Event Stream pane"
    );
    assert!(
        output.screen.contains("Event Inspector"),
        "Missing Event Inspector pane"
    );
    assert!(
        output.screen.contains("[CAT: FILE]"),
        "Tab shortcut did not switch category to FILE"
    );
    assert!(
        output.screen.contains("[FAILURES ONLY]"),
        "f shortcut did not toggle [FAILURES ONLY]"
    );
    let paused_idx = output
        .snapshots
        .iter()
        .position(|s| s.contains("[PAUSED]"))
        .expect("Space shortcut did not toggle [PAUSED]");
    assert!(
        output.snapshots[paused_idx + 1..]
            .iter()
            .any(|s| s.contains("[LIVE]")),
        "Space shortcut did not resume [LIVE] after [PAUSED]"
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

#[test]
fn test_virtual_terminal_reconstructs_zero_shift_tab_diff() {
    // Frame 1 renders [CAT: ALL] at col 20; Frame 2 writes FI\x1b[1CE] at the same column.
    let stream = b"\x1b[?1049h\x1b[2;1HEvents: 0/0 | [LIVE] [CAT: ALL]\x1b[2;28HFI\x1b[1CE]";
    let snapshots = VirtualTerminal::from_bytes(stream).finish();
    assert!(
        snapshots.iter().any(|s| s.contains("[CAT: FILE]")),
        "Expected reconstructed [CAT: FILE], got {:?}",
        snapshots
    );
}

#[test]
fn test_virtual_terminal_reconstructs_one_col_shift_conpty_diff() {
    let stream = concat!(
        "\x1b[?1049h",
        "\x1b[2;53H35/35 | [LIVE]  [CAT: ALL] ",
        "\x1b[2;53H0/35 | [LIVE]  [CAT: FI\x1b[1CE\x1b[m",
    );
    let snapshots = VirtualTerminal::from_bytes(stream.as_bytes()).finish();
    assert!(
        snapshots.iter().any(|s| s.contains("[CAT: FILE]")),
        "Expected reconstructed [CAT: FILE] across 1-col shift, got {:?}",
        snapshots
    );
}

#[test]
fn test_virtual_terminal_preserves_transient_same_row_transitions() {
    let stream = concat!(
        "\x1b[?1049h",
        "\x1b[2;1H0/35 | [LIVE] [CAT: FILE]",
        "\x1b[2;1H0/35 | [LIVE] [FAILURES ONLY]",
        "\x1b[2;1H0/35 | [PAUSED] [FAILURES ONLY]",
        "\x1b[2;1H0/35 | [LIVE] [FAILURES ONLY]",
        "\x1b[?1049l",
    );
    let snapshots = VirtualTerminal::from_bytes(stream.as_bytes()).finish();
    let cat_idx = snapshots
        .iter()
        .position(|s| s.contains("[CAT: FILE]"))
        .expect("Missing [CAT: FILE] snapshot");
    let fail_idx = snapshots
        .iter()
        .position(|s| s.contains("[FAILURES ONLY]"))
        .expect("Missing [FAILURES ONLY] snapshot");
    let paused_idx = snapshots
        .iter()
        .position(|s| s.contains("[PAUSED]"))
        .expect("Missing [PAUSED] snapshot");
    let live_after_paused = snapshots[paused_idx + 1..]
        .iter()
        .any(|s| s.contains("[LIVE]"));
    assert!(
        cat_idx < fail_idx,
        "Expected [CAT: FILE] before [FAILURES ONLY]"
    );
    assert!(
        fail_idx < paused_idx,
        "Expected [FAILURES ONLY] before [PAUSED]"
    );
    assert!(
        live_after_paused,
        "Expected [LIVE] after [PAUSED], got {:?}",
        snapshots
    );
}

#[test]
fn test_virtual_terminal_handles_rep_ich_dch_and_private_csi() {
    // Private sequences (?25l, ?2026h/l) must be ignored without corrupting text.
    // REP repeats 'X' 3 times -> "XXXX"; ' ' + REP 2 -> 3 spaces.
    // ICH at col 1 inserts 2 blanks in "ABCD" -> "A  BCD"; DCH at col 2 on "ABCDEF" -> "ABEF".
    let stream = concat!(
        "\x1b[?25l\x1b[?2026h",
        "\x1b[1;1HX\x1b[3b \x1b[2bY",
        "\x1b[2;1HABCD\x1b[2;2H\x1b[2@",
        "\x1b[3;1HABCDEF\x1b[3;3H\x1b[2P",
        "\x1b[?2026l\x1b[?25h",
    );
    let snapshots = VirtualTerminal::from_bytes(stream.as_bytes()).finish();
    assert!(
        snapshots.iter().any(|s| s == "XXXX   Y"),
        "REP failed: {:?}",
        snapshots
    );
    assert!(
        snapshots.iter().any(|s| s == "A  BCD"),
        "ICH failed: {:?}",
        snapshots
    );
    assert!(
        snapshots.iter().any(|s| s == "ABEF"),
        "DCH failed: {:?}",
        snapshots
    );
}

#[test]
fn test_virtual_terminal_saturates_huge_csi_params() {
    let max = usize::MAX;
    let corner_stream = format!("\x1b[2;2H\x1b[{max}B\x1b[{max}CZ");
    let mut vt = VirtualTerminal::from_bytes(corner_stream.as_bytes());
    assert_eq!(vt.row, CONPTY_HEIGHT - 1);
    assert_eq!(vt.col, CONPTY_WIDTH - 1);
    assert!(vt.pending_wrap);
    let snapshots = vt.finish();
    assert!(
        snapshots
            .last()
            .is_some_and(|s| s.len() == CONPTY_WIDTH && s.ends_with('Z')),
        "Expected bottom-right corner cell 'Z', got {:?}",
        snapshots
    );

    let cnl_stream = format!("\x1b[2;2H\x1b[{max}EW\x1b[{max}X\x1b[{max}@\x1b[{max}P");
    vt = VirtualTerminal::from_bytes(cnl_stream.as_bytes());
    assert_eq!(vt.row, CONPTY_HEIGHT - 1);
    assert_eq!(vt.col, 1);
    let cnl_snapshots = vt.finish();
    assert!(
        cnl_snapshots.iter().any(|s| s == "W"),
        "Expected CNL to clamp to bottom row col 0 before 'W', got {:?}",
        cnl_snapshots
    );
}
