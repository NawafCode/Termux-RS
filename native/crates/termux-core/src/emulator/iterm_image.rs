//! Port of `ITermImage.java` — an iTerm image received via `OSC 1337`.
//!
//! - https://iterm2.com/documentation-images.html

use base64::engine::general_purpose::{STANDARD, URL_SAFE};
use base64::Engine;

/// The states of an [`ITermImage`] — port of `ITermImage.ImageState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ImageState {
    Init = 0,
    ArgumentsRead = 1,
    ImageReading = 2,
    ImageRead = 3,
    ImageDecoded = 4,
    Failed = 5,
}

impl ImageState {
    fn name(self) -> &'static str {
        match self {
            ImageState::Init => "init",
            ImageState::ArgumentsRead => "arguments_read",
            ImageState::ImageReading => "image_reading",
            ImageState::ImageRead => "image_read",
            ImageState::ImageDecoded => "image_decoded",
            ImageState::Failed => "Failed",
        }
    }
}

/// An iTerm image in the process of being received — port of `ITermImage`.
///
/// The Java version indexes into the OSC argument string with UTF-16 units;
/// this port uses `char` indices, which agree for the ASCII content used by
/// the protocol.
pub struct ITermImage {
    is_multipart: bool,
    width: i32,
    height: i32,
    inline: bool,
    preserve_aspect_ratio: bool,
    encoded_image: String,
    decoded_image: Option<Vec<u8>>,
    current_state: ImageState,
    previous_state: ImageState,
}

impl ITermImage {
    pub fn new(is_multipart: bool) -> Self {
        Self {
            is_multipart,
            width: -1,
            height: -1,
            inline: false,
            preserve_aspect_ratio: true,
            encoded_image: String::with_capacity(4096),
            decoded_image: None,
            current_state: ImageState::Init,
            previous_state: ImageState::Init,
        }
    }

    pub fn is_multipart(&self) -> bool {
        self.is_multipart
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    pub fn is_inline(&self) -> bool {
        self.inline
    }

    pub fn should_preserve_aspect_ratio(&self) -> bool {
        self.preserve_aspect_ratio
    }

    pub fn is_image_decoded(&self) -> bool {
        self.current_state == ImageState::ImageDecoded
    }

    pub fn decoded_image(&self) -> Option<&[u8]> {
        self.decoded_image.as_deref()
    }

    /// Port of `ITermImage.setState()`. The state transition cannot go back
    /// or change once the image has been decoded.
    fn set_state(&mut self, new_state: ImageState) -> bool {
        if new_state < self.current_state || self.current_state == ImageState::ImageDecoded {
            log::error!(
                "Invalid image state transition from \"{}\" to \"{}\"",
                self.current_state.name(),
                new_state.name()
            );
            return false;
        }

        // The Failed state can be set again, but the previous state is kept
        // so that the last valid state is preserved.
        if self.current_state != ImageState::Failed {
            self.previous_state = self.current_state;
        }

        self.current_state = new_state;
        true
    }

    fn set_state_failed(&mut self, error: Option<&str>) -> bool {
        if let Some(error) = error {
            log::error!("{error}");
        }
        self.set_state(ImageState::Failed)
    }

    fn ensure_state(&mut self, expected_state: ImageState, function_name: &str) -> bool {
        if self.current_state != expected_state {
            log::error!(
                "The current image state is \"{}\" but expected \"{}\" while calling '{}' for {} image",
                self.current_state.name(),
                expected_state.name(),
                function_name,
                if self.is_multipart { "multipart" } else { "singlepart" },
            );
            return false;
        }
        true
    }

    /// Port of `ITermImage.readArguments()`. Returns the index of the next
    /// argument to read, or `-1` on failure.
    pub fn read_arguments(
        &mut self,
        cell_width_pixels: i32,
        columns: i32,
        cell_height_pixels: i32,
        rows: i32,
        osc_args: &[char],
        mut index: usize,
    ) -> i32 {
        if !self.ensure_state(ImageState::Init, "ImageState.readArguments()") {
            return -1;
        }

        let mut last_param = false;
        while index < osc_args.len() {
            let ch = osc_args[index];
            // End of optional arguments.
            if ch == ':' && !self.is_multipart {
                break;
            } else if ch == ' ' {
                index += 1;
                continue;
            }

            let key_end_index = match osc_args[index..]
                .iter()
                .position(|&c| c == '=')
                .map(|p| index + p)
            {
                Some(i) => i,
                None => {
                    self.set_state_failed(Some(&format!(
                            "The key for an argument not found after index {index} in osc argument string"
                        )));
                    return -1;
                }
            };
            let arg_key: String = osc_args[index..key_end_index].iter().collect();

            let value_end_index = match osc_args[key_end_index..]
                .iter()
                .position(|&c| c == ';')
                .map(|p| key_end_index + p)
            {
                Some(i) => {
                    index = i + 1;
                    i
                }
                None => {
                    if !self.is_multipart {
                        // The last key value for `File=` command arguments
                        // may end with a colon `:` instead of a semi
                        // colon `;`.
                        match osc_args[key_end_index..]
                            .iter()
                            .position(|&c| c == ':')
                            .map(|p| key_end_index + p)
                        {
                            Some(i) => {
                                index = i;
                                last_param = true;
                                i
                            }
                            None => {
                                self.set_state_failed(Some(&format!(
                                        "The value for an argument not found after index {index} in osc argument string"
                                    )));
                                return -1;
                            }
                        }
                    } else {
                        // The last key value for `MultipartFile=` command
                        // arguments may end without a semi colon `;`.
                        index = osc_args.len();
                        osc_args.len()
                    }
                }
            };

            if value_end_index <= key_end_index {
                self.set_state_failed(Some(&format!(
                    "The argument key end index {key_end_index} is <= value end index {value_end_index} in osc argument string"
                )));
                return -1;
            }

            let arg_value: String = osc_args[key_end_index + 1..value_end_index]
                .iter()
                .collect();

            if arg_key.eq_ignore_ascii_case("inline") {
                self.inline = arg_value == "1";
            } else if arg_key.eq_ignore_ascii_case("preserveAspectRatio") {
                self.preserve_aspect_ratio = arg_value != "0";
            } else if arg_key.eq_ignore_ascii_case("width") {
                let mut factor = cell_width_pixels as f64;
                let mut int_value_end_index = arg_value.len();
                if arg_value.ends_with("px") {
                    factor = 1.0;
                    int_value_end_index -= 2;
                } else if arg_value.ends_with('%') {
                    factor = 0.01 * cell_width_pixels as f64 * columns as f64;
                    int_value_end_index -= 1;
                }
                if let Ok(v) = arg_value[..int_value_end_index].parse::<i32>() {
                    self.width = (factor * v as f64) as i32;
                }
            } else if arg_key.eq_ignore_ascii_case("height") {
                let mut factor = cell_height_pixels as f64;
                let mut int_value_end_index = arg_value.len();
                if arg_value.ends_with("px") {
                    factor = 1.0;
                    int_value_end_index -= 2;
                } else if arg_value.ends_with('%') {
                    factor = 0.01 * cell_height_pixels as f64 * rows as f64;
                    int_value_end_index -= 1;
                }
                if let Ok(v) = arg_value[..int_value_end_index].parse::<i32>() {
                    self.height = (factor * v as f64) as i32;
                }
            } else {
                // `name` and `size` keys are not supported.
            }

            if last_param {
                break;
            }
        }

        self.set_state(ImageState::ArgumentsRead);
        index as i32
    }

    /// Port of `ITermImage.readImage()`.
    pub fn read_image(&mut self, osc_args: &[char], index: usize) -> bool {
        if !self.is_multipart {
            if !self.ensure_state(ImageState::ArgumentsRead, "ImageState.readImage()") {
                return false;
            }

            if index < osc_args.len() {
                if let Some(colon_index) = osc_args[index..]
                    .iter()
                    .position(|&c| c == ':')
                    .map(|p| index + p)
                {
                    if colon_index + 1 < osc_args.len() {
                        self.set_state(ImageState::ImageReading);
                        let image_start_index = colon_index + 1;
                        self.encoded_image
                            .extend(osc_args[image_start_index..].iter());
                        self.set_state(ImageState::ImageRead);
                        return true;
                    }
                }
            }

            self.set_state_failed(Some(&format!(
                "Failed to read singlepart image from index {index} in osc argument string"
            )));
            return false;
        }

        if self.current_state != ImageState::ImageReading
            && !self.ensure_state(ImageState::ArgumentsRead, "ImageState.readImage()")
        {
            return false;
        }

        // An empty `FilePart=` command could be received as well, so change
        // state before the length check below.
        self.set_state(ImageState::ImageReading);

        if index < osc_args.len() {
            self.encoded_image.extend(osc_args[index..].iter());
            return true;
        }

        self.set_state_failed(Some(&format!(
            "Failed to read multipart image from index {index} in osc argument string"
        )));
        false
    }

    /// Port of `ITermImage.setMultiPartImageRead()`.
    pub fn set_multipart_image_read(&mut self) -> bool {
        if !self.is_multipart {
            log::error!(
                "Attempting to call 'ImageState.setMultiPartImageRead()' for a singlepart image"
            );
            return false;
        }

        // A `FileEnd` command may have been received without a `FilePart=`
        // command preceding it.
        if !self.ensure_state(
            ImageState::ImageReading,
            "ImageState.setMultiPartImageRead()",
        ) {
            return false;
        }

        self.set_state(ImageState::ImageRead)
    }

    /// Port of `ITermImage.decodeImage()`.
    pub fn decode_image(&mut self) -> bool {
        if !self.ensure_state(ImageState::ImageRead, "ImageState.decodeImage()") {
            return false;
        }

        if self.encoded_image.is_empty() {
            self.set_state_failed(Some("Cannot decoded an empty image"));
            return false;
        }

        while self.encoded_image.len() % 4 != 0 {
            self.encoded_image.push('=');
        }

        // Clear the original encoded image from memory as it is no longer
        // needed.
        let encoded_image = std::mem::take(&mut self.encoded_image);

        // Android's `Base64.DEFAULT` accepts the URL-safe alphabet; try both.
        match STANDARD
            .decode(&encoded_image)
            .or_else(|_| URL_SAFE.decode(&encoded_image))
        {
            Ok(decoded) if decoded.len() >= 2 => {
                self.decoded_image = Some(decoded);
                self.set_state(ImageState::ImageDecoded)
            }
            _ => {
                self.set_state_failed(Some("The decoded image is not valid"));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn state_transitions() {
        let mut image = ITermImage::new(false);
        // Cannot skip states.
        assert!(!image.decode_image());
        assert!(!image.set_multipart_image_read());
        // Cannot go back once decoded.
        let mut image = ITermImage::new(false);
        assert!(image.set_state(ImageState::ArgumentsRead));
        assert!(!image.set_state(ImageState::Init));
        // Failed can be set repeatedly and preserves the previous state.
        let mut image = ITermImage::new(false);
        image.set_state(ImageState::ArgumentsRead);
        assert!(image.set_state_failed(None));
        assert!(image.set_state_failed(None));
        assert_eq!(image.previous_state, ImageState::ArgumentsRead);
    }

    #[test]
    fn read_singlepart_arguments() {
        let mut image = ITermImage::new(false);
        // `File=inline=1;width=10px;height=5px:`
        let args = to_chars("1337;File=inline=1;width=10px;height=5px:");
        let index = image.read_arguments(13, 10, 15, 5, &args, 10);
        assert!(index >= 10);
        assert!(image.is_inline());
        assert_eq!(10, image.width());
        assert_eq!(5, image.height());
        assert!(image.should_preserve_aspect_ratio());

        // Percent widths are relative to the full terminal size.
        let mut image = ITermImage::new(false);
        let args = to_chars("1337;File=inline=0;width=50%;height=25%:");
        let index = image.read_arguments(10, 80, 20, 24, &args, 10);
        assert!(index >= 10);
        assert!(!image.is_inline());
        assert_eq!(400, image.width(), "50% of 80 columns * 10 pixels");
        assert_eq!(120, image.height(), "25% of 24 rows * 20 pixels");
    }

    #[test]
    fn read_multipart_arguments() {
        let mut image = ITermImage::new(true);
        let args = to_chars("1337;MultipartFile=inline=1;width=80");
        let index = image.read_arguments(10, 80, 20, 24, &args, 19);
        assert!(index >= 19);
        assert!(image.is_inline());
        assert_eq!(800, image.width());
        // The missing height stays at its initial value.
        assert_eq!(-1, image.height());
    }

    #[test]
    fn decode_singlepart_image() {
        let mut image = ITermImage::new(false);
        image.set_state(ImageState::ArgumentsRead);
        // "hello" in base64 is "aGVsbG8=".
        let args = to_chars("1337;File=inline=1:aGVsbG8");
        assert!(image.read_image(&args, 10));
        assert!(image.decode_image());
        assert!(image.is_image_decoded());
        assert_eq!(b"hello", image.decoded_image().unwrap());

        // Padding is added automatically.
        let mut image = ITermImage::new(false);
        image.set_state(ImageState::ArgumentsRead);
        let args = to_chars("1337;File=inline=1:aGVsbG8=");
        assert!(image.read_image(&args, 10));
        assert!(image.decode_image());
        assert_eq!(b"hello", image.decoded_image().unwrap());

        // Invalid base64 fails.
        let mut image = ITermImage::new(false);
        image.set_state(ImageState::ArgumentsRead);
        let args = to_chars("1337;File=inline=1:!!!not-base64!!!");
        assert!(image.read_image(&args, 10));
        assert!(!image.decode_image());
        assert!(!image.is_image_decoded());
    }

    #[test]
    fn multipart_image() {
        let mut image = ITermImage::new(true);
        image.set_state(ImageState::ArgumentsRead);
        assert!(image.read_image(&to_chars("1337;FilePart=aGVs"), 14));
        assert!(image.read_image(&to_chars("1337;FilePart=bG8="), 14));
        assert!(image.set_multipart_image_read());
        assert!(image.decode_image());
        assert_eq!(b"hello", image.decoded_image().unwrap());
    }
}
