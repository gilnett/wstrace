// wstrace - Compact String Interning Pool & Interned Event Representation
// Deduplicates recurring paths, registry keys, and operation names while keeping
// all stored handles Send + Sync + 'static with zero lifetime infection.

use std::collections::HashMap;
use std::sync::Arc;

use crate::event::{EventCategory, TraceEvent};

/// Compact 32-bit handle referencing an interned string inside a `StringPool`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SymbolId(u32);

impl SymbolId {
    /// Returns the raw numeric index of this interned symbol.
    pub fn as_u32(self) -> u32 {
        self.0
    }

    /// Constructs a `SymbolId` from a raw numeric index.
    pub fn from_u32(raw: u32) -> Self {
        Self(raw)
    }
}

/// Deduplicating string arena backed by `Arc<str>` for zero-allocation lookups via `Borrow<str>`.
#[derive(Debug, Default)]
pub struct StringPool {
    strings: Vec<Arc<str>>,
    lookup: HashMap<Arc<str>, SymbolId>,
    total_bytes: usize,
}

impl StringPool {
    /// Creates an empty pool with default capacity.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an empty pool pre-allocated for `capacity` unique strings.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            strings: Vec::with_capacity(capacity),
            lookup: HashMap::with_capacity(capacity),
            total_bytes: 0,
        }
    }

    /// Interns `value` and returns its compact `SymbolId`.
    /// Performs zero heap allocations when `value` is already present.
    #[inline]
    pub fn intern(&mut self, value: &str) -> SymbolId {
        if let Some(&id) = self.lookup.get(value) {
            return id;
        }

        let idx =
            u32::try_from(self.strings.len()).expect("invariant: string pool capacity fits in u32");
        let id = SymbolId(idx);
        let shared: Arc<str> = Arc::from(value);
        self.total_bytes += shared.len();
        self.strings.push(Arc::clone(&shared));
        self.lookup.insert(shared, id);
        id
    }

    /// Resolves a `SymbolId` to its borrowed `&str` slice in O(1) time.
    #[inline]
    pub fn resolve(&self, id: SymbolId) -> Option<&str> {
        self.strings.get(id.0 as usize).map(AsRef::as_ref)
    }

    /// Returns the number of unique interned strings.
    pub fn len(&self) -> usize {
        self.strings.len()
    }

    /// Returns true if no strings have been interned yet.
    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }

    /// Returns the cumulative UTF-8 byte length of unique interned strings.
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Clears all interned strings while retaining allocated backing capacity.
    ///
    /// # Invariant & Safety Warning
    /// Clearing the pool invalidates all previously issued [`SymbolId`] handles.
    /// Resolving a pre-clear handle against a reset pool may return unexpected strings or `None`.
    pub fn clear(&mut self) {
        self.strings.clear();
        self.lookup.clear();
        self.total_bytes = 0;
    }
}

/// Compact, `Send + Sync + 'static` trace event storing recurring text fields as `SymbolId`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternedEvent {
    pub id: u64,
    pub timestamp: SymbolId,
    pub pid: u32,
    pub tid: u32,
    pub category: EventCategory,
    pub operation: SymbolId,
    pub target: SymbolId,
    pub result: SymbolId,
    pub duration_us: u64,
    pub is_failure: bool,
    pub details: SymbolId,
}

/// Zero-allocation borrowed view over an `InternedEvent` resolved against a `StringPool`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InternedEventView<'a> {
    pub id: u64,
    pub timestamp: &'a str,
    pub pid: u32,
    pub tid: u32,
    pub category: EventCategory,
    pub operation: &'a str,
    pub target: &'a str,
    pub result: &'a str,
    pub duration_us: u64,
    pub is_failure: bool,
    pub details: &'a str,
}

impl InternedEvent {
    /// Interns a `TraceEvent` into `pool`, deduplicating recurring text fields.
    pub fn from_trace_event(event: &TraceEvent, pool: &mut StringPool) -> Self {
        Self {
            id: event.id,
            timestamp: pool.intern(&event.timestamp),
            pid: event.pid,
            tid: event.tid,
            category: event.category,
            operation: pool.intern(&event.operation),
            target: pool.intern(&event.target),
            result: pool.intern(&event.result),
            duration_us: event.duration_us,
            is_failure: event.is_failure,
            details: pool.intern(&event.details),
        }
    }

    /// Borrows all resolved string fields without heap allocations.
    pub fn as_view<'a>(&'a self, pool: &'a StringPool) -> Option<InternedEventView<'a>> {
        Some(InternedEventView {
            id: self.id,
            timestamp: pool.resolve(self.timestamp)?,
            pid: self.pid,
            tid: self.tid,
            category: self.category,
            operation: pool.resolve(self.operation)?,
            target: pool.resolve(self.target)?,
            result: pool.resolve(self.result)?,
            duration_us: self.duration_us,
            is_failure: self.is_failure,
            details: pool.resolve(self.details)?,
        })
    }

    /// Materializes a full `TraceEvent` from the interned representation.
    pub fn to_trace_event(&self, pool: &StringPool) -> Option<TraceEvent> {
        let view = self.as_view(pool)?;
        Some(TraceEvent {
            id: view.id,
            timestamp: view.timestamp.to_string(),
            pid: view.pid,
            tid: view.tid,
            category: view.category,
            operation: view.operation.to_string(),
            target: view.target.to_string(),
            result: view.result.to_string(),
            duration_us: view.duration_us,
            is_failure: view.is_failure,
            details: view.details.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_string_pool_deduplicates_and_resolves() {
        let mut pool = StringPool::with_capacity(8);
        assert!(pool.is_empty());

        let a = pool.intern("NtCreateFile");
        let b = pool.intern("C:\\Windows\\System32\\ntdll.dll");
        let a_dup = pool.intern("NtCreateFile");

        assert_eq!(a, a_dup);
        assert_ne!(a, b);
        assert_eq!(pool.len(), 2);
        assert_eq!(pool.resolve(a), Some("NtCreateFile"));
        assert_eq!(pool.resolve(b), Some("C:\\Windows\\System32\\ntdll.dll"));
        assert_eq!(pool.resolve(SymbolId::from_u32(999)), None);
    }

    #[test]
    fn test_interned_event_roundtrip_and_zero_copy_view() {
        let mut pool = StringPool::new();
        let original = TraceEvent::new(
            7,
            4096,
            12,
            EventCategory::FileSystem,
            "NtOpenFile",
            "C:\\Windows\\System32\\kernel32.dll",
            "STATUS_SUCCESS",
            false,
        )
        .with_duration(35)
        .with_details("handle=0x40");

        let interned = InternedEvent::from_trace_event(&original, &mut pool);
        let view = interned.as_view(&pool).expect("view must resolve");
        assert_eq!(view.id, original.id);
        assert_eq!(view.operation, "NtOpenFile");
        assert_eq!(view.target, "C:\\Windows\\System32\\kernel32.dll");
        assert_eq!(view.result, "STATUS_SUCCESS");
        assert_eq!(view.details, "handle=0x40");

        let materialized = interned
            .to_trace_event(&pool)
            .expect("materialization must succeed");
        assert_eq!(
            serde_json::to_string(&materialized).unwrap(),
            serde_json::to_string(&original).unwrap()
        );
    }

    #[test]
    fn test_interned_types_are_send_sync_static() {
        fn assert_send_sync_static<T: Send + Sync + 'static>() {}
        assert_send_sync_static::<SymbolId>();
        assert_send_sync_static::<StringPool>();
        assert_send_sync_static::<InternedEvent>();
    }

    #[test]
    fn test_string_pool_memory_reduction_on_repetitive_workload() {
        let mut pool = StringPool::with_capacity(64);
        let mut raw_bytes = 0usize;

        for i in 0..10_000u64 {
            let op = if i % 2 == 0 {
                "NtCreateFile"
            } else {
                "NtReadFile"
            };
            let target = "C:\\Windows\\System32\\ntdll.dll";
            raw_bytes += op.len() + target.len();
            let _ = pool.intern(op);
            let _ = pool.intern(target);
        }

        assert_eq!(pool.len(), 3);
        assert!(
            pool.total_bytes() * 100 < raw_bytes,
            "Interned bytes ({}) must be drastically smaller than raw bytes ({})",
            pool.total_bytes(),
            raw_bytes
        );

        pool.clear();
        assert!(pool.is_empty());
        assert_eq!(pool.total_bytes(), 0);
    }
}
