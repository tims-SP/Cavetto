//! Session-bound consent for one installed application's manual feed refreshes.

use super::{AppGateway, State};
use crate::{network::HttpScope, CAP_NET_HTTP};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use url::Url;
use uuid::Uuid;

const MAX_SOURCES: usize = 32;
const MAX_JS_REVISION: u64 = (1 << 53) - 1;
const REVIEW_LIFETIME: Duration = Duration::from_secs(120);
const REFRESH_LIFETIME: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct SourceConsents(BTreeMap<String, Source>);

struct Source {
    url: Url,
    host: String,
    review: Option<Ticket>,
    allowed: bool,
    refresh: Option<Ticket>,
    revision: Option<u64>,
}

struct Ticket {
    id: Uuid,
    expires: Instant,
}

impl Ticket {
    fn new(lifetime: Duration) -> Self {
        Self {
            id: Uuid::new_v4(),
            expires: Instant::now() + lifetime,
        }
    }

    fn live(&self) -> bool {
        Instant::now() < self.expires
    }
}

impl Source {
    fn revoke(&mut self) {
        self.allowed = false;
        self.review = None;
        self.refresh = None;
    }

    fn refresh(&mut self, request_id: Uuid) -> Result<&mut Ticket, String> {
        self.refresh
            .as_mut()
            .filter(|refresh| refresh.id == request_id && refresh.live())
            .ok_or_else(|| "source refresh expired or unavailable".into())
    }
}

impl SourceConsents {
    pub(super) fn revoke_all(&mut self) {
        for source in self.0.values_mut() {
            source.revoke();
        }
    }

    fn get_mut(&mut self, source_id: &str) -> Result<&mut Source, String> {
        self.0
            .get_mut(source_id)
            .ok_or_else(|| "source consent unavailable".into())
    }
}

impl State {
    fn source_consents(&mut self) -> Result<&mut SourceConsents, String> {
        self.source_consents.as_mut().ok_or_else(|| {
            "source consent requires an installed application declaring network.http".into()
        })
    }
}

impl AppGateway {
    /// Start a short-lived, one-use review of the exact HTTPS source selected
    /// by the host. Only a separate trusted user confirmation may approve it.
    pub fn review_source_http(
        &self,
        generation: &str,
        source_id: &str,
        url: &str,
    ) -> Result<Uuid, String> {
        if source_id.is_empty() {
            return Err("invalid source identity".into());
        }
        let parsed = Url::parse(url).map_err(|_| "invalid feed URL")?;
        if parsed.scheme() != "https"
            || parsed.fragment().is_some()
            || url.contains('\\')
            || url.bytes().any(|byte| byte <= 32 || byte == 127)
        {
            return Err("expected an HTTPS feed URL without a fragment".into());
        }
        let prefix = url.split_once('?').map_or(url, |(prefix, _)| prefix);
        let scope = HttpScope::new("GET", prefix)?;
        let mut state = self.admitted(generation, CAP_NET_HTTP)?;
        let sources = &mut state.source_consents()?.0;
        if !sources.contains_key(source_id) && sources.len() >= MAX_SOURCES {
            sources.retain(|_, source| {
                source.allowed || source.review.as_ref().is_some_and(Ticket::live)
            });
            if sources.len() >= MAX_SOURCES {
                return Err("source consent limit reached".into());
            }
        }
        let source = sources.entry(source_id.into()).or_insert_with(|| Source {
            url: parsed.clone(),
            host: scope.host().into(),
            review: None,
            allowed: false,
            refresh: None,
            revision: None,
        });
        if source.url != parsed || source.allowed {
            return Err("source already bound to a different URL or approved".into());
        }
        let review = Ticket::new(REVIEW_LIFETIME);
        let id = review.id;
        source.review = Some(review);
        Ok(id)
    }

    /// Confirm the displayed review. This grants only source consent and never
    /// adds a host to the installation's existing network permission.
    pub fn confirm_source_http(
        &self,
        generation: &str,
        source_id: &str,
        review_id: Uuid,
    ) -> Result<(), String> {
        let mut state = self.admitted(generation, CAP_NET_HTTP)?;
        let source = state.source_consents()?.get_mut(source_id)?;
        if !source
            .review
            .as_ref()
            .is_some_and(|review| review.id == review_id && review.live())
        {
            return Err("source review expired or unavailable".into());
        }
        source.review = None;
        source.allowed = true;
        Ok(())
    }

    /// Withdraw one source's approval, review and active refresh. Saved feed
    /// data and other sources' decisions are outside this operation.
    pub fn revoke_source_http(&self, generation: &str, source_id: &str) -> Result<(), String> {
        self.active(generation)?
            .source_consents()?
            .get_mut(source_id)?
            .revoke();
        Ok(())
    }

    /// Register a manual refresh. The host supplies the saved content revision
    /// for this source when starting a new generation.
    pub fn begin_source_http_refresh(
        &self,
        generation: &str,
        source_id: &str,
        previous_revision: Option<u64>,
    ) -> Result<Uuid, String> {
        let mut state = self.admitted(generation, CAP_NET_HTTP)?;
        let source = state.source_consents()?.get_mut(source_id)?;
        if !source.allowed {
            return Err("source consent required".into());
        }
        self.check_source_host(source)?;
        if previous_revision.is_some_and(|revision| revision >= MAX_JS_REVISION)
            || (source.revision.is_some() && source.revision != previous_revision)
        {
            return Err("source content revision unavailable or stale".into());
        }
        if source.refresh.as_ref().is_some_and(Ticket::live) {
            return Err("source refresh already in progress".into());
        }
        let ticket = Ticket::new(REFRESH_LIFETIME);
        let request_id = ticket.id;
        source.revision = previous_revision;
        source.refresh = Some(ticket);
        Ok(request_id)
    }

    /// Retire exactly the displayed request. A later response cannot commit.
    pub fn cancel_source_http_refresh(
        &self,
        generation: &str,
        source_id: &str,
        request_id: Uuid,
    ) -> Result<(), String> {
        let mut state = self.active(generation)?;
        let source = state.source_consents()?.get_mut(source_id)?;
        source.refresh(request_id)?;
        source.refresh = None;
        Ok(())
    }

    fn check_source_host(&self, source: &Source) -> Result<(), String> {
        self.permissions
            .evaluate(&self.ctx, CAP_NET_HTTP, Some(&source.host), None, false)
            .allowed
            .then_some(())
            .ok_or_else(|| "network permission denied for this source host".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GrantScope;

    const HOST: &str = "feeds.example.org";
    const A: &str = "https://feeds.example.org/alpha.xml?edition=one";
    const B: &str = "https://feeds.example.org/beta.xml";

    fn installed(root: &std::path::Path) -> AppGateway {
        AppGateway::open_declared(root, "installed", "g", &[CAP_NET_HTTP.into()]).unwrap()
    }

    fn grant_host(gateway: &AppGateway) {
        gateway
            .grant(
                "g",
                CAP_NET_HTTP,
                GrantScope::HostLocked {
                    hosts: vec![HOST.into()],
                },
            )
            .unwrap();
    }

    #[test]
    fn reviews_and_refresh_admission_are_bound_to_one_source() {
        let root = tempfile::tempdir().unwrap();
        let gateway = installed(root.path());
        grant_host(&gateway);
        assert!(gateway.begin_source_http_refresh("g", "a", None).is_err());
        let review_a = gateway.review_source_http("g", "a", A).unwrap();
        let review_b = gateway.review_source_http("g", "b", B).unwrap();
        assert!(gateway.confirm_source_http("g", "b", review_a).is_err());
        gateway.confirm_source_http("g", "a", review_a).unwrap();
        assert!(gateway.confirm_source_http("g", "a", review_a).is_err());
        assert!(gateway.begin_source_http_refresh("g", "b", None).is_err());
        gateway.confirm_source_http("g", "b", review_b).unwrap();
        let request_a = gateway
            .begin_source_http_refresh("g", "a", Some(3))
            .unwrap();
        let request_b = gateway
            .begin_source_http_refresh("g", "b", Some(4))
            .unwrap();
        assert!(gateway
            .cancel_source_http_refresh("g", "b", request_a)
            .is_err());
        gateway.revoke_source_http("g", "a").unwrap();
        assert!(gateway
            .cancel_source_http_refresh("g", "a", request_a)
            .is_err());
        assert!(gateway
            .begin_source_http_refresh("g", "a", Some(3))
            .is_err());
        gateway
            .cancel_source_http_refresh("g", "b", request_b)
            .unwrap();
        assert!(gateway
            .begin_source_http_refresh("g", "b", Some(3))
            .is_err());
        assert!(gateway.begin_source_http_refresh("g", "b", Some(4)).is_ok());
    }

    #[test]
    fn expired_review_and_unavailable_base_authority_cannot_start_refresh() {
        let root = tempfile::tempdir().unwrap();
        let gateway = installed(&root.path().join("app"));
        let undeclared = AppGateway::open(&root.path().join("undeclared"), "g").unwrap();
        assert!(undeclared.review_source_http("g", "a", A).is_err());
        let review = gateway.review_source_http("g", "a", A).unwrap();
        assert!(gateway.confirm_source_http("old", "a", review).is_err());
        gateway
            .state
            .lock()
            .source_consents()
            .unwrap()
            .get_mut("a")
            .unwrap()
            .review
            .as_mut()
            .unwrap()
            .expires = Instant::now();
        assert!(gateway.confirm_source_http("g", "a", review).is_err());
        let fresh = gateway.review_source_http("g", "a", A).unwrap();
        gateway.confirm_source_http("g", "a", fresh).unwrap();
        assert!(gateway.begin_source_http_refresh("g", "a", None).is_err());
        grant_host(&gateway);
        assert!(gateway.begin_source_http_refresh("g", "a", None).is_ok());
        gateway.revoke("g", CAP_NET_HTTP).unwrap();
        grant_host(&gateway);
        assert!(gateway.begin_source_http_refresh("g", "a", None).is_err());
    }
}
