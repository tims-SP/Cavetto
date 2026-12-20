//! Retire presentation state without discarding live transitions or their trace.

use super::{
    make_diagnostic, CapabilityStatus, DiagnosticSeverity, MotionDiagnostic, MotionDomain,
    RuntimeTrack, SessionStatus, TrackState, TransitionSession,
};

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
        self.session_requests.clear();
    }

    pub(super) fn replace_session(
        &mut self,
        session: TransitionSession,
        capability: CapabilityStatus,
    ) {
        let id = session.session_id.clone();
        let previous = self.sessions.insert(id.clone(), session);
        if previous.is_some() {
            self.session_requests.retain(|(key, _)| key != &id);
        }
        self.session_requests.push_front((id, capability));
        if let Some(old) = previous {
            // A later explicit request may reuse a session ID. Its old
            // position in the FIFO must never retire the new instance.
            if old.status.is_terminal() {
                self.finished_sessions.retain(|key| *key != old.session_id);
            }
            self.refresh_capability_key(&old.shared_id);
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
                self.session_requests.retain(|(id, _)| id != &oldest);
                self.refresh_capability_key(&retired.shared_id);
            }
        }
    }

    pub(super) fn refresh_capability_key(&mut self, key: &str) {
        // An older request may be rejected after a newer one became active,
        // or the latest request may have aged out before a longer-lived one.
        if let Some((_, report)) = self
            .session_requests
            .iter()
            .find(|(id, _)| self.sessions.get(id).is_some_and(|s| s.shared_id == key))
        {
            self.capability_reports
                .insert(key.to_owned(), report.clone());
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

    // Register the descriptor, identity and both public capability keys together.
    // Failed topology validation has no owner and must not publish any of these.
    pub(super) fn store_track(&mut self, track: RuntimeTrack) {
        let desc = &track.descriptor;
        let key = desc.track_id.clone();
        self.identities
            .entry(desc.identity.element_id.clone())
            .or_insert_with(|| desc.identity.clone());
        self.capability_reports.insert(
            format!("{}.{:?}", desc.identity.element_id, desc.channel),
            track.capability.clone(),
        );
        self.capability_reports
            .insert(key.clone(), track.capability.clone());
        if let Some(old) = self.tracks.insert(key, track) {
            // A late FIFO expiry must never retire the new owner.
            if old.state.is_terminal() {
                self.detached_tracks
                    .retain(|id| id != &old.descriptor.track_id);
            }
            let old = old.descriptor;
            let current = &self.tracks[&old.track_id].descriptor;
            if old.identity.element_id != current.identity.element_id
                || old.channel != current.channel
            {
                self.refresh_capability_key(&format!(
                    "{}.{:?}",
                    old.identity.element_id, old.channel
                ));
            }
        }
    }

    pub(super) fn retire_element_tracks(&mut self, element_id: &str) {
        let mut discard = Vec::new();
        let mut detached = Vec::new();
        for (id, track) in &self.tracks {
            if track.descriptor.identity.element_id != element_id {
                continue;
            }
            // A completed track still contributes its fill. Remove it before
            // the next occupant draws. Cancellation and refusal remain
            // inspectable after unmount, including idempotent late cancels.
            if track.state == TrackState::Completed {
                discard.push(id.clone());
            } else if !self.detached_tracks.contains(id) {
                detached.push(id.clone());
            }
        }
        self.detached_tracks.extend(detached);
        while self.detached_tracks.len() > HISTORY_LIMIT {
            discard.push(self.detached_tracks.pop_front().expect("nonempty history"));
        }
        for key in discard {
            if let Some(track) = self.tracks.remove(&key) {
                self.refresh_capability_key(&key);
                self.refresh_capability_key(&format!(
                    "{}.{:?}",
                    track.descriptor.identity.element_id, track.descriptor.channel
                ));
            }
        }
        self.trim_detached_diagnostics();
    }

    pub(super) fn record_track_failure(&mut self, diagnostic: MotionDiagnostic) {
        // Preserve the latest refusal for each live request. Repeated invalid
        // submissions with the same ID must not crowd out unrelated failures.
        self.diagnostics.retain(|d| {
            d.code != diagnostic.code
                || d.element_id != diagnostic.element_id
                || d.channel != diagnostic.channel
                || d.track_ids != diagnostic.track_ids
        });
        self.diagnostics.push(diagnostic);
        self.trim_detached_diagnostics();
    }

    pub(super) fn trim_detached_diagnostics(&mut self) {
        if self.diagnostics.len() <= HISTORY_LIMIT {
            return;
        }
        let detached = |d: &MotionDiagnostic| {
            !d.track_ids.is_empty() && !self.identities.contains_key(&d.element_id)
        };
        let mut excess = self
            .diagnostics
            .iter()
            .filter(|d| detached(d))
            .count()
            .saturating_sub(HISTORY_LIMIT);
        if excess > 0 {
            self.diagnostics.retain(|d| {
                if excess > 0 && detached(d) {
                    excess -= 1;
                    false
                } else {
                    true
                }
            });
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
