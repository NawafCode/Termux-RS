//! The Rust port of `termux-shared/src/main/java/com/termux/shared/termux/data/TermuxUrlUtils.java`.
//!
//! The pattern is the original's, for an engine that never backtracks: text such
//! as `http://a:a:a:...` no longer takes quadratic time. Alternatives are still
//! preferred from left to right, so the same text is matched.

#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

/// `(?i)`, `\s` and `\d` follow Unicode here, as they do on Android.
static URL: LazyLock<Regex> = LazyLock::new(|| {
    const SCHEME: &str = concat!(
        "(?:dav|dict|dns|file|finger|ftps?|git|gemini|gopher|https?|imaps?|irc[6s]?|ip[fn]s|",
        r"ldaps?|pop3s?|rediss?|rsync|rtsp[su]?|sftp|smbs?|smtps?|svn(?:\+ssh)?|tcp|telnet|tftp|",
        "udp|vnc|wss?)",
    );
    const OCTET: &str = "(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)";
    const LETTER: &str = r"[a-z\u{a1}-\u{ffff}0-9]";
    const PATH: &str = r"[a-z0-9:@%\-._~!$&()*+,;=?/]*";

    let label = format!("(?:{LETTER}-*)*{LETTER}+");
    // The last label of a domain has two characters or more.
    let domain = format!(r"{label}(?:(?:\.{label})*\.(?:{LETTER}-*)+{LETTER}+)?");
    let pattern = format!(
        r"(?i){SCHEME}://(?:\S+(?::\S*)?@)?(?:(?:{OCTET}\.){{3}}{OCTET}|{domain}|/{label})(?::\d{{1,5}})?(?:/{PATH})?(?:#{PATH})?"
    );
    // INFALLIBLE: the pattern is constant and compiled by the tests below.
    Regex::new(&pattern).expect("the URL pattern is valid")
});

/// Port of `findUrls` (`termux-shared/src/main/java/com/termux/shared/termux/data/TermuxUrlUtils.java:124`).
///
/// Returns each URL once, in order of appearance.
pub fn find_urls(text: String) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    Ok(URL
        .find_iter(&text)
        .map(|url| url.as_str())
        .filter(|url| seen.insert(*url))
        .map(str::to_owned)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::find_urls;

    fn urls(text: &str) -> Vec<String> {
        find_urls(text.to_owned()).unwrap()
    }

    #[test]
    fn finds_each_url_once_in_order() {
        assert_eq!(
            urls("see http://b.com, https://a.com/x#y and http://b.com"),
            ["http://b.com", "https://a.com/x#y"]
        );
        assert!(urls("no links: http:// file:/// a.com").is_empty());
    }

    #[test]
    fn a_domain_ends_with_two_characters_or_more() {
        assert_eq!(urls("http://a.b.c"), ["http://a"]);
        assert_eq!(urls("http://a.b.cd"), ["http://a.b.cd"]);
        assert_eq!(urls("http://1.2.3.4.5"), ["http://1.2.3.4"]);
    }

    #[test]
    fn spaces_digits_and_case_follow_unicode() {
        assert_eq!(urls("http://us\u{a0}er@b.com"), ["http://us"]);
        assert_eq!(urls("http://a.com:١٢/x"), ["http://a.com:١٢/x"]);
        assert_eq!(
            urls("HTTP\u{17f}://a.com/\u{212a}"),
            ["HTTP\u{17f}://a.com/\u{212a}"]
        );
        assert_eq!(urls("http://مثال.com"), ["http://مثال.com"]);
    }

    #[test]
    fn repeated_colons_take_linear_time() {
        let started = std::time::Instant::now();
        assert_eq!(
            urls(&format!("http://{}", "a:".repeat(30_000))),
            ["http://a"]
        );
        assert!(started.elapsed().as_secs() < 5);
    }
}
