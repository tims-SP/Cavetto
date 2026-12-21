//! Terminal outcomes from the SDK launcher. The one-way pipe cannot carry
//! commands, paths or diagnostics into the application or its observers.

use parking_lot::Mutex;
use serde_json::{json, Value};
use std::io::{self, Read};
use std::sync::Arc;

#[derive(Clone, Copy, Default)]
struct Status {
    connected: bool,
    sequence: u64,
    failure: Option<&'static str>,
}

/// One launcher subscription per SDK host. A disabled watch has no status.
#[derive(Clone, Default)]
pub struct Watch(Arc<Mutex<Option<Status>>>);

impl Watch {
    /// Start once from the SDK host executable, never from a control connection.
    /// The process owns stdin and the thread. The launcher closes its write end
    /// to cancel the subscription. An invalid byte also terminates the reader.
    ///
    /// # Errors
    /// Returns a thread creation error or an error if already subscribed.
    pub fn start(
        &self,
        on_error: fn(io::Error),
    ) -> io::Result<Option<std::thread::JoinHandle<()>>> {
        if std::env::var_os("CAVETTO_PREVIEW_WATCH").as_deref() != Some(std::ffi::OsStr::new("1")) {
            return Ok(None);
        }
        let mut slot = self.0.lock();
        if slot.is_some() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let watch = self.clone();
        let reader = std::thread::Builder::new()
            .name("project-feedback".into())
            .spawn(move || {
                if let Err(error) = watch.read(io::stdin().lock()) {
                    on_error(error);
                }
            })?;
        *slot = Some(Status {
            connected: true,
            ..Status::default()
        });
        Ok(Some(reader))
    }

    #[cfg(feature = "control-server")]
    pub(crate) fn connected(&self) -> bool {
        self.0.lock().is_some_and(|status| status.connected)
    }

    fn read(&self, mut pipe: impl Read) -> io::Result<()> {
        let mut byte = [0];
        let result = loop {
            match pipe.read(&mut byte) {
                Ok(0) => break Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => break Err(e),
                Ok(_) => {}
            }
            let failure = match byte[0] {
                b'B' => Some("build"),
                b'R' => Some("reload"),
                b'S' => None,
                _ => break Err(io::ErrorKind::InvalidData.into()),
            };
            if let Some(status) = self.0.lock().as_mut() {
                status.sequence = status.sequence.saturating_add(1);
                status.failure = failure;
            }
        };
        if let Some(status) = self.0.lock().as_mut() {
            status.connected = false;
        }
        result
    }

    /// The preview HUD retains the last failed stage until a successful reload.
    pub fn failure(&self) -> Option<&'static str> {
        self.0.lock().and_then(|status| status.failure)
    }

    /// Report the last launcher result separately from the currently running build.
    pub fn snapshot(&self, active_revision: Option<&str>) -> Option<Value> {
        let status = (*self.0.lock())?;
        let outcome = match status.failure {
            Some("build") => "build_failed",
            Some(_) => "reload_failed",
            None if status.sequence == 0 => "idle",
            None => "reloaded",
        };
        Some(json!({
            "connected":status.connected, "sequence":status.sequence,
            "outcome":outcome, "active_code_revision":active_revision,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feedback_counts_results_and_invalid_data_cannot_clear_a_failure() {
        let watch = Watch::default();
        assert_eq!(watch.snapshot(None), None);
        *watch.0.lock() = Some(Status {
            connected: true,
            ..Status::default()
        });
        assert_eq!(watch.snapshot(None).unwrap()["outcome"], "idle");
        let err = watch.read(&b"BBSR?S"[..]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(watch.failure(), Some("reload"));
        assert_eq!(
            watch.snapshot(Some("rev-a")),
            Some(json!({
                "connected":false, "sequence":4, "outcome":"reload_failed", "active_code_revision":"rev-a",
            }))
        );
    }

    #[test]
    fn only_a_successful_save_clears_the_hud_and_eof_marks_disconnection() {
        let watch = Watch::default();
        *watch.0.lock() = Some(Status {
            connected: true,
            ..Status::default()
        });
        watch.read(&b"RBS"[..]).unwrap();
        assert_eq!(watch.failure(), None);
        assert_eq!(
            watch.snapshot(None),
            Some(json!({
                "connected":false, "sequence":3, "outcome":"reloaded", "active_code_revision":null,
            }))
        );
    }
}
