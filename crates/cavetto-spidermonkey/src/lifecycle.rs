//! Owner-serialized, generation-local execution limits. No application policy,
//! platform lifecycle discovery, CPU quota or background timer throttling lives here.
use std::{
    fmt,
    time::{Duration, Instant},
};

/// Host-reported execution phase, independent of debugger suspension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionPhase {
    Foreground,
    Background,
}

/// Explicit host update for one live generation. Missing limits retain the
/// generation's original allowance; no product-specific background tier is inferred.
#[derive(Clone, Copy, Debug)]
pub struct LifecycleUpdate {
    pub sequence: u64,
    pub phase: ExecutionPhase,
    pub turn_budget: Option<Duration>,
    pub requested_at: Instant,
    /// Explicit command deadline. Expired queued updates have no effect.
    pub expires_at: Instant,
}

/// Checkpoint measurements for this worker, excluding initialization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LifecycleSnapshot {
    pub phase: ExecutionPhase,
    pub sequence: u64,
    pub turn_budget: Duration,
    pub phase_changes: u64,
    pub dispatched_turns: u64,
    pub completed_turns: u64,
    pub foreground_turns: u64,
    pub background_turns: u64,
    pub apply_delay: Duration,
    /// Request to first completed foreground turn, not first paint or CPU time.
    pub resume_latency: Option<Duration>,
}

/// Rejected updates never mutate the current generation's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecycleError {
    StaleSequence,
    InvalidBudget,
    InFlight,
    FutureTimestamp,
    Expired,
}
impl fmt::Display for LifecycleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Expired => "EXPIRED_LIFECYCLE: command deadline elapsed",
            Self::StaleSequence => "STALE_LIFECYCLE: sequence must increase",
            Self::InvalidBudget => {
                "INVALID_LIFECYCLE_BUDGET: expected a positive limit within the original allowance"
            }
            Self::InFlight => "LIFECYCLE_BUSY: a turn is still in flight",
            Self::FutureTimestamp => "INVALID_LIFECYCLE_TIME: request is in the future",
        })
    }
}
impl std::error::Error for LifecycleError {}

pub(crate) struct Lifecycle {
    original: Duration,
    snapshot: LifecycleSnapshot,
    in_flight: bool,
    resume_requested: Option<Instant>,
}
impl Lifecycle {
    pub(crate) fn new(original: Duration) -> Self {
        Self {
            original,
            snapshot: LifecycleSnapshot {
                phase: ExecutionPhase::Foreground,
                sequence: 0,
                turn_budget: original,
                phase_changes: 0,
                dispatched_turns: 0,
                completed_turns: 0,
                foreground_turns: 0,
                background_turns: 0,
                apply_delay: Duration::ZERO,
                resume_latency: None,
            },
            in_flight: false,
            resume_requested: None,
        }
    }
    pub(crate) fn snapshot(&self) -> LifecycleSnapshot {
        self.snapshot
    }
    pub(crate) fn update(
        &mut self,
        update: LifecycleUpdate,
        now: Instant,
    ) -> Result<LifecycleSnapshot, LifecycleError> {
        if now >= update.expires_at {
            return Err(LifecycleError::Expired);
        }
        if update.sequence <= self.snapshot.sequence {
            return Err(LifecycleError::StaleSequence);
        }
        if self.in_flight {
            return Err(LifecycleError::InFlight);
        }
        let budget = update.turn_budget.unwrap_or(self.original);
        if budget.is_zero() || budget > self.original {
            return Err(LifecycleError::InvalidBudget);
        }
        let delay = now
            .checked_duration_since(update.requested_at)
            .ok_or(LifecycleError::FutureTimestamp)?;
        if update.phase != self.snapshot.phase {
            self.snapshot.phase_changes = self.snapshot.phase_changes.saturating_add(1);
            self.resume_requested =
                (update.phase == ExecutionPhase::Foreground).then_some(update.requested_at);
            self.snapshot.resume_latency = None;
        }
        self.snapshot.phase = update.phase;
        self.snapshot.sequence = update.sequence;
        self.snapshot.turn_budget = budget;
        self.snapshot.apply_delay = delay;
        Ok(self.snapshot)
    }
    pub(crate) fn dispatched(&mut self) {
        self.in_flight = true;
        self.snapshot.dispatched_turns = self.snapshot.dispatched_turns.saturating_add(1);
        let count = match self.snapshot.phase {
            ExecutionPhase::Foreground => &mut self.snapshot.foreground_turns,
            ExecutionPhase::Background => &mut self.snapshot.background_turns,
        };
        *count = count.saturating_add(1);
    }
    pub(crate) fn completed(&mut self, now: Instant) {
        if self.in_flight {
            self.in_flight = false;
            self.snapshot.completed_turns = self.snapshot.completed_turns.saturating_add(1);
            if let Some(requested) = self.resume_requested.take() {
                self.snapshot.resume_latency = Some(now.saturating_duration_since(requested));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn update(
        sequence: u64,
        phase: ExecutionPhase,
        budget: Option<Duration>,
        at: Instant,
    ) -> LifecycleUpdate {
        LifecycleUpdate {
            sequence,
            phase,
            turn_budget: budget,
            requested_at: at,
            expires_at: at + Duration::from_secs(5),
        }
    }
    #[test]
    fn same_worker_restores_original_limit_and_measures_first_completed_resume() {
        let at = Instant::now();
        let mut worker = Lifecycle::new(Duration::from_secs(3));
        worker.dispatched();
        worker.completed(at);
        worker
            .update(
                update(
                    1,
                    ExecutionPhase::Background,
                    Some(Duration::from_millis(20)),
                    at,
                ),
                at,
            )
            .unwrap();
        worker.dispatched();
        worker.completed(at + Duration::from_millis(2));
        let requested = at + Duration::from_millis(3);
        let state = worker
            .update(
                update(2, ExecutionPhase::Foreground, None, requested),
                requested + Duration::from_millis(1),
            )
            .unwrap();
        assert_eq!(state.turn_budget, Duration::from_secs(3));
        assert_eq!(state.apply_delay, Duration::from_millis(1));
        assert_eq!(state.resume_latency, None);
        worker.dispatched();
        worker.completed(requested + Duration::from_millis(7));
        worker.dispatched();
        worker.completed(requested + Duration::from_millis(10));
        let state = worker.snapshot();
        assert_eq!(
            (
                state.phase_changes,
                state.dispatched_turns,
                state.completed_turns
            ),
            (2, 4, 4)
        );
        assert_eq!((state.foreground_turns, state.background_turns), (3, 1));
        assert_eq!(state.resume_latency, Some(Duration::from_millis(7)));
    }
    #[test]
    fn rejects_stale_invalid_and_in_flight_updates_without_mutating_state() {
        let at = Instant::now();
        let limit = Duration::from_millis(100);
        let mut worker = Lifecycle::new(limit);
        worker
            .update(
                update(4, ExecutionPhase::Background, Some(limit / 2), at),
                at,
            )
            .unwrap();
        let before = worker.snapshot();
        for sequence in [0, 3, 4] {
            assert_eq!(
                worker.update(update(sequence, ExecutionPhase::Foreground, None, at), at),
                Err(LifecycleError::StaleSequence)
            );
            assert_eq!(worker.snapshot(), before);
        }
        for budget in [Duration::ZERO, limit * 2] {
            assert_eq!(
                worker.update(update(5, ExecutionPhase::Foreground, Some(budget), at), at),
                Err(LifecycleError::InvalidBudget)
            );
            assert_eq!(worker.snapshot(), before);
        }
        assert_eq!(
            worker.update(update(5, ExecutionPhase::Foreground, None, at + limit), at),
            Err(LifecycleError::FutureTimestamp)
        );
        assert_eq!(worker.snapshot(), before);
        let mut expired = update(5, ExecutionPhase::Foreground, None, at);
        expired.expires_at = at;
        assert_eq!(worker.update(expired, at), Err(LifecycleError::Expired));
        assert_eq!(worker.snapshot(), before);
        worker.dispatched();
        let pending = worker.snapshot();
        assert_eq!(
            worker.update(update(5, ExecutionPhase::Foreground, None, at), at),
            Err(LifecycleError::InFlight)
        );
        assert_eq!(worker.snapshot(), pending);
        worker.completed(at);
        assert!(worker
            .update(update(5, ExecutionPhase::Foreground, None, at), at)
            .is_ok());
    }
    #[test]
    fn absent_phase_tier_and_untouched_peer_keep_existing_allowance() {
        let at = Instant::now();
        let limit = Duration::from_millis(120);
        let mut worker = Lifecycle::new(limit);
        let peer = Lifecycle::new(limit);
        worker
            .update(update(1, ExecutionPhase::Background, None, at), at)
            .unwrap();
        assert_eq!(worker.snapshot().turn_budget, limit);
        assert_eq!(peer.snapshot().sequence, 0);
        assert_eq!(peer.snapshot().phase, ExecutionPhase::Foreground);
        assert_eq!(peer.snapshot().turn_budget, limit);
    }
}
