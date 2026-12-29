//! A page change and the UI handing off the JPEG must have a single winner.
//! Only the worker that claims that handoff may try to publish the photo.
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Open,
    Cancelled,
    Denied,
    Saved,
    Failed,
    SyncUnconfirmed,
    Retired,
}

const PREVIEW: u8 = 0;
const CANCELLED: u8 = 1;
const ACCEPTED: u8 = 2;
const WRITING: u8 = 3;
const SYNC_UNCONFIRMED: u8 = 4;

pub struct Handoff(AtomicU8);

impl Handoff {
    pub fn new() -> Self {
        Self(AtomicU8::new(PREVIEW))
    }

    fn advance(&self, from: u8, to: u8) -> bool {
        self.0
            .compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub fn accept(&self) -> bool {
        self.advance(PREVIEW, ACCEPTED)
    }

    pub fn claim(&self) -> bool {
        self.advance(ACCEPTED, WRITING)
    }

    // The JNI boolean records publication. Keep the separate durability result
    // on the same request until its completion reaches the original owner.
    pub fn sync_unconfirmed(&self) {
        self.0.store(SYNC_UNCONFIRMED, Ordering::Release);
    }

    pub fn next(
        &self,
        receiver: &Receiver<Event>,
        foreground: bool,
        current: bool,
    ) -> Result<Event, TryRecvError> {
        if !foreground {
            self.advance(PREVIEW, CANCELLED);
        }
        if !current {
            return Ok(Event::Retired);
        }
        if self.0.load(Ordering::Acquire) == CANCELLED {
            return Ok(Event::Cancelled);
        }
        let event = receiver.try_recv()?;
        if event == Event::Saved && self.0.load(Ordering::Acquire) == SYNC_UNCONFIRMED {
            return Ok(Event::SyncUnconfirmed);
        }
        Ok(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;

    #[test]
    fn leaving_before_handoff_rejects_late_callbacks() {
        let photo = Handoff::new();
        let (tx, rx) = sync_channel(2);
        tx.send(Event::Open).unwrap();
        assert_eq!(photo.next(&rx, false, true), Ok(Event::Cancelled));
        assert!(!photo.accept());
        assert!(!photo.claim());
        assert_eq!(photo.next(&rx, true, true), Ok(Event::Cancelled));
    }

    fn switch_during_save(result: Event, return_before_result: bool) {
        let photo = Handoff::new();
        let (tx, rx) = sync_channel(2);
        assert!(!photo.claim());
        assert!(photo.accept());
        assert_eq!(photo.next(&rx, false, true), Err(TryRecvError::Empty));
        assert!(!photo.accept());
        assert!(photo.claim());
        assert_eq!(photo.next(&rx, false, true), Err(TryRecvError::Empty));
        assert!(!photo.claim());
        tx.send(result).unwrap();
        assert_eq!(photo.next(&rx, return_before_result, true), Ok(result));
        assert_eq!(photo.next(&rx, true, true), Err(TryRecvError::Empty));
    }

    #[test]
    fn saved_while_in_files() {
        switch_during_save(Event::Saved, false);
    }

    #[test]
    fn failure_after_return_to_images() {
        switch_during_save(Event::Failed, true);
    }

    #[test]
    fn failure_while_in_files() {
        switch_during_save(Event::Failed, false);
    }

    #[test]
    fn saved_after_return_to_images() {
        switch_during_save(Event::Saved, true);
    }

    #[test]
    fn expired_owner_cannot_receive_a_queued_success() {
        let photo = Handoff::new();
        let (tx, rx) = sync_channel(2);
        assert!(photo.accept());
        assert!(photo.claim());
        tx.send(Event::Saved).unwrap();
        assert_eq!(photo.next(&rx, false, false), Ok(Event::Retired));
    }

    #[test]
    fn directory_sync_failure_is_still_a_publication() {
        let photo = Handoff::new();
        let (tx, rx) = sync_channel(1);
        assert!(photo.accept());
        assert!(photo.claim());
        photo.sync_unconfirmed();
        tx.send(Event::Saved).unwrap();
        assert_eq!(photo.next(&rx, false, true), Ok(Event::SyncUnconfirmed));
    }
}
