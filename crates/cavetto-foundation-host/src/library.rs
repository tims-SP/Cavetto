//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
//! Files owns the user gesture. Core owns the actual library and admission.
use super::{Action, Workspace, FILES};
use cavetto_core::file_import::{LibraryAction, LibraryError, LibraryRequest, LibraryResult};
use cavetto_scene_mutation::contract::HostEvent;
use serde_json::Value;

#[derive(Default)]
pub(super) struct Library {
    pub(super) request: Option<LibraryRequest>,
    pub(super) status: Option<String>,
    recent: Option<String>,
}

pub(super) fn import_limit(extension: &str) -> Option<u64> {
    if cavetto_host_images::EXTENSIONS.contains(&extension) {
        Some(cavetto_host_images::MAX_FILE)
    } else if cavetto_host_books::EXTENSIONS.contains(&extension) {
        Some(cavetto_host_books::LIMIT)
    } else {
        match extension {
            "mp4" | "webm" | "mkv" => Some(32 * 1024 * 1024),
            "srt" | "vtt" => Some(cavetto_host_video::CAPTION_LIMIT),
            _ => None,
        }
    }
}

fn failure(err: LibraryError) -> &'static str {
    match err {
        LibraryError::Denied => "Access denied. Choose a file outside Cavetto’s private storage.",
        LibraryError::NoPicker => "No file chooser is available on this system.",
        LibraryError::Unavailable => {
            "Desktop request failed. Check the file chooser and file manager."
        }
        LibraryError::InvalidEncoding => "Choose a file encoded as UTF-8.",
        LibraryError::InvalidContent => "The selected document could not be parsed.",
        LibraryError::InvalidFile => "Choose a nonempty local file without links or hidden names.",
        LibraryError::Unsupported => "Choose a supported image, book, video or subtitle file.",
        LibraryError::SizeLimit => "Choose a file up to 32 MiB. Subtitles are limited to 512 KiB.",
        LibraryError::Conflict => {
            "That name is already in Imports. Rename your file and try again."
        }
        LibraryError::Storage => "Cannot write to Cavetto Home. Check access and free space.",
        LibraryError::PublicationUnconfirmed => {
            "Import unconfirmed. Check Imports before trying again."
        }
    }
}

impl Library {
    /// Only suggest a Home path the receiving provider already lists.
    /// A suggestion never grants access or imports into a private index.
    pub(super) fn suggest(&self, payload: &mut Value) {
        let Some(recent) = self.recent.as_deref() else {
            return;
        };
        if payload["available"]
            .as_array()
            .is_some_and(|paths| paths.iter().any(|path| path.as_str() == Some(recent)))
            || (cfg!(target_os = "linux")
                && payload["subtitle_capable"].as_bool() == Some(true)
                && payload["subtitle_files"]
                    .as_array()
                    .is_some_and(|paths| paths.iter().any(|path| path.as_str() == Some(recent))))
        {
            payload["recentImport"] = Value::from(recent);
        }
    }

    pub(super) fn cancel(&mut self) {
        if self.request.take().is_some() {
            self.status = Some("Selection cancelled.".into());
        }
    }
}

impl Workspace {
    /// Match the original host-side snapshot, not a label or path returned by
    /// JavaScript after dispatch. The provider can also be a live deck companion.
    pub(super) fn check_library_gesture(
        &self,
        owner: usize,
        first: &HostEvent,
        action: &Action,
    ) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        let confirm;
        let (provider, expected) = match action {
            Action::ImportFiles {} => (FILES, "files-import"),
            Action::OpenHomeFolder {} => (FILES, "files-open-home"),
            Action::CancelImport {} => (FILES, "files-cancel-import"),
            #[cfg(target_os = "linux")]
            Action::BooksRemoveExcerpt { index, .. } => {
                confirm = format!("book-excerpt-remove-confirm-{index}");
                (super::BOOKS, confirm.as_str())
            }
            _ => return Ok(()),
        };
        let actual = self
            .scene
            .node(first.target_node_id)
            .and_then(|node| node.attrs.get("id"))
            .and_then(serde_json::Value::as_str);
        if owner != provider
            || first.event_type != "click"
            || first.phase != cavetto_scene_mutation::contract::EventPhase::Target
            || first.origin_node_id.is_some()
            || actual != Some(expected)
        {
            return Err("operation denied for this provider or task state".into());
        }
        Ok(())
    }

    pub(super) fn begin_library(&mut self, import: bool) -> Result<(), String> {
        if self.library.request.is_some() || self.picker.is_some() || self.saving() {
            return Err("operation denied for this provider or task state".into());
        }
        let action = if import {
            self.library.recent = None;
            LibraryAction::Import(import_limit)
        } else {
            LibraryAction::OpenFolder
        };
        let status = match self
            .core
            .begin_library_request(&self.apps[&FILES].subject, action)
        {
            Ok(request) => {
                self.library.request = Some(request);
                if import {
                    "Choose one file in the system dialog."
                } else {
                    "Opening Cavetto Home…"
                }
            }
            Err(error) => failure(error),
        };
        self.library.status = Some(status.into());
        Ok(())
    }

    pub(super) fn poll_library(&mut self) -> bool {
        let Some(request) = self.library.request.as_mut() else {
            return false;
        };
        let message = match self.core.poll_library_request(request) {
            Ok(None) => return false,
            Ok(Some(LibraryResult::Opened)) => "Opened Cavetto Home.".into(),
            Ok(Some(LibraryResult::Selected(_))) => failure(LibraryError::Denied).into(),
            Ok(Some(LibraryResult::Cancelled)) => "Selection cancelled.".into(),
            Ok(Some(LibraryResult::Imported(entry))) => {
                let message = format!("Imported {} · {} bytes", entry.relative_path, entry.bytes);
                self.library.recent = Some(entry.relative_path);
                message
            }
            Err(error) => failure(error).into(),
        };
        self.library.request = None;
        self.library.status = Some(message);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_import_only_refers_to_an_exact_visible_candidate() {
        let mut library = Library::default();
        let mut visible = serde_json::json!({"available": ["Imports/A.txt", "Imports/Café.txt"]});
        library.suggest(&mut visible);
        assert!(visible.get("recentImport").is_none());
        library.recent = Some("Imports/Café.txt".into());
        for mut denied in [
            serde_json::json!({}),
            serde_json::json!({"available":[]}),
            serde_json::json!({"available":["Imports/Cafe\u{301}.txt", "Imports/café.txt"]}),
        ] {
            library.suggest(&mut denied);
            assert!(denied.get("recentImport").is_none());
        }
        library.suggest(&mut visible);
        assert_eq!(visible["recentImport"], "Imports/Café.txt");
        assert_eq!(visible["available"][0], "Imports/A.txt");
    }

    #[test]
    fn library_offers_only_media_supported_by_the_native_providers() {
        for extension in [
            "png", "jpg", "jpeg", "bmp", "gif", "webp", "txt", "epub", "html", "md", "markdown",
            "htm", "mp4", "webm", "mkv",
        ] {
            assert!(import_limit(extension).is_some());
        }
        for extension in ["srt", "vtt"] {
            assert_eq!(
                import_limit(extension),
                Some(cavetto_host_video::CAPTION_LIMIT)
            );
        }
        for extension in ["js", "pdf", "json", "mp3", "png.exe", ""] {
            assert!(import_limit(extension).is_none());
        }
    }
}
