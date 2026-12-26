//! The Rust port of the text functions of `UrlUtils`.

#![forbid(unsafe_code)]

/// Port of `removeProtocol` (`src/main/java/reference/UrlUtilsReference.java`).
///
/// Removes a leading `https://www.`, `https://` or `www.`, in lower case only.
pub fn remove_protocol(url_string: String) -> Result<String, String> {
    Ok(without_protocol(&url_string).to_owned())
}

fn without_protocol(url: &str) -> &str {
    match url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    {
        Some(rest) => rest.strip_prefix("www.").unwrap_or(rest),
        None => url.strip_prefix("www.").unwrap_or(url),
    }
}

/// Port of `areUrlsEqual` (`src/main/java/reference/UrlUtilsReference.java`).
///
/// Ignores the protocol and trailing slashes.
pub fn are_urls_equal(url1: String, url2: String) -> Result<bool, String> {
    Ok(without_trailing_slashes(without_protocol(&url1))
        == without_trailing_slashes(without_protocol(&url2)))
}

/// Removes what the pattern `/+$` matches. `$` also matches before a final line
/// terminator, which Android takes to be any of these; a desktop JVM knows
/// fewer.
fn without_trailing_slashes(text: &str) -> String {
    let body = text.strip_suffix("\r\n").unwrap_or_else(|| {
        text.strip_suffix(['\n', '\x0b', '\x0c', '\r', '\u{85}', '\u{2028}', '\u{2029}'])
            .unwrap_or(text)
    });
    format!("{}{}", body.trim_end_matches('/'), &text[body.len()..])
}

#[cfg(test)]
mod tests {
    use super::{are_urls_equal, remove_protocol};

    #[test]
    fn protocol_and_www_are_removed_once() {
        for (url, expected) in [
            ("https://www.example.com", "example.com"),
            ("http://example.com", "example.com"),
            ("www.www.example.com", "www.example.com"),
            ("HTTP://example.com", "HTTP://example.com"),
            ("ftp://www.example.com", "ftp://www.example.com"),
        ] {
            assert_eq!(remove_protocol(url.to_owned()).unwrap(), expected);
        }
    }

    #[test]
    fn trailing_slashes_do_not_matter() {
        let equal = |a: &str, b: &str| are_urls_equal(a.to_owned(), b.to_owned()).unwrap();
        assert!(equal("https://www.example.com//", "example.com"));
        assert!(equal("example.com/\r\n", "example.com\r\n"));
        assert!(!equal("example.com/\n", "example.com"));
        // The slash is removed on the left and there is none to remove on the right.
        assert!(equal("example.com/\n\r/", "example.com/\n\r"));
        assert!(!equal("example.com/a", "example.com/A"));
    }
}
