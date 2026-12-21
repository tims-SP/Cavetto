//! Spec: docs/specs/node-compat.md
//! Session bytes in JS are generation-local opaque handles. rustls owns the
//! resumable values, verifies expiry and consumes each TLS 1.3 ticket at most once.
//! Never store a config referencing Capture inside Registry (reference cycle).
use std::collections::VecDeque;
use std::fmt;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use rustls::client::{ClientSessionMemoryCache, ClientSessionStore, Resumption};
use rustls::client::{Tls12ClientSessionValue, Tls13ClientSessionValue};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, NamedGroup};

use super::{Emitter, Event};

const REGISTRY_CAP: usize = 128;
const PENDING_CAP: usize = 16;

#[derive(Clone, Default)]
pub(super) struct Registry {
    entries: Arc<Mutex<VecDeque<Entry>>>,
}

struct Entry {
    scope: String,
    token: String,
    base: Arc<ClientConfig>,
    cache: Arc<ClientSessionMemoryCache>,
}

impl Registry {
    pub(super) fn prepare(
        &self,
        scope: String,
        offered: Option<String>,
        fresh: Arc<ClientConfig>,
        id: u64,
        emitter: Emitter,
    ) -> Result<(Arc<ClientConfig>, Arc<Capture>), String> {
        let selected = self.select(&scope, offered.as_deref());
        let (base, cache) = match selected {
            Some((b, c)) => (b, c),
            None => (fresh, Arc::new(ClientSessionMemoryCache::new(1))),
        };

        let capture = Arc::new(Capture {
            cache,
            base: base.clone(),
            scope,
            registry: self.clone(),
            id,
            emitter,
            pending: Mutex::new(Some(VecDeque::new())),
            initial: random_token().ok_or("EIO: cannot allocate TLS session")?,
        });

        let mut cfg = (*base).clone();
        cfg.resumption = Resumption::store(capture.clone());
        Ok((Arc::new(cfg), capture))
    }

    fn select(
        &self,
        scope: &str,
        offered: Option<&str>,
    ) -> Option<(Arc<ClientConfig>, Arc<ClientSessionMemoryCache>)> {
        let offered = offered?;
        let mut guard = self.entries.lock().ok()?;
        let pos = guard
            .iter()
            .position(|e| e.scope == scope && e.token == offered)?;
        let entry = guard.remove(pos)?;
        let result = (entry.base.clone(), entry.cache.clone());
        guard.push_back(entry);
        Some(result)
    }

    fn register(
        &self,
        scope: String,
        token: String,
        base: Arc<ClientConfig>,
        cache: Arc<ClientSessionMemoryCache>,
    ) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.retain(|e| !(e.scope == scope && e.token == token));
            guard.push_back(Entry {
                scope,
                token,
                base,
                cache,
            });
            while guard.len() > REGISTRY_CAP {
                guard.pop_front();
            }
        }
    }
}

pub(super) struct Capture {
    cache: Arc<ClientSessionMemoryCache>,
    base: Arc<ClientConfig>,
    scope: String,
    registry: Registry,
    id: u64,
    emitter: Emitter,
    pending: Mutex<Option<VecDeque<Pending>>>,
    initial: String,
}

#[derive(Clone)]
struct Pending {
    ticket: Option<String>,
    kind: PendingKind,
    token: String,
}

#[derive(Clone, Copy)]
enum PendingKind {
    Tls12,
    Tls13,
}

impl fmt::Debug for Capture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Capture")
            .field("id", &self.id)
            .field("scope", &"<redacted>")
            .field("token", &"<redacted>")
            .finish()
    }
}

fn random_token() -> Option<String> {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).ok()?;
    Some(STANDARD.encode(buf))
}

impl Capture {
    fn enqueue(&self, kind: PendingKind, token: String) {
        let ticket = super::client_tickets::accepted(matches!(kind, PendingKind::Tls13));
        let Ok(mut pending) = self.pending.lock() else {
            return;
        };
        if let Some(queue) = pending.as_mut() {
            if queue.len() < PENDING_CAP {
                queue.push_back(Pending {
                    kind,
                    token,
                    ticket,
                });
            }
        } else {
            self.emitter.send(Event::Session(self.id, token, ticket));
        }
    }

    // rustls can save a ticket inside connect(), or later while reading records.
    // Queue both cases behind Connected so JS sees secureConnect first.
    pub(super) fn connected(&self, mut info: serde_json::Value, local: Option<SocketAddr>) {
        let Ok(mut state) = self.pending.lock() else {
            return;
        };
        let Some(pending) = state.take() else { return };
        let early = pending
            .iter()
            .rev()
            .find(|p| matches!(p.kind, PendingKind::Tls12));
        if let Some(ticket) = early.and_then(|p| p.ticket.as_ref()) {
            info["ticket"] = serde_json::Value::String(ticket.clone());
        }
        let handle = early.map(|p| &p.token).unwrap_or(&self.initial);
        info["session"] = serde_json::Value::String(handle.clone());
        self.emitter.send(Event::Connected(self.id, info, local));
        for p in pending {
            self.emitter
                .send(Event::Session(self.id, p.token, p.ticket));
        }
    }
}

impl ClientSessionStore for Capture {
    fn set_kx_hint(&self, server_name: ServerName<'static>, group: NamedGroup) {
        self.cache.set_kx_hint(server_name, group);
    }

    fn kx_hint(&self, server_name: &ServerName<'_>) -> Option<NamedGroup> {
        self.cache.kx_hint(server_name)
    }

    fn set_tls12_session(&self, server_name: ServerName<'static>, value: Tls12ClientSessionValue) {
        let Some(token) = random_token() else {
            return;
        };
        let sub_cache = Arc::new(ClientSessionMemoryCache::new(1));
        sub_cache.set_tls12_session(server_name, value);
        self.registry.register(
            self.scope.clone(),
            token.clone(),
            self.base.clone(),
            sub_cache,
        );
        self.enqueue(PendingKind::Tls12, token);
    }

    fn tls12_session(&self, server_name: &ServerName<'_>) -> Option<Tls12ClientSessionValue> {
        self.cache.tls12_session(server_name)
    }

    fn remove_tls12_session(&self, server_name: &ServerName<'static>) {
        self.cache.remove_tls12_session(server_name);
    }

    fn insert_tls13_ticket(
        &self,
        server_name: ServerName<'static>,
        value: Tls13ClientSessionValue,
    ) {
        let Some(token) = random_token() else {
            return;
        };
        let sub_cache = Arc::new(ClientSessionMemoryCache::new(1));
        sub_cache.insert_tls13_ticket(server_name, value);
        self.registry.register(
            self.scope.clone(),
            token.clone(),
            self.base.clone(),
            sub_cache,
        );
        self.enqueue(PendingKind::Tls13, token);
    }

    fn take_tls13_ticket(
        &self,
        server_name: &ServerName<'static>,
    ) -> Option<Tls13ClientSessionValue> {
        self.cache.take_tls13_ticket(server_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Arc<ClientConfig> {
        Arc::new(
            ClientConfig::builder_with_provider(Arc::new(crate::node_crypto::tls_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(rustls::RootCertStore::empty())
                .with_no_client_auth(),
        )
    }

    #[test]
    fn select_is_exact_scope() {
        let registry = Registry::default();
        let base = fixture();
        let cache = Arc::new(ClientSessionMemoryCache::new(1));
        registry.register(
            "scope-a".to_owned(),
            "tok".to_owned(),
            base.clone(),
            cache.clone(),
        );
        assert!(Registry::default().select("scope-a", Some("tok")).is_none());
        assert!(registry.select("scope-b", Some("tok")).is_none());
        assert!(registry.select("scope-a", Some("other")).is_none());
        assert!(registry.select("scope-a", None).is_none());
        let (selected_base, selected_cache) = registry.select("scope-a", Some("tok")).unwrap();
        assert!(Arc::ptr_eq(&selected_base, &base));
        assert!(Arc::ptr_eq(&selected_cache, &cache));
    }

    #[test]
    fn register_bounds_entries_on_overflow() {
        let registry = Registry::default();
        let base = fixture();
        for i in 0..(REGISTRY_CAP + 32) {
            let cache = Arc::new(ClientSessionMemoryCache::new(1));
            registry.register("scope".to_owned(), format!("tok-{i}"), base.clone(), cache);
        }
        let guard = registry.entries.lock().unwrap();
        assert_eq!(guard.len(), REGISTRY_CAP);
        assert!(guard.iter().all(|e| e.token != "tok-0"));
        assert!(guard
            .iter()
            .any(|e| e.token == format!("tok-{}", REGISTRY_CAP + 31)));
    }
}
