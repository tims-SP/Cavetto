//! The native window is the only source of authority for a standalone picker.
//! The dialog, pathname, and verification stay outside the JS owner thread.
use super::{BundleSource, HostEvent, Runtime, Target};
use cavetto_core::file_import::{LibraryError, LibraryResult, FEED_BYTES};
use cavetto_spidermonkey::PickerRequest;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(120);
pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(40);
const _: () = assert!(cavetto_host_feeds::LIMIT == FEED_BYTES);

pub(super) struct Picker {
    protected: Option<PathBuf>,
    pending: Option<(Instant, PickerRequest)>,
}

impl Picker {
    pub(super) fn new(source: Option<&BundleSource>, root: &Path) -> Self {
        let protected = match source {
            Some(BundleSource::SignedApp(app)) => app.protected_profile(),
            Some(BundleSource::FilePath { path, .. }) if crate::project::is_project(path) => {
                // SDK projects share a parent state tree. Protect sibling projects
                // too. An explicit private data directory protects its whole tree.
                let dev = root.ancestors().nth(3).filter(|path| {
                    path.ends_with("cavetto-dev")
                        && root.parent() == Some(path.join("native/projects").as_path())
                });
                Some(dev.unwrap_or(root))
            }
            _ => None,
        };
        Self {
            protected: protected.map(Path::to_path_buf),
            pending: None,
        }
    }

    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn retire(&mut self) {
        self.protected = None;
        self.cancel();
    }

    pub(super) fn cancel(&mut self) {
        self.pending = None;
    }

    pub(super) fn dispatch(
        &mut self,
        runtime: &mut Runtime,
        target: Target,
        events: &[HostEvent],
        trusted: bool,
    ) -> Result<Option<cavetto_spidermonkey::InputDispatchReceipt>, String> {
        let Some(profile) = self
            .protected
            .as_deref()
            .filter(|_| trusted && !self.pending())
        else {
            return runtime.dispatch_with_receipt(target, events).map(Some);
        };
        let (request, turn) = runtime.dispatch_with_picker_receipt(target, events, profile, validate_feed)?;
        self.pending = request.map(|request| (Instant::now(), request));
        Ok(turn)
    }

    /// A single fixed message delivers the result to the same generation.
    /// Never put the document, JS exception or platform path in diagnostics.
    pub(super) fn tick(
        &mut self,
        runtime: &mut Runtime,
        target: Target,
        rx: &super::js_queue::Commands,
    ) -> Result<bool, String> {
        if rx.is_closed() {
            self.retire();
            return Ok(false);
        }
        let Some((start, request)) = self.pending.as_mut() else {
            return Ok(false);
        };
        let id = request.id();
        let result = if start.elapsed() >= TIMEOUT {
            failure("TIMEOUT")
        } else {
            match request.poll(runtime, target) {
                Ok(None) => return Ok(false),
                Ok(Some(LibraryResult::Selected(document))) => selected(document.into_bytes()),
                Ok(Some(LibraryResult::Cancelled)) => failure("CANCELLED"),
                Ok(Some(_)) => failure("DENIED"),
                Err(error) => failed_selection(error),
            }
        };
        self.pending = None;
        let message = json!({"type":"file.picker", "requestId":id, "result":result});
        if rx.is_closed() {
            self.retire();
            return Ok(false);
        }
        match runtime.message(target, &message) {
            Ok(Value::Bool(true)) => Ok(true),
            _ => Err("The app could not receive the document selection.".into()),
        }
    }
}

pub(super) fn validate_feed(bytes: &[u8]) -> Result<(), LibraryError> {
    if bytes.len() > cavetto_host_feeds::LIMIT {
        return Err(LibraryError::SizeLimit);
    }
    std::str::from_utf8(bytes).map_err(|_| LibraryError::InvalidEncoding)?;
    cavetto_host_feeds::read_local_feed(bytes)
        .map(|_| ())
        .map_err(|_| LibraryError::InvalidContent)
}

fn selected(bytes: Vec<u8>) -> Value {
    match String::from_utf8(bytes) {
        Ok(mut text) => {
            if text.starts_with('\u{feff}') {
                text.drain(..'\u{feff}'.len_utf8());
            }
            json!({"ok": true, "text": text})
        }
        Err(_) => failure("INVALID_ENCODING"),
    }
}

fn failure(code: &'static str) -> Value {
    json!({"ok": false, "code": code})
}

fn failed_selection(error: LibraryError) -> Value {
    use LibraryError::{
        Denied, InvalidContent, InvalidEncoding, InvalidFile, NoPicker, SizeLimit, Unsupported,
    };
    failure(match error {
        NoPicker => "UNSUPPORTED_CAPABILITY",
        Denied => "DENIED",
        SizeLimit => "TOO_LARGE",
        InvalidEncoding => "INVALID_ENCODING",
        InvalidContent => "INVALID_CONTENT",
        InvalidFile | Unsupported => "INVALID_FILE",
        _ => "IO_ERROR",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_without_copying_paths_or_malformed_bytes_to_the_result() {
        let feed = "<feed><entry><id>n</id><content>茶</content></entry></feed>";
        let bytes = format!("\u{feff}{feed}").into_bytes();
        assert_eq!(validate_feed(&bytes), Ok(()));
        assert_eq!(selected(bytes), json!({"ok":true,"text":feed}));
        for (bytes, code) in [
            (vec![0xff], "INVALID_ENCODING"),
            (b"<secret>do-not-echo</secret>".to_vec(), "INVALID_CONTENT"),
            (vec![b' '; cavetto_host_feeds::LIMIT + 1], "TOO_LARGE"),
        ] {
            let err = validate_feed(&bytes).unwrap_err();
            assert_eq!(failed_selection(err), json!({"ok":false,"code":code}));
        }
        assert_eq!(
            failed_selection(LibraryError::NoPicker),
            failure("UNSUPPORTED_CAPABILITY")
        );
        assert_eq!(
            failed_selection(LibraryError::Unavailable),
            failure("IO_ERROR")
        );
    }
}
