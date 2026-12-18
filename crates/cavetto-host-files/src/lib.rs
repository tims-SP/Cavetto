//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/specs/capability-and-platform.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH, CON-FOUNDATION-SLICE)
//! Reusable host storage capability for local libraries and optional WebDAV.
//!
//! This crate contains no UI or runtime ownership. Upper-layer applications
//! consume these bounded operations through a host/capability adapter.

pub mod dav;
pub mod local;

use dav::Dav;
use local::Entry;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// One explicit selection authorizes a single read of that WebDAV revision.
/// The shell can bind this request to an existing playback session before I/O.
#[derive(Clone)]
pub struct SubtitleRequest {
    server: Arc<Dav>,
    item: Entry,
    consumed: Arc<AtomicBool>,
}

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
        self.server.subtitles(&self.item).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests;
