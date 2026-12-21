//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/specs/capability-and-platform.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH, CON-FOUNDATION-SLICE)
//! Reusable host storage capability for local libraries and optional WebDAV.
//!
//! This crate contains no UI or runtime ownership. Upper-layer applications
//! consume these bounded operations through a host/capability adapter.
//!
//! On Unix and Windows, `scoped` offers file access under an explicit root.
//! Full library operations and WebDAV transfers require Linux, Android or
//! Windows. Disable the default `webdav` feature for local-only consumers.

#[cfg(feature = "webdav")]
pub mod dav;
pub mod local;
#[cfg(any(unix, windows))]
pub mod scoped;

#[cfg(feature = "webdav")]
use dav::Dav;
#[cfg(feature = "webdav")]
use local::Entry;
#[cfg(feature = "webdav")]
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// One explicit selection authorizes a single read of that WebDAV revision.
/// The shell can bind this request to an existing playback session before I/O.
#[cfg(feature = "webdav")]
#[derive(Clone)]
pub struct SubtitleRequest {
    server: Arc<Dav>,
    item: Entry,
    consumed: Arc<AtomicBool>,
}

#[cfg(feature = "webdav")]
impl SubtitleRequest {
    pub fn new(server: Arc<Dav>, item: Entry) -> Self {
        Self {
            server,
            item,
            consumed: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn read(&self) -> Result<Vec<u8>, String> {
        if self.consumed.swap(true, Ordering::AcqRel) {
            return Err("Subtitle request already used".into());
        }
        self.server
            .subtitles(&self.item)
            .map_err(|error| error.to_string())
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "android", windows)))]
mod tests;
