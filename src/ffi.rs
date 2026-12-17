//! C ABI for embedding the checker in other languages (feature `ffi`).
//!
//! The same exports build for WebAssembly with the `wasm` feature (which enables `ffi`), for
//! example `cargo build --lib --release --target wasm32-wasip2 --features wasm`. Wasm callers use
//! [`tato_alloc`] / [`tato_dealloc`] to place the source NUL-terminated string in linear memory.
//!
//! This interface is unstable until 1.0: names and signatures may change in 0.x releases.

use std::ffi::{c_char, CStr, CString};

fn as_str<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller promises `p` is a valid NUL-terminated C string for the call.
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}

fn into_c_string(s: String) -> *mut c_char {
    CString::new(s).map(CString::into_raw).unwrap_or(std::ptr::null_mut())
}

/// Check `src` and return the `tato check --json` NDJSON, with `"<embedded>"` as the file name.
///
/// The result is a NUL-terminated UTF-8 string owned by the caller: release it with
/// [`tato_free`]. Returns NULL if `src` is NULL or not valid UTF-8.
///
/// # Safety
///
/// `src` must be NULL or point to a NUL-terminated C string that stays valid for the call.
#[no_mangle]
pub unsafe extern "C" fn tato_check_json(src: *const c_char) -> *mut c_char {
    // SAFETY: the caller guarantees `src` is NULL or a valid C string.
    unsafe { tato_check_json_file(c"<embedded>".as_ptr(), src) }
}

/// Like [`tato_check_json`], with `file` as the name reported in each diagnostic.
///
/// Use the file's base name to match `tato check --json` byte for byte. Release the result with
/// [`tato_free`]. Returns NULL if either argument is NULL or not valid UTF-8.
///
/// # Safety
///
/// `file` and `src` must each be NULL or point to a NUL-terminated C string that stays valid for
/// the call.
#[no_mangle]
pub unsafe extern "C" fn tato_check_json_file(file: *const c_char, src: *const c_char) -> *mut c_char {
    let (Some(file), Some(src)) = (as_str(file), as_str(src)) else {
        return std::ptr::null_mut();
    };
    into_c_string(crate::check_json(file, src))
}

/// Free a string returned by [`tato_check_json`] or [`tato_check_json_file`]. NULL is a no-op.
///
/// # Safety
///
/// `s` must be NULL or a pointer returned by one of the check functions and not freed before.
#[no_mangle]
pub unsafe extern "C" fn tato_free(s: *mut c_char) {
    if !s.is_null() {
        // SAFETY: `s` came from `CString::into_raw`.
        drop(unsafe { CString::from_raw(s) });
    }
}

/// Allocate `len` bytes in the library's memory for a source string. Returns NULL on failure.
///
/// Wasm callers write a NUL-terminated UTF-8 string into the buffer (`len` must include the
/// terminator), pass the pointer to [`tato_check_json`], then free the buffer with
/// [`tato_dealloc`]. Release the returned NDJSON with [`tato_free`].
#[no_mangle]
pub extern "C" fn tato_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::null_mut();
    }
    match std::alloc::Layout::from_size_align(len, 1) {
        // SAFETY: the layout has non-zero size.
        Ok(layout) => unsafe { std::alloc::alloc(layout) },
        Err(_) => std::ptr::null_mut(),
    }
}

/// Free a buffer from [`tato_alloc`]. NULL or zero length is a no-op.
///
/// # Safety
///
/// `ptr` must be NULL or a pointer returned by [`tato_alloc`] with the same `len`, not freed
/// before.
#[no_mangle]
pub unsafe extern "C" fn tato_dealloc(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    if let Ok(layout) = std::alloc::Layout::from_size_align(len, 1) {
        // SAFETY: `ptr` came from `alloc` with this layout.
        unsafe { std::alloc::dealloc(ptr, layout) };
    }
}
