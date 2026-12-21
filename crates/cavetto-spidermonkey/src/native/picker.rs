//! Native file selection is separate from ordinary input and debugger turns.
use super::{encode_events, HostEvent, Input, Runtime, Target};
use cavetto_core::file_import::{
    feed_limit, DocumentCheck, LibraryError, LibraryRequest, LibraryResult,
};
use std::path::Path;

/// A single asynchronous operation. Dropping it cancels delivery.
pub struct PickerRequest {
    target: Target,
    id: u32,
    request: Result<LibraryRequest, LibraryError>,
}

impl PickerRequest {
    /// An opaque per-generation correlation ID, not an authorization token.
    #[must_use]
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Poll on the owning runtime and recheck the subject and its grants.
    ///
    /// # Errors
    /// Returns a path-free failure if the target changed, the grant is no
    /// longer valid, or the platform could not safely deliver one document.
    pub fn poll(
        &mut self,
        runtime: &Runtime,
        target: Target,
    ) -> Result<Option<LibraryResult>, LibraryError> {
        if target != self.target {
            return Err(LibraryError::Denied);
        }
        let source = &runtime
            .lookup(target)
            .map_err(|_| LibraryError::Denied)?
            .generation;
        self.request
            .as_mut()
            .map_err(|error| *error)?
            .poll_read_only(source)
    }
}

impl Runtime {
    /// Deliver a **trusted, visible physical activation** to a standalone app.
    /// The caller must check the painted geometry and generation first. Never
    /// expose this route to a replay, control channel or a forwarded JS event.
    /// The protected profile is selected by the host, never by the application.
    ///
    /// # Errors
    /// Returns the same dispatch errors as ordinary input. OS errors are
    /// delivered asynchronously by polling the returned request.
    pub fn dispatch_with_picker(
        &mut self,
        target: Target,
        events: &[HostEvent],
        profile: &Path,
        validate: DocumentCheck,
    ) -> Result<Option<PickerRequest>, String> {
        let source = &self.lookup(target)?.generation;
        if !source.subject().is_live()
            || !source.declares("file.picker")
            || !crate::picker::direct_button(self.scene(target)?, events)
        {
            self.dispatch(target, events)?;
            return Ok(None);
        }
        let payload = encode_events(self.scene(target)?, events)?;
        let reply = self.turn(target, Input::PickerEvents(payload))?;
        if reply.is_empty() {
            return Ok(None);
        }
        // This tiny reply was constructed in Rust by PickerTurn after JS
        // returned successfully. Never interpret the application's return.
        let id = serde_json::from_str::<serde_json::Value>(&reply)
            .ok()
            .and_then(|data| data["picker"]["requestId"].as_u64())
            .and_then(|id| u32::try_from(id).ok())
            .filter(|&id| id != 0)
            .ok_or("invalid activation acknowledgement")?;
        let source = &self.lookup(target)?.generation;
        let request = LibraryRequest::begin_read_only(source, profile, feed_limit)
            .map(|request| request.with_document_validation(validate));
        Ok(Some(PickerRequest {
            target,
            id,
            request,
        }))
    }
}
