//! Retire presentation state without discarding live transitions or their trace.

use super::{make_diagnostic, DiagnosticSeverity, MotionDomain, SessionStatus, TransitionSession};

// Match one default motion.trace inspection window. A session can span
// many frames, so the independent trace ring keeps its own event budget.
const HISTORY_LIMIT: usize = 200;
const PROXY_DIAGNOSTIC: &str = "MOTION_PROXY_UNSUPPORTED";

impl SessionStatus {
    pub(super) fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Evicted | Self::Cancelled)
    }
}

impl MotionDomain {
    pub(super) fn clear_sessions(&mut self) {
        self.sessions.clear();
        self.finished_sessions.clear();
    }

    pub(super) fn replace_session(&mut self, session: TransitionSession) {
        let id = session.session_id.clone();
        if let Some(old) = self.sessions.insert(id, session) {
            // A later explicit request may reuse a session ID. Its old
            // position in the FIFO must never retire the new instance.
            if old.status.is_terminal() {
                self.finished_sessions.retain(|key| *key != old.session_id);
            }
            self.release_shared_key(&old.shared_id);
        }
    }

    pub(super) fn finish_session(&mut self, id: String) {
        let session = self
            .sessions
            .get_mut(&id)
            .expect("just finished this session");
        debug_assert!(session.status.is_terminal());
        session.source_snapshot = None;
        session.target_snapshot = None;
        // The inspector needs the final sampled bounds of completed
        // sessions and the requested capability of rejected driver kinds.
        // Neither produces a drawable layer. Eviction drops the proxy.
        if session.status == SessionStatus::Evicted {
            session.proxy = None;
        }
        self.finished_sessions.push_back(id);
        if self.finished_sessions.len() > HISTORY_LIMIT {
            let oldest = self
                .finished_sessions
                .pop_front()
                .expect("nonempty history");
            if let Some(retired) = self.sessions.remove(&oldest) {
                self.release_shared_key(&retired.shared_id);
            }
        }
    }

    fn release_shared_key(&mut self, key: &str) {
        if self.sessions.values().any(|s| s.shared_id == key) {
            return;
        }
        // The public capability table also accepts track IDs and
        // "element.Channel" keys. Keep a matching track's own report.
        let track = self.tracks.get(key).or_else(|| {
            let (element, channel) = key.rsplit_once('.')?;
            self.tracks
                .values()
                .filter(|t| {
                    t.descriptor.identity.element_id == element
                        && format!("{:?}", t.descriptor.channel) == channel
                })
                .max_by_key(|t| t.submission_order)
        });
        if let Some(track) = track {
            self.capability_reports
                .insert(key.to_owned(), track.capability.clone());
        } else {
            self.capability_reports.remove(key);
        }
    }

    pub(super) fn proxy_diagnostic(&mut self, source: String, message: String) {
        // One repeatedly rejected request can fill history even when it
        // always reuses the same session ID. Never remove track diagnostics.
        let mut previous = self
            .diagnostics
            .iter()
            .enumerate()
            .filter(|(_, diagnostic)| diagnostic.code == PROXY_DIAGNOSTIC);
        if let Some((first, _)) = previous.next() {
            if previous.count() + 1 >= HISTORY_LIMIT {
                self.diagnostics.remove(first);
            }
        }
        self.diagnostics.push(make_diagnostic(
            PROXY_DIAGNOSTIC,
            DiagnosticSeverity::Warning,
            source,
            None,
            Vec::new(),
            message,
            self.clock.now_us,
        ));
    }
}
