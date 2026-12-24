//! CAP0: Capability Registry, Default-Deny Dynamic Permission Engine,
//! Persistent Grant Store, Async Prompt Queue, OS Revocation Sync, and AppLifecyclePhase Bus.

use cavetto_evidence_store::{
    make_event, EvidenceStoreBackend, ExecutionContext, OriginActor, OriginChannel,
    PersistenceClass, ProducerKind,
};
use chrono::Utc;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;
use uuid::Uuid;

pub(crate) mod http_sites;

// Policy changes govern future picker requests. No file has been selected.
pub(crate) const FILE_REQUEST_SCOPE: &str = "user_file_selection_requests";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionState {
    NotRequested,
    PromptRequired,
    Granted,
    Denied,
    Revoked,
    Unsupported,
}

/// Typed failures from permission grant persistence and handle lifecycle checks.
#[derive(Debug, Error)]
pub enum PermissionError {
    /// Grant-store filesystem operation failed.
    #[error("{action}: {source}")]
    Io {
        /// Operation that failed.
        action: &'static str,
        /// Underlying filesystem error.
        #[source]
        source: std::io::Error,
    },
    /// Grant-store JSON encoding or decoding failed.
    #[error("{action}: {source}")]
    Json {
        /// Operation that failed.
        action: &'static str,
        /// Underlying JSON error.
        #[source]
        source: serde_json::Error,
    },
    /// A grant referenced an unregistered capability.
    #[error("unknown capability '{capability_id}'")]
    UnknownCapability {
        /// Missing capability identifier.
        capability_id: String,
    },
    /// The capability is registered for diagnostics but has no supported provider.
    #[error("UNSUPPORTED_CAPABILITY: '{capability_id}' is unavailable on this host")]
    UnsupportedCapability {
        /// Capability whose provider is unavailable.
        capability_id: String,
    },
    /// A pending prompt id was not found or already resolved.
    #[error("pending prompt '{prompt_id}' not found")]
    PromptNotFound {
        /// Missing prompt identifier.
        prompt_id: String,
    },
    /// Application is not active or the request budget is exhausted.
    #[error("inactive application or request budget exhausted")]
    RequestRejected,
    /// A native capability handle cannot be opened in the current lifecycle phase.
    #[error("cannot open capability handle '{capability_id}' while lifecycle phase is {phase:?}")]
    HandleLifecycle {
        /// Capability requested for the handle.
        capability_id: String,
        /// Current application lifecycle phase.
        phase: AppLifecyclePhase,
    },
    /// Handle registration requires an active application.
    #[error("inactive application")]
    InactiveApplication,
    /// A session- or host-scoped grant does not cover the requested handle.
    #[error("EACCES: capability scope not granted")]
    ScopeNotGranted,
}

impl PermissionState {
    fn as_wire_str(self) -> &'static str {
        match self {
            Self::NotRequested => "not_requested",
            Self::PromptRequired => "prompt_required",
            Self::Granted => "granted",
            Self::Denied => "denied",
            Self::Revoked => "revoked",
            Self::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GrantScope {
    AllowOnce,
    Session,
    Persistent,
    HostLocked { hosts: Vec<String> },
    UserPickedPath { paths: Vec<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppLifecyclePhase {
    Active,
    Inactive,
    Background,
    Suspended,
    Terminating,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityDescriptor {
    pub id: String,
    pub category: String,
    pub requires_permission: bool,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CapabilitySupport {
    Supported { backend: String },
    Unsupported { reason: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredGrant {
    pub capability_id: String,
    pub state: PermissionState,
    pub scope: GrantScope,
    pub updated_utc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingPrompt {
    pub prompt_id: String,
    pub capability_id: String,
    pub scope_summary: String,
    pub generation_id: String,
    pub requested_utc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceHandleEntry {
    pub handle_id: String,
    pub capability_id: String,
    pub generation_id: String,
    pub kind: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionDecision {
    pub capability_id: String,
    pub allowed: bool,
    pub state: PermissionState,
    pub prompt_id: Option<String>,
    pub reason: String,
}

#[derive(Default, Serialize, Deserialize)]
struct PersistedGrantsFile {
    grants: BTreeMap<String, StoredGrant>,
    // Old grants authorized a plaintext file. They cannot authorize a real
    // keyring, even when the application retains its installation identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credential_policy: Option<u8>,
}

const SECURE_CREDENTIAL_POLICY: u8 = 1;

struct EngineInner {
    registry: BTreeMap<String, CapabilityDescriptor>,
    support: BTreeMap<String, CapabilitySupport>,
    grants: BTreeMap<String, StoredGrant>,
    session_grants: BTreeMap<String, StoredGrant>,
    pending_prompts: VecDeque<PendingPrompt>,
    active_handles: BTreeMap<String, ResourceHandleEntry>,
    // Trusted native callbacks only; cancellation must be nonblocking and must not reenter the engine.
    handle_cancellations: BTreeMap<String, Arc<dyn Fn() + Send + Sync>>,
    // Dropping the sender wakes the native reactor even when JS is paused.
    requests: BTreeMap<uuid::Uuid, (String, String, tokio::sync::oneshot::Sender<()>)>,
    lifecycle_phase: AppLifecyclePhase,
    grant_store_path: Option<PathBuf>,
    audit_seq: u64,
    last_grant_seq: u64,
    change_waker: Option<std::sync::Weak<dyn Fn(&str) + Send + Sync>>,
}

impl EngineInner {
    // Check under the grant / handle insertion lock. A previous grant or a
    // queued prompt cannot turn an unsupported provider into a working one.
    fn require_supported(&self, capability_id: &str) -> Result<(), PermissionError> {
        match self.support.get(capability_id) {
            Some(CapabilitySupport::Supported { .. }) => Ok(()),
            Some(CapabilitySupport::Unsupported { .. }) => {
                Err(PermissionError::UnsupportedCapability {
                    capability_id: capability_id.into(),
                })
            }
            None => Err(PermissionError::UnknownCapability {
                capability_id: capability_id.into(),
            }),
        }
    }
}

pub struct DynamicPermissionEngine {
    inner: Mutex<EngineInner>,
    evidence: Option<Arc<dyn EvidenceStoreBackend>>,
}

impl DynamicPermissionEngine {
    pub fn new(
        grant_store_path: Option<PathBuf>,
        evidence: Option<Arc<dyn EvidenceStoreBackend>>,
    ) -> Result<Self, PermissionError> {
        let mut grants = BTreeMap::new();
        if let Some(ref p) = grant_store_path {
            Self::finish_revocation(p).map_err(|source| PermissionError::Io {
                action: "recover grant revocation",
                source,
            })?;
            if p.try_exists().map_err(|source| PermissionError::Io {
                action: "inspect grant store",
                source,
            })? {
                let raw = fs::read_to_string(p).map_err(|source| PermissionError::Io {
                    action: "read grant store",
                    source,
                })?;
                let parsed: PersistedGrantsFile =
                    serde_json::from_str(&raw).map_err(|source| PermissionError::Json {
                        action: "parse grant store",
                        source,
                    })?;
                grants = parsed.grants;
                if parsed.credential_policy != Some(SECURE_CREDENTIAL_POLICY)
                    && grants
                        .get(crate::providers::CREDENTIALS)
                        .is_some_and(|grant| grant.state == PermissionState::Granted)
                {
                    grants.remove(crate::providers::CREDENTIALS);
                }
            }
        }
        Ok(Self {
            inner: Mutex::new(EngineInner {
                registry: BTreeMap::new(),
                support: BTreeMap::new(),
                grants,
                session_grants: BTreeMap::new(),
                pending_prompts: VecDeque::new(),
                active_handles: BTreeMap::new(),
                handle_cancellations: BTreeMap::new(),
                requests: BTreeMap::new(),
                lifecycle_phase: AppLifecyclePhase::Active,
                grant_store_path,
                audit_seq: 0,
                last_grant_seq: 0,
                change_waker: None,
            }),
            evidence,
        })
    }

    pub fn register_capability(&self, desc: CapabilityDescriptor, support: CapabilitySupport) {
        let mut g = self.inner.lock();
        g.support.insert(desc.id.clone(), support);
        g.registry.insert(desc.id.clone(), desc);
    }

    /// Associate this generation with its owner queue. The callback may only
    /// signal readiness. It cannot call back into the gateway or grant access.
    pub fn set_change_waker(&self, wake: &Arc<dyn Fn(&str) + Send + Sync>) {
        self.inner.lock().change_waker = Some(Arc::downgrade(wake));
    }

    /// A change hint scoped to this engine. A grant for any capability may
    /// advance it. Callers must still request a fresh handle for every retry.
    pub fn grant_revision(&self) -> u64 {
        self.inner.lock().last_grant_seq
    }

    /// Timestamp of the persisted decision for a Host reviewing an idle app.
    /// A missing decision uses the provider default. No grant scope is exported.
    #[must_use]
    pub fn decision_time(&self, capability: &str) -> Option<String> {
        self.inner
            .lock()
            .grants
            .get(capability)
            .map(|decision| decision.updated_utc.clone())
    }

    // Restoring the chooser means returning to the initial prompt policy.
    // A persistent grant would also clear the denial but skip that policy.
    pub(crate) fn restore_file_requests(
        &self,
        ctx: &ExecutionContext,
    ) -> Result<(), PermissionError> {
        const PICKER: &str = "file.picker";
        let (seq, wake) = {
            let mut g = self.inner.lock();
            g.require_supported(PICKER)?;
            if g.session_grants.contains_key(PICKER)
                || !g.grants.get(PICKER).is_some_and(|grant| {
                    matches!(
                        grant.state,
                        PermissionState::Denied | PermissionState::Revoked
                    )
                })
            {
                return Err(PermissionError::RequestRejected);
            }
            // Keep the time of the reset so a review from before a block and
            // restore cycle can never stand in for the latest user decision.
            let previous = g
                .grants
                .insert(
                    PICKER.into(),
                    StoredGrant {
                        capability_id: PICKER.into(),
                        state: PermissionState::NotRequested,
                        scope: GrantScope::Session,
                        updated_utc: Utc::now().to_rfc3339(),
                    },
                )
                .expect("checked under the same lock");
            if let Err(error) = Self::persist_grants(&g, false) {
                g.grants.insert(PICKER.into(), previous);
                return Err(error);
            }
            g.audit_seq += 1;
            g.last_grant_seq = g.audit_seq;
            (
                g.audit_seq,
                g.change_waker.as_ref().and_then(std::sync::Weak::upgrade),
            )
        };
        if let Some(wake) = wake {
            wake(PICKER);
        }
        self.emit_audit(
            ctx,
            PICKER,
            "prompt",
            PermissionState::NotRequested,
            Some(FILE_REQUEST_SCOPE),
            "require a new user selection for each request",
            seq,
        );
        Ok(())
    }

    pub fn list_capabilities(
        &self,
    ) -> Vec<(CapabilityDescriptor, CapabilitySupport, PermissionState)> {
        let g = self.inner.lock();
        g.registry
            .values()
            .map(|d| {
                let sup = g
                    .support
                    .get(&d.id)
                    .cloned()
                    .unwrap_or(CapabilitySupport::Unsupported {
                        reason: "not probed".into(),
                    });
                let state = match sup {
                    CapabilitySupport::Unsupported { .. } => PermissionState::Unsupported,
                    CapabilitySupport::Supported { .. } => g
                        .session_grants
                        .get(&d.id)
                        .or_else(|| g.grants.get(&d.id))
                        .map(|s| s.state)
                        .unwrap_or(if d.requires_permission {
                            PermissionState::NotRequested
                        } else {
                            PermissionState::Granted
                        }),
                };
                (d.clone(), sup, state)
            })
            .collect()
    }

    pub(crate) fn revocation_path(path: &Path) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(".revoking");
        PathBuf::from(name)
    }

    // Only revocations publish a recovery record. Finish it before reading
    // old grants or publishing a subsequent approval. Failure blocks startup.
    fn finish_revocation(path: &Path) -> std::io::Result<()> {
        let pending = Self::revocation_path(path);
        if pending.try_exists()? {
            fs::rename(pending, path)?;
            crate::persistence::sync_parent(path)?;
        }
        Ok(())
    }

    fn persist_grants(inner: &EngineInner, revoking: bool) -> Result<(), PermissionError> {
        if let Some(ref p) = inner.grant_store_path {
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent).map_err(|source| PermissionError::Io {
                    action: "create grant directory",
                    source,
                })?;
            }
            let file = PersistedGrantsFile {
                grants: inner.grants.clone(),
                credential_policy: inner
                    .grants
                    .contains_key(crate::providers::CREDENTIALS)
                    .then_some(SECURE_CREDENTIAL_POLICY),
            };
            let bytes = serde_json::to_vec_pretty(&file).map_err(|source| {
                PermissionError::Json {
                    action: "serialize grant store",
                    source,
                }
            })?;
            if revoking {
                // Commit the entire replacement first. Even if the final
                // rename fails, a restart cannot reload superseded grants.
                crate::persistence::publish(&Self::revocation_path(p), &bytes).map_err(
                    |source| PermissionError::Io {
                        action: "stage grant revocation",
                        source,
                    },
                )?;
            }
            Self::finish_revocation(p).map_err(|source| PermissionError::Io {
                action: "apply grant revocation",
                source,
            })?;
            if !revoking {
                crate::persistence::publish(p, &bytes).map_err(|source| PermissionError::Io {
                    action: "write grant store",
                    source,
                })?;
            }
        }
        Ok(())
    }

    #[expect(clippy::too_many_arguments, reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch")]
    fn emit_audit(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
        decision: &str,
        state: PermissionState,
        scope_summary: Option<&str>,
        reason: &str,
        seq: u64,
    ) {
        if let Some(ref ev) = self.evidence {
            let state_str = state.as_wire_str();
            let rec = make_event(
                "capability.permission.evaluated",
                json!({
                    "capability_id": capability_id,
                    "decision": decision,
                    "permission_state": state_str,
                    "scope_summary": scope_summary.unwrap_or("capability"),
                    "reason": reason
                }),
                "runtime.capability_gateway",
                ProducerKind::Runtime,
                OriginActor::Application,
                OriginChannel::RuntimeInternal,
                ctx,
                PersistenceClass::Critical,
                seq,
            );
            let _ = ev.submit(rec);
        }
    }

    /// Evaluates authorization (default-deny). Enqueues an async prompt when `PromptRequired`.
    pub fn evaluate(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
        requested_host: Option<&str>,
        user_picked_path: Option<&str>,
        enqueue_prompt: bool,
    ) -> PermissionDecision {
        let (decision, seq) = {
            let mut g = self.inner.lock();
            g.audit_seq += 1;
            let seq = g.audit_seq;
            let Some(desc) = g.registry.get(capability_id).cloned() else {
                return PermissionDecision {
                    capability_id: capability_id.to_string(),
                    allowed: false,
                    state: PermissionState::Denied,
                    prompt_id: None,
                    reason: format!("unregistered capability '{capability_id}' (default-deny)"),
                };
            };
            if let Some(CapabilitySupport::Unsupported { reason }) = g.support.get(capability_id) {
                return PermissionDecision {
                    capability_id: capability_id.to_string(),
                    allowed: false,
                    state: PermissionState::Unsupported,
                    prompt_id: None,
                    reason: reason.clone(),
                };
            }
            let existing = g
                .session_grants
                .get(capability_id)
                .or_else(|| g.grants.get(capability_id))
                .cloned();

            if !desc.requires_permission && existing.is_none() {
                return PermissionDecision {
                    capability_id: capability_id.to_string(),
                    allowed: true,
                    state: PermissionState::Granted,
                    prompt_id: None,
                    reason: "capability does not require dynamic prompt".into(),
                };
            }

            // OS user-mediated file picker selection satisfies single-selection consent without double-prompting.
            if capability_id == "file.picker"
                && user_picked_path.is_some()
                && existing
                    .as_ref()
                    .is_none_or(|grant| grant.state == PermissionState::NotRequested)
            {
                return PermissionDecision {
                    capability_id: capability_id.to_string(),
                    allowed: true,
                    state: PermissionState::Granted,
                    prompt_id: None,
                    reason: "OS user-mediated picker selection".into(),
                };
            }

            match existing {
                Some(grant) if grant.state == PermissionState::Granted => {
                    match &grant.scope {
                        GrantScope::HostLocked { hosts } => {
                            if let Some(host) = requested_host {
                                if hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
                                    (
                                        PermissionDecision {
                                            capability_id: capability_id.to_string(),
                                            allowed: true,
                                            state: PermissionState::Granted,
                                            prompt_id: None,
                                            reason: format!(
                                                "host '{host}' permitted by host-locked grant"
                                            ),
                                        },
                                        seq,
                                    )
                                } else {
                                    (
                                        PermissionDecision {
                                            capability_id: capability_id.to_string(),
                                            allowed: false,
                                            state: PermissionState::Denied,
                                            prompt_id: None,
                                            reason: format!(
                                                "host '{host}' outside granted scope {:?}",
                                                hosts
                                            ),
                                        },
                                        seq,
                                    )
                                }
                            } else {
                                (
                                    PermissionDecision {
                                        capability_id: capability_id.to_string(),
                                        allowed: false,
                                        state: PermissionState::Denied,
                                        prompt_id: None,
                                        reason: "missing target host for host-locked capability"
                                            .into(),
                                    },
                                    seq,
                                )
                            }
                        }
                        GrantScope::AllowOnce => {
                            // Consume AllowOnce immediately
                            g.session_grants.remove(capability_id);
                            (
                                PermissionDecision {
                                    capability_id: capability_id.to_string(),
                                    allowed: true,
                                    state: PermissionState::Granted,
                                    prompt_id: None,
                                    reason: "one-time grant consumed".into(),
                                },
                                seq,
                            )
                        }
                        _ => (
                            PermissionDecision {
                                capability_id: capability_id.to_string(),
                                allowed: true,
                                state: PermissionState::Granted,
                                prompt_id: None,
                                reason: "granted".into(),
                            },
                            seq,
                        ),
                    }
                }
                Some(grant)
                    if matches!(
                        grant.state,
                        PermissionState::Denied | PermissionState::Revoked
                    ) =>
                {
                    (
                        PermissionDecision {
                            capability_id: capability_id.to_string(),
                            allowed: false,
                            state: grant.state,
                            prompt_id: None,
                            reason: format!("capability previously {:?}", grant.state),
                        },
                        seq,
                    )
                }
                _ => {
                    let prompt_id = if enqueue_prompt {
                        let pid = format!("prompt-{}", Uuid::new_v4());
                        g.pending_prompts.push_back(PendingPrompt {
                            prompt_id: pid.clone(),
                            capability_id: capability_id.to_string(),
                            scope_summary: requested_host
                                .map(|h| format!("host:{h}"))
                                .unwrap_or_else(|| "capability".into()),
                            generation_id: ctx.generation_id.clone(),
                            requested_utc: Utc::now().to_rfc3339(),
                        });
                        Some(pid)
                    } else {
                        None
                    };
                    (
                        PermissionDecision {
                            capability_id: capability_id.to_string(),
                            allowed: false,
                            state: PermissionState::PromptRequired,
                            prompt_id,
                            reason: "default-deny: dynamic user/policy authorization required"
                                .into(),
                        },
                        seq,
                    )
                }
            }
        };

        self.emit_audit(
            ctx,
            capability_id,
            if decision.allowed { "allow" } else { "deny" },
            decision.state,
            requested_host,
            &decision.reason,
            seq,
        );
        decision
    }

    // The installer holds the profile and authority leases. This is a new
    // declaration interval, not a user revocation of a running capability.
    pub(crate) fn reset_installation_decisions(
        &self,
        ctx: &ExecutionContext,
        capabilities: &[String],
    ) -> Result<(), PermissionError> {
        let mut g = self.inner.lock();
        if g.active_handles
            .values()
            .any(|handle| handle.active && capabilities.contains(&handle.capability_id))
            || g.session_grants.keys().any(|id| capabilities.contains(id))
        {
            return Err(PermissionError::RequestRejected);
        }
        let previous = g.grants.clone();
        for id in capabilities {
            if g.grants.contains_key(id) {
                g.grants.insert(
                    id.clone(),
                    StoredGrant {
                        capability_id: id.clone(),
                        state: PermissionState::Denied,
                        scope: GrantScope::Session,
                        updated_utc: Utc::now().to_rfc3339(),
                    },
                );
            }
        }
        if let Err(error) = Self::persist_grants(&g, false) {
            g.grants = previous;
            return Err(error);
        }
        let mut events = Vec::new();
        for id in capabilities {
            g.audit_seq += 1;
            events.push((id, g.audit_seq));
        }
        drop(g);
        for (id, seq) in events {
            self.emit_audit(
                ctx,
                id,
                "deny",
                PermissionState::Denied,
                Some("new declaration interval"),
                "upgrade requires fresh consent",
                seq,
            );
        }
        Ok(())
    }

    pub fn pending_prompts(&self) -> Vec<PendingPrompt> {
        self.inner.lock().pending_prompts.iter().cloned().collect()
    }

    pub fn grant(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
        scope: GrantScope,
    ) -> Result<(), PermissionError> {
        self.grant_locked(self.inner.lock(), ctx, capability_id, scope)
    }

    fn grant_locked(
        &self,
        guard: parking_lot::MutexGuard<'_, EngineInner>,
        ctx: &ExecutionContext,
        capability_id: &str,
        scope: GrantScope,
    ) -> Result<(), PermissionError> {
        let (seq, wake) = {
            let mut g = guard;
            g.require_supported(capability_id)?;
            g.pending_prompts
                .retain(|p| p.capability_id != capability_id);
            let stored = StoredGrant {
                capability_id: capability_id.to_string(),
                state: PermissionState::Granted,
                scope: scope.clone(),
                updated_utc: Utc::now().to_rfc3339(),
            };
            match scope {
                GrantScope::AllowOnce | GrantScope::Session => {
                    g.session_grants.insert(capability_id.to_string(), stored);
                }
                GrantScope::Persistent
                | GrantScope::HostLocked { .. }
                | GrantScope::UserPickedPath { .. } => {
                    let previous = g.grants.insert(capability_id.to_string(), stored);
                    if let Err(e) = Self::persist_grants(&g, false) {
                        g.grants.remove(capability_id);
                        if let Some(old) = previous {
                            g.grants.insert(capability_id.to_string(), old);
                        }
                        return Err(e);
                    }
                    g.session_grants.remove(capability_id);
                }
            }
            // A replacement grant can narrow scope while an old hop is in flight.
            g.requests.retain(|_, (cap, _, _)| cap != capability_id);
            g.audit_seq += 1;
            g.last_grant_seq = g.audit_seq;
            (g.audit_seq, g.change_waker.as_ref().and_then(std::sync::Weak::upgrade))
        };
        if let Some(wake) = wake {
            wake(capability_id);
        }
        self.emit_audit(
            ctx,
            capability_id,
            "allow",
            PermissionState::Granted,
            Some("granted"),
            "explicit grant recorded",
            seq,
        );
        Ok(())
    }

    /// Resolves a pending asynchronous authorization prompt for the current generation.
    /// Only same-generation prompts can be decided, and a matching request is
    /// consumed even if later persistence fails.
    /// A mismatched prompt ID or generation leaves the queue unchanged. A matching
    /// decision consumes that request and can invalidate other pending requests for
    /// the same capability.
    ///
    /// # Errors
    /// Returns [`PermissionError::PromptNotFound`] for a non-matching prompt, an error
    /// for an unknown or unsupported capability, and an error when authorization
    /// persistence fails.
    pub fn resolve_prompt(
        &self,
        ctx: &ExecutionContext,
        prompt_id: &str,
        approve: bool,
        scope: GrantScope,
    ) -> Result<(), PermissionError> {
        let mut guard = self.inner.lock();
        let prompt = {
            let Some(pos) = guard
                .pending_prompts
                .iter()
                .position(|p| p.prompt_id == prompt_id && p.generation_id == ctx.generation_id)
            else {
                return Err(PermissionError::PromptNotFound {
                    prompt_id: prompt_id.to_string(),
                });
            };
            let Some(prompt) = guard.pending_prompts.remove(pos) else {
                return Err(PermissionError::PromptNotFound {
                    prompt_id: prompt_id.to_string(),
                });
            };
            prompt
        };
        let cap_id = prompt.capability_id;
        if approve {
            self.grant_locked(guard, ctx, &cap_id, scope)
        } else {
            self.deny_locked(
                guard,
                ctx,
                &cap_id,
                false,
                "user denied async authorization prompt",
            )
        }
    }

    /// Revokes (or OS-sync revokes) a capability and terminates all bound active handles immediately.
    pub fn deny_or_revoke(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
        os_revoke: bool,
        reason: &str,
    ) -> Result<(), PermissionError> {
        self.deny_locked(self.inner.lock(), ctx, capability_id, os_revoke, reason)
    }

    fn deny_locked(
        &self,
        guard: parking_lot::MutexGuard<'_, EngineInner>,
        ctx: &ExecutionContext,
        capability_id: &str,
        os_revoke: bool,
        reason: &str,
    ) -> Result<(), PermissionError> {
        let next_state = if os_revoke {
            PermissionState::Revoked
        } else {
            PermissionState::Denied
        };
        self.withdraw_locked(guard, ctx, capability_id, (next_state, GrantScope::Session), reason)
    }

    // Narrowing the allowed hosts is also a withdrawal. Retire all handles
    // issued under the old scope before publishing its replacement.
    fn withdraw_locked(
        &self,
        guard: parking_lot::MutexGuard<'_, EngineInner>,
        ctx: &ExecutionContext,
        capability_id: &str,
        (next_state, scope): (PermissionState, GrantScope),
        reason: &str,
    ) -> Result<(), PermissionError> {
        let (terminated_handles, cancels, persist_res, seq, wake) = {
            let mut g = guard;
            g.session_grants.remove(capability_id);
            g.pending_prompts
                .retain(|p| p.capability_id != capability_id);
            let stored = StoredGrant {
                capability_id: capability_id.to_string(),
                state: next_state,
                scope,
                updated_utc: Utc::now().to_rfc3339(),
            };
            g.grants.insert(capability_id.to_string(), stored);

            let mut dropped = Vec::new();
            let mut cancels = Vec::new();
            for handle in g.active_handles.values_mut() {
                if handle.capability_id == capability_id && handle.active {
                    handle.active = false;
                    dropped.push(handle.handle_id.clone());
                }
            }
            for id in &dropped {
                if let Some(cancel) = g.handle_cancellations.remove(id) {
                    cancels.push(cancel);
                }
            }
            g.requests.retain(|_, (cap, _, _)| cap != capability_id);
            let persist_res = Self::persist_grants(&g, true);
            g.audit_seq += 1;
            g.last_grant_seq = g.audit_seq;
            (dropped, cancels, persist_res, g.audit_seq, g.change_waker.as_ref().and_then(std::sync::Weak::upgrade))
        };
        for cancel in cancels {
            cancel();
        }
        if let Some(wake) = wake {
            wake(capability_id);
        }
        persist_res?;
        self.emit_audit(
            ctx,
            capability_id,
            "deny",
            next_state,
            Some(&format!("terminated_handles={}", terminated_handles.len())),
            reason,
            seq,
        );
        Ok(())
    }

    /// Register before evaluating a grant. Revocation between admission
    /// and the first poll therefore also cancels the request (#52).
    pub(crate) fn begin_request(
        &self, capability: &str, generation: &str,
    ) -> Result<(Uuid, tokio::sync::oneshot::Receiver<()>), PermissionError> {
        let mut g = self.inner.lock();
        if g.lifecycle_phase != AppLifecyclePhase::Active || g.requests.len() >= 32 {
            return Err(PermissionError::RequestRejected);
        }
        let id = Uuid::new_v4();
        let (tx, rx) = tokio::sync::oneshot::channel();
        g.requests.insert(id, (capability.into(), generation.into(), tx));
        Ok((id, rx))
    }

    /// Cancel just one request owned by the given capability and generation.
    pub(crate) fn cancel_request(&self, capability: &str, generation: &str, id: Uuid) -> bool {
        let mut inner = self.inner.lock();
        let owns_request = inner
            .requests
            .get(&id)
            .is_some_and(|(owner, epoch, _)| owner == capability && epoch == generation);
        owns_request && inner.requests.remove(&id).is_some()
    }

    /// Serialize completion against cancellation and withdrawal. A late result cannot win.
    pub(crate) fn finish_request(&self, id: Uuid) -> bool {
        self.inner.lock().requests.remove(&id).is_some()
    }

    pub fn register_handle(
        &self,
        capability_id: &str,
        generation_id: &str,
        kind: &str,
    ) -> Result<String, PermissionError> {
        let mut g = self.inner.lock();
        if g.lifecycle_phase != AppLifecyclePhase::Active {
            return Err(PermissionError::HandleLifecycle {
                capability_id: capability_id.to_string(),
                phase: g.lifecycle_phase,
            });
        }
        g.require_supported(capability_id)?;
        let id = format!("cap-h-{}", Uuid::new_v4());
        g.active_handles.insert(
            id.clone(),
            ResourceHandleEntry {
                handle_id: id.clone(),
                capability_id: capability_id.to_string(),
                generation_id: generation_id.to_string(),
                kind: kind.to_string(),
                active: true,
            },
        );
        Ok(id)
    }

    /// Atomically bind a native transport cancellation to an already approved exact host scope.
    /// The caller evaluates the grant for audit first; this repeats the scoped check under the
    /// handle-registration lock so a concurrent revocation cannot admit a new transport.
    pub fn register_host_locked_handle(
        &self,
        capability_id: &str,
        generation_id: &str,
        endpoint: &str,
        kind: &str,
        cancel: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<String, PermissionError> {
        self.register_native_handle(capability_id, generation_id, kind, cancel, |scope| {
            matches!(scope, GrantScope::HostLocked { hosts } if hosts.iter().any(|h|h.eq_ignore_ascii_case(endpoint)))
        })
    }

    /// Atomically admit an App-private native resource under an existing session
    /// grant. Does not accept a host/path-locked or AllowOnce grant.
    pub fn register_session_handle(
        &self,
        capability_id: &str,
        generation_id: &str,
        kind: &str,
        cancel: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<String, PermissionError> {
        self.register_native_handle(capability_id, generation_id, kind, cancel, |scope| {
            matches!(scope, GrantScope::Session)
        })
    }

    fn register_native_handle(
        &self,
        capability_id: &str,
        generation_id: &str,
        kind: &str,
        cancel: Arc<dyn Fn() + Send + Sync>,
        matches_scope: impl FnOnce(&GrantScope) -> bool,
    ) -> Result<String, PermissionError> {
        let mut g = self.inner.lock();
        if g.lifecycle_phase != AppLifecyclePhase::Active {
            return Err(PermissionError::InactiveApplication);
        }
        g.require_supported(capability_id)?;
        let grant = g
            .session_grants
            .get(capability_id)
            .or_else(|| g.grants.get(capability_id));
        if !grant.is_some_and(|grant| {
            grant.state == PermissionState::Granted && matches_scope(&grant.scope)
        }) {
            return Err(PermissionError::ScopeNotGranted);
        }
        let id = format!("cap-h-{}", Uuid::new_v4());
        g.active_handles.insert(
            id.clone(),
            ResourceHandleEntry {
                handle_id: id.clone(),
                capability_id: capability_id.into(),
                generation_id: generation_id.into(),
                kind: kind.into(),
                active: true,
            },
        );
        g.handle_cancellations.insert(id.clone(), cancel);
        Ok(id)
    }

    pub fn release_generation_handle(&self, id: &str, generation: &str) -> bool {
        let mut g = self.inner.lock();
        if !g
            .active_handles
            .get(id)
            .is_some_and(|h| h.generation_id == generation)
        {
            return false;
        }
        g.active_handles.remove(id);
        g.handle_cancellations.remove(id);
        true
    }

    pub fn generation_handle_count(&self, generation: &str) -> usize {
        self.inner
            .lock()
            .active_handles
            .values()
            .filter(|h| h.generation_id == generation)
            .count()
    }

    pub(crate) fn forget_handle(&self, handle_id: &str) {
        let mut g = self.inner.lock();
        g.active_handles.remove(handle_id);
        g.handle_cancellations.remove(handle_id);
    }

    pub fn is_handle_active(&self, handle_id: &str) -> bool {
        self.inner
            .lock()
            .active_handles
            .get(handle_id)
            .is_some_and(|h| h.active)
    }

    /// Unified `AppLifecyclePhase` transition: leaving `Active` pauses/terminates active
    /// media, audio, BT, location, and sensor handles so OS sessions never leak.
    pub fn set_lifecycle_phase(&self, phase: AppLifecyclePhase) -> usize {
        let (deactivated, callbacks) = {
            let mut g = self.inner.lock();
            g.lifecycle_phase = phase;
            if phase != AppLifecyclePhase::Active {
                let mut deactivated = g.requests.len();
                g.requests.clear();
                for h in g.active_handles.values_mut() {
                    if h.active {
                        h.active = false;
                        deactivated += 1;
                    }
                }
                let callbacks = std::mem::take(&mut g.handle_cancellations);
                (deactivated, callbacks.into_values().collect::<Vec<_>>())
            } else {
                (0, Vec::new())
            }
        };
        for cancel in callbacks {
            cancel();
        }
        deactivated
    }

    /// Drops all resource handles bound to an ended `App Generation` (on hot reload/restart).
    pub fn teardown_generation(&self, generation_id: &str) -> usize {
        let (removed, cancels) = {
            let mut g = self.inner.lock();
            let before = g.active_handles.len() + g.requests.len();
            let ids: Vec<_> = g
                .active_handles
                .values()
                .filter(|h| h.generation_id == generation_id)
                .map(|h| h.handle_id.clone())
                .collect();
            let mut cancels = Vec::new();
            for id in ids {
                if let Some(cancel) = g.handle_cancellations.remove(&id) {
                    cancels.push(cancel);
                }
            }
            g.requests
                .retain(|_, (_, generation, _)| generation != generation_id);
            g.active_handles
                .retain(|_, h| h.generation_id != generation_id);
            g.pending_prompts
                .retain(|p| p.generation_id != generation_id);
            (before - g.active_handles.len() - g.requests.len(), cancels)
        };
        for cancel in cancels {
            cancel();
        }
        removed
    }

    /// Synchronizes an OS/browser authorization observation from `OsPermissionProvider`
    /// into the single authoritative `DynamicPermissionEngine`.
    pub fn sync_os_observation(
        &self,
        ctx: &ExecutionContext,
        obs: &cavetto_platform_core::OsAuthorizationObservation,
    ) -> Result<(), PermissionError> {
        use cavetto_platform_core::AuthorizationState;
        match obs.os_state {
            AuthorizationState::Revoked => self.deny_or_revoke(
                ctx,
                &obs.capability_id,
                true,
                "OS permission revoked via OsPermissionProvider",
            ),
            AuthorizationState::Denied | AuthorizationState::Restricted => self.deny_or_revoke(
                ctx,
                &obs.capability_id,
                false,
                "OS/policy authorization denied or restricted",
            ),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_errors_keep_readable_messages() {
        assert_eq!(
            PermissionError::UnknownCapability {
                capability_id: "media.camera".into()
            }
            .to_string(),
            "unknown capability 'media.camera'"
        );
        assert_eq!(
            PermissionError::HandleLifecycle {
                capability_id: "clipboard".into(),
                phase: AppLifecyclePhase::Suspended,
            }
            .to_string(),
            "cannot open capability handle 'clipboard' while lifecycle phase is Suspended"
        );
        assert_eq!(PermissionState::PromptRequired.as_wire_str(), "prompt_required");
    }
}
