// Local journal and collection contracts. No network operations.
use super::Collection;

#[test]
fn configuration_identity_and_invalid_inputs() {
    let base = "https://example.org/files/";
    let collection = Collection::parse(base).unwrap();
    assert_eq!(collection.stamp(), Collection::parse(base).unwrap().stamp());
    for input in ["https://example.org/Files/", "https://other.org/files/"] {
        assert_ne!(
            collection.stamp(),
            Collection::parse(input).unwrap().stamp()
        );
    }
    for input in [
        "http://example.org/files/",
        "https://example.org/files",
        "https://example.org/../files/",
        "https://example.org/files//",
        "https://example.org/files/?x=1",
        "https://example.org/ToKeN/",
        "https://user@example.org/files/",
        "https://127.0.0.1/files/",
    ] {
        assert!(Collection::parse(input).is_none());
    }
    assert_eq!(
        collection.resource("a.txt").as_deref(),
        Some("https://example.org/files/a.txt")
    );
    for leaf in ["", "../a", "a/b", ".a", "a%2fb", "a?x", "a#x"] {
        assert!(collection.resource(leaf).is_none());
    }
}
