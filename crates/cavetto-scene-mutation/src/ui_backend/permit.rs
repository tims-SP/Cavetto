//! One-shot admission shared between the controller and the UI thread.
//! A timed-out queued command must not mutate a later frame.

use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};
use web_time::Instant;

const PENDING: u8 = 0;
const STARTED: u8 = 1;
const CANCELLED: u8 = 2;

/// Clone of a single job's admission state, never transmitted by the client.
#[derive(Debug, Clone)]
pub struct UiInputPermit {
    deadline: Instant,
    state: Arc<AtomicU8>,
}

impl UiInputPermit {
    /// Reject before any action has been accepted by the window.
    pub const EXPIRED: &'static str = "HOST_ACTION_EXPIRED: input cancelled before dispatch";
    /// Dispatch was admitted. Missing confirmation cannot justify a retry.
    pub const UNKNOWN: &'static str =
        "HOST_ACTION_RESULT_UNKNOWN: dispatch started, observe state before retrying";

    pub fn until(deadline: Instant) -> Self {
        Self {
            deadline,
            state: Arc::new(AtomicU8::new(PENDING)),
        }
    }

    pub fn expired(&self) -> bool {
        Instant::now() >= self.deadline
    }

    /// An inexpensive early rejection. Only `try_begin` authorizes mutation.
    pub fn pending(&self) -> bool {
        self.state.load(Ordering::Acquire) == PENDING && !self.expired()
    }

    /// Called by the UI thread once, immediately before its first mutation.
    pub fn try_begin(&self) -> bool {
        if self
            .state
            .compare_exchange(PENDING, STARTED, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        // Check after the compare-exchange too. A descheduled caller must
        // never authorize an expired command, even if the receiver is late.
        if self.expired() {
            self.state.store(CANCELLED, Ordering::Release);
            return false;
        }
        true
    }

    /// Returns true only if no side effect can have started. Once the UI
    /// thread wins admission a timeout must conservatively report uncertainty.
    #[must_use]
    pub fn cancel(&self) -> bool {
        matches!(
            self.state
                .compare_exchange(PENDING, CANCELLED, Ordering::AcqRel, Ordering::Acquire),
            Ok(_) | Err(CANCELLED)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn expiration_and_admission_are_exclusive() {
        let expired = UiInputPermit::until(Instant::now());
        assert!(!expired.try_begin());
        assert!(expired.cancel());

        let cancelled = UiInputPermit::until(Instant::now() + Duration::from_secs(10));
        assert!(cancelled.clone().cancel());
        assert!(!cancelled.pending());
        assert!(!cancelled.try_begin());

        let admitted = UiInputPermit::until(Instant::now() + Duration::from_secs(10));
        assert!(admitted.try_begin());
        assert!(!admitted.clone().cancel());
        assert!(!admitted.try_begin());
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn controller_and_window_cannot_both_win_admission() {
        use std::{sync::Barrier, thread};
        let barrier = Arc::new(Barrier::new(2));
        for _ in 0..16 {
            let permit = UiInputPermit::until(Instant::now() + Duration::from_secs(30));
            let worker = permit.clone();
            let ready = barrier.clone();
            let waiting = thread::spawn(move || {
                ready.wait();
                worker.try_begin()
            });
            barrier.wait();
            let cancelled = permit.cancel();
            let applied = waiting.join().unwrap();
            assert_ne!(applied, cancelled);
        }
    }
}
