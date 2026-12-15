// wstrace - TUI Application State & Event Filtering Engine

use std::collections::VecDeque;

use crate::event::{EventCategory, TraceEvent};

pub struct App {
    pub target_pid: u32,
    pub target_name: String,
    pub events: VecDeque<TraceEvent>,
    pub max_buffer_size: usize,
    pub dropped_events: usize,
    pub selected_index: usize,
    pub is_paused: bool,
    pub search_query: String,
    #[allow(dead_code)]
    pub is_searching: bool,
    pub filter_failures_only: bool,
    pub filter_category: Option<EventCategory>,
    pub include_pattern: Option<String>,
    pub exclude_pattern: Option<String>,
    pub should_quit: bool,
    pub status_message: Option<String>,
    pub is_terminated: bool,
}

/// Zero-allocation case-insensitive substring match for ASCII inputs,
/// falling back to Unicode lowercase comparison only when non-ASCII bytes are present.
#[inline]
fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        return h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

impl App {
    pub fn new(
        target_pid: u32,
        target_name: String,
        only_failures: bool,
        include_pattern: Option<String>,
        exclude_pattern: Option<String>,
        buffer_size: usize,
    ) -> Self {
        let max_buffer_size = buffer_size.max(1);
        Self {
            target_pid,
            target_name,
            events: VecDeque::with_capacity(max_buffer_size),
            max_buffer_size,
            dropped_events: 0,
            selected_index: 0,
            is_paused: false,
            search_query: String::new(),
            is_searching: false,
            filter_failures_only: only_failures,
            filter_category: None,
            include_pattern,
            exclude_pattern,
            should_quit: false,
            status_message: None,
            is_terminated: false,
        }
    }

    pub fn with_category(mut self, category: Option<EventCategory>) -> Self {
        self.filter_category = category;
        self
    }

    pub fn matches_filters(&self, ev: &TraceEvent) -> bool {
        if self.filter_failures_only && !ev.is_failure {
            return false;
        }
        if let Some(cat) = self.filter_category {
            if ev.category != cat {
                return false;
            }
        }
        if let Some(inc) = &self.include_pattern {
            if !contains_ignore_case(&ev.target, inc) && !contains_ignore_case(&ev.operation, inc) {
                return false;
            }
        }
        if let Some(exc) = &self.exclude_pattern {
            if contains_ignore_case(&ev.target, exc) || contains_ignore_case(&ev.operation, exc) {
                return false;
            }
        }
        true
    }

    pub fn push_event(&mut self, event: TraceEvent) {
        if event.operation == "ProcessHandOff" {
            self.target_pid = event.pid;
            self.is_terminated = false;
            if let Some(app_name) = event
                .details
                .strip_prefix("Handoff to packaged application: ")
            {
                self.target_name = app_name.to_string();
            }
            self.status_message = Some(format!(
                "[HANDOFF] Tracing target application (PID: {})",
                event.pid
            ));
        }

        if event.operation == "ProcessExit" && self.target_pid != 0 && event.pid == self.target_pid
        {
            self.is_terminated = true;
            self.status_message = Some(format!("[PROCESS EXITED] {}", event.details));
        }

        if !self.is_paused {
            if self.events.len() >= self.max_buffer_size {
                self.events.pop_front();
                self.dropped_events += 1;
                if self.selected_index > 0 {
                    self.selected_index -= 1;
                }
            }
            self.events.push_back(event);
            if self.events.len() > 1 && self.selected_index == self.events.len() - 2 {
                self.selected_index = self.events.len() - 1;
            }
        }
    }

    /// Zero-allocation iterator over filtered events with their buffer indices.
    pub fn filtered_events_iter(&self) -> impl Iterator<Item = (usize, &TraceEvent)> + '_ {
        self.events.iter().enumerate().filter(|(_, ev)| {
            if !self.matches_filters(ev) {
                return false;
            }
            if !self.search_query.is_empty()
                && !contains_ignore_case(&ev.operation, &self.search_query)
                && !contains_ignore_case(&ev.target, &self.search_query)
                && !contains_ignore_case(&ev.result, &self.search_query)
            {
                return false;
            }
            true
        })
    }

    /// Counts matching events without allocating an intermediate `Vec`.
    pub fn filtered_count(&self) -> usize {
        self.filtered_events_iter().count()
    }

    pub fn filtered_events(&self) -> Vec<(usize, &TraceEvent)> {
        self.filtered_events_iter().collect()
    }

    pub fn select_next(&mut self) {
        let count = self.filtered_count();
        if count > 0 && self.selected_index < count - 1 {
            self.selected_index += 1;
        }
    }

    pub fn select_previous(&mut self) {
        if self.selected_index > 0 {
            self.selected_index -= 1;
        }
    }

    pub fn toggle_pause(&mut self) {
        self.is_paused = !self.is_paused;
        self.status_message = Some(if self.is_paused {
            "Tracing PAUSED - Press [Space] to resume".to_string()
        } else {
            "Tracing LIVE".to_string()
        });
    }

    pub fn toggle_failures_only(&mut self) {
        self.filter_failures_only = !self.filter_failures_only;
        self.selected_index = 0;
    }

    pub fn cycle_category(&mut self) {
        self.filter_category = match self.filter_category {
            None => Some(EventCategory::FileSystem),
            Some(EventCategory::FileSystem) => Some(EventCategory::Registry),
            Some(EventCategory::Registry) => Some(EventCategory::Network),
            Some(EventCategory::Network) => Some(EventCategory::Process),
            Some(EventCategory::Process) => None,
            _ => None,
        };
        self.selected_index = 0;
    }

    pub fn clear_events(&mut self) {
        self.events.clear();
        self.dropped_events = 0;
        self.selected_index = 0;
        self.status_message = Some("[CLEARED] Event buffer emptied (Ctrl+X)".to_string());
    }

    pub fn selected_event(&self) -> Option<TraceEvent> {
        let filtered = self.filtered_events();
        filtered
            .get(self.selected_index)
            .map(|(_, ev)| (*ev).clone())
    }

    pub fn copy_selected_to_clipboard(&mut self) -> bool {
        if let Some(ev) = self.selected_event() {
            let formatted = format!(
                "[{}] [{}] {} -> {} ({}) | Details: {}",
                ev.timestamp,
                ev.category.as_str(),
                ev.operation,
                ev.result,
                ev.target,
                ev.details
            );
            let success = crate::tui::clipboard::set_clipboard_text(&formatted);
            if success {
                self.status_message = Some(format!("[COPIED TO CLIPBOARD] {}", ev.target));
            } else {
                self.status_message =
                    Some("[CLIPBOARD ERROR] Failed to access clipboard".to_string());
            }
            success
        } else {
            self.status_message = Some("[EMPTY] No event selected to copy".to_string());
            false
        }
    }

    pub fn copy_all_to_clipboard(&mut self) -> bool {
        let filtered = self.filtered_events();
        if filtered.is_empty() {
            self.status_message = Some("[EMPTY] No events to copy".to_string());
            return false;
        }

        let mut buffer = String::with_capacity(filtered.len() * 128);
        for (_, ev) in &filtered {
            buffer.push_str(&format!(
                "[{}] [{}] {} -> {} ({}) | Details: {}\r\n",
                ev.timestamp,
                ev.category.as_str(),
                ev.operation,
                ev.result,
                ev.target,
                ev.details
            ));
        }

        let success = crate::tui::clipboard::set_clipboard_text(&buffer);
        if success {
            self.status_message = Some(format!(
                "[COPIED ALL] {} events copied to clipboard",
                filtered.len()
            ));
        } else {
            self.status_message = Some("[CLIPBOARD ERROR] Failed to access clipboard".to_string());
        }
        success
    }
}

#[cfg(test)]
mod tests;
