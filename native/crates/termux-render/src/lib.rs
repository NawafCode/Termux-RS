//! OpenGL ES 3.0 GPU terminal renderer for Termux-RS with Arabic/Bidi,
//! Color Emoji, and Sixel/iTerm2 inline image support.

pub mod atlas;
pub mod bidi;
pub mod colr;
pub mod egl;
pub mod fonts;
pub mod frame_builder;
pub mod gles;
pub mod render_thread;
pub mod selection;
pub mod shaders;
pub mod shaper;
pub mod sixel_tex;
pub mod types;

pub use bidi::BidiLayout;
pub use egl::{release_native_window, NativeWindowPtr};
pub use fonts::FontCatalog;
pub use frame_builder::CapturedScreen;
pub use render_thread::{EmulatorSource, GpuRendererHandle};
pub use sixel_tex::SixelTextureCache;
pub use types::{FontMetrics, SelectionState, ViewState};
