//! App logic of Termux.
//!
//! Like `termux-core`, this crate does not depend on Android. What the app
//! needs from the system is passed in by `termux-jni`.

pub mod bootstrap;
pub mod documents;
pub mod files;
pub mod identity;
pub mod results;
pub mod settings;
pub mod termux_paths;

// Ported from Java and verified with rust-anything, see `rust/MAP.md`.

/// Names, types and permissions of files.
#[path = "../../../../rust/file-names-rs/src/port.rs"]
pub mod file_names;
/// Decisions of the extra keys, the session list and the shortcuts.
#[path = "../../../../rust/interface-logic-rs/src/port.rs"]
pub mod interface_logic;
/// Decisions on the space around the terminal.
#[path = "../../../../rust/layout-logic-rs/src/port.rs"]
pub mod layout_logic;
/// Texts for errors, reports and long log messages.
#[path = "../../../../rust/messages-rs/src/port.rs"]
pub mod messages;
/// Calculations on preferences. Android keeps the preferences themselves.
#[path = "../../../../rust/preferences-rs/src/port.rs"]
pub mod preferences;
/// The format of `termux.properties` and the meaning of its keys.
#[path = "../../../../rust/properties-rs/src/port.rs"]
pub mod properties;
/// Decisions of the service that runs sessions and tasks.
#[path = "../../../../rust/service-logic-rs/src/port.rs"]
pub mod service_logic;
/// Texts around shell commands: variables, interpreters and results.
#[path = "../../../../rust/shell-text-rs/src/port.rs"]
pub mod shell_text;
/// The output of `getprop`.
#[path = "../../../../rust/system-properties-rs/src/port.rs"]
pub mod system_properties;
/// Decisions of the terminal view: keys, size and scrolling.
#[path = "../../../../rust/view-logic-rs/src/port.rs"]
pub mod view_logic;
