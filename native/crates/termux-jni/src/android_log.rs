//! Minimal Android Logcat backend for the `log` crate.
//!
//! Forwards `log::error!` / `log::warn!` emitted by `termux-core` directly to
//! Android's `__android_log_write` without adding extra third-party crates. On
//! non-Android hosts (tests/clippy), initialization is a no-op.

#[cfg(target_os = "android")]
mod imp {
    use std::ffi::{c_char, c_int, CString};
    use std::sync::Once;

    use log::{Level, LevelFilter, Log, Metadata, Record};

    const ANDROID_LOG_ERROR: c_int = 6;
    const ANDROID_LOG_WARN: c_int = 5;
    const ANDROID_LOG_INFO: c_int = 4;
    const ANDROID_LOG_DEBUG: c_int = 3;
    const ANDROID_LOG_VERBOSE: c_int = 2;

    const TAG: &[u8] = b"TermuxCore\0";

    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    struct AndroidLogger;

    impl Log for AndroidLogger {
        fn enabled(&self, metadata: &Metadata) -> bool {
            metadata.level() <= Level::Warn
        }

        fn log(&self, record: &Record) {
            if !self.enabled(record.metadata()) {
                return;
            }
            let prio = match record.level() {
                Level::Error => ANDROID_LOG_ERROR,
                Level::Warn => ANDROID_LOG_WARN,
                Level::Info => ANDROID_LOG_INFO,
                Level::Debug => ANDROID_LOG_DEBUG,
                Level::Trace => ANDROID_LOG_VERBOSE,
            };
            let formatted = format!("{}", record.args());
            // Replace any interior NUL byte so CString creation always succeeds.
            let sanitized = if formatted.as_bytes().contains(&0) {
                formatted.replace('\0', "\\0")
            } else {
                formatted
            };
            if let Ok(message) = CString::new(sanitized) {
                // SAFETY: `TAG` and `message` are valid NUL-terminated strings.
                unsafe {
                    let _ =
                        __android_log_write(prio, TAG.as_ptr().cast::<c_char>(), message.as_ptr());
                }
            }
        }

        fn flush(&self) {}
    }

    static LOGGER: AndroidLogger = AndroidLogger;
    static INIT: Once = Once::new();

    pub fn init() {
        INIT.call_once(|| {
            if log::set_logger(&LOGGER).is_ok() {
                log::set_max_level(LevelFilter::Warn);
            }
        });
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    pub fn init() {}
}

/// Initializes the Android Logcat logger (idempotent; no-op on non-Android).
pub fn init() {
    imp::init();
}
