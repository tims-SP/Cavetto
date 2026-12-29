//! Spec: docs/specs/runtime-and-core.md (CON-EXCHANGE-LEASE, CTR-APP-ECOSYSTEM-ARCH)
//! In-process Article → Board → Files contracts for trusted host dispatch.
//!
//! The host supplies live subjects, verified provider declarations and user
//! decisions. Apps receive references and invocation results, never the registry.
//! Feature authorization is independent of permission to access the filesystem.

#[cfg(not(target_os = "wasi"))]
use crate::Subject;
#[cfg(not(target_os = "wasi"))]
use std::{
    collections::{BTreeSet, HashMap},
    io::{Read, Seek, SeekFrom},
    time::{Duration, Instant},
};
#[cfg(not(target_os = "wasi"))]
use uuid::Uuid;

// Local text slice budgets. Larger resources need a streaming representation.
pub const MAX_ARTICLE_BYTES: usize = 2 * 1024 * 1024;
#[cfg(not(target_os = "wasi"))]
const MAX_OWNER_BYTES: usize = 16 * 1024 * 1024;
#[cfg(not(target_os = "wasi"))]
const MAX_OWNER_ITEMS: usize = 128;
#[cfg(not(target_os = "wasi"))]
const MAX_LEASES_PER_APP: usize = 256;
#[cfg(not(target_os = "wasi"))]
const MAX_TTL: Duration = Duration::from_secs(3600);

/// Exact matches only. The typed calls below implement version 1 of each operation.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum Operation {
    Collect,
    Save,
}

#[cfg(not(target_os = "wasi"))]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ResourceKey {
    owner: Subject,
    key: String,
}

/// Identifies an immutable revision. Possession alone grants no read access.
#[cfg(not(target_os = "wasi"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceRef {
    source: ResourceKey,
    revision: Uuid,
}

pub const MAX_CHUNK_BYTES: usize = 64 * 1024;

/// Immutable temporary copy. Capture it on the owning worker, then move the
/// result into the registry. A failed preparation publishes no resource.
#[cfg(not(target_os = "wasi"))]
pub struct StreamSource {
    file: std::fs::File,
    len: usize,
}

#[cfg(not(target_os = "wasi"))]
impl StreamSource {
    pub fn capture(input: impl Read) -> Result<Self, String> {
        let mut file = tempfile::tempfile().map_err(|e| e.to_string())?;
        let len = std::io::copy(&mut input.take(MAX_OWNER_BYTES as u64 + 1), &mut file)
            .map_err(|e| e.to_string())? as usize;
        if len > MAX_OWNER_BYTES {
            return Err("stream exceeds owner budget".into());
        }
        Ok(Self { file, len })
    }
}

#[cfg(not(target_os = "wasi"))]
enum Content {
    Inline(Box<[u8]>),
    Stream(StreamSource),
}

#[cfg(not(target_os = "wasi"))]
impl Content {
    fn len(&self) -> usize {
        match self {
            Self::Inline(bytes) => bytes.len(),
            Self::Stream(source) => source.len,
        }
    }
}

#[cfg(not(target_os = "wasi"))]
struct Resource {
    revision: Uuid,
    content: Content,
}

#[cfg(not(target_os = "wasi"))]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Lease(Uuid);

#[cfg(not(target_os = "wasi"))]
struct Access {
    resource: ResourceRef,
    reader: Subject,
    expires: Instant,
    // At most one explicit save destination. A fresh nonce invalidates
    // outstanding requests even when the same provider is authorized again.
    save: Option<(Subject, Uuid)>,
}

/// One use. The provider may defer acceptance until its picker confirms a
/// destination. Dropping this value cancels the request without copying any data.
#[cfg(not(target_os = "wasi"))]
#[derive(Debug)]
pub struct SaveRequest {
    lease: Lease,
    delegation: Uuid,
}

#[cfg(not(target_os = "wasi"))]
#[derive(Default)]
pub struct Exchange {
    providers: BTreeSet<(Subject, Operation, u32)>,
    grants: BTreeSet<(Subject, Subject, Operation, u32)>,
    // Retain only the last Save v1 approval boundary for each live pair.
    // A revoke and regrant between Host frames still retires the old offer.
    save_epochs: HashMap<(Subject, Subject), Uuid>,
    resources: HashMap<ResourceKey, Resource>,
    leases: HashMap<Lease, Access>,
}

#[cfg(not(target_os = "wasi"))]
impl Exchange {
    pub fn register(
        &mut self,
        provider: &Subject,
        op: Operation,
        version: u32,
    ) -> Result<(), String> {
        if !provider.is_live() || version == 0 {
            return Err("invalid provider or contract version".into());
        }
        self.providers.insert((provider.clone(), op, version));
        Ok(())
    }

    pub fn providers(&self, op: Operation, version: u32) -> Vec<Subject> {
        self.providers
            .iter()
            .filter(|(p, o, v)| p.is_live() && *o == op && *v == version)
            .map(|(p, _, _)| p.clone())
            .collect()
    }

    /// Never pick the first registration or silently switch suppliers when
    /// the selected provider disappears. Discovery itself grants no authority.
    pub fn resolve(
        &self,
        op: Operation,
        version: u32,
        preferred: Option<&Subject>,
    ) -> Result<Subject, String> {
        if let Some(selected) = preferred {
            if selected.is_live() && self.providers.contains(&(selected.clone(), op, version)) {
                return Ok(selected.clone());
            }
            return Err("selected provider unavailable".into());
        }
        match self.providers(op, version).as_slice() {
            [only] => Ok(only.clone()),
            [] => Err("no compatible provider".into()),
            _ => Err("select a provider".into()),
        }
    }

    pub fn grant(
        &mut self,
        caller: &Subject,
        provider: &Subject,
        op: Operation,
        version: u32,
    ) -> Result<(), String> {
        if !caller.is_live()
            || !provider.is_live()
            || !self.providers.contains(&(provider.clone(), op, version))
        {
            return Err("feature unavailable for this generation or version".into());
        }
        let inserted = self.grants.insert((caller.clone(), provider.clone(), op, version));
        if inserted && op == Operation::Save && version == 1 {
            self.save_epochs.insert((caller.clone(), provider.clone()), Uuid::new_v4());
        }
        Ok(())
    }

    /// Inspect the current grant for this exact caller, provider and contract.
    /// A positive read does not create or extend a resource lease. Each use
    /// must still validate live authority at execution time.
    pub fn has_grant(
        &self,
        caller: &Subject,
        provider: &Subject,
        op: Operation,
        version: u32,
    ) -> bool {
        caller.is_live()
            && provider.is_live()
            && self
                .grants
                .contains(&(caller.clone(), provider.clone(), op, version))
    }

    /// Host correlation for the last Save v1 grant or revocation of this
    /// live pair. Reading it does not imply a current grant.
    pub fn save_epoch(&self, caller: &Subject, provider: &Subject) -> Option<[u8; 16]> {
        if !caller.is_live() || !provider.is_live() {
            return None;
        }
        self.save_epochs.get(&(caller.clone(), provider.clone())).map(|epoch| *epoch.as_bytes())
    }

    pub(crate) fn authorize(
        &self,
        caller: &Subject,
        provider: &Subject,
        op: Operation,
    ) -> Result<(), String> {
        if !self.has_grant(caller, provider, op, 1) {
            return Err("operation denied".into());
        }
        Ok(())
    }

    pub fn revoke(&mut self, caller: &Subject, provider: &Subject, op: Operation, version: u32) {
        let removed = self.grants.remove(&(caller.clone(), provider.clone(), op, version));
        if removed && op == Operation::Save && version == 1 {
            self.save_epochs.insert((caller.clone(), provider.clone()), Uuid::new_v4());
        }
        if version != 1 {
            return;
        }
        match op {
            Operation::Collect => self
                .leases
                .retain(|_, a| &a.resource.source.owner != caller || &a.reader != provider),
            Operation::Save => {
                for access in self.leases.values_mut() {
                    if &access.reader == caller
                        && access.save.as_ref().is_some_and(|(p, _)| p == provider)
                    {
                        access.save = None;
                    }
                }
            }
        }
    }

    /// Publishing changed bytes invalidates existing leases for this resource.
    /// A failed update leaves the previous revision and its readers intact.
    pub fn publish(
        &mut self,
        owner: &Subject,
        key: &str,
        bytes: Vec<u8>,
    ) -> Result<ResourceRef, String> {
        if bytes.len() > MAX_ARTICLE_BYTES {
            return Err("article exceeds inline limit".into());
        }
        self.publish_content(owner, key, Content::Inline(bytes.into_boxed_slice()))
    }

    pub fn publish_stream(
        &mut self,
        owner: &Subject,
        key: &str,
        source: StreamSource,
    ) -> Result<ResourceRef, String> {
        self.publish_content(owner, key, Content::Stream(source))
    }

    fn publish_content(
        &mut self,
        owner: &Subject,
        key: &str,
        content: Content,
    ) -> Result<ResourceRef, String> {
        if !owner.is_live() || key.is_empty() || key.len() > 1024 {
            return Err("invalid resource or owner".into());
        }
        let source = ResourceKey {
            owner: owner.clone(),
            key: key.to_owned(),
        };
        if let Some(old) = self.resources.get(&source) {
            if matches!((&old.content, &content), (Content::Inline(a), Content::Inline(b)) if a == b)
            {
                return Ok(ResourceRef {
                    source,
                    revision: old.revision,
                });
            }
        }
        let mut size = content.len();
        let mut count = 1;
        for (k, r) in &self.resources {
            if &k.owner == owner && k != &source {
                size += r.content.len();
                count += 1;
            }
        }
        if size > MAX_OWNER_BYTES || count > MAX_OWNER_ITEMS {
            return Err("article budget exhausted".into());
        }
        let revision = Uuid::new_v4();
        self.resources
            .insert(source.clone(), Resource { revision, content });
        self.leases.retain(|_, a| a.resource.source != source);
        Ok(ResourceRef { source, revision })
    }

    fn content(&self, resource: &ResourceRef) -> Result<&[u8], String> {
        match self.lookup(resource)? {
            Content::Inline(bytes) => Ok(bytes),
            Content::Stream(_) => Err("pull stream data in bounded ranges".into()),
        }
    }

    fn lookup(&self, resource: &ResourceRef) -> Result<&Content, String> {
        self.resources
            .get(&resource.source)
            .filter(|r| r.revision == resource.revision)
            .map(|r| &r.content)
            .ok_or_else(|| "article revision unavailable".into())
    }

    pub fn unpublish(&mut self, owner: &Subject, resource: &ResourceRef) -> Result<(), String> {
        if !owner.is_live() || &resource.source.owner != owner {
            return Err("article owner required".into());
        }
        self.lookup(resource)?;
        self.resources.remove(&resource.source);
        self.leases.retain(|_, a| &a.resource != resource);
        Ok(())
    }

    pub fn collect(
        &mut self,
        feed: &Subject,
        board: &Subject,
        resource: &ResourceRef,
        ttl: Duration,
    ) -> Result<Lease, String> {
        self.authorize(feed, board, Operation::Collect)?;
        if &resource.source.owner != feed || ttl.is_zero() || ttl > MAX_TTL {
            return Err("invalid article owner or lease lifetime".into());
        }
        self.lookup(resource)?;
        let now = Instant::now();
        self.leases.retain(|_, a| a.expires > now);
        for subject in [feed, board] {
            if self
                .leases
                .values()
                .filter(|a| &a.reader == subject || &a.resource.source.owner == subject)
                .count()
                >= MAX_LEASES_PER_APP
            {
                return Err("lease budget exhausted".into());
            }
        }
        let lease = Lease(Uuid::new_v4());
        self.leases.insert(
            lease.clone(),
            Access {
                resource: resource.clone(),
                reader: board.clone(),
                expires: now + ttl,
                save: None,
            },
        );
        Ok(lease)
    }

    fn access(&self, lease: &Lease) -> Result<&Access, String> {
        let access = self
            .leases
            .get(lease)
            .filter(|a| a.expires > Instant::now())
            .ok_or_else(|| "inactive resource lease".to_string())?;
        self.authorize(
            &access.resource.source.owner,
            &access.reader,
            Operation::Collect,
        )?;
        Ok(access)
    }

    pub fn read(&self, reader: &Subject, lease: &Lease) -> Result<&[u8], String> {
        let access = self.access(lease)?;
        if &access.reader != reader {
            return Err("resource reader mismatch".into());
        }
        self.content(&access.resource)
    }

    /// One request pulls at most 64 KiB. No producer runs ahead of the reader.
    /// The lease and live authority are checked on every range. EOF is empty.
    pub fn read_chunk(
        &mut self,
        reader: &Subject,
        lease: &Lease,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<u8>, String> {
        let access = self.access(lease)?;
        if &access.reader != reader || !(1..=MAX_CHUNK_BYTES).contains(&limit) {
            return Err("invalid reader or chunk size".into());
        }
        let content = self.lookup(&access.resource)?;
        let count = content
            .len()
            .checked_sub(offset)
            .ok_or("offset past end")?
            .min(limit);
        match content {
            Content::Inline(bytes) => Ok(bytes[offset..offset + count].to_vec()),
            Content::Stream(source) => {
                let mut file = &source.file;
                file.seek(SeekFrom::Start(offset as u64))
                    .map_err(|e| e.to_string())?;
                let mut bytes = vec![0; count];
                file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
                Ok(bytes)
            }
        }
    }

    /// The source owner explicitly permits one Files provider to receive a copy.
    /// Board's invocation grant alone cannot extend its read lease.
    pub fn delegate_save(
        &mut self,
        owner: &Subject,
        lease: &Lease,
        provider: &Subject,
    ) -> Result<(), String> {
        let access = self.access(lease)?;
        if &access.resource.source.owner != owner {
            return Err("article owner required".into());
        }
        self.authorize(&access.reader, provider, Operation::Save)?;
        self.leases.get_mut(lease).unwrap().save = Some((provider.clone(), Uuid::new_v4()));
        Ok(())
    }

    fn save_access(&self, provider: &Subject, lease: &Lease) -> Result<(&Access, Uuid), String> {
        let access = self.access(lease)?;
        self.authorize(&access.reader, provider, Operation::Save)?;
        let (_, nonce) = access
            .save
            .as_ref()
            .filter(|(p, _)| p == provider)
            .ok_or_else(|| "save destination not delegated".to_string())?;
        Ok((access, *nonce))
    }

    pub fn request_save(
        &self,
        board: &Subject,
        provider: &Subject,
        lease: &Lease,
    ) -> Result<SaveRequest, String> {
        let (access, delegation) = self.save_access(provider, lease)?;
        if board != &access.reader {
            return Err("save caller mismatch".into());
        }
        Ok(SaveRequest {
            lease: lease.clone(),
            delegation,
        })
    }

    /// Recheck live authority after user interaction. Delivery creates an
    /// independent copy for the provider's task. Revocation blocks new copies.
    pub fn accept_save(&self, provider: &Subject, request: SaveRequest) -> Result<Vec<u8>, String> {
        let (access, nonce) = self.save_access(provider, &request.lease)?;
        if nonce != request.delegation {
            return Err("save delegation changed".into());
        }
        Ok(self.content(&access.resource)?.to_vec())
    }

    /// Host cleanup. Releases the reader and any delegated save rights together.
    pub fn release(&mut self, lease: &Lease) {
        self.leases.remove(lease);
    }

    pub fn retire(&mut self, subject: &Subject) {
        self.providers.retain(|(p, _, _)| p != subject);
        self.grants
            .retain(|(c, p, _, _)| c != subject && p != subject);
        self.save_epochs.retain(|(caller, provider), _| caller != subject && provider != subject);
        self.resources.retain(|k, _| &k.owner != subject);
        self.leases.retain(|_, access| {
            if access.save.as_ref().is_some_and(|(p, _)| p == subject) {
                access.save = None;
            }
            &access.resource.source.owner != subject && &access.reader != subject
        });
    }
}

#[cfg(all(test, not(target_os = "wasi")))]
mod tests {
    use super::*;
    use Operation::{Collect, Save};

    const TTL: Duration = Duration::from_secs(30);

    fn setup() -> (Exchange, Subject, Subject, Subject, ResourceRef, Lease) {
        let (feed, board, files) = (
            Subject::test("feed"),
            Subject::test("board"),
            Subject::test("files"),
        );
        let mut x = Exchange::default();
        x.register(&board, Collect, 1).unwrap();
        x.register(&files, Save, 1).unwrap();
        x.grant(&feed, &board, Collect, 1).unwrap();
        x.grant(&board, &files, Save, 1).unwrap();
        let article = x.publish(&feed, "id", b"v1".to_vec()).unwrap();
        let lease = x.collect(&feed, &board, &article, TTL).unwrap();
        (x, feed, board, files, article, lease)
    }

    #[test]
    fn exact_contract_and_provider_no_implicit_substitution() {
        let (mut x, feed, board, files, _, lease) = setup();
        let other = Subject::test("other");
        assert!(x.grant(&board, &other, Save, 1).is_err());
        x.register(&other, Save, 2).unwrap();
        x.grant(&board, &other, Save, 2).unwrap();
        assert!(x.has_grant(&board, &other, Save, 2));
        assert!(!x.has_grant(&board, &other, Save, 1));
        assert!(!x.has_grant(&board, &other, Collect, 2));
        assert!(!x.has_grant(&feed, &other, Save, 2));
        assert_eq!(x.resolve(Save, 1, None).unwrap(), files);
        assert!(x.resolve(Save, 1, Some(&other)).is_err());
        assert!(x.resolve(Save, 3, None).is_err());
        assert!(x.delegate_save(&feed, &lease, &other).is_err());
        x.register(&other, Save, 1).unwrap();
        assert_eq!(x.providers(Save, 1).len(), 2);
        assert!(x.resolve(Save, 1, None).is_err());
        assert_eq!(x.resolve(Save, 1, Some(&files)).unwrap(), files);
        assert!(x.delegate_save(&feed, &lease, &other).is_err());
        x.grant(&board, &other, Save, 1).unwrap();
        x.delegate_save(&feed, &lease, &files).unwrap();
        assert!(x.request_save(&board, &other, &lease).is_err());
        let request = x.request_save(&board, &files, &lease).unwrap();
        assert!(x.accept_save(&other, request).is_err());
        x.retire(&files);
        assert!(!x.has_grant(&board, &files, Save, 1));
        assert!(x.resolve(Save, 1, Some(&files)).is_err());
        assert_eq!(x.resolve(Save, 1, None).unwrap(), other);
        assert!(x.request_save(&board, &other, &lease).is_err());
        assert_eq!(x.read(&board, &lease).unwrap(), b"v1");
    }

    #[test]
    fn source_caller_and_provider_have_distinct_rights() {
        let (mut x, feed, board, files, article, lease) = setup();
        x.grant(&files, &board, Collect, 1).unwrap();
        assert!(x.collect(&files, &board, &article, TTL).is_err());
        assert!(x.read(&files, &lease).is_err());
        assert!(x.request_save(&board, &files, &lease).is_err());
        assert!(x.delegate_save(&board, &lease, &files).is_err());
        x.delegate_save(&feed, &lease, &files).unwrap();
        assert!(x.request_save(&feed, &files, &lease).is_err());
        let request = x.request_save(&board, &files, &lease).unwrap();
        let mut copy = x.accept_save(&files, request).unwrap();
        assert_eq!(copy, b"v1");
        copy.clear();
        assert_eq!(x.read(&board, &lease).unwrap(), b"v1");
        x.release(&lease);
        assert!(x.read(&board, &lease).is_err());
    }

    #[test]
    fn regrant_does_not_restore_pending_picker_or_retired_handles() {
        let (mut x, feed, board, files, _, lease) = setup();
        x.delegate_save(&feed, &lease, &files).unwrap();
        let stale = x.request_save(&board, &files, &lease).unwrap();
        x.revoke(&board, &files, Save, 1);
        assert!(!x.has_grant(&board, &files, Save, 1));
        x.grant(&board, &files, Save, 1).unwrap();
        assert!(x.has_grant(&board, &files, Save, 1));
        assert!(x.request_save(&board, &files, &lease).is_err());
        x.delegate_save(&feed, &lease, &files).unwrap();
        assert!(x.accept_save(&files, stale).is_err());
        let request = x.request_save(&board, &files, &lease).unwrap();
        x.revoke(&feed, &board, Collect, 1);
        x.grant(&feed, &board, Collect, 1).unwrap();
        assert!(x.accept_save(&files, request).is_err());
        assert!(x.read(&board, &lease).is_err());
    }

    #[test]
    fn fresh_generation_of_same_app_has_no_rights_to_previous_leases() {
        let (mut x, feed, board, files, _, lease) = setup();
        let reopened = Subject::test("board");
        assert!(!x.has_grant(&reopened, &files, Save, 1));
        x.delegate_save(&feed, &lease, &files).unwrap();
        let pending = x.request_save(&board, &files, &lease).unwrap();
        x.register(&reopened, Collect, 1).unwrap();
        x.grant(&feed, &reopened, Collect, 1).unwrap();
        x.grant(&reopened, &files, Save, 1).unwrap();
        assert!(x.read(&reopened, &lease).is_err());
        assert!(x.request_save(&reopened, &files, &lease).is_err());
        x.retire(&board);
        assert!(x.accept_save(&files, pending).is_err());
        assert_eq!(x.providers(Collect, 1), vec![reopened]);
    }

    #[test]
    fn changed_or_expired_article_rejected_at_handoff() {
        let (mut x, feed, board, files, article, lease) = setup();
        x.delegate_save(&feed, &lease, &files).unwrap();
        let request = x.request_save(&board, &files, &lease).unwrap();
        assert_eq!(x.publish(&feed, "id", b"v1".to_vec()).unwrap(), article);
        let current = x.publish(&feed, "id", b"v2".to_vec()).unwrap();
        assert!(x.accept_save(&files, request).is_err());
        assert!(x.collect(&feed, &board, &article, TTL).is_err());
        assert!(x.unpublish(&feed, &article).is_err());
        let fresh = x.collect(&feed, &board, &current, TTL).unwrap();
        x.delegate_save(&feed, &fresh, &files).unwrap();
        let pending = x.request_save(&board, &files, &fresh).unwrap();
        x.leases.get_mut(&fresh).unwrap().expires = Instant::now();
        assert!(x.read(&board, &fresh).is_err());
        assert!(x.accept_save(&files, pending).is_err());
        assert!(x.collect(&feed, &board, &current, Duration::ZERO).is_err());
        assert!(x.collect(&feed, &board, &current, Duration::MAX).is_err());
        x.unpublish(&feed, &current).unwrap();
        assert!(x.collect(&feed, &board, &current, TTL).is_err());
    }

    #[test]
    fn bounded_publication_and_cleanup_are_owner_scoped() {
        let (mut x, feed, board, files, article, lease) = setup();
        assert!(x
            .publish(&feed, "id", vec![0; MAX_ARTICLE_BYTES + 1])
            .is_err());
        assert_eq!(x.read(&board, &lease).unwrap(), b"v1");
        for i in 1..MAX_OWNER_ITEMS {
            x.publish(&feed, &i.to_string(), vec![0]).unwrap();
        }
        assert!(x.publish(&feed, "extra", vec![]).is_err());
        let other = x.publish(&files, "id", vec![42]).unwrap();
        for _ in 1..MAX_LEASES_PER_APP {
            x.collect(&feed, &board, &article, TTL).unwrap();
        }
        assert!(x.collect(&feed, &board, &article, TTL).is_err());
        x.retire(&feed);
        assert!(x.leases.is_empty());
        assert_eq!(x.resources.len(), 1);
        assert_eq!(x.content(&other).unwrap(), &[42]);
    }
}
