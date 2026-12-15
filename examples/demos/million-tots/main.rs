//! million-tots: a million tots in a field, and each wants to know how far away the nearest potato is.

// The tots runtime and the JIT are on a branch of their own. Until it is merged these features do not exist.
#![allow(unexpected_cfgs)]

#[path = "../common/mod.rs"]
mod common;

#[cfg(all(feature = "jit", feature = "tots"))]
mod field;

#[cfg(all(feature = "jit", feature = "tots"))]
fn main() {
    field::run(&common::Args::parse());
}

#[cfg(not(all(feature = "jit", feature = "tots")))]
fn main() {
    common::die("this demo needs the tots runtime and the JIT (--features jit,tots). Both are on branch pete/cranelift-tots until that is merged");
}
