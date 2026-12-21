//! Spec: docs/specs/runtime-and-core.md (CON-FOUNDATION-SLICE).
//! Release assets are inputs to the executable, never read from the launch directory.

use cavetto_foundation::Sources;
use std::path::Path;

macro_rules! asset {
    ($name:literal) => {
        (
            include_str!(concat!("../../../dist/", $name, ".js")),
            include_str!(concat!("../../../dist/", $name, ".js.manifest.json")).to_owned(),
        )
    };
}

// Keep the order aligned with the installed Foundation package. The loader checks
// the role and the source digest of each slot before creating any JS realm.
pub(super) fn sources(feed: Option<&Path>) -> Result<Sources, String> {
    let (deck, manifest) = asset!("shell-deck");
    Sources::bundled_release(
        vec![
            asset!("shell"),
            asset!("feed-reader"),
            asset!("staging-board"),
            asset!("file-manager"),
            asset!("home"),
            asset!("images"),
            asset!("books"),
            asset!("video"),
        ],
        vec![("shell-deck", deck, manifest)],
        feed,
    )
}
