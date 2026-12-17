//! Rust plugin ABI: a versioned C ABI for `cdylib` plugins loaded in process.
//!
//! A plugin exports four symbols:
//!
//! - `tato_plugin_abi_version() -> u32`: the ABI version the plugin was built against.
//! - `tato_plugin_manifest() -> *const c_char`: a NUL-terminated JSON manifest listing the exported
//!   functions, their parameter and result types, and their effects.
//! - `tato_plugin_call(name: *const c_char, args: *const c_char) -> *mut c_char`: call one function.
//!   `args` is a JSON object of named arguments in the same encoding as `tool`s; the reply is a
//!   JSON object with exactly one of `ok`, `err` or `panic`.
//! - `tato_plugin_free(ptr: *mut c_char)`: free a reply from `tato_plugin_call`.
//!
//! The host checks the ABI version and the manifest against the program's `extern` declarations
//! before any call. Every mismatch, a plugin panic, or a malformed reply becomes a [`PluginError`]
//! naming the extern, never a crash.

use crate::ast::{FnDecl, TypeExpr};
use crate::diag::{Diag, Span};
use crate::interp::Value;
use crate::schema;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::ffi::{CStr, CString};
use std::os::raw::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub const ABI_VERSION: u32 = 1;

pub const ABI_VERSION_SYMBOL: &str = "tato_plugin_abi_version";
pub const MANIFEST_SYMBOL: &str = "tato_plugin_manifest";
pub const CALL_SYMBOL: &str = "tato_plugin_call";
pub const FREE_SYMBOL: &str = "tato_plugin_free";

/// The manifest a plugin returns from `tato_plugin_manifest`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub abi_version: u32,
    pub functions: Vec<ManifestFn>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFn {
    pub name: String,
    pub params: Vec<ManifestParam>,
    pub ret: String,
    #[serde(default)]
    pub effects: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestParam {
    #[serde(rename = "type")]
    pub ty: String,
    pub name: String,
}

/// One `extern` declaration from a checked tato program, in the form the plugin manifest is checked against.
#[derive(Clone, Debug)]
pub struct ExternDecl {
    pub name: String,
    pub params: Vec<(String, TypeExpr)>,
    pub ret: TypeExpr,
    pub effects: Vec<String>,
}

impl ExternDecl {
    /// An `extern` declaration is an ordinary [`FnDecl`] without a body; its types and effects are the same.
    pub fn from_fn(f: &FnDecl) -> ExternDecl {
        ExternDecl {
            name: f.name.clone(),
            params: f.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect(),
            ret: f.ret.clone(),
            effects: f.declared_effects(),
        }
    }

    fn manifest_fn(&self) -> ManifestFn {
        ManifestFn {
            name: self.name.clone(),
            params: self.params.iter().map(|(name, ty)| ManifestParam { name: name.clone(), ty: ty.to_string() }).collect(),
            ret: self.ret.to_string(),
            effects: self.effects.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginError {
    /// This platform has no `dlopen`/`dlsym`.
    Unsupported(String),
    Open {
        path: PathBuf,
        message: String,
    },
    MissingSymbol {
        path: PathBuf,
        symbol: String,
    },
    /// The plugin's ABI version is not the one this tato speaks.
    AbiMismatch {
        path: PathBuf,
        expected: u32,
        found: u32,
    },
    Manifest {
        path: PathBuf,
        message: String,
    },
    /// The manifest is valid JSON but disagrees with the tato `extern` declarations.
    ManifestMismatch {
        path: PathBuf,
        problems: Vec<String>,
    },
    UnknownExtern {
        name: String,
    },
    Arity {
        name: String,
        expected: usize,
        found: usize,
    },
    /// The plugin answered with `err` or a message the host could not read.
    Call {
        name: String,
        message: String,
    },
    /// The plugin panicked (or unwound through the call entry).
    Panic {
        name: String,
        message: String,
    },
    /// The reply was well-formed JSON but not of the extern's return type.
    Reply {
        name: String,
        message: String,
    },
}

impl PluginError {
    /// The diagnostic code used when an error reaches the tato runtime.
    pub fn code(&self) -> &'static str {
        "E0707"
    }

    pub fn to_diag(&self, span: Span) -> Diag {
        Diag::new(self.code(), span, self.to_string())
    }
}

impl std::fmt::Display for PluginError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            PluginError::Unsupported(why) => write!(f, "in-process plugins are not supported on this platform: {}", why),
            PluginError::Open { path, message } => write!(f, "cannot load plugin `{}`: {}", path.display(), message),
            PluginError::MissingSymbol { path, symbol } => {
                write!(f, "plugin `{}` does not export `{}`; it is not a tato plugin or was built for an older ABI", path.display(), symbol)
            }
            PluginError::AbiMismatch { path, expected, found } => {
                write!(f, "plugin `{}` was built for ABI version {}, but this tato expects ABI version {}", path.display(), found, expected)
            }
            PluginError::Manifest { path, message } => write!(f, "plugin `{}` has an unreadable manifest: {}", path.display(), message),
            PluginError::ManifestMismatch { path, problems } => {
                write!(f, "plugin `{}` manifest does not match the tato extern declarations: {}", path.display(), problems.join("; "))
            }
            PluginError::UnknownExtern { name } => write!(f, "extern `{}` is not declared in the plugin manifest", name),
            PluginError::Arity { name, expected, found } => {
                write!(f, "extern `{}` takes {} argument(s), not {}", name, expected, found)
            }
            PluginError::Call { name, message } => write!(f, "plugin call to extern `{}` failed: {}", name, message),
            PluginError::Panic { name, message } => write!(f, "plugin call to extern `{}` panicked: {}", name, message),
            PluginError::Reply { name, message } => write!(f, "plugin call to extern `{}` returned a value of the wrong type: {}", name, message),
        }
    }
}

impl std::error::Error for PluginError {}

type VersionSymbol = unsafe extern "C" fn() -> u32;
type ManifestSymbol = unsafe extern "C" fn() -> *const std::os::raw::c_char;
type CallSymbol = unsafe extern "C" fn(*const std::os::raw::c_char, *const std::os::raw::c_char) -> *mut std::os::raw::c_char;
type FreeSymbol = unsafe extern "C" fn(*mut std::os::raw::c_char);

#[cfg(unix)]
mod sys {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    pub struct Lib {
        handle: *mut c_void,
        pub path: PathBuf,
    }

    impl Lib {
        pub fn open(path: &Path) -> Result<Lib, String> {
            let c = CString::new(path.as_os_str().as_bytes()).map_err(|_| "path contains a NUL byte".to_string())?;
            unsafe {
                dlerror();
                let handle = dlopen(c.as_ptr(), RTLD_NOW | RTLD_LOCAL);
                if handle.is_null() {
                    let e = dlerror();
                    let msg = if e.is_null() { "unknown dlopen error".to_string() } else { CStr::from_ptr(e).to_string_lossy().into_owned() };
                    return Err(msg);
                }
                Ok(Lib { handle, path: path.to_path_buf() })
            }
        }

        pub unsafe fn symbol<T>(&self, name: &str) -> Option<T> {
            let c = CString::new(name).ok()?;
            dlerror();
            let p = dlsym(self.handle, c.as_ptr());
            if p.is_null() {
                dlerror();
                return None;
            }
            // The caller names the correct function type from the ABI.
            Some(std::mem::transmute_copy(&p))
        }
    }

    impl Drop for Lib {
        fn drop(&mut self) {
            unsafe {
                dlclose(self.handle);
            }
        }
    }

    #[cfg(target_os = "linux")]
    const RTLD_NOW: i32 = 0x00002;
    #[cfg(target_os = "linux")]
    const RTLD_LOCAL: i32 = 0;
    #[cfg(not(target_os = "linux"))]
    const RTLD_NOW: i32 = 0x2;
    #[cfg(not(target_os = "linux"))]
    const RTLD_LOCAL: i32 = 0x4;

    extern "C" {
        fn dlopen(filename: *const std::os::raw::c_char, flags: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const std::os::raw::c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> i32;
        fn dlerror() -> *mut std::os::raw::c_char;
    }
}

#[cfg(not(unix))]
mod sys {
    use super::*;

    pub struct Lib {
        pub path: PathBuf,
    }

    impl Lib {
        pub fn open(_path: &Path) -> Result<Lib, String> {
            Err("dlopen is only implemented on Unix".to_string())
        }
        pub unsafe fn symbol<T>(&self, _name: &str) -> Option<T> {
            None
        }
    }
}

/// A loaded plugin, its checked manifest, and the program's extern declarations it answers.
pub struct Plugin {
    // Kept alive for as long as the function pointers below are callable.
    lib: Rc<sys::Lib>,
    manifest: Manifest,
    decls: Vec<ExternDecl>,
    call: CallSymbol,
    free: FreeSymbol,
}

impl Plugin {
    /// Load the `cdylib` at `path` and check its ABI version and manifest against `decls`.
    ///
    /// A version or manifest mismatch is returned as an error and the library is closed again; it
    /// never calls into the plugin's functions.
    pub fn load(path: &Path, decls: &[ExternDecl]) -> Result<Plugin, PluginError> {
        #[cfg(not(unix))]
        {
            return Err(PluginError::Unsupported("dlopen is only implemented on Unix".to_string()));
        }
        #[cfg(unix)]
        {
            let lib = Rc::new(sys::Lib::open(path).map_err(|message| PluginError::Open { path: path.to_path_buf(), message })?);
            let missing = |symbol: &str| PluginError::MissingSymbol { path: path.to_path_buf(), symbol: symbol.to_string() };
            let version: VersionSymbol = unsafe { lib.symbol(ABI_VERSION_SYMBOL) }.ok_or_else(|| missing(ABI_VERSION_SYMBOL))?;
            let manifest_fn: ManifestSymbol = unsafe { lib.symbol(MANIFEST_SYMBOL) }.ok_or_else(|| missing(MANIFEST_SYMBOL))?;
            let call: CallSymbol = unsafe { lib.symbol(CALL_SYMBOL) }.ok_or_else(|| missing(CALL_SYMBOL))?;
            let free: FreeSymbol = unsafe { lib.symbol(FREE_SYMBOL) }.ok_or_else(|| missing(FREE_SYMBOL))?;

            let found = unsafe { version() };
            if found != ABI_VERSION {
                return Err(PluginError::AbiMismatch { path: path.to_path_buf(), expected: ABI_VERSION, found });
            }

            let raw = unsafe { manifest_fn() };
            if raw.is_null() {
                return Err(PluginError::Manifest { path: path.to_path_buf(), message: "manifest pointer is null".to_string() });
            }
            let text = unsafe { CStr::from_ptr(raw) }
                .to_str()
                .map_err(|e| PluginError::Manifest { path: path.to_path_buf(), message: format!("manifest is not UTF-8 ({})", e) })?;
            let manifest: Manifest =
                serde_json::from_str(text).map_err(|e| PluginError::Manifest { path: path.to_path_buf(), message: format!("invalid JSON ({})", e) })?;

            if manifest.abi_version != ABI_VERSION {
                return Err(PluginError::AbiMismatch { path: path.to_path_buf(), expected: ABI_VERSION, found: manifest.abi_version });
            }
            let problems = check_manifest(&manifest, decls);
            if !problems.is_empty() {
                return Err(PluginError::ManifestMismatch { path: path.to_path_buf(), problems });
            }

            Ok(Plugin { lib, manifest, decls: decls.to_vec(), call, free })
        }
    }

    pub fn path(&self) -> &Path {
        &self.lib.path
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Call `name` with a JSON object of arguments, returning the raw `ok` JSON or an error naming the extern.
    pub fn call_raw(&self, name: &str, args: &Json) -> Result<Json, PluginError> {
        if !self.manifest.functions.iter().any(|f| f.name == name) {
            return Err(PluginError::UnknownExtern { name: name.to_string() });
        }
        let c_name = CString::new(name).map_err(|_| PluginError::Call { name: name.to_string(), message: "name contains a NUL byte".to_string() })?;
        let c_args =
            CString::new(args.to_string()).map_err(|_| PluginError::Call { name: name.to_string(), message: "arguments contain a NUL byte".to_string() })?;

        // A Rust plugin built with `panic = unwind` can still unwind through a `C-unwind` entry; catch it here
        // in case the plugin's own wrapper let it through.
        let reply = catch_unwind(AssertUnwindSafe(|| unsafe { (self.call)(c_name.as_ptr(), c_args.as_ptr()) }))
            .map_err(|p| PluginError::Panic { name: name.to_string(), message: panic_message(p) })?;
        let reply = ReplyGuard { ptr: reply as *mut std::os::raw::c_char, free: self.free };
        if reply.ptr.is_null() {
            return Err(PluginError::Call { name: name.to_string(), message: "the plugin returned no reply (crashed or aborted)".to_string() });
        }
        let text = unsafe { CStr::from_ptr(reply.ptr) }
            .to_str()
            .map_err(|e| PluginError::Call { name: name.to_string(), message: format!("reply is not UTF-8 ({})", e) })?;
        let json: Json =
            serde_json::from_str(text).map_err(|e| PluginError::Call { name: name.to_string(), message: format!("reply is not valid JSON ({})", e) })?;
        let Some(obj) = json.as_object() else {
            return Err(PluginError::Call { name: name.to_string(), message: "reply is not a JSON object with `ok`, `err` or `panic`".to_string() });
        };
        match (obj.get("ok"), obj.get("err"), obj.get("panic")) {
            (Some(ok), None, None) => Ok(ok.clone()),
            (None, Some(Json::String(e)), None) => Err(PluginError::Call { name: name.to_string(), message: e.clone() }),
            (None, None, Some(Json::String(e))) => Err(PluginError::Panic { name: name.to_string(), message: e.clone() }),
            (None, None, None) => Err(PluginError::Call { name: name.to_string(), message: "reply has no `ok`, `err` or `panic`".to_string() }),
            _ => Err(PluginError::Call { name: name.to_string(), message: "reply must have exactly one of `ok`, `err` and `panic`".to_string() }),
        }
    }

    /// Call `name` with interpreter values, encode the arguments and decode the reply with the
    /// declaration's types, using the same encoding as `tool`s.
    pub fn call_value(&self, types: &schema::Types, name: &str, args: &[Value]) -> Result<Value, PluginError> {
        let decl = self.decls.iter().find(|d| d.name == name).ok_or_else(|| PluginError::UnknownExtern { name: name.to_string() })?;
        if decl.params.len() != args.len() {
            return Err(PluginError::Arity { name: name.to_string(), expected: decl.params.len(), found: args.len() });
        }
        let mut obj = serde_json::Map::new();
        for ((pname, _), value) in decl.params.iter().zip(args) {
            obj.insert(pname.clone(), schema::encode(value));
        }
        let reply = self.call_raw(name, &Json::Object(obj))?;
        types.decode(&decl.ret, &reply, "$").map_err(|message| PluginError::Reply { name: name.to_string(), message })
    }

    /// Call an `extern` by its declaration object, looking up its return type for decoding.
    pub fn call_decl(&self, types: &schema::Types, decl: &ExternDecl, args: &[Value]) -> Result<Value, PluginError> {
        self.call_value(types, &decl.name, args)
    }

    /// Call `name` with JSON arguments, decode the reply as `ret` and encode it back. This is the path a
    /// JSON-boundary caller uses; the result matches the interpreter's encoding of the same value.
    pub fn call_json_typed(&self, types: &schema::Types, decl: &ExternDecl, args: &Json) -> Result<Json, PluginError> {
        let Some(obj) = args.as_object() else {
            return Err(PluginError::Call { name: decl.name.clone(), message: "arguments must be a JSON object".to_string() });
        };
        let mut values = vec![];
        for (pname, ty) in &decl.params {
            let j = obj.get(pname).ok_or_else(|| PluginError::Call { name: decl.name.clone(), message: format!("missing argument `{}`", pname) })?;
            let v = types.decode(ty, j, &format!("$.{}", pname)).map_err(|message| PluginError::Call { name: decl.name.clone(), message })?;
            values.push(v);
        }
        let v = self.call_value(types, &decl.name, &values)?;
        Ok(schema::encode(&v))
    }
}

struct ReplyGuard {
    ptr: *mut std::os::raw::c_char,
    free: FreeSymbol,
}

impl Drop for ReplyGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { (self.free)(self.ptr) };
        }
    }
}

fn panic_message(p: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_string()
    }
}

fn canon_type(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn canon_effects(effects: &[String]) -> Vec<String> {
    let mut v: Vec<String> = effects.iter().map(|e| e.trim().to_string()).collect();
    v.sort();
    v.dedup();
    v
}

/// Compare a manifest with the program's extern declarations. Returns one problem per difference,
/// with enough detail to fix the plugin or the declaration.
pub fn check_manifest(manifest: &Manifest, decls: &[ExternDecl]) -> Vec<String> {
    let mut problems = vec![];
    for decl in decls {
        let want = decl.manifest_fn();
        let Some(got) = manifest.functions.iter().find(|f| f.name == decl.name) else {
            problems.push(format!("extern `{}` is not in the manifest", decl.name));
            continue;
        };
        if got.params.len() != want.params.len() {
            problems.push(format!("extern `{}` takes {} parameter(s) in tato but the manifest lists {}", decl.name, want.params.len(), got.params.len()));
        }
        for (i, (w, g)) in want.params.iter().zip(&got.params).enumerate() {
            if w.name != g.name {
                problems.push(format!("extern `{}` parameter {} is `{}` in tato but `{}` in the manifest", decl.name, i + 1, w.name, g.name));
            }
            if canon_type(&w.ty) != canon_type(&g.ty) {
                problems.push(format!("extern `{}` parameter `{}` is `{}` in tato but `{}` in the manifest", decl.name, w.name, w.ty, g.ty));
            }
        }
        if canon_type(&want.ret) != canon_type(&got.ret) {
            problems.push(format!("extern `{}` returns `{}` in tato but `{}` in the manifest", decl.name, want.ret, got.ret));
        }
        let we = canon_effects(&want.effects);
        let ge = canon_effects(&got.effects);
        if we != ge {
            problems.push(format!("extern `{}` declares effects {{{}}} in tato but the manifest lists {{{}}}", decl.name, we.join(", "), ge.join(", ")));
        }
    }
    for f in &manifest.functions {
        if !decls.iter().any(|d| d.name == f.name) {
            problems.push(format!("manifest exports `{}`, which is not an extern declaration in the program", f.name));
        }
    }
    problems
}
