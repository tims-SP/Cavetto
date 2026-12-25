//! Adapter for a single reviewed transfer to the original mounted VM.
//! The app owns document interpretation. Only its opaque reply can be cached.
use super::{Runtime, Workspace, READER};
use crate::{sha256_hex, storage, Subject, Target};
use cavetto_core::{execution::HttpResponseData, storage::AppStorageLease};
use serde_json::{json, Value};
use std::{io, path::PathBuf};

const UNAVAILABLE: &str = "Resource operation is no longer available.";
const MAX_SNAPSHOT: u64 = 2 * 1024 * 1024;

/// Progress supplied by the trusted receiver, never deserialized from the VM.
pub enum ResourceEvent<'a> {
    Open(&'a str),
    Close(&'a str, bool),
    Reading(&'a str, &'a str),
    Finish(&'a str, Option<&'a HttpResponseData>),
    Cancel(&'a str),
}

struct Active {
    id: String,
    registration: super::RegisteredHttpResource,
    token: String,
    receiver: Subject,
    owner: Subject,
    lease: AppStorageLease,
    // A digest is captured once, when the transfer starts, before delivery.
    expected: Option<Option<String>>,
    revision: u64,
}

#[derive(Default)]
pub(super) struct Transfer {
    active: Option<Active>,
    declined: Option<String>,
    last: Option<(String, String, &'static str)>,
}

impl Transfer {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
    pub(super) fn busy(&self) -> bool {
        self.active.is_some()
    }
    pub(super) fn reading(&self, id: &str, request: &str) -> bool {
        self.active
            .as_ref()
            .is_some_and(|a| a.id == id && a.token == request && a.expected.is_some())
    }
    pub(super) fn project(&self, id: &str, view: &mut Value, record: &mut Value) {
        if let Some(active) = self.active.as_ref().filter(|a| a.id == id) {
            if active.expected.is_some() {
                view["phase"] = json!("refreshing");
                view["requestId"] = json!(active.token);
            } else {
                view["phase"] = json!("reviewing");
            }
        } else if self.declined.as_deref() == Some(id) {
            view["phase"] = json!("declined");
        } else if let Some((_, request, result)) =
            self.last.as_ref().filter(|(key, _, _)| key == id)
        {
            record["requestId"] = json!(request);
            record["result"] = json!(result);
        }
    }
}

impl Workspace {
    pub(super) fn resource_path(
        &self,
        url: &str,
        lease: &AppStorageLease,
    ) -> Result<PathBuf, String> {
        let owner = &self.apps[&READER].subject;
        if !lease.permits(owner) {
            return Err(UNAVAILABLE.into());
        }
        let dir = self.core.app_cache_dir(owner.app())?;
        if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(UNAVAILABLE.into());
        }
        // Directory::cache rejects duplicate normalized URLs. The directory
        // uses the exact URL as its stable source key. A registration UUID
        // belongs to one execution and must never be restored from disk.
        let key = sha256_hex(format!("{}\0{url}", owner.installation()).as_bytes());
        Ok(dir.join(format!("resource-{key}.json")))
    }

    pub(super) fn resource_snapshot(
        &self,
        url: &str,
        lease: &AppStorageLease,
    ) -> Result<(Option<String>, Value), String> {
        let path = self.resource_path(url, lease)?;
        let bytes = storage::read_index(&path, MAX_SNAPSHOT).map_err(|_| UNAVAILABLE)?;
        let Some(bytes) = bytes else {
            return Ok((None, Value::Null));
        };
        let value = serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)?;
        Ok((Some(sha256_hex(&bytes)), value))
    }

    pub(super) fn transfer_current(&self, rt: &Runtime) -> bool {
        let Some(active) = &self.feed.resources.transfer.active else {
            return true;
        };
        let mounted = &self.apps[&READER];
        self.reader_active()
            && self.directory_resource(&active.id)
            && mounted.subject == active.owner
            && active.lease.permits(&mounted.subject)
            && rt
                .subject(mounted.target)
                .is_ok_and(|subject| *subject == active.receiver)
            && self
                .mounted_http_resource(rt, mounted.target, &active.id)
                .is_ok_and(|entry| entry.exact_url() == active.registration.exact_url())
            && self
                .core
                .gateway(&active.owner)
                .is_ok_and(|gateway| gateway.permissions().grant_revision() == active.revision)
    }

    /// Check the painted request before acting on a native reply or polling.
    pub fn resource_pending(&self, rt: &Runtime, target: Target, id: &str, token: &str) -> bool {
        self.apps[&READER].target == target
            && self.transfer_current(rt)
            && self
                .feed
                .resources
                .transfer
                .active
                .as_ref()
                .is_some_and(|a| a.id == id && a.token == token)
    }

    /// Dispose of an abandoned native operation, including after a policy
    /// change. A stale receiver must never clear a newer operation.
    ///
    /// # Errors
    /// Returns an error if the restored scene could not be published.
    pub fn retire_resource(
        &mut self,
        rt: &mut Runtime,
        target: Target,
        id: &str,
        token: &str,
    ) -> Result<(), String> {
        if self.apps[&READER].target == target
            && self
                .feed
                .resources
                .transfer
                .active
                .as_ref()
                .is_some_and(|a| a.id == id && a.token == token)
        {
            self.feed.resources.transfer.reset();
            self.refresh_reader_appearance(rt)?;
            self.publish(rt)?;
        }
        Ok(())
    }

    /// Bind a fresh native review or advance its matching operation.
    ///
    /// # Errors
    /// Rejects foreign, expired, replayed or out-of-order actions and presentation failures.
    pub fn resource_event(
        &mut self,
        rt: &mut Runtime,
        target: Target,
        id: &str,
        event: ResourceEvent<'_>,
    ) -> Result<(), String> {
        use ResourceEvent::*;
        if !self.reader_active()
            || self.apps[&READER].target != target
            || !self.directory_resource(id)
        {
            return Err(UNAVAILABLE.into());
        }
        let registered = self.mounted_http_resource(rt, target, id)?.clone();
        let owner = self.apps[&READER].subject.clone();
        let gateway = self.core.gateway(&owner)?;
        let revision = gateway.permissions().grant_revision();
        let matches = |token: &str, reading: bool| {
            self.feed.resources.transfer.active.as_ref().is_some_and(|a| {
                a.id == id
                    && a.registration.exact_url() == registered.exact_url()
                    && a.owner == owner
                    && a.token == token
                    && a.expected.is_some() == reading
                    && rt.subject(target).is_ok_and(|s| *s == a.receiver)
            })
        };
        match event {
            Open(token) if !token.is_empty() && !self.feed.resources.transfer.busy() => {
                self.feed.resources.transfer = Transfer {
                    active: Some(Active {
                        id: id.into(),
                        registration: registered,
                        token: token.into(),
                        receiver: rt.subject(target)?.clone(),
                        lease: self.provider_storage(READER, ())?,
                        owner,
                        expected: None,
                        revision,
                    }),
                    ..Transfer::default()
                };
            }
            // Applying a site decision can itself advance the grant revision.
            Close(token, approved) if matches(token, false) => {
                self.feed.resources.transfer.active = None;
                self.feed.resources.transfer.declined = (!approved).then(|| id.to_owned());
            }
            Reading(token, request)
                if matches(token, false) && !request.is_empty() && self.transfer_current(rt) =>
            {
                let pending = self.feed.resources.transfer.active.as_ref().ok_or(UNAVAILABLE)?;
                let url = pending.registration.exact_url();
                if !gateway
                    .review_http_site(owner.generation(), url)
                    .is_ok_and(|s| s.allowed())
                {
                    return Err(UNAVAILABLE.into());
                }
                let (digest, _) = self.resource_snapshot(url, &pending.lease)?;
                let pending = self.feed.resources.transfer.active.as_mut().ok_or(UNAVAILABLE)?;
                pending.token = request.into();
                pending.expected = Some(digest);
            }
            Cancel(request) if matches(request, true) => {
                self.feed.resources.transfer.active = None;
                self.feed.resources.transfer.last = Some((id.into(), request.into(), "cancelled"));
            }
            Finish(request, response) if matches(request, true) && self.transfer_current(rt) => {
                let success =
                    response.is_some_and(|r| self.persist_delivery(rt, target, r).is_ok());
                self.feed.resources.transfer.active = None;
                self.feed.resources.transfer.last = Some((
                    id.into(),
                    request.into(),
                    if success { "succeeded" } else { "failed" },
                ));
            }
            _ => return Err(UNAVAILABLE.into()),
        }
        self.refresh_reader_appearance(rt)?;
        self.publish(rt)
    }

    fn persist_delivery(
        &self,
        rt: &mut Runtime,
        target: Target,
        response: &HttpResponseData,
    ) -> Result<(), String> {
        let active = self.feed.resources.transfer.active.as_ref().ok_or(UNAVAILABLE)?;
        let url = active.registration.exact_url();
        let expected = active.expected.as_ref().ok_or(UNAVAILABLE)?;
        if response.status != 200
            || response.truncated
            || response.bytes_read != response.body.len()
        {
            return Err(UNAVAILABLE.into());
        }
        let document = cavetto_host_feeds::parse_foundation(url, response.body.as_bytes())?;
        let value = rt.message(
            target,
            &json!({"type":"prepare_resource","value":{
                "sourceId":active.id,"url":url,"requestId":active.token,"document":document
            }}),
        )?;
        if !value.is_object() {
            return Err(UNAVAILABLE.into());
        }
        let bytes = serde_json::to_vec(&value).map_err(|_| UNAVAILABLE)?;
        if bytes.len() as u64 > MAX_SNAPSHOT {
            return Err(UNAVAILABLE.into());
        }
        let path = self.resource_path(url, &active.lease)?;
        storage::write_private_checked(&path, &bytes, || {
            let prior = storage::read_index(&path, MAX_SNAPSHOT)?
                .as_deref()
                .map(sha256_hex);
            if !self.transfer_current(rt) || &prior != expected {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        })
        .map_err(|_| UNAVAILABLE.into())
    }
}
