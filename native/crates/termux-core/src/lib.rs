//! Safe Rust core for Termux.
//!
//! The crate is intentionally free of Android dependencies so that the core
//! logic can be built and tested on a regular Linux host. The Android-facing
//! bindings live in the separate `termux-jni` crate.

pub mod byte_queue;
pub mod emulator;
pub mod local_socket;
pub mod process;
pub mod pty;
pub mod screen;
pub mod session;
pub mod wcwidth;

// Ported from Java and verified with rust-anything, see `rust/MAP.md`.

/// Splits the command lines of the `am` socket into arguments.
#[path = "../../../../rust/argument-tokenizer-rs/src/port.rs"]
pub mod arguments;
/// Conversions between text and values.
#[path = "../../../../rust/data-utils-rs/src/port.rs"]
pub mod conversions;
/// Text form of file permissions.
#[path = "../../../../rust/file-permissions-rs/src/port.rs"]
pub mod file_permissions;
/// The bytes a terminal sends for a key.
#[path = "../../../../rust/key-handler-rs/src/port.rs"]
pub mod key_codes;
/// Compares and shortens URLs.
#[path = "../../../../rust/url-utils-rs/src/port.rs"]
pub mod url_text;
/// URL search in terminal text.
#[path = "../../../../rust/find-urls-rs/src/port.rs"]
pub mod urls;

mod wcwidth_tables;
