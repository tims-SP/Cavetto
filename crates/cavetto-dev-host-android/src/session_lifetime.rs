//! Android Session admission and off-UI final resource ownership.
use std::sync::{mpsc, Arc, Mutex};

pub(crate) struct Admission(Mutex<bool>);

impl Admission {
    pub(crate) fn new() -> Self {
        Self(Mutex::new(true))
    }

    // Only enqueue work here; never wait for JS or call back into the UI.
    pub(crate) fn run<T>(&self, enqueue: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let open = self
            .0
            .lock()
            .map_err(|_| "session admission poisoned".to_owned())?;
        if !*open {
            return Err("session retired".into());
        }
        enqueue()
    }

    #[cfg(test)]
    pub(crate) fn retire(&self) {
        self.retire_once(|| {});
    }

    // Serialize with enqueue and other retirement callers. The action may
    // close this Session's queue/wake and signal its reaper without waiting
    // for JS or re-entering Admission.
    pub(crate) fn retire_once(&self, action: impl FnOnce()) -> bool {
        let mut open = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if !*open {
            return false;
        }
        *open = false;
        action();
        true
    }
}

// Start before creating a HostLifetime. The worker retains the resource slot
// until the release sender disconnects. Explicit retirement can disconnect
// it even while a queued renderer callback still owns the Session.
pub(crate) struct Retirement<T: Send + 'static> {
    slot: Arc<Mutex<Option<T>>>,
    release: Mutex<Option<mpsc::Sender<()>>>,
}

impl<T: Send + 'static> Retirement<T> {
    #[cfg(any(test, not(feature = "control-server")))]
    pub(crate) fn new() -> std::io::Result<Self> {
        Self::after_registration(|_| {})
    }

    pub(crate) fn after_registration(
        registered: impl FnOnce(&mut T) + Send + 'static,
    ) -> std::io::Result<Self> {
        let slot = Arc::new(Mutex::new(None));
        let worker_slot = Arc::clone(&slot);
        let (release, wait) = mpsc::channel::<()>();
        std::thread::Builder::new()
            .name("cavetto-session-retire".into())
            .spawn(move || {
                let mounted = wait.recv().is_ok();
                let mut resource = worker_slot
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take();
                if mounted {
                    if let Some(resource) = &mut resource {
                        registered(resource);
                    }
                    // Session retirement disconnects the sender.
                    for () in wait {}
                }
                drop(resource);
            })?;
        Ok(Self {
            slot,
            release: Mutex::new(Some(release)),
        })
    }

    // Reject replacement or reuse after release without dropping the resource.
    pub(crate) fn attach(&mut self, resource: T) -> Result<(), T> {
        if self
            .release
            .get_mut()
            .unwrap_or_else(|error| error.into_inner())
            .is_none()
        {
            return Err(resource);
        }
        let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
        if slot.is_some() {
            return Err(resource);
        }
        *slot = Some(resource);
        Ok(())
    }

    // Startup hands control setup to the worker only after the window is
    // registered, so a rejected window never claims a listener.
    pub(crate) fn registered(&self) {
        if let Some(sender) = self
            .release
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
        {
            let _ = sender.send(());
        }
    }

    // Disconnect the worker's wait without transferring or destroying any
    // resource on this thread. Final Drop also disconnects an unused sender.
    pub(crate) fn release(&self) {
        let sender = self
            .release
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        drop(sender);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn retired_admission_rejects_without_running_and_other_session_stays_open() {
        let old = Admission::new();
        let new = Admission::new();
        assert_eq!(old.run(|| Ok(7)), Ok(7));
        old.retire();
        old.retire();
        assert_eq!(
            old.run::<()>(|| panic!("retired enqueue")),
            Err("session retired".into())
        );
        assert_eq!(new.run(|| Ok(9)), Ok(9));
    }

    #[test]
    fn retirement_serializes_with_in_flight_enqueue() {
        let admission = Arc::new(Admission::new());
        let (entered, started) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let worker_admission = Arc::clone(&admission);
        let worker = thread::spawn(move || {
            worker_admission.run(|| {
                entered.send(()).unwrap();
                wait.recv().unwrap();
                Ok(())
            })
        });
        started.recv().unwrap();
        let retiring = Arc::clone(&admission);
        let retire = thread::spawn(move || retiring.retire());
        release.send(()).unwrap();
        assert_eq!(worker.join().unwrap(), Ok(()));
        retire.join().unwrap();
        assert!(admission.run(|| Ok(())).is_err());
    }

    #[test]
    fn retirement_action_is_once_and_late_admission_stays_closed() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let old = Admission::new();
        let new = Admission::new();
        let actions = AtomicUsize::new(0);
        assert!(old.retire_once(|| {
            actions.fetch_add(1, Ordering::SeqCst);
        }));
        assert!(!old.retire_once(|| panic!("duplicate retirement action")));
        assert_eq!(actions.load(Ordering::SeqCst), 1);
        assert_eq!(
            old.run::<()>(|| panic!("late old enqueue")),
            Err("session retired".into())
        );
        assert_eq!(new.run(|| Ok(23)), Ok(23));
    }

    #[test]
    fn concurrent_retirement_serializes_one_action() {
        let admission = Arc::new(Admission::new());
        let (entered, started) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let first = Arc::clone(&admission);
        let first = thread::spawn(move || {
            first.retire_once(|| {
                entered.send(()).unwrap();
                wait.recv().unwrap();
            })
        });
        started.recv().unwrap();
        let second = Arc::clone(&admission);
        let second = thread::spawn(move || second.retire_once(|| panic!("second action")));
        release.send(()).unwrap();
        assert!(first.join().unwrap());
        assert!(!second.join().unwrap());
        assert!(admission.run(|| Ok(())).is_err());
    }

    struct Resource(mpsc::Sender<thread::ThreadId>);
    impl Drop for Resource {
        fn drop(&mut self) {
            self.0.send(thread::current().id()).unwrap();
        }
    }

    #[test]
    fn worker_starts_only_after_registration_and_skips_a_failed_window() {
        use std::time::Duration;
        let (started, start) = mpsc::channel();
        let (dropped, done) = mpsc::channel();
        let mut owner = Retirement::after_registration(move |_: &mut Resource| {
            started.send(thread::current().id()).unwrap();
        })
        .unwrap();
        assert!(owner.attach(Resource(dropped)).is_ok());
        assert!(matches!(start.try_recv(), Err(mpsc::TryRecvError::Empty)));
        owner.registered();
        assert_ne!(
            start.recv_timeout(Duration::from_secs(2)).unwrap(),
            thread::current().id()
        );
        owner.release();
        assert_ne!(
            done.recv_timeout(Duration::from_secs(2)).unwrap(),
            thread::current().id()
        );

        let (started, start) = mpsc::channel();
        let (dropped, done) = mpsc::channel();
        let mut failed = Retirement::after_registration(move |_: &mut Resource| {
            started.send(()).unwrap();
        })
        .unwrap();
        assert!(failed.attach(Resource(dropped)).is_ok());
        failed.release();
        failed.registered();
        assert!(matches!(
            start.recv_timeout(Duration::from_secs(2)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        assert_ne!(
            done.recv_timeout(Duration::from_secs(2)).unwrap(),
            thread::current().id()
        );
    }

    #[test]
    fn cancelling_registered_candidate_releases_only_its_resources() {
        use crate::{control_slot::ControlSlot, profile_slot::ProfileStarts};
        use std::{
            io,
            net::{TcpListener, TcpStream},
            path::Path,
            time::Duration,
        };

        const TIMEOUT: Duration = Duration::from_secs(2);
        static CONTROL: ControlSlot = ControlSlot::new();
        static PROFILES: ProfileStarts = ProfileStarts::new();

        let old_path = Path::new("old-test-profile");
        let candidate_path = Path::new("candidate-test-profile");
        let _old_profile = PROFILES.reserve(old_path).unwrap();
        let old_listener = CONTROL
            .waiter()
            .attach(|| TcpListener::bind(("127.0.0.1", 0)).map(Some))
            .unwrap()
            .unwrap();
        let address = old_listener.server().local_addr().unwrap();

        let waiting = Arc::new(CONTROL.waiter());
        let candidate_wait = Arc::clone(&waiting);
        let (registered, observed) = mpsc::channel();
        let (continue_attach, paused) = mpsc::channel();
        let (skipped, did_skip) = mpsc::channel();
        let (dropped, done) = mpsc::channel();
        let mut candidate = Retirement::after_registration(move |_| {
            registered.send(()).unwrap();
            paused.recv_timeout(TIMEOUT).unwrap();
            let attachment = candidate_wait
                .attach::<TcpListener, io::Error>(|| {
                    panic!("cancelled candidate tried to claim the control listener")
                })
                .unwrap();
            skipped.send(attachment.is_none()).unwrap();
        })
        .unwrap();
        assert!(candidate
            .attach((PROFILES.reserve(candidate_path).unwrap(), Resource(dropped)))
            .is_ok());
        candidate.registered();
        observed.recv_timeout(TIMEOUT).unwrap();
        assert!(PROFILES.reserve(candidate_path).is_none());

        waiting.cancel();
        candidate.release();
        continue_attach.send(()).unwrap();
        assert!(did_skip.recv_timeout(TIMEOUT).unwrap());
        assert_ne!(done.recv_timeout(TIMEOUT).unwrap(), thread::current().id());
        assert!(PROFILES.reserve(candidate_path).is_some());
        assert!(PROFILES.reserve(old_path).is_none());
        let _client = TcpStream::connect_timeout(&address, TIMEOUT).unwrap();
        let _accepted = old_listener.server().accept().unwrap();
    }

    #[test]
    fn final_resource_is_dropped_once_off_the_releasing_thread() {
        let (done, received) = mpsc::channel();
        let mut owner = Retirement::new().unwrap();
        assert!(owner.attach(Resource(done)).is_ok());
        assert!(received.try_recv().is_err());
        drop(owner);
        assert_ne!(received.recv().unwrap(), thread::current().id());
        assert!(received.recv().is_err());
    }

    #[test]
    fn explicit_release_reclaims_resources_while_a_callback_retains_the_owner() {
        let (done, received) = mpsc::channel();
        let mut owner = Retirement::new().unwrap();
        assert!(owner.attach(Resource(done)).is_ok());
        let owner = Arc::new(owner);
        let callback = Arc::clone(&owner);

        owner.release();
        owner.release();
        assert_ne!(
            received
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            thread::current().id()
        );
        assert!(matches!(
            received.recv_timeout(std::time::Duration::from_secs(2)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        drop(callback);

        let mut owner =
            Arc::try_unwrap(owner).unwrap_or_else(|_| panic!("only the caller remains"));
        let (done, rejected) = mpsc::channel();
        let resource = owner
            .attach(Resource(done))
            .err()
            .expect("owner was released");
        drop(resource);
        assert_eq!(rejected.try_recv().unwrap(), thread::current().id());
    }

    #[test]
    fn empty_owner_and_rejected_replacement_preserve_ownership() {
        drop(Retirement::<Resource>::new().unwrap());
        let (done, received) = mpsc::channel();
        let mut owner = Retirement::new().unwrap();
        assert!(owner.attach(Resource(done.clone())).is_ok());
        let rejected = owner.attach(Resource(done)).err().unwrap();
        drop(rejected);
        assert_eq!(received.recv().unwrap(), thread::current().id());
        drop(owner);
        assert_ne!(received.recv().unwrap(), thread::current().id());
    }
}
