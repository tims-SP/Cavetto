use super::*;
use crate::GrantScope;
use std::{cell::Cell, path::Path};
use tokio::sync::oneshot::error::TryRecvError;

const GENERATION: &str = "active";
const HOST: &str = "example.org";
const RESOURCE: &str = "https://example.org/items/one?view=full";
const NEIGHBOR: &str = "https://example.org/items/two";

fn installed(root: &Path, installation: &str) -> Arc<AppGateway> {
    Arc::new(
        AppGateway::open_declared(root, installation, GENERATION, &[CAP_NET_HTTP.to_owned()])
            .unwrap(),
    )
}

fn grant(gateway: &AppGateway) {
    gateway
        .grant(
            GENERATION,
            CAP_NET_HTTP,
            GrantScope::HostLocked {
                hosts: vec![HOST.into()],
            },
        )
        .unwrap();
}

fn confirm(gateway: &Arc<AppGateway>, resource: &str) -> ConfirmedHttpRead {
    let review = gateway.review_http_read(GENERATION, resource).unwrap();
    assert_eq!(review.resource(), resource);
    assert!(!format!("{review:?}").contains(resource));
    review.confirm().unwrap()
}

fn response() -> HttpResponseData {
    HttpResponseData {
        status: 200,
        final_url_redacted: "https://example.org/items/one".into(),
        body: "isolated bytes".into(),
        bytes_read: 14,
        truncated: false,
    }
}

fn never_read(
    _: HttpRequestSpec,
    _: &mut dyn FnMut(Uuid) -> Result<(), String>,
) -> Result<HttpResponseData, String> {
    panic!("rejected request reached the transport");
}

#[test]
fn site_decisions_bind_the_installed_owner_and_preserve_other_sites() {
    const OTHER: &str = "https://news.example.org/path";
    let dir = tempfile::tempdir().unwrap();
    let gateway = installed(dir.path(), "installed");
    let another = tempfile::tempdir().unwrap();
    let foreign = installed(another.path(), "foreign");
    let review = |url| gateway.review_http_site(GENERATION, url).unwrap();
    let change = |url, allowed| gateway.apply_http_site(GENERATION, review(url), allowed).unwrap();
    let original = review(RESOURCE);
    assert_eq!(original.host(), HOST);
    assert!(!original.allowed());
    assert!(gateway.review_http_read(GENERATION, RESOURCE).is_err());
    assert!(foreign.apply_http_site(GENERATION, original, true).is_err());
    assert!(foreign.review_http_read(GENERATION, RESOURCE).is_err());
    assert!(gateway.review_http_site("stale", RESOURCE).is_err());
    let stale = review(OTHER);
    change(RESOURCE, true);
    assert!(gateway.apply_http_site(GENERATION, stale, true).is_err());
    assert!(review(NEIGHBOR).allowed());
    assert!(!review(OTHER).allowed());
    assert!(gateway.review_http_read(GENERATION, OTHER).is_err());
    change(OTHER, true);
    let prior = gateway.review_http_read(GENERATION, RESOURCE).unwrap();
    let stale = review(RESOURCE);
    change(RESOURCE, false);
    assert!(!review(RESOURCE).allowed());
    assert!(review(OTHER).allowed());
    assert!(gateway.review_http_read(GENERATION, RESOURCE).is_err());
    assert!(gateway.review_http_read(GENERATION, OTHER).is_ok());
    change(RESOURCE, true);
    assert!(gateway.apply_http_site(GENERATION, stale, false).is_err());
    assert_eq!(prior.confirm().unwrap_err(), ConfirmedReadError::Retired);
    change(OTHER, false);
    let previous = review(RESOURCE);
    gateway.shutdown();
    let fresh = installed(dir.path(), "installed");
    assert!(fresh.review_http_site(GENERATION, RESOURCE).unwrap().allowed());
    assert!(!fresh.review_http_site(GENERATION, OTHER).unwrap().allowed());
    assert!(fresh.apply_http_site(GENERATION, previous, false).is_err());
    let remove = fresh.review_http_site(GENERATION, RESOURCE).unwrap();
    fresh.apply_http_site(GENERATION, remove, false).unwrap();
    assert!(fresh.review_http_read(GENERATION, RESOURCE).is_err());
}

#[test]
fn only_installed_active_gateways_can_apply_a_site_decision() {
    let dir = tempfile::tempdir().unwrap();
    let session = AppGateway::session(dir.path().into(), GENERATION).unwrap();
    assert!(session.review_http_site(GENERATION, RESOURCE).is_err());
    let gateway = installed(dir.path(), "installed");
    for url in ["https://example.org/path#fragment", "https://example.org/path bad", "invalid"] {
        assert!(gateway.review_http_site(GENERATION, url).is_err());
    }
    let choice = gateway.review_http_site(GENERATION, RESOURCE).unwrap();
    gateway.set_os_denied(GENERATION, CAP_NET_HTTP, true).unwrap();
    assert!(gateway.apply_http_site(GENERATION, choice, true).is_err());
    assert!(gateway.review_http_site(GENERATION, RESOURCE).is_err());
    gateway.set_os_denied(GENERATION, CAP_NET_HTTP, false).unwrap();
    assert!(gateway.review_http_read(GENERATION, RESOURCE).is_err());
}

#[test]
fn confirmed_read_requires_an_installed_host_grant_and_one_exact_request() {
    let root = tempfile::tempdir().unwrap();
    let gateway = installed(&root.path().join("first"), "installed-a");
    let other = installed(&root.path().join("second"), "installed-b");
    assert_eq!(
        gateway.review_http_read(GENERATION, RESOURCE).unwrap_err(),
        ConfirmedReadError::Denied
    );
    let session = Arc::new(AppGateway::session(root.path().join("session"), GENERATION).unwrap());
    grant(&session);
    assert_eq!(
        session.review_http_read(GENERATION, RESOURCE).unwrap_err(),
        ConfirmedReadError::Denied
    );
    grant(&gateway);
    grant(&other);
    for invalid in [
        "https://example.org/a/%2e%2e/b",
        "https://example.org/a?token=value#fragment",
        "https://user@example.org/a",
    ] {
        assert_eq!(
            gateway.review_http_read(GENERATION, invalid).unwrap_err(),
            ConfirmedReadError::InvalidResource
        );
    }
    drop(gateway.review_http_read(GENERATION, RESOURCE).unwrap());
    assert_eq!(gateway.permissions.generation_handle_count(GENERATION), 0);

    let request = confirm(&gateway, RESOURCE);
    for (owner, generation, resource) in [
        (&gateway, "retired", RESOURCE),
        (&other, GENERATION, RESOURCE),
        (&gateway, GENERATION, NEIGHBOR),
        (
            &gateway,
            GENERATION,
            "https://example.org/items/one?view=short",
        ),
    ] {
        assert_eq!(
            owner
                .read_confirmed_http_with(generation, &request, resource, never_read)
                .unwrap_err(),
            ConfirmedReadError::Denied
        );
    }
    let reads = Cell::new(0);
    let result = gateway
        .read_confirmed_http_with(GENERATION, &request, RESOURCE, |spec, register| {
            assert_eq!((spec.method.as_str(), spec.url.as_str()), ("GET", RESOURCE));
            assert!(spec.headers.is_empty() && spec.body.is_none());
            assert_eq!(spec.max_redirects, 0);
            let (id, _) = gateway
                .permissions
                .begin_request(CAP_NET_HTTP, GENERATION)
                .unwrap();
            register(id)?;
            reads.set(reads.get() + 1);
            assert!(gateway.permissions.finish_request(id));
            Ok(response())
        })
        .unwrap();
    assert_eq!(result.body, "isolated bytes");
    assert_eq!(reads.get(), 1);
    assert_eq!(
        gateway
            .read_confirmed_http_with(GENERATION, &request, RESOURCE, never_read)
            .unwrap_err(),
        ConfirmedReadError::Retired
    );
    assert!(!gateway
        .cancel_confirmed_http_read(GENERATION, &request)
        .unwrap());
    assert_eq!(gateway.permissions.generation_handle_count(GENERATION), 0);
}

#[test]
fn confirmed_read_cancel_stops_only_one_request_and_discards_late_bytes() {
    let root = tempfile::tempdir().unwrap();
    let gateway = installed(root.path(), "installed");
    grant(&gateway);
    let a = confirm(&gateway, RESOURCE);
    let b = confirm(&gateway, NEIGHBOR);
    assert_ne!(a.id(), b.id());
    let result = gateway.read_confirmed_http_with(GENERATION, &b, NEIGHBOR, |_, register_b| {
        let (b_id, mut b_pending) = gateway
            .permissions
            .begin_request(CAP_NET_HTTP, GENERATION)
            .unwrap();
        register_b(b_id)?;
        let result = gateway.read_confirmed_http_with(GENERATION, &a, RESOURCE, |_, register_a| {
            let (a_id, mut a_pending) = gateway
                .permissions
                .begin_request(CAP_NET_HTTP, GENERATION)
                .unwrap();
            register_a(a_id)?;
            assert!(gateway.cancel_confirmed_http_read(GENERATION, &a).unwrap());
            assert_eq!(a_pending.try_recv(), Err(TryRecvError::Closed));
            assert_eq!(b_pending.try_recv(), Err(TryRecvError::Empty));
            Ok(response())
        });
        assert_eq!(result.unwrap_err(), ConfirmedReadError::Retired);
        assert!(gateway.permissions.finish_request(b_id));
        Ok(response())
    });
    assert_eq!(result.unwrap().body, "isolated bytes");
    assert_eq!(gateway.permissions.generation_handle_count(GENERATION), 0);
}

#[test]
fn confirmed_read_cancel_before_transport_registration_reads_no_bytes() {
    let root = tempfile::tempdir().unwrap();
    let gateway = installed(root.path(), "installed");
    grant(&gateway);
    let request = confirm(&gateway, RESOURCE);
    let reads = Cell::new(0);
    let result = gateway.read_confirmed_http_with(GENERATION, &request, RESOURCE, |_, register| {
        assert!(gateway
            .cancel_confirmed_http_read(GENERATION, &request)
            .unwrap());
        let (id, _) = gateway
            .permissions
            .begin_request(CAP_NET_HTTP, GENERATION)
            .unwrap();
        let registered = register(id);
        assert!(gateway.permissions.finish_request(id));
        registered?;
        reads.set(reads.get() + 1);
        Ok(response())
    });
    assert_eq!(result.unwrap_err(), ConfirmedReadError::Retired);
    assert_eq!(reads.get(), 0);
    assert_eq!(gateway.permissions.generation_handle_count(GENERATION), 0);
}

#[test]
fn confirmed_read_withdrawal_and_retirement_do_not_revive_an_old_approval() {
    let root = tempfile::tempdir().unwrap();
    let gateway = installed(root.path(), "installed");
    grant(&gateway);
    let waiting = gateway.review_http_read(GENERATION, RESOURCE).unwrap();
    let old = confirm(&gateway, RESOURCE);
    let result = gateway.read_confirmed_http_with(GENERATION, &old, RESOURCE, |_, register| {
        let (id, mut pending) = gateway
            .permissions
            .begin_request(CAP_NET_HTTP, GENERATION)
            .unwrap();
        register(id)?;
        gateway.revoke(GENERATION, CAP_NET_HTTP).unwrap();
        assert_eq!(pending.try_recv(), Err(TryRecvError::Closed));
        grant(&gateway);
        Ok(response())
    });
    assert_eq!(result.unwrap_err(), ConfirmedReadError::Retired);
    assert_eq!(waiting.confirm().unwrap_err(), ConfirmedReadError::Retired);

    let replacement = confirm(&gateway, RESOURCE);
    let result = gateway.read_confirmed_http_with(GENERATION, &replacement, RESOURCE, |_, _| {
        Err("isolated transport failure".into())
    });
    assert_eq!(result.unwrap_err(), ConfirmedReadError::Transport);
    assert_eq!(
        gateway
            .read_confirmed_http_with(GENERATION, &replacement, RESOURCE, never_read)
            .unwrap_err(),
        ConfirmedReadError::Retired
    );

    let next = confirm(&gateway, RESOURCE);
    gateway.shutdown();
    AppGateway::rebind_retained(root.path(), "reinstalled").unwrap();
    let reopened = installed(root.path(), "reinstalled");
    assert_eq!(
        reopened
            .read_confirmed_http_with(GENERATION, &next, RESOURCE, never_read)
            .unwrap_err(),
        ConfirmedReadError::Denied
    );
}

#[test]
fn confirmed_read_failed_attempt_requires_new_confirmation_before_same_resource_retry() {
    let root = tempfile::tempdir().unwrap();
    let gateway = installed(root.path(), "installed");
    grant(&gateway);
    let original = confirm(&gateway, RESOURCE);
    let attempts = Cell::new(0);
    let send = |ticket: &ConfirmedHttpRead, outcome| {
        gateway.read_confirmed_http_with(GENERATION, ticket, RESOURCE, |spec, register| {
            assert_eq!(spec.url, RESOURCE);
            let (id, _) = gateway
                .permissions
                .begin_request(CAP_NET_HTTP, GENERATION)
                .unwrap();
            register(id)?;
            attempts.set(attempts.get() + 1);
            assert!(gateway.permissions.finish_request(id));
            outcome
        })
    };
    assert_eq!(
        send(&original, Err("isolated I/O failure".into())).unwrap_err(),
        ConfirmedReadError::Transport
    );
    assert_eq!(
        gateway
            .read_confirmed_http_with(GENERATION, &original, RESOURCE, never_read)
            .unwrap_err(),
        ConfirmedReadError::Retired
    );
    let retry = confirm(&gateway, RESOURCE);
    assert_ne!(original.id(), retry.id());
    assert_eq!(send(&retry, Ok(response())).unwrap().body, "isolated bytes");
    assert_eq!(attempts.get(), 2);
    assert_eq!(gateway.permissions.generation_handle_count(GENERATION), 0);
}

fn stage_response(
    gateway: &Arc<AppGateway>,
    request: &Arc<ConfirmedHttpRead>,
) -> HeldHttpResponse {
    gateway
        .read_for_delivery_with(GENERATION, request, RESOURCE, |spec, register| {
            assert_eq!(spec.url, RESOURCE);
            assert_eq!(spec.max_redirects, 0);
            let (id, _) = gateway
                .permissions
                .begin_request(CAP_NET_HTTP, GENERATION)
                .unwrap();
            register(id)?;
            assert!(gateway.permissions.finish_request(id));
            Ok(response())
        })
        .unwrap()
}

#[test]
fn confirmed_delivery_preserves_raw_bytes_only_for_the_current_approval() {
    let root = tempfile::tempdir().unwrap();
    let gateway = installed(root.path(), "installed");
    grant(&gateway);
    let request = Arc::new(confirm(&gateway, RESOURCE));
    let held = stage_response(&gateway, &request);
    assert_eq!(gateway.permissions.generation_handle_count(GENERATION), 1);
    assert!(!format!("{held:?}").contains("isolated bytes"));

    let value = gateway
        .take_confirmed_http_response(GENERATION, held)
        .unwrap();
    assert_eq!(value.status, 200);
    assert_eq!(value.body, "isolated bytes");
    assert_eq!(value.bytes_read, 14);
    assert_eq!(value.final_url_redacted, "https://example.org/items/one");
    assert!(!value.truncated);
    assert_eq!(gateway.permissions.generation_handle_count(GENERATION), 0);
    assert_eq!(
        gateway
            .read_confirmed_http_with(GENERATION, &request, RESOURCE, never_read)
            .unwrap_err(),
        ConfirmedReadError::Retired
    );
}

#[test]
fn confirmed_delivery_rejects_a_completed_read_after_revoke_and_regrant() {
    let root = tempfile::tempdir().unwrap();
    let gateway = installed(root.path(), "installed");
    grant(&gateway);
    let request = Arc::new(confirm(&gateway, RESOURCE));
    let held = stage_response(&gateway, &request);

    gateway.revoke(GENERATION, CAP_NET_HTTP).unwrap();
    grant(&gateway);
    assert_eq!(
        gateway
            .take_confirmed_http_response(GENERATION, held)
            .unwrap_err(),
        ConfirmedReadError::Retired
    );

    let fresh = Arc::new(confirm(&gateway, RESOURCE));
    let response = gateway
        .take_confirmed_http_response(GENERATION, stage_response(&gateway, &fresh))
        .unwrap();
    assert_eq!(response.body, "isolated bytes");
}

#[test]
fn confirmed_delivery_rejects_foreign_owners_and_cancellation_after_completion() {
    let root = tempfile::tempdir().unwrap();
    let gateway = installed(&root.path().join("owner"), "installed");
    let other = installed(&root.path().join("other"), "neighbor");
    grant(&gateway);
    grant(&other);
    let request = Arc::new(confirm(&gateway, RESOURCE));
    assert_eq!(
        other
            .take_confirmed_http_response(GENERATION, stage_response(&gateway, &request))
            .unwrap_err(),
        ConfirmedReadError::Denied
    );
    let next = Arc::new(confirm(&gateway, RESOURCE));
    let held = stage_response(&gateway, &next);
    assert!(gateway
        .cancel_confirmed_http_read(GENERATION, &next)
        .unwrap());
    assert_eq!(
        gateway
            .take_confirmed_http_response(GENERATION, held)
            .unwrap_err(),
        ConfirmedReadError::Retired
    );
    assert_eq!(gateway.permissions.generation_handle_count(GENERATION), 0);
}

fn installed_transfer(root: &Path) -> Arc<AppGateway> {
    Arc::new(
        AppGateway::open_declared(
            root,
            "transfer",
            GENERATION,
            &[crate::CAP_HTTP_CREATE_REVIEW.to_owned()],
        )
        .unwrap(),
    )
}

fn change_transfer_site(gateway: &AppGateway, allow: bool) {
    let review = gateway
        .review_http_transfer_site(GENERATION, NEIGHBOR)
        .unwrap();
    assert_eq!(review.host(), HOST);
    assert_ne!(review.allowed(), allow);
    gateway
        .apply_http_transfer_site(GENERATION, review, allow)
        .unwrap();
}

#[test]
fn transfer_declaration_requires_an_installed_owner_and_two_independent_confirmations() {
    let dir = tempfile::tempdir().unwrap();
    let declarations = [
        CAP_NET_HTTP.to_owned(),
        crate::CAP_HTTP_CREATE_REVIEW.to_owned(),
    ];
    assert!(AppGateway::open_declared(dir.path(), "both", GENERATION, &declarations).is_err());
    let session = AppGateway::session(dir.path().join("session"), GENERATION).unwrap();
    assert!(session
        .review_http_transfer_site(GENERATION, NEIGHBOR)
        .is_err());
    let gateway = installed_transfer(dir.path());
    let create = || gateway.review_http_create(GENERATION, NEIGHBOR, "旅行".into());
    let read = || gateway.review_http_readback(GENERATION, NEIGHBOR);
    assert!(create().is_err());
    assert!(read().is_err());
    change_transfer_site(&gateway, true);
    assert!(gateway.review_http_read(GENERATION, NEIGHBOR).is_err());
    assert!(gateway.review_http_readback("stale", NEIGHBOR).is_err());
    assert!(gateway
        .review_http_create("stale", NEIGHBOR, "old".into())
        .is_err());
    assert!(gateway.review_http_readback(GENERATION, RESOURCE).is_err());
    assert!(gateway
        .review_http_readback(GENERATION, "https://other.example.org/")
        .is_err());
    for capability in &declarations {
        let denied = gateway
            .invoke(GENERATION, capability, "request", &serde_json::Value::Null)
            .unwrap_err();
        assert_eq!(denied, "this HTTP operation requires native confirmation");
    }
    let payload = create().unwrap();
    assert_eq!(payload.bytes(), "旅行".len());
    assert_eq!(payload.resource(), NEIGHBOR);
    let put = payload.confirm().unwrap();
    let get = read().unwrap().confirm().unwrap();
    put.check_authority().unwrap();
    get.check_authority().unwrap();
    assert!(put.cancel().unwrap());
    assert!(!put.cancel().unwrap());
    assert!(put.check_authority().is_err());
    get.check_authority().unwrap();
    assert!(get.cancel().unwrap());
    assert!(get.check_authority().is_err());
    assert_eq!(gateway.permissions.generation_handle_count(GENERATION), 0);
}

#[test]
fn transfer_regrant_never_reactivates_a_review_or_a_confirmed_request() {
    let dir = tempfile::tempdir().unwrap();
    let gateway = installed_transfer(dir.path());
    let create = || {
        gateway
            .review_http_create(GENERATION, NEIGHBOR, "data".into())
            .unwrap()
    };
    let read = || gateway.review_http_readback(GENERATION, NEIGHBOR).unwrap();
    change_transfer_site(&gateway, true);
    for policy in [
        None,
        Some(crate::CAP_HTTP_CREATE_REVIEW),
        Some(CAP_NET_HTTP),
    ] {
        let preview = create();
        let pending_read = read();
        let put = create().confirm().unwrap();
        let get = read().confirm().unwrap();
        if let Some(capability) = policy {
            gateway.set_os_denied(GENERATION, capability, true).unwrap();
            assert!(gateway
                .review_http_transfer_site(GENERATION, NEIGHBOR)
                .is_err());
            gateway
                .set_os_denied(GENERATION, capability, false)
                .unwrap();
        } else {
            change_transfer_site(&gateway, false);
        }
        change_transfer_site(&gateway, true);
        assert!(preview.confirm().is_err());
        assert!(pending_read.confirm().is_err());
        assert!(put.check_authority().is_err());
        assert!(get.check_authority().is_err());
        // Withdrawal marks old handles inactive. Their owners still hold
        // the slots until they release their independent confirmations.
        drop((put, get));
        assert_eq!(gateway.permissions.generation_handle_count(GENERATION), 0);
        create().confirm().unwrap().check_authority().unwrap();
        read().confirm().unwrap().check_authority().unwrap();
    }
    let put = create().confirm().unwrap();
    let get = read().confirm().unwrap();
    gateway
        .revoke(GENERATION, crate::CAP_HTTP_CREATE_REVIEW)
        .unwrap();
    change_transfer_site(&gateway, true);
    assert!(put.check_authority().is_err());
    assert!(get.check_authority().is_err());
    let old_create = create();
    let old_read = read();
    let before_shutdown = create().confirm().unwrap();
    let old_site = gateway
        .review_http_transfer_site(GENERATION, NEIGHBOR)
        .unwrap();
    gateway.shutdown();
    let replacement = installed_transfer(dir.path());
    assert!(old_create.confirm().is_err());
    assert!(old_read.confirm().is_err());
    assert!(before_shutdown.check_authority().is_err());
    assert!(replacement
        .apply_http_transfer_site(GENERATION, old_site, false)
        .is_err());
    replacement
        .review_http_readback(GENERATION, NEIGHBOR)
        .unwrap()
        .confirm()
        .unwrap()
        .check_authority()
        .unwrap();
}
