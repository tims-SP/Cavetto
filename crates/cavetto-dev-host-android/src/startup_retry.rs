//! Explicit, single-use retry for an Android host with no registered window.

pub(crate) struct StartupRetry<Request, Window> {
    sequence: u64,
    pending: Option<(u64, State<Request, Window>)>,
}

enum State<Request, Window> {
    Waiting(Request),
    Preparing,
    Ready(Window),
}

pub(crate) enum Attempt<Request> {
    Prepare(Request),
    Waiting,
    Ready,
    Stale,
}

impl<Request, Window> StartupRetry<Request, Window> {
    pub(crate) const fn new() -> Self {
        Self {
            sequence: 0,
            pending: None,
        }
    }

    pub(crate) fn ticket(&self) -> u64 {
        self.pending.as_ref().map_or(0, |(ticket, _)| *ticket)
    }

    pub(crate) fn defer(&mut self, request: Request) {
        self.sequence = self.sequence.wrapping_add(1).max(1);
        self.pending = Some((self.sequence, State::Waiting(request)));
    }

    pub(crate) fn begin(&mut self, ticket: u64) -> Attempt<Request> {
        let Some((_, state)) = self.pending.as_mut().filter(|(id, _)| *id == ticket) else {
            return Attempt::Stale;
        };
        match state {
            State::Waiting(_) => {
                let State::Waiting(request) = std::mem::replace(state, State::Preparing) else {
                    unreachable!();
                };
                Attempt::Prepare(request)
            }
            State::Preparing => Attempt::Waiting,
            State::Ready(_) => Attempt::Ready,
        }
    }

    pub(crate) fn again(&mut self, ticket: u64, request: Request) -> bool {
        if let Some((id, state @ State::Preparing)) = &mut self.pending {
            if *id == ticket {
                *state = State::Waiting(request);
                return true;
            }
        }
        false
    }

    pub(crate) fn prepared(&mut self, ticket: u64, window: Window) -> Result<(), Window> {
        if let Some((id, state @ State::Preparing)) = &mut self.pending {
            if *id == ticket {
                *state = State::Ready(window);
                return Ok(());
            }
        }
        Err(window)
    }

    pub(crate) fn is_ready(&self, ticket: u64) -> bool {
        matches!(&self.pending, Some((id, State::Ready(_))) if *id == ticket)
    }

    pub(crate) fn commit(&mut self, ticket: u64) -> Option<Window> {
        if self.is_ready(ticket) {
            return self.cancel(ticket);
        }
        None
    }

    // Return any prepared window to the caller for destruction outside the
    // startup mutex. Dropping it uses the ordinary Session retirement path.
    pub(crate) fn cancel(&mut self, ticket: u64) -> Option<Window> {
        if ticket == 0 || self.ticket() != ticket {
            return None;
        }
        match self.pending.take() {
            Some((_, State::Ready(window))) => Some(window),
            _ => None,
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::profile_slot::ProfileStarts;
    use std::{
        fs::{self, DirBuilder, File},
        os::unix::fs::DirBuilderExt,
    };

    #[test]
    fn released_profile_requires_an_explicit_retry_and_mounts_once() {
        let starts = ProfileStarts::new();
        let root = std::env::temp_dir().join(format!("cavetto-reenter-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&root).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());

        let profile = root.join("cavetto-dev-data-foundation");
        let store = profile.join("system/installs");
        fs::create_dir_all(&store).unwrap();
        let marker = profile.join("saved");
        fs::write(&marker, b"previous data").unwrap();
        let predecessor = starts.reserve(&profile).unwrap();
        let lock = store.join("store.lock");
        let old = File::create_new(&lock).unwrap();
        old.try_lock().unwrap();

        let mut pending = StartupRetry::new();
        pending.defer(profile.clone());
        let ticket = pending.ticket();
        let Attempt::Prepare(root) = pending.begin(ticket) else {
            panic!("user retry")
        };
        assert!(starts.reserve(&root).is_none());
        assert!(pending.again(ticket, root));
        assert!(pending.commit(ticket).is_none());

        // Profile ownership includes shutdown after the file lock goes away.
        drop(old);
        assert!(starts.reserve(&profile).is_none());
        drop(predecessor);
        assert!(pending.commit(ticket).is_none());

        let Attempt::Prepare(root) = pending.begin(ticket) else {
            panic!("user retry after close")
        };
        assert_eq!(root, profile);
        let successor = starts.reserve(&root).unwrap();
        let new = File::options().read(true).write(true).open(lock).unwrap();
        new.try_lock().unwrap();
        assert!(pending.prepared(ticket, (new, successor)).is_ok());
        assert!(pending.commit(ticket + 1).is_none());
        let _mounted = pending.commit(ticket).unwrap();
        assert!(pending.commit(ticket).is_none());
        assert_eq!(fs::read(marker).unwrap(), b"previous data");
    }

    #[test]
    fn cancelling_or_replacing_a_ticket_rejects_a_late_preparation() {
        let mut pending = StartupRetry::<_, &str>::new();
        pending.defer("first");
        let first = pending.ticket();
        assert!(matches!(pending.begin(first), Attempt::Prepare("first")));
        pending.cancel(first);
        pending.defer("second");
        let second = pending.ticket();
        assert_ne!(first, second);
        assert_eq!(pending.prepared(first, "old window"), Err("old window"));
        assert!(matches!(pending.begin(second), Attempt::Prepare("second")));
        assert!(pending.prepared(second, "new window").is_ok());
        assert_eq!(pending.cancel(second), Some("new window"));
        assert!(pending.commit(second).is_none());
    }
}
