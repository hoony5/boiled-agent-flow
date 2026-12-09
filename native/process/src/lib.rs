//! Process-local Windows Job ownership; the host owns admission and receipts.
use serde_json::{json, Value};
use std::ffi::{c_char, CString};
#[cfg(windows)]
mod windows;
type Result<T> = std::result::Result<T, &'static str>;

pub fn execute(v: Value) -> Result<Value> {
    #[cfg(windows)]
    {
        windows::execute(&v)
    }
    #[cfg(not(windows))]
    {
        let _ = v;
        Err("relay_job_guard_windows_only")
    }
}
#[no_mangle]
pub extern "C" fn process_abi_version() -> u32 {
    2
}
/// # Safety
/// Input is a readable byte span for the duration of the call.
/// The result must be freed once using process_free from this library.
#[no_mangle]
pub unsafe extern "C" fn process_request(ptr: *const u8, len: usize) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        if ptr.is_null() || len > 1_048_576 {
            return Err("invalid_process_request");
        }
        let v =
            boiled_json_input::parse(unsafe { std::slice::from_raw_parts(ptr, len) }, 1_048_576)
                .map_err(|_| "invalid_process_request")?;
        execute(v)
    });
    let reply = match result {
        Ok(Ok(v)) => json!({"ok":true,"result":v}),
        Ok(Err(e)) => json!({"ok":false,"error":e}),
        Err(_) => json!({"ok":false,"error":"native_process_internal_error"}),
    };
    CString::new(reply.to_string())
        .expect("JSON no literal NUL")
        .into_raw()
}
/// # Safety
/// Pointer is null or an outstanding allocation returned by process_request.
#[no_mangle]
pub unsafe extern "C" fn process_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}
