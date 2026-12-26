//! Safe Rust core for Termux.
//!
//! The crate is intentionally free of Android dependencies so that the core
//! logic can be built and tested on a regular Linux host. The Android-facing
//! bindings live in the separate `termux-jni` crate.

pub mod byte_queue;
pub mod emulator;
pub mod local_socket;
pub mod pty;
pub mod screen;
pub mod session;
/// URL search in terminal text, ported and verified with rust-anything.
#[path = "../../../../rust/find-urls-rs/src/port.rs"]
pub mod urls;
pub mod wcwidth;

mod wcwidth_tables;
