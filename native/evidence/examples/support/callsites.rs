//! Opt-in macOS allocation-call-stack diagnostic. Not production code.
#[cfg(target_os = "macos")]
mod implementation {
    use serde_json::{json, Value};
    use std::{
        ffi::c_void,
        sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
            Mutex,
        },
    };
    const DEPTH: usize = 20;
    const SLOTS: usize = 8192;
    #[derive(Clone, Copy)]
    struct Slot {
        stack: [usize; DEPTH],
        frames: usize,
        allocations: u64,
        reallocations: u64,
        bytes: u64,
    }
    const EMPTY: Slot = Slot {
        stack: [0; DEPTH],
        frames: 0,
        allocations: 0,
        reallocations: 0,
        bytes: 0,
    };
    static TABLE: Mutex<[Slot; SLOTS]> = Mutex::new([EMPTY; SLOTS]);
    static ENABLED: AtomicBool = AtomicBool::new(false);
    static ACTIVE: AtomicBool = AtomicBool::new(false);
    static DROPPED: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" {
        fn backtrace(buffer: *mut *mut c_void, size: i32) -> i32;
        fn _dyld_get_image_header(image_index: u32) -> *const c_void;
    }
    pub fn configure(enabled: bool) {
        ENABLED.store(enabled, Relaxed);
        if enabled {
            let mut frames = [std::ptr::null_mut(); DEPTH];
            // Initialize the native unwinder outside the measurement.
            unsafe {
                backtrace(frames.as_mut_ptr(), DEPTH as i32);
            }
        }
    }
    pub fn begin() {
        if ENABLED.load(Relaxed) {
            let mut table = TABLE.lock().unwrap();
            table.fill(EMPTY);
            DROPPED.store(0, Relaxed);
            ACTIVE.store(true, Relaxed);
        }
    }
    pub fn end() {
        ACTIVE.store(false, Relaxed);
    }
    #[inline(never)]
    pub fn record(bytes: usize, reallocation: bool) {
        if !ACTIVE.load(Relaxed) {
            return;
        }
        // A reentrant allocator call or another thread cannot block the
        // allocator. Report any missed records; never hide them.
        let Ok(mut table) = TABLE.try_lock() else {
            DROPPED.fetch_add(1, Relaxed);
            return;
        };
        let mut frames = [std::ptr::null_mut(); DEPTH];
        let n = unsafe { backtrace(frames.as_mut_ptr(), DEPTH as i32) }.max(0) as usize;
        if n == 0 {
            DROPPED.fetch_add(1, Relaxed);
            return;
        }
        let mut key = [0usize; DEPTH];
        let mut hash = 0xcbf29ce484222325u64;
        for (i, ptr) in frames[..n].iter().enumerate() {
            key[i] = *ptr as usize;
            hash = (hash ^ key[i] as u64).wrapping_mul(0x100000001b3);
        }
        for probe in 0..SLOTS {
            let slot = &mut table[(hash as usize + probe) & (SLOTS - 1)];
            if slot.frames == 0 {
                slot.frames = n;
                slot.stack = key;
            }
            if slot.frames == n && slot.stack == key {
                slot.allocations += u64::from(!reallocation);
                slot.reallocations += u64::from(reallocation);
                slot.bytes += bytes as u64;
                return;
            }
        }
        DROPPED.fetch_add(1, Relaxed);
    }
    pub fn report() -> Value {
        if !ENABLED.load(Relaxed) {
            return Value::Null;
        }
        let table = TABLE.lock().unwrap();
        let mut slots: Vec<_> = table.iter().filter(|s| s.frames != 0).collect();
        slots.sort_unstable_by_key(|s| std::cmp::Reverse(s.bytes));
        let base = unsafe { _dyld_get_image_header(0) } as usize;
        let total_allocations: u64 = slots.iter().map(|s| s.allocations).sum();
        let total_reallocations: u64 = slots.iter().map(|s| s.reallocations).sum();
        let total_bytes: u64 = slots.iter().map(|s| s.bytes).sum();
        let groups:Vec<_>=slots.iter().map(|s|json!({
            "allocation_calls":s.allocations,"reallocation_calls":s.reallocations,"requested_bytes":s.bytes,
            "frames":s.stack[..s.frames].iter().map(|p|format!("0x{p:x}")).collect::<Vec<_>>()
        })).collect();
        json!({"kind":"exact_requested_allocation_stack_groups","platform":"macos","image_load_address":format!("0x{base:x}"),
            "stack_depth_limit":DEPTH,"table_slots":SLOTS,"dropped_records":DROPPED.load(Relaxed),
            "total_allocation_calls":total_allocations,"total_reallocation_calls":total_reallocations,
            "total_requested_bytes":total_bytes,"groups":groups})
    }
}
#[cfg(target_os = "macos")]
pub use implementation::*;
#[cfg(not(target_os = "macos"))]
pub fn configure(enabled: bool) {
    assert!(!enabled, "callsite diagnostic currently requires macOS");
}
#[cfg(not(target_os = "macos"))]
pub fn begin() {}
#[cfg(not(target_os = "macos"))]
pub fn end() {}
#[cfg(not(target_os = "macos"))]
pub fn record(_: usize, _: bool) {}
#[cfg(not(target_os = "macos"))]
pub fn report() -> serde_json::Value {
    serde_json::Value::Null
}
