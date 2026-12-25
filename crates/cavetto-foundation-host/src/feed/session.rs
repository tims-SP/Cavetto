//! One installed Reader's local selections, reviews and read progress.
//! Replacing the installation starts a fresh session before restoring the
//! selected articles from the new owner's storage.
#[cfg(any(target_os = "ios", test))]
use super::ReaderPicker;
use super::{opml, resources, InstallReview, Selection, Source, Status};

pub(crate) struct Feed {
    pub(crate) pending_title: Option<String>,
    pub(super) source: Source,
    pub(super) revision: u32,
    pub(super) digest: Option<String>,
    pub(super) request: Option<Selection>,
    #[cfg(any(target_os = "ios", test))]
    pub(super) ios_picker: Option<ReaderPicker>,
    #[cfg(all(test, target_os = "linux"))]
    pub(super) android_picker_ready: Option<bool>,
    pub(super) review: Option<InstallReview>,
    pub(super) resources: resources::State,
    pub(super) status: Option<Status>,
    pub(super) opml: opml::Opml,
    pub(super) opening_opml: bool,
}

impl Feed {
    pub(crate) fn revision(&self) -> u32 {
        self.revision
    }

    pub(crate) fn new(default_feed: bool) -> Self {
        Self {
            pending_title: None,
            source: if default_feed {
                Source::Welcome
            } else {
                Source::Session
            },
            revision: 0,
            digest: None,
            request: None,
            #[cfg(any(target_os = "ios", test))]
            ios_picker: None,
            #[cfg(all(test, target_os = "linux"))]
            android_picker_ready: None,
            review: None,
            resources: resources::State::default(),
            status: None,
            opml: opml::Opml::default(),
            opening_opml: false,
        }
    }

    pub(crate) fn session_only(&self) -> bool {
        self.source == Source::Session
    }

    pub(crate) fn selecting(&self) -> bool {
        self.request.is_some()
    }

    pub(crate) fn busy(&self) -> bool {
        self.selecting() || self.review.is_some() || self.resources.busy()
    }

    pub(crate) fn dismiss(&mut self) {
        if self.resources.dismiss_active() {
            return;
        }
        self.request = None;
        self.review = None;
        self.opml.cancel();
        self.status = Some("Selection cancelled. Your reading list is unchanged.".into());
    }

    // Native review availability describes the host. A pending gesture,
    // picker, read, or directory registration belongs to the old instance.
    pub(super) fn for_next_generation(&self) -> Self {
        Self {
            resources: self.resources.for_next_generation(),
            ..Self::new(true)
        }
    }
}
