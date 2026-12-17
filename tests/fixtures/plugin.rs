//! Fixture cdylib for `tests/plugin.rs`. Built directly with `rustc --crate-type=cdylib`, with no crates.
//! It implements the tato plugin ABI: version, manifest JSON, a JSON-in/JSON-out call entry, and free.
//! Compile with `--cfg bad_abi` for a plugin built against ABI version 2.

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};

#[cfg(bad_abi)]
const ABI: u32 = 2;
#[cfg(not(bad_abi))]
const ABI: u32 = 1;

const MANIFEST_C: &[u8] = concat!(
    r#"{"abi_version":1,"functions":["#,
    r#"{"name":"make_order","params":[{"name":"id","type":"Int"},{"name":"total","type":"Int"}],"ret":"Order","effects":[]},"#,
    r#"{"name":"double","params":[{"name":"x","type":"Int"}],"ret":"Int","effects":[]},"#,
    r#"{"name":"boom","params":[],"ret":"Int","effects":[]}"#,
    r#"]}"#,
    "\0"
)
.as_bytes();

#[no_mangle]
pub extern "C" fn tato_plugin_abi_version() -> u32 {
    ABI
}

#[no_mangle]
pub extern "C" fn tato_plugin_manifest() -> *const c_char {
    MANIFEST_C.as_ptr() as *const c_char
}

/// Find `"key":` in a flat JSON object and return the text after it up to `,` or `}`.
fn field<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{}\":", key);
    let start = json.find(&pat)? + pat.len();
    let rest = json[start..].trim_start();
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    Some(rest[..end].trim().trim_matches('"'))
}

fn reply(ok: bool, value: &str) -> *mut c_char {
    let body = if ok { format!("{{\"ok\":{}}}", value) } else { format!("{{\"err\":{:?}}}", value) };
    CString::new(body).unwrap().into_raw()
}

fn dispatch(name: &str, args: &str) -> *mut c_char {
    match name {
        "make_order" => {
            let id = field(args, "id").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
            let total = field(args, "total").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
            reply(true, &format!("{{\"id\":{},\"total\":{},\"tags\":[\"rush\",\"gift\"],\"status\":{{\"Paid\":{}}}}}", id, total, total / 2))
        }
        "double" => {
            let x = field(args, "x").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
            reply(true, &format!("{}", x.saturating_mul(2)))
        }
        "boom" => panic!("boom went off"),
        _ => reply(false, &format!("no such plugin function `{}`", name)),
    }
}

#[no_mangle]
pub extern "C" fn tato_plugin_call(name: *const c_char, args: *const c_char) -> *mut c_char {
    if name.is_null() || args.is_null() {
        return reply(false, "null argument");
    }
    let name = unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned();
    let args = unsafe { CStr::from_ptr(args) }.to_string_lossy().into_owned();
    // The ABI requires the call entry to catch panics and report them in the reply.
    match catch_unwind(AssertUnwindSafe(|| dispatch(&name, &args))) {
        Ok(ptr) => ptr,
        Err(p) => {
            let msg = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "panic".to_string());
            let body = format!("{{\"panic\":{:?}}}", msg);
            CString::new(body).unwrap().into_raw()
        }
    }
}

#[no_mangle]
pub extern "C" fn tato_plugin_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            drop(CString::from_raw(ptr));
        }
    }
}
