//! Port of `TerminalSixel.java` — a terminal sixel received via
//! `DCS q s..s ST` or `DCS P1; P2; P3; q s..s ST`.
//!
//! Android's `Bitmap` (ARGB_8888 `int` pixels) is replaced by a flat RGBA
//! `u8` buffer. Allocation failures are reported as `None`/`false` instead of
//! being caught as `OutOfMemoryError`, mirroring the Java error handling.

/// The default color map — port of `TerminalSixel.SIXEL__INITIAL_COLOR_MAP`.
pub const SIXEL_INITIAL_COLOR_MAP: [u32; 16] = [
    0xFF00_0000,
    0xFF33_33CC,
    0xFFCC_2323,
    0xFF33_CC33,
    0xFFCC_33CC,
    0xFF33_CCCC,
    0xFFCC_CC33,
    0xFF77_7777,
    0xFF44_4444,
    0xFF56_5699,
    0xFF99_4444,
    0xFF56_9956,
    0xFF99_5699,
    0xFF56_9999,
    0xFF99_9956,
    0xFFCC_CCCC,
];

/// A sixel is a group of six pixels in a vertical column.
pub const SIXEL_LINE_LEN: usize = 6;

/// The amount of extra dimension added when resizing a sixel when receiving
/// more image data.
pub const SIXEL_BITMAP_RESIZE_EXTRA_DIMENSION: i32 = 100;

/// The max value for the sixel Graphics Repeat Introducer.
pub const SIXEL_MAX_REPEAT: i32 = 8192;

/// An in-progress sixel image. Port of `TerminalSixel`.
pub struct TerminalSixel {
    /// Pixels in RGBA order, `buf_width * buf_height * 4` bytes long.
    pixels: Vec<u8>,
    /// The allocated bitmap dimensions.
    buf_width: i32,
    buf_height: i32,
    /// The used (drawn) image dimensions.
    width: i32,
    height: i32,
    cur_x: i32,
    cur_y: i32,
    color_map: [u32; 256],
    color: u32,
}

impl TerminalSixel {
    /// Port of `TerminalSixel.build()`.
    pub fn build(bitmap_width: i32, bitmap_height: i32) -> Option<Self> {
        let pixel_count = (bitmap_width as u64)
            .checked_mul(bitmap_height as u64)?
            .checked_mul(4)? as usize;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(pixel_count).ok()?;
        pixels.resize(pixel_count, 0);
        let mut color_map = [0u32; 256];
        color_map[..SIXEL_INITIAL_COLOR_MAP.len()].copy_from_slice(&SIXEL_INITIAL_COLOR_MAP);
        let color = color_map[0];
        Some(Self {
            pixels,
            buf_width: bitmap_width,
            buf_height: bitmap_height,
            width: 0,
            height: 0,
            cur_x: 0,
            cur_y: 0,
            color_map,
            color,
        })
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// Consumes the sixel, returning the pixel buffer with its allocated and
    /// used dimensions.
    pub fn into_parts(self) -> (Vec<u8>, i32, i32, i32, i32) {
        (
            self.pixels,
            self.buf_width,
            self.buf_height,
            self.width,
            self.height,
        )
    }

    /// Port of `TerminalSixel.readData()`.
    pub fn read_data(&mut self, code_point: u32, repeat: i32) -> bool {
        if repeat > SIXEL_MAX_REPEAT {
            log::error!(
                "The sixel repeat value {repeat} is greater than max repeat value {SIXEL_MAX_REPEAT}"
            );
            return false;
        }

        // Graphics Carriage Return `$`:
        // > The $ (2/4) character indicates the end of the sixel line. The
        // > active position returns to the left page border of the same sixel
        // > line. You can use this character to overprint lines.
        if code_point == u32::from(b'$') {
            self.cur_x = 0;
            return true;
        }

        // Graphics New Line `-`:
        // > The - (2/13) character indicates the end of a sixel line. The
        // > active position moves to the left margin of the next sixel line.
        if code_point == u32::from(b'-') {
            self.cur_x = 0;
            self.cur_y += SIXEL_LINE_LEN as i32;
            return true;
        }

        if self.buf_width < self.cur_x + repeat {
            let new_bitmap_width = self
                .cur_x
                .checked_add(repeat)
                .and_then(|v| v.checked_add(SIXEL_BITMAP_RESIZE_EXTRA_DIMENSION));
            match new_bitmap_width {
                Some(w) => {
                    if !self.resize_pixels(w, self.buf_height) {
                        return false;
                    }
                }
                None => {
                    log::error!("The new sixel bitmap width overflowed");
                    return false;
                }
            }
        }

        if self.buf_height < self.cur_y + SIXEL_LINE_LEN as i32 {
            let new_bitmap_height = self
                .cur_y
                .checked_add(SIXEL_LINE_LEN as i32)
                .and_then(|v| v.checked_add(SIXEL_BITMAP_RESIZE_EXTRA_DIMENSION));
            match new_bitmap_height {
                Some(h) => {
                    if !self.resize_pixels(self.buf_width, h) {
                        return false;
                    }
                }
                None => {
                    log::error!("The new sixel bitmap height overflowed");
                    return false;
                }
            }
        }

        let mut repeat = repeat;
        if self.cur_x + repeat > self.buf_width {
            repeat = self.buf_width - self.cur_x;
        }

        if self.cur_y + SIXEL_LINE_LEN as i32 > self.buf_height {
            log::error!(
                "The sixel cursor y position {} is greater than bitmap height {}",
                self.cur_y + SIXEL_LINE_LEN as i32,
                self.buf_height
            );
            return false;
        }

        // Sixel data characters are in the range of `?` (0x3F) to `~` (0x7E).
        // Each sixel data character represents six vertical pixels of data,
        // with a binary value equal to the character code value minus hex 3F.
        if repeat > 0 && (u32::from(b'?')..=u32::from(b'~')).contains(&code_point) {
            let b = code_point as u8 - b'?';
            if self.cur_y + SIXEL_LINE_LEN as i32 > self.height {
                self.height = self.cur_y + SIXEL_LINE_LEN as i32;
            }

            while repeat > 0 {
                for i in 0..SIXEL_LINE_LEN {
                    if (b & (1 << i)) != 0 {
                        self.set_pixel(self.cur_x, self.cur_y + i as i32);
                    }
                }
                self.cur_x += 1;
                if self.cur_x > self.width {
                    self.width = self.cur_x;
                }
                repeat -= 1;
            }
        }

        true
    }

    /// Port of `TerminalSixel.resize()`.
    pub fn resize(&mut self, sixel_width: i32, sixel_height: i32) -> bool {
        if sixel_width < 1 || sixel_height < 1 {
            return false;
        }

        let new_bitmap_width = i32::max(sixel_width, self.buf_width);
        let new_bitmap_height = i32::max(sixel_height, self.buf_height);

        if self.buf_width < new_bitmap_width || self.buf_height < new_bitmap_height {
            self.resize_pixels(new_bitmap_width, new_bitmap_height)
        } else {
            true
        }
    }

    /// Port of `TerminalSixel.setColor()`.
    pub fn set_color(&mut self, color: i32) {
        if (0..self.color_map.len() as i32).contains(&color) {
            self.color = self.color_map[color as usize];
        }
    }

    /// Port of `TerminalSixel.setRGBColor()`.
    pub fn set_rgb_color(&mut self, color: i32, r: i32, g: i32, b: i32) {
        if (0..self.color_map.len() as i32).contains(&color) {
            let red = i32::min(255, r * 255 / 100) as u32;
            let green = i32::min(255, g * 255 / 100) as u32;
            let blue = i32::min(255, b * 255 / 100) as u32;
            self.color = 0xff00_0000 + (red << 16) + (green << 8) + blue;
            self.color_map[color as usize] = self.color;
        }
    }

    fn set_pixel(&mut self, x: i32, y: i32) {
        let index = (y as usize * self.buf_width as usize + x as usize) * 4;
        let color = self.color;
        self.pixels[index] = (color >> 16 & 0xFF) as u8; // R.
        self.pixels[index + 1] = (color >> 8 & 0xFF) as u8; // G.
        self.pixels[index + 2] = (color & 0xFF) as u8; // B.
        self.pixels[index + 3] = (color >> 24 & 0xFF) as u8; // A.
    }

    /// Port of `TerminalBitmap.resizeBitmap()` for the sixel buffer: copies
    /// the top-left region to a resized (transparent) buffer.
    fn resize_pixels(&mut self, new_width: i32, new_height: i32) -> bool {
        let new_size = (new_width as u64)
            .checked_mul(new_height as u64)
            .and_then(|v| v.checked_mul(4));
        let Some(new_size) = new_size else {
            log::error!(
                "The new sixel bitmap size for width {new_width} and height {new_height} overflowed"
            );
            return false;
        };
        if new_size > crate::screen::MAX_BITMAP_SIZE as u64 {
            log::error!(
                "The new sixel bitmap after resize with width {new_width} and height {new_height} \
                 has size {new_size} greater than max bitmap size {}",
                crate::screen::MAX_BITMAP_SIZE
            );
            return false;
        }

        let mut new_pixels = Vec::new();
        if new_pixels.try_reserve_exact(new_size as usize).is_err() {
            log::error!("Resize sixel bitmap to width {new_width} and height {new_height} failed");
            return false;
        }
        new_pixels.resize(new_size as usize, 0);

        let copy_width = usize::min(self.buf_width as usize, new_width as usize);
        let copy_height = usize::min(self.buf_height as usize, new_height as usize);
        for row in 0..copy_height {
            let src_start = row * self.buf_width as usize * 4;
            let dst_start = row * new_width as usize * 4;
            new_pixels[dst_start..dst_start + copy_width * 4]
                .copy_from_slice(&self.pixels[src_start..src_start + copy_width * 4]);
        }

        self.pixels = new_pixels;
        self.buf_width = new_width;
        self.buf_height = new_height;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel_at(sixel: &TerminalSixel, x: i32, y: i32) -> (u8, u8, u8, u8) {
        let index = (y as usize * sixel.buf_width as usize + x as usize) * 4;
        (
            sixel.pixels[index],
            sixel.pixels[index + 1],
            sixel.pixels[index + 2],
            sixel.pixels[index + 3],
        )
    }

    #[test]
    fn basic_sixels() {
        // '?' (0x3F) has value 0, so it draws no pixels, but it still
        // advances the cursor and grows the used height like Java does.
        let mut sixel = TerminalSixel::build(100, 100).unwrap();
        assert!(sixel.read_data(u32::from('?'), 1));
        assert_eq!((1, 6), (sixel.width, sixel.height));
        assert_eq!((1, 0), (sixel.cur_x, sixel.cur_y));
        assert_eq!((0, 0, 0, 0), pixel_at(&sixel, 0, 0));

        // '~' (0x7E) has value 63, so all six pixels are set in the default
        // (black, 0xFF000000) color.
        let mut sixel = TerminalSixel::build(100, 100).unwrap();
        assert!(sixel.read_data(u32::from('~'), 1));
        assert_eq!((1, 6), (sixel.width, sixel.height));
        assert_eq!((1, 0), (sixel.cur_x, sixel.cur_y));
        for i in 0..SIXEL_LINE_LEN {
            assert_eq!((0, 0, 0, 0xFF), pixel_at(&sixel, 0, i as i32));
        }
    }

    #[test]
    fn repeat_and_carriage_return() {
        // '@' (0x40) has value 1: only the first (top) pixel of each column.
        let mut sixel = TerminalSixel::build(100, 100).unwrap();
        assert!(sixel.read_data(u32::from('@'), 3));
        assert_eq!(3, sixel.width);
        for x in 0..3 {
            assert_eq!((0, 0, 0, 0xFF), pixel_at(&sixel, x, 0));
            assert_eq!((0, 0, 0, 0), pixel_at(&sixel, x, 1));
        }
        // Graphics Carriage Return $ resets the active x position.
        assert!(sixel.read_data(u32::from('$'), 1));
        assert_eq!(0, sixel.cur_x);
        assert!(sixel.read_data(u32::from('@'), 1));
        assert_eq!(3, sixel.width, "width must not shrink");
        // The new pixel overwrites column 0.
        assert_eq!((0, 0, 0, 0xFF), pixel_at(&sixel, 0, 0));
    }

    #[test]
    fn new_line_advances_y() {
        let mut sixel = TerminalSixel::build(100, 100).unwrap();
        assert!(sixel.read_data(u32::from('@'), 1));
        assert_eq!(6, sixel.height);
        assert!(sixel.read_data(u32::from('-'), 1));
        assert_eq!(0, sixel.cur_x);
        assert_eq!(SIXEL_LINE_LEN as i32, sixel.cur_y);
        assert!(sixel.read_data(u32::from('@'), 1));
        assert_eq!(
            2 * SIXEL_LINE_LEN as i32,
            sixel.height,
            "height grows past the new line"
        );
        assert_eq!((0, 0, 0, 0xFF), pixel_at(&sixel, 0, SIXEL_LINE_LEN as i32));
    }

    #[test]
    fn colors() {
        let mut sixel = TerminalSixel::build(100, 100).unwrap();
        // Basic color #1 is 0xFF3333CC in the initial map.
        sixel.set_color(1);
        assert!(sixel.read_data(u32::from('~'), 1));
        assert_eq!((0x33, 0x33, 0xCC, 0xFF), pixel_at(&sixel, 0, 0));

        // RGB color: #200;2;100;50;0 -> r=255, g=127 (127.5 truncated), b=0.
        sixel.set_rgb_color(200, 100, 50, 0);
        assert!(sixel.read_data(u32::from('~'), 1));
        assert_eq!((0xFF, 0x7F, 0x00, 0xFF), pixel_at(&sixel, 1, 0));

        // And the palette entry itself is updated.
        let mut sixel = TerminalSixel::build(100, 100).unwrap();
        sixel.set_rgb_color(3, 100, 0, 0);
        sixel.set_color(3);
        assert!(sixel.read_data(u32::from('~'), 1));
        assert_eq!((0xFF, 0x00, 0x00, 0xFF), pixel_at(&sixel, 0, 0));
    }

    #[test]
    fn repeat_over_limit_fails() {
        let mut sixel = TerminalSixel::build(100, 100).unwrap();
        assert!(!sixel.read_data(u32::from('~'), SIXEL_MAX_REPEAT + 1));
    }

    #[test]
    fn raster_resize() {
        let mut sixel = TerminalSixel::build(10, 10).unwrap();
        assert!(sixel.resize(100, 50));
        assert_eq!((100, 50), (sixel.buf_width, sixel.buf_height));
        // Shrinking must not lose pixels: the buffer only grows.
        assert!(sixel.resize(1, 1));
        assert_eq!((100, 50), (sixel.buf_width, sixel.buf_height));
        assert!(!sixel.resize(0, 10));
    }
}
