//! Local imports have a smaller scope than network subscriptions.

use super::{foundation_channel, read_data, Channel, LIMIT};

/// Parse one local RSS or Atom document without loading linked content.
///
/// # Errors
/// Reject non-UTF-8 data, unsupported formats, invalid or ambiguous articles,
/// titles over 1024 Unicode scalars, and files exceeding 2 MiB or 64 entries.
/// Never quote private input in errors.
pub fn read_local_feed(bytes: &[u8]) -> Result<Channel, String> {
    const INVALID: &str = "Choose a valid UTF-8 RSS or Atom feed with 1–64 articles.";
    if bytes.len() > LIMIT {
        return Err("Feed exceeds 2 MiB.".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| INVALID)?;
    let content = text.strip_prefix('\u{feff}').unwrap_or(text);
    // The general subscription parser trims Unicode whitespace. At a local
    // XML document boundary only the four XML whitespace characters count.
    let xml = content.trim_matches([' ', '\t', '\n', '\r']);
    if !xml.starts_with('<')
        || !xml.ends_with('>')
        || xml.chars().any(|ch| {
            matches!(
                ch,
                '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}'
            )
        })
    {
        return Err(INVALID.into());
    }
    let (title, articles) = read_data("feed.xml", bytes).map_err(|_| INVALID)?;
    if !(1..=64).contains(&articles.len())
        || articles.iter().any(|item| item.text.trim().is_empty())
    {
        return Err(INVALID.into());
    }
    foundation_channel(title, articles).map_err(|_| INVALID.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATOM: &str = "<feed><entry><id>n</id><content>茶</content></entry></feed>";

    #[test]
    fn utf8_bom_is_optional_and_counts_against_the_original_byte_budget() {
        let mut bytes = format!("\u{feff}{ATOM}").into_bytes();
        bytes.resize(LIMIT, b' ');
        assert_eq!(read_local_feed(&bytes).unwrap().stories[0].text, "茶");
        bytes.push(b' ');
        assert!(read_local_feed(&bytes).is_err());
        assert!(read_local_feed(&[b'<', 0xf0, 0]).is_err());
        for invalid in [
            "",
            "\u{b}",
            "<feed/>",
            "\u{feff}\u{feff}",
            "<!DOCTYPE feed>",
            r#"{"version":"https://jsonfeed.org/version/1","items":[{"content_text":"secret"}]}"#,
        ] {
            let message = read_local_feed(invalid.as_bytes()).unwrap_err();
            assert!(!message.contains("secret"));
        }
        for prefix in [
            "\u{b}",
            "\0",
            "\u{fffe}",
            "\u{feff}\u{feff}",
            "<!DOCTYPE feed>",
        ] {
            assert!(read_local_feed(format!("{prefix}{ATOM}").as_bytes()).is_err());
        }
    }

    #[test]
    fn xml_accepts_trailing_misc_but_not_unicode_padding() {
        for suffix in ["\u{a0}", " \u{2003}\r\n", "\u{85}", "\u{feff}"] {
            assert!(read_local_feed(format!("{ATOM}{suffix}").as_bytes()).is_err());
        }
        let valid = format!("{ATOM}\n<!-- note --><?end ok?> \t\r\n");
        assert_eq!(
            read_local_feed(valid.as_bytes()).unwrap().stories[0].text,
            "茶"
        );
    }

    #[test]
    fn title_limits_count_scalars_and_never_change_the_selected_article() {
        let feed = |channel: &str, item: &str| {
            format!(
                "<feed><title>{channel}</title><entry><title>{item}</title><content>Tea</content></entry></feed>"
            )
        };
        let title = "茶🍃".repeat(512);
        let valid = read_local_feed(feed(&title, &title).as_bytes()).unwrap();
        assert_eq!(valid.title, title);
        assert_eq!(valid.stories[0].title, title);
        let too_long = format!("{title}a");
        for input in [feed(&too_long, "one"), feed("one", &too_long)] {
            assert!(read_local_feed(input.as_bytes()).is_err());
            assert!(crate::parse_foundation("feed.xml", input.as_bytes()).is_err());
        }
    }

    #[test]
    fn the_local_picker_never_truncates_empty_duplicate_or_excess_items() {
        let rss = |items: usize, extra: &str| {
            let mut feed = String::from("<rss><channel>");
            for i in 0..items {
                feed.push_str(&format!(
                    "<item><guid>{i}</guid><description>Body</description></item>"
                ));
            }
            format!("{feed}{extra}</channel></rss>")
        };
        assert_eq!(
            read_local_feed(rss(64, "").as_bytes())
                .unwrap()
                .stories
                .len(),
            64
        );
        assert!(read_local_feed(rss(65, "").as_bytes()).is_err());
        assert!(read_local_feed(rss(1, "<item/>").as_bytes()).is_err());
        let duplicate = "<item><guid>0</guid><description>Other</description></item>";
        assert!(read_local_feed(rss(1, duplicate).as_bytes()).is_err());
    }
}
