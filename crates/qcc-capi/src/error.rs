//! C ABI status codes, thread-local error diagnostics, and panic firewall (`ADR-0014`).

use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Status codes returned by all fallible QCC C ABI functions.
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QccStatus {
    /// Operation succeeded.
    QCC_OK = 0,
    /// A required pointer argument was `NULL`.
    QCC_ERR_NULL_POINTER = 1,
    /// An argument value was out of range, invalid, or malformed UTF-8.
    QCC_ERR_INVALID_ARG = 2,
    /// OpenQASM 3 parsing or lowering failed.
    QCC_ERR_PARSE = 3,
    /// Target creation, preset lookup, or JSON validation failed.
    QCC_ERR_TARGET = 4,
    /// Compilation pipeline execution failed.
    QCC_ERR_COMPILE = 5,
    /// Serialization or emission (QASM / JSON) failed.
    QCC_ERR_EMIT = 6,
    /// A Rust panic was caught at the FFI boundary.
    QCC_ERR_PANIC = 7,
}

thread_local! {
    static LAST_ERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

/// Records an error message in the current thread's diagnostic slot.
pub(crate) fn set_last_error(msg: impl Into<String>) {
    let raw = msg.into().replace('\0', " ");
    let cstr = CString::new(raw).unwrap_or_else(|_| {
        CString::new("unknown QCC C API error").expect("static message contains no NUL")
    });
    LAST_ERROR.with(|slot| {
        *slot.borrow_mut() = Some(cstr);
    });
}

/// Clears the current thread's last error message.
pub(crate) fn clear_last_error() {
    LAST_ERROR.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

/// Runs an FFI operation behind a `catch_unwind` panic firewall.
pub(crate) fn ffi_guard<F>(f: F) -> QccStatus
where
    F: FnOnce() -> Result<(), (QccStatus, String)>,
{
    clear_last_error();
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => QccStatus::QCC_OK,
        Ok(Err((code, msg))) => {
            set_last_error(msg);
            code
        }
        Err(payload) => {
            let detail = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".to_string()
            };
            set_last_error(format!("panic caught at QCC C ABI boundary: {detail}"));
            QccStatus::QCC_ERR_PANIC
        }
    }
}

/// Converts a NUL-terminated UTF-8 `const char*` into `&str`, failing closed on null/UTF-8 error.
pub(crate) unsafe fn read_cstr<'a>(
    ptr: *const c_char,
    label: &str,
) -> Result<&'a str, (QccStatus, String)> {
    if ptr.is_null() {
        return Err((
            QccStatus::QCC_ERR_NULL_POINTER,
            format!("null pointer passed for {label}"),
        ));
    }
    // SAFETY: Caller guarantees `ptr` is a valid NUL-terminated C string for `'a`.
    let cstr = unsafe { CStr::from_ptr(ptr) };
    cstr.to_str().map_err(|e| {
        (
            QccStatus::QCC_ERR_INVALID_ARG,
            format!("invalid UTF-8 in {label}: {e}"),
        )
    })
}

/// Allocates a heap-owned NUL-terminated C string replacing any embedded NUL bytes.
pub(crate) fn into_owned_cstr(s: String) -> Result<*mut c_char, (QccStatus, String)> {
    let cstr = CString::new(s).map_err(|e| {
        (
            QccStatus::QCC_ERR_EMIT,
            format!("string contains interior NUL byte: {e}"),
        )
    })?;
    Ok(cstr.into_raw())
}

/// Writes an owned pointer into `*out` after verifying `out` is non-null.
pub(crate) unsafe fn write_out_ptr<T>(
    out: *mut *mut T,
    value: *mut T,
    label: &str,
) -> Result<(), (QccStatus, String)> {
    if out.is_null() {
        return Err((
            QccStatus::QCC_ERR_NULL_POINTER,
            format!("null output pointer passed for {label}"),
        ));
    }
    // SAFETY: Non-null output pointer supplied by caller.
    unsafe {
        *out = value;
    }
    Ok(())
}

/// Returns a newly allocated copy of the calling thread's last error message, or `NULL` if none.
///
/// The caller must free any non-`NULL` returned pointer with [`qcc_string_free`].
#[no_mangle]
pub extern "C" fn qcc_last_error_message() -> *mut c_char {
    LAST_ERROR.with(|slot| match slot.borrow().as_ref() {
        Some(msg) => msg.clone().into_raw(),
        None => std::ptr::null_mut(),
    })
}

/// Clears the calling thread's last error message.
#[no_mangle]
pub extern "C" fn qcc_clear_last_error() {
    clear_last_error();
}

/// Frees a string previously returned by a QCC C ABI function. Safe to call with `NULL`.
///
/// # Safety
/// `ptr` must either be `NULL` or a pointer returned by a `qcc_*` function that transfers
/// ownership of a `char*` and must not be freed more than once.
#[no_mangle]
pub unsafe extern "C" fn qcc_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        // SAFETY: Pointer originated from `CString::into_raw`.
        drop(unsafe { CString::from_raw(ptr) });
    }
}
