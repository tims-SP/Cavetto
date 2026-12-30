//! Exercise the shared feed entry points with namespace collisions.
use cavetto_host_feeds::{parse, parse_foundation, read_local_feed};

#[test]
fn media_attachment_keeps_the_rss_article_and_its_identity() {
    let rss = include_bytes!("fixtures/harbour.rss");
    let channel = read_local_feed(rss).unwrap();
    assert_eq!(channel, parse_foundation("feed.xml", rss).unwrap());
    assert_eq!(channel.stories.len(), 1);
    let story = &channel.stories[0];
    assert_eq!(story.id, "harbour-17");
    assert_eq!(story.title, "Morning ferry");
    assert_eq!(story.link, "https://example.org/harbour/17");
    assert_eq!(story.text, "At 07:15 the blue ferry returned to Pier 3.");
    assert_eq!(parse("feed.xml", rss).unwrap().stories[0].text, story.text);
}

#[test]
fn rss_uses_the_content_module_uri_not_the_prefix() {
    let rss = br#"<rss xmlns:content="urn:other" xmlns:full="http://purl.org/rss/1.0/modules/content/">
      <channel><content:title>Other</content:title><title>Journal</title>
      <content:item/><item>
        <content:guid>other</content:guid><guid>one</guid>
        <content:title>Other</content:title><title>Notes</title>
        <content:link>other</content:link><link>https://example.org/1</link>
        <content:encoded>Other</content:encoded><description>Excerpt</description>
        <full:encoded><![CDATA[<p>Full &amp; complete</p>]]></full:encoded>
      </item><item><full:encoded> </full:encoded><description>Fallback</description></item>
      </channel></rss>"#;
    let feed = read_local_feed(rss).unwrap();
    assert_eq!(feed.title, "Journal");
    assert_eq!(feed.stories.len(), 2);
    let first = &feed.stories[0];
    assert_eq!(first.id, "one");
    assert_eq!(first.title, "Notes");
    assert_eq!(first.link, "https://example.org/1");
    assert_eq!(first.text, "Full & complete");
    assert_eq!(feed.stories[1].text, "Fallback");
}

#[test]
fn atom_uses_content_then_summary_without_foreign_fields() {
    let atom = br#"<a:feed xmlns:a="http://www.w3.org/2005/Atom" xmlns:x="urn:other">
      <x:entry/><a:entry>
        <x:id>other</x:id><a:id>one</a:id><x:content>Other</x:content>
        <a:summary>Excerpt</a:summary><a:content type="html">&lt;b&gt;Full&lt;/b&gt;</a:content>
      </a:entry><a:entry><a:content/><a:summary>Fallback</a:summary></a:entry>
    </a:feed>"#;
    let feed = read_local_feed(atom).unwrap();
    assert_eq!(feed.stories.len(), 2);
    assert_eq!(feed.stories[0].id, "one");
    assert_eq!(feed.stories[0].text, "Full");
    assert_eq!(feed.stories[1].text, "Fallback");
}

#[test]
fn invisible_xml_body_falls_back_without_rewriting_usable_text() {
    let atom = br#"<feed>
        <entry><content> &#xFEFF;&#xA0; </content><summary>Excerpt</summary></entry>
        <entry><content>1&#xFEFF;2</content><summary>Ignored</summary></entry>
    </feed>"#;
    let rss = br#"<rss xmlns:c="http://purl.org/rss/1.0/modules/content/"><channel>
        <item><c:encoded>&#xFEFF;</c:encoded><description>Excerpt</description></item>
    </channel></rss>"#;
    for input in [atom.as_slice(), rss.as_slice()] {
        let feed = read_local_feed(input).unwrap();
        assert_eq!(feed, parse_foundation("feed.xml", input).unwrap());
        assert_eq!(feed.stories[0].text, "Excerpt");
    }
    assert_eq!(read_local_feed(atom).unwrap().stories[1].text, "1\u{feff}2");

    let blank = b"<feed><entry><title>Tea</title><content>&#xFEFF;</content></entry></feed>";
    assert!(read_local_feed(blank).is_err());
    assert!(parse_foundation("feed.xml", blank).is_err());
}

#[test]
fn extensions_alone_cannot_supply_a_body() {
    for input in [
        r#"<rss xmlns:media="http://search.yahoo.com/mrss/"><channel><item>
           <title>Private</title><media:content url="https://example.org/1.jpg"/>
           </item></channel></rss>"#,
        r#"<feed xmlns="urn:other"><entry><content>Private</content></entry></feed>"#,
        r#"<rss xmlns:x="urn:other"><channel><item><title>Private</title>
           <x:description>Other</x:description><x:encoded>Other</x:encoded>
           <x:content>Other</x:content></item></channel></rss>"#,
        r#"<feed xmlns="http://www.w3.org/2005/Atom" xmlns:x="urn:other">
           <entry><title>Private</title><x:summary>Other</x:summary></entry></feed>"#,
    ] {
        let error = read_local_feed(input.as_bytes()).unwrap_err();
        assert!(!error.contains("Private"));
        assert!(parse_foundation("feed.xml", input.as_bytes()).is_err());
    }
}
