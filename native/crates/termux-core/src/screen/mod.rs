//! Terminal screen model — ports of `TerminalRow.java`, `TerminalBuffer.java`
//! and `TextStyle.java`.

mod buffer;
mod row;

pub mod text_style;

pub use buffer::{TerminalBuffer, TERMINAL_BITMAP_NUM_END, TERMINAL_BITMAP_NUM_START};
pub use row::TerminalRow;

/// The max size in bytes of a terminal image's pixels — port of
/// `TerminalBitmap.MAX_BITMAP_SIZE`.
///
/// Java reads this from `ro.hwui.max_texture_allocation_size` (default 150MB
/// on Android 15+ and 100MB below). The pure-Rust core uses the 150MB default
/// for every platform; the JNI layer may override it later.
pub const MAX_BITMAP_SIZE: i64 = 150 * 1024 * 1024;

/// An image (bitmap/sixel) attached to the terminal screen.
///
/// The image protocol parsing (Sixel, iTerm2) is ported separately; this
/// struct holds the raw pixel data so the buffer can manage image lifecycles
/// (garbage collection, scroll-out removal).
pub struct TerminalImage {
    /// The image pixels in RGBA order.
    pub pixels: Box<[u8]>,
    /// The image size in pixels.
    pub width: u32,
    pub height: u32,
    /// The size of a terminal cell used when placing the image.
    pub cell_width: i32,
    pub cell_height: i32,
    /// The number of rows scrolled when the image was placed.
    pub scroll_lines: i32,
    /// The cursor movement (columns, rows) caused by placing the image.
    pub cursor_delta: (i32, i32),
}
