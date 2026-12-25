//! Update a single reviewed host in the existing installation grant.
//! The host list stays private to the permission engine.
use super::{
    AppLifecyclePhase, DynamicPermissionEngine, EngineInner, ExecutionContext, GrantScope,
    PermissionError, PermissionState,
};
use crate::CAP_NET_HTTP;

#[derive(PartialEq, Eq)]
pub(crate) struct Decision {
    revision: u64,
    hosts: Vec<String>,
}

impl Decision {
    pub(crate) fn permits(&self, host: &str) -> bool {
        self.hosts.iter().any(|h| h.eq_ignore_ascii_case(host))
    }
}

impl EngineInner {
    fn site_decision(&self) -> Result<Decision, PermissionError> {
        self.require_supported(CAP_NET_HTTP)?;
        if self.lifecycle_phase != AppLifecyclePhase::Active
            || self.session_grants.contains_key(CAP_NET_HTTP)
        {
            return Err(PermissionError::RequestRejected);
        }
        let hosts = match self.grants.get(CAP_NET_HTTP) {
            Some(grant) if grant.state == PermissionState::Granted => {
                let GrantScope::HostLocked { hosts } = &grant.scope else {
                    return Err(PermissionError::RequestRejected);
                };
                hosts.clone()
            }
            _ => Vec::new(),
        };
        Ok(Decision {
            revision: self.last_grant_seq,
            hosts,
        })
    }
}

impl DynamicPermissionEngine {
    pub(crate) fn review_sites(&self) -> Result<Decision, PermissionError> {
        self.inner.lock().site_decision()
    }

    pub(crate) fn change_site(
        &self,
        ctx: &ExecutionContext,
        expected: Decision,
        host: String,
        allow: bool,
    ) -> Result<(), PermissionError> {
        let guard = self.inner.lock();
        if guard.site_decision()? != expected || expected.permits(&host) == allow {
            return Err(PermissionError::RequestRejected);
        }
        let mut hosts = expected.hosts;
        if allow {
            hosts.push(host);
            return self.grant_locked(guard, ctx, CAP_NET_HTTP, GrantScope::HostLocked { hosts });
        }
        hosts.retain(|h| !h.eq_ignore_ascii_case(&host));
        let next = if hosts.is_empty() {
            (PermissionState::Denied, GrantScope::Session)
        } else {
            (PermissionState::Granted, GrantScope::HostLocked { hosts })
        };
        self.withdraw_locked(guard, ctx, CAP_NET_HTTP, next, "reviewed host removed")
    }
}
