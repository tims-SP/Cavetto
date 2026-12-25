//! Single-application owner lifecycle. Platform signals and budget policy are
//! supplied by the trusted Host; Workspace scheduling is deliberately unsupported.
use super::App;
use cavetto_spidermonkey::{ExecutionPhase, LifecycleSnapshot, LifecycleUpdate, Target};
use std::time::{Duration, Instant};

pub(super) struct FocusBudget {
    target: Target,
    unfocused: Duration,
    last_at: Option<Instant>,
}

impl FocusBudget {
    pub(super) fn new(target: Target, unfocused: Duration) -> Self {
        Self {
            target,
            unfocused,
            last_at: None,
        }
    }
}

impl App {
    pub(super) fn window_focus_changed(
        &mut self,
        generation: u64,
        focused: bool,
        requested_at: Instant,
    ) -> Result<(), String> {
        let Some(policy) = &self.focus_budget else {
            return Ok(());
        };
        let (target, current) = self.read_lifecycle(generation)?;
        if policy.target != target || policy.last_at.is_some_and(|at| requested_at < at) {
            return Err("STALE_LIFECYCLE: outdated window focus".into());
        }
        let update = LifecycleUpdate {
            sequence: current
                .sequence
                .checked_add(1)
                .ok_or("lifecycle sequence exhausted")?,
            phase: if focused {
                ExecutionPhase::Foreground
            } else {
                ExecutionPhase::Background
            },
            turn_budget: (!focused).then_some(policy.unfocused),
            requested_at,
            // Never apply an event that sat through a long owner stall.
            expires_at: requested_at
                .checked_add(Duration::from_secs(30))
                .ok_or("invalid window event time")?,
        };
        let applied = self.update_lifecycle(generation, target, update)?;
        if let Some(policy) = &mut self.focus_budget {
            policy.last_at = Some(requested_at);
        }
        eprintln!(
            "Cavetto window focus: {:?}, turn {} ms, changes {}, completed {}",
            applied.phase,
            applied.turn_budget.as_millis(),
            applied.phase_changes,
            applied.completed_turns,
        );
        Ok(())
    }

    fn lifecycle_target(&self, generation: u64) -> Result<Target, String> {
        if generation != self.generation {
            return Err("STALE_LIFECYCLE: host generation changed".into());
        }
        if self.workspace.is_some() {
            return Err("UNSUPPORTED_CAPABILITY: lifecycle budget requires one application".into());
        }
        Ok(self.target)
    }

    pub(super) fn read_lifecycle(
        &self,
        generation: u64,
    ) -> Result<(Target, LifecycleSnapshot), String> {
        let target = self.lifecycle_target(generation)?;
        Ok((target, self.core.target_lifecycle(target)?))
    }

    pub(super) fn update_lifecycle(
        &mut self,
        generation: u64,
        target: Target,
        update: LifecycleUpdate,
    ) -> Result<LifecycleSnapshot, String> {
        if self.lifecycle_target(generation)? != target {
            return Err("STALE_LIFECYCLE: application target changed".into());
        }
        self.core.update_target_lifecycle(target, update)
    }
}

#[cfg(all(
    test,
    feature = "devtools",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
mod tests {
    use super::super::{spawn, HostServices};
    use crate::{JsCmd, RuntimeBundle, SharedHostState};
    use cavetto_spidermonkey::{Bundle, ExecutionPhase, LifecycleUpdate};
    use parking_lot::{Condvar, Mutex};
    use sha2::{Digest, Sha256};
    use std::{
        sync::{mpsc, Arc},
        time::{Duration, Instant},
    };

    #[test]
    fn owner_serializes_phase_updates_and_preserves_rejection_receipts() {
        let source = r#"cavettoEmit(JSON.stringify([["create",1,"fragment","",""]]));"#;
        let manifest = serde_json::json!({
            "artifact_id":"lifecycle-owner", "artifact_digest":format!("{:x}", Sha256::digest(source))
        });
        let bundle = Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap();
        let root = std::env::temp_dir().join(format!("cavetto-lifecycle-{}", uuid::Uuid::new_v4()));
        let shared = Arc::new((Mutex::new(SharedHostState::default()), Condvar::new()));
        let (wake, _paint) = async_channel::bounded(1);
        let (queue, _, owner) = spawn(
            RuntimeBundle::from(bundle),
            root.clone(),
            shared,
            wake,
            HostServices::default(),
        )
        .unwrap();
        let timeout = Duration::from_secs(5);
        let read = || {
            let (reply, rx) = mpsc::channel();
            queue
                .send(JsCmd::ReadLifecycle {
                    generation: 1,
                    reply,
                })
                .unwrap();
            rx.recv_timeout(timeout).unwrap().unwrap()
        };
        let (target, initial) = read();
        let change = |generation, sequence, phase, turn_budget, expires_at| {
            let (reply, rx) = mpsc::channel();
            queue
                .send(JsCmd::UpdateLifecycle {
                    generation,
                    target,
                    update: LifecycleUpdate {
                        sequence,
                        phase,
                        turn_budget,
                        requested_at: Instant::now(),
                        expires_at,
                    },
                    reply,
                })
                .unwrap();
            rx.recv_timeout(timeout).unwrap()
        };
        change(
            1,
            1,
            ExecutionPhase::Background,
            Some(Duration::from_millis(100)),
            Instant::now() + timeout,
        )
        .unwrap();
        let (_, before) = read();
        for generation in [0, 2] {
            assert!(change(
                generation,
                2,
                ExecutionPhase::Foreground,
                None,
                Instant::now() + timeout
            )
            .unwrap_err()
            .contains("STALE_LIFECYCLE"));
            assert_eq!(read().1, before);
        }
        assert!(change(
            1,
            1,
            ExecutionPhase::Foreground,
            None,
            Instant::now() + timeout
        )
        .is_err());
        assert_eq!(read().1, before);
        assert!(
            change(1, 2, ExecutionPhase::Foreground, None, Instant::now())
                .unwrap_err()
                .contains("EXPIRED_LIFECYCLE")
        );
        assert_eq!(read().1, before);
        change(
            1,
            2,
            ExecutionPhase::Foreground,
            None,
            Instant::now() + timeout,
        )
        .unwrap();
        let (reply, rx) = mpsc::channel();
        queue
            .send(JsCmd::EvalSource {
                source: "1 + 2".into(),
                source_url: "lifecycle-test.js".into(),
                reply,
            })
            .unwrap();
        assert_eq!(rx.recv_timeout(timeout).unwrap().unwrap(), "3");
        let (same, resumed) = read();
        assert_eq!(same, target);
        assert_eq!(resumed.turn_budget, initial.turn_budget);
        assert_eq!(resumed.phase_changes, 2);
        assert!(resumed.completed_turns > before.completed_turns);
        assert!(resumed.resume_latency.is_some());
        queue.close();
        let (reply, rx) = mpsc::channel();
        assert!(queue
            .send(JsCmd::ReadLifecycle {
                generation: 1,
                reply
            })
            .is_err());
        assert!(rx.recv_timeout(timeout).unwrap().is_err());
        let (reply, rx) = mpsc::channel();
        assert!(queue
            .send(JsCmd::UpdateLifecycle {
                generation: 1,
                target,
                update: LifecycleUpdate {
                    sequence: 3,
                    phase: ExecutionPhase::Background,
                    turn_budget: None,
                    requested_at: Instant::now(),
                    expires_at: Instant::now() + timeout,
                },
                reply,
            })
            .is_err());
        assert!(rx.recv_timeout(timeout).unwrap().is_err());
        owner.join().unwrap();
        if root.exists() {
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}
