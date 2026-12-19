// wstrace - Event Data Structures

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub fn current_timestamp() -> String {
    // SAFETY: GetLocalTime accepts a valid pointer to stack-allocated SYSTEMTIME
    // storage and populates time fields without heap allocations or side effects.
    unsafe {
        let mut st = std::mem::MaybeUninit::<SYSTEMTIME>::uninit();
        GetLocalTime(st.as_mut_ptr());
        let st = st.assume_init();
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
        )
    }
}

/// Returns true if `ch` is a control character or Unicode BiDi override.
#[inline]
fn is_unsafe_terminal_char(ch: char) -> bool {
    let code = ch as u32;
    ch.is_control() || matches!(code, 0x200E..=0x200F | 0x202A..=0x202E | 0x2066..=0x2069)
}

/// Zero-allocation variant of `sanitize_terminal_text`: borrows `input` directly when
/// no control or BiDi override characters are present, and allocates only when sanitization
/// is actually required.
pub fn sanitize_terminal_text_cow(input: &str) -> Cow<'_, str> {
    if !input.chars().any(is_unsafe_terminal_char) {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if is_unsafe_terminal_char(ch) {
            out.push('?');
        } else {
            out.push(ch);
        }
    }
    Cow::Owned(out)
}

/// Sanitizes untrusted strings before rendering to a terminal (stdout or TUI),
/// stripping C0/C1 control characters (including ANSI/VT ESC, CSI, OSC) and
/// Unicode BiDi override characters to prevent terminal escape injection.
pub fn sanitize_terminal_text(input: &str) -> String {
    sanitize_terminal_text_cow(input).into_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventCategory {
    FileSystem,
    Registry,
    Network,
    Process,
    Memory,
    Error,
}

impl EventCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::FileSystem => "FILE",
            Self::Registry => "REG",
            Self::Network => "NET",
            Self::Process => "PROC",
            Self::Memory => "MEM",
            Self::Error => "ERR",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceEvent {
    pub id: u64,
    pub timestamp: String,
    pub pid: u32,
    pub tid: u32,
    pub category: EventCategory,
    pub operation: String,
    pub target: String,
    pub result: String,
    pub duration_us: u64,
    pub is_failure: bool,
    pub details: String,
}

impl TraceEvent {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u64,
        pid: u32,
        tid: u32,
        category: EventCategory,
        operation: impl Into<String>,
        target: impl Into<String>,
        result: impl Into<String>,
        is_failure: bool,
    ) -> Self {
        let now = current_timestamp();
        Self {
            id,
            timestamp: now,
            pid,
            tid,
            category,
            operation: operation.into(),
            target: target.into(),
            result: result.into(),
            duration_us: 0,
            is_failure,
            details: String::new(),
        }
    }

    pub fn with_duration(mut self, duration_us: u64) -> Self {
        self.duration_us = duration_us;
        self
    }

    pub fn with_details(mut self, details: impl Into<String>) -> Self {
        self.details = details.into();
        self
    }

    pub fn with_status_code(mut self, code: u32) -> Self {
        let is_nt = self.operation.starts_with("Nt") || self.operation.starts_with("Zw");
        let resolved = if is_nt {
            crate::capture::lookup_ntstatus(code)
                .or_else(|| crate::capture::lookup_win32_error(code))
        } else {
            crate::capture::lookup_error_code(code)
        };

        if let Some(info) = resolved {
            self.result = format!("{} (0x{:08X})", info.name, code);
            self.is_failure = info.severity.is_failure();
        } else {
            self.result = format!("0x{:08X}", code);
            self.is_failure = if is_nt {
                code >= 0x8000_0000
            } else {
                code != 0
            };
        }
        self
    }

    pub fn with_ntstatus(mut self, status: u32) -> Self {
        if let Some(info) = crate::capture::lookup_ntstatus(status) {
            self.result = format!("{} (0x{:08X})", info.name, status);
            self.is_failure = info.severity.is_failure();
        } else {
            self.result = format!("0x{:08X}", status);
            self.is_failure = status >= 0x8000_0000;
        }
        self
    }
}

#[cfg(test)]
mod tests;
