//! Session-bound consent for one installed application's manual feed refreshes.

use super::{AppGateway, State};
use crate::{network::HttpScope, HttpRequestSpec, HttpResponseData, CAP_NET_HTTP};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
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
    refresh: Option<Refresh>,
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

struct Refresh {
    ticket: Ticket,
    phase: RefreshPhase,
}

#[derive(PartialEq, Eq)]
enum RefreshPhase {
    Pending,
    Fetching(Uuid),
    Ready,
}

impl Source {
    fn revoke(&mut self) -> Option<Uuid> {
        self.allowed = false;
        self.review = None;
        self.retire_refresh()
    }

    fn retire_refresh(&mut self) -> Option<Uuid> {
        match self.refresh.take()?.phase {
            RefreshPhase::Fetching(transport_id) => Some(transport_id),
            _ => None,
        }
    }

    fn refresh(&mut self, request_id: Uuid) -> Result<&mut Refresh, String> {
        self.refresh
            .as_mut()
            .filter(|refresh| refresh.ticket.id == request_id && refresh.ticket.live())
            .ok_or_else(|| "source refresh expired or unavailable".into())
    }
}

impl SourceConsents {
    pub(super) fn revoke_all(&mut self) {
        for source in self.0.values_mut() {
            // The capability-wide revocation already stopped its requests.
            let _ = source.revoke();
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
        let mut state = self.active(generation)?;
        let source = state.source_consents()?.get_mut(source_id)?;
        self.cancel_source_transport(source.revoke());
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
        if source
            .refresh
            .as_ref()
            .is_some_and(|refresh| refresh.ticket.live())
        {
            return Err("source refresh already in progress".into());
        }
        let ticket = Ticket::new(REFRESH_LIFETIME);
        let request_id = ticket.id;
        self.cancel_source_transport(source.retire_refresh());
        source.revision = previous_revision;
        source.refresh = Some(Refresh {
            ticket,
            phase: RefreshPhase::Pending,
        });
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
        self.cancel_source_transport(source.retire_refresh());
        Ok(())
    }

    fn cancel_source_transport(&self, transport_id: Option<Uuid>) {
        if let Some(id) = transport_id {
            self.permissions.finish_request(id);
        }
    }

    /// Issue one GET to the reviewed URL using the existing network policy.
    /// Redirects to a different URL require a separate review.
    pub fn request_source_http(
        &self,
        generation: &str,
        source_id: &str,
        request_id: Uuid,
    ) -> Result<HttpResponseData, String> {
        self.request_source_http_with(generation, source_id, request_id, |spec, cancelled| {
            self.network.request(&self.ctx, spec, cancelled)
        })
    }

    fn request_source_http_with(
        &self,
        generation: &str,
        source_id: &str,
        request_id: Uuid,
        send: impl FnOnce(HttpRequestSpec, oneshot::Receiver<()>) -> Result<HttpResponseData, String>,
    ) -> Result<HttpResponseData, String> {
        let mut state = self.admitted(generation, CAP_NET_HTTP)?;
        let source = state.source_consents()?.get_mut(source_id)?;
        self.check_source_host(source)?;
        let refresh = source.refresh(request_id)?;
        if refresh.phase != RefreshPhase::Pending {
            return Err("source refresh already started".into());
        }
        let timeout_ms = refresh
            .ticket
            .expires
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(10_000) as u64;
        let (transport_id, cancelled) = self
            .permissions
            .begin_request(CAP_NET_HTTP, generation)
            .map_err(|error| error.to_string())?;
        refresh.phase = RefreshPhase::Fetching(transport_id);
        let spec = HttpRequestSpec {
            method: "GET".into(),
            url: source.url.as_str().into(),
            headers: Vec::new(),
            body: None,
            timeout_ms,
            max_bytes: 2 * 1024 * 1024,
            max_redirects: 0,
        };
        drop(state);
        let result = self
            .network
            .finish_registered_request(transport_id, send(spec, cancelled));
        let mut state = self.admitted(generation, CAP_NET_HTTP)?;
        let source = state.source_consents()?.get_mut(source_id)?;
        source.refresh(request_id)?;
        let response = result.and_then(|response| {
            self.check_source_host(source)?;
            if !(200..300).contains(&response.status) || response.truncated {
                return Err("feed response unsuccessful or incomplete".into());
            }
            Ok(response)
        });
        if response.is_ok() {
            source.refresh(request_id)?.phase = RefreshPhase::Ready;
        } else {
            source.refresh = None;
        }
        response
    }

    /// Publish the verified response at most once, while serialized with
    /// cancellation and withdrawal. The trusted callback must publish
    /// atomically and may not reenter the gateway. Failure retires the request.
    pub fn commit_source_http_refresh<T>(
        &self,
        generation: &str,
        source_id: &str,
        request_id: Uuid,
        revision: u64,
        publish: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let mut state = self.admitted(generation, CAP_NET_HTTP)?;
        let source = state.source_consents()?.get_mut(source_id)?;
        self.check_source_host(source)?;
        if source.refresh(request_id)?.phase != RefreshPhase::Ready {
            return Err("source refresh has no response to commit".into());
        }
        if revision > MAX_JS_REVISION
            || source.revision.is_some_and(|previous| revision <= previous)
        {
            return Err("source content revision did not advance".into());
        }
        source.refresh = None;
        let result = publish()?;
        source.revision = Some(revision);
        Ok(result)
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
    fn response() -> HttpResponseData {
        HttpResponseData {
            status: 200,
            final_url_redacted: String::new(),
            body: "isolated fixture".into(),
            bytes_read: 16,
            truncated: false,
        }
    }

    fn allow(gateway: &AppGateway, source: &str, url: &str) {
        let review = gateway.review_source_http("g", source, url).unwrap();
        gateway.confirm_source_http("g", source, review).unwrap();
    }

    fn live(cancelled: &mut oneshot::Receiver<()>) {
        assert_eq!(
            cancelled.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
    }

    fn stopped(cancelled: &mut oneshot::Receiver<()>) {
        assert_eq!(
            cancelled.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        );
    }

    fn unexpected_publish() -> Result<(), String> {
        panic!("unavailable response must not publish")
    }

    #[test]
    fn withdrawing_a_cancels_only_its_transport_and_cannot_resurrect_its_result() {
        let root = tempfile::tempdir().unwrap();
        let gateway = installed(root.path());
        grant_host(&gateway);
        allow(&gateway, "a", A);
        allow(&gateway, "b", B);
        let a = gateway
            .begin_source_http_refresh("g", "a", Some(2))
            .unwrap();
        let b = gateway
            .begin_source_http_refresh("g", "b", Some(11))
            .unwrap();
        gateway
            .request_source_http_with("g", "b", b, |spec, mut b_cancelled| {
                assert_eq!(spec.url, B);
                live(&mut b_cancelled);
                let result =
                    gateway.request_source_http_with("g", "a", a, |spec, mut a_cancelled| {
                        assert_eq!(spec.url, A);
                        assert_eq!(spec.method, "GET");
                        assert_eq!(spec.max_redirects, 0);
                        assert!(spec.headers.is_empty() && spec.body.is_none());
                        live(&mut a_cancelled);
                        gateway.revoke_source_http("g", "a").unwrap();
                        stopped(&mut a_cancelled);
                        live(&mut b_cancelled);
                        allow(&gateway, "a", A);
                        Ok(response())
                    });
                assert!(result.is_err());
                assert!(gateway
                    .commit_source_http_refresh("g", "a", a, 3, unexpected_publish)
                    .is_err());
                live(&mut b_cancelled);
                Ok(response())
            })
            .unwrap();
        let published = gateway.commit_source_http_refresh("g", "b", b, 12, || Ok("saved"));
        assert_eq!(published.unwrap(), "saved");
        assert!(gateway
            .commit_source_http_refresh("g", "b", b, 13, unexpected_publish)
            .is_err());
    }

    #[test]
    fn cancellation_and_generation_teardown_stop_the_registered_request() {
        let root = tempfile::tempdir().unwrap();
        let gateway = installed(root.path());
        grant_host(&gateway);
        allow(&gateway, "a", A);
        let first = gateway.begin_source_http_refresh("g", "a", None).unwrap();
        let result = gateway.request_source_http_with("g", "a", first, |_, mut cancelled| {
            live(&mut cancelled);
            gateway.cancel_source_http_refresh("g", "a", first).unwrap();
            stopped(&mut cancelled);
            Ok(response())
        });
        assert!(result.is_err());
        assert!(gateway
            .commit_source_http_refresh("g", "a", first, 1, unexpected_publish)
            .is_err());
        let second = gateway.begin_source_http_refresh("g", "a", None).unwrap();
        let result = gateway.request_source_http_with("g", "a", second, |_, mut cancelled| {
            assert!(gateway.cancel_source_http_refresh("g", "a", first).is_err());
            live(&mut cancelled);
            gateway.shutdown();
            stopped(&mut cancelled);
            Ok(response())
        });
        assert!(result.is_err());
        assert!(gateway
            .commit_source_http_refresh("g", "a", second, 1, unexpected_publish)
            .is_err());
        let reopened =
            AppGateway::open_declared(root.path(), "installed", "fresh", &[CAP_NET_HTTP.into()])
                .unwrap();
        assert!(reopened
            .commit_source_http_refresh("fresh", "a", second, 1, unexpected_publish)
            .is_err());
    }

    #[test]
    fn expired_or_failed_refresh_can_only_be_retried_by_a_new_manual_request() {
        let root = tempfile::tempdir().unwrap();
        let gateway = installed(root.path());
        grant_host(&gateway);
        allow(&gateway, "a", A);
        let first = gateway
            .begin_source_http_refresh("g", "a", Some(9))
            .unwrap();
        gateway
            .request_source_http_with("g", "a", first, |_, _| Ok(response()))
            .unwrap();
        assert!(gateway
            .commit_source_http_refresh("g", "a", first, 9, unexpected_publish)
            .is_err());
        gateway
            .state
            .lock()
            .source_consents()
            .unwrap()
            .get_mut("a")
            .unwrap()
            .refresh
            .as_mut()
            .unwrap()
            .ticket
            .expires = Instant::now();
        assert!(gateway
            .commit_source_http_refresh("g", "a", first, 10, unexpected_publish)
            .is_err());
        let failed = gateway
            .begin_source_http_refresh("g", "a", Some(9))
            .unwrap();
        let result =
            gateway.request_source_http_with("g", "a", failed, |_, _| Err("offline".into()));
        assert_eq!(result.unwrap_err(), "offline");
        assert!(gateway
            .request_source_http_with("g", "a", failed, |_, _| panic!("no retransmission"))
            .is_err());
        let retry = gateway
            .begin_source_http_refresh("g", "a", Some(9))
            .unwrap();
        gateway
            .request_source_http_with("g", "a", retry, |_, _| Ok(response()))
            .unwrap();
        let result = gateway
            .commit_source_http_refresh("g", "a", retry, 10, || Err::<(), _>("save failed".into()));
        assert_eq!(result.unwrap_err(), "save failed");
        assert!(gateway
            .commit_source_http_refresh("g", "a", retry, 10, unexpected_publish)
            .is_err());
        let next = gateway
            .begin_source_http_refresh("g", "a", Some(9))
            .unwrap();
        gateway
            .request_source_http_with("g", "a", next, |_, _| Ok(response()))
            .unwrap();
        gateway
            .commit_source_http_refresh("g", "a", next, 10, || Ok(()))
            .unwrap();
    }
}
