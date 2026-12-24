//! Host-owned resource identity for one installed execution generation.
//! Spec: docs/specs/runtime-and-core.md (CON-SOURCE-GENERATION).
//! Registrations carry exact request values. Approval belongs to the Gateway.

use super::SourceGeneration;
use crate::{package::ResourceReview, Core, Running, Subject};
use cavetto_capability_gateway::network::HttpScope;
use std::{collections::BTreeMap, fmt, sync::Arc};
use thiserror::Error;
use uuid::Uuid;

const MAX_REGISTRATIONS: usize = 256;
const MAX_VALUE_BYTES: usize = 4096;

/// A rejected registration update or lookup.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum ResourceRegistrationError {
    #[error("resource registration requires an active opted-in installation")]
    Denied,
    #[error("invalid resource registration")]
    Invalid,
    #[error("resource registration is no longer current")]
    Stale,
}

/// A registered candidate for a trusted review. Resolve its ID again against
/// the original live subject before approval, dispatch and delivery.
#[derive(Clone)]
pub struct RegisteredHttpResource {
    id: Uuid,
    exact_url: Arc<str>,
}

impl fmt::Debug for RegisteredHttpResource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RegisteredHttpResource")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl RegisteredHttpResource {
    /// Test one candidate against the registration format before submitting
    /// a collection. This neither contacts the server nor checks or grants
    /// access. Registration repeats the same check for every entry.
    pub fn supports_url(url: &str) -> bool {
        if !url.starts_with("https://")
            || url.len() > MAX_VALUE_BYTES
            || url.contains(['#', '\\'])
            || url.bytes().any(|byte| byte <= 32 || byte == 127)
        {
            return false;
        }
        let prefix = url.split_once('?').map_or(url, |(prefix, _)| prefix);
        HttpScope::new("GET", prefix).is_ok()
    }

    /// Host-issued identifier for this exact value in its owning generation.
    pub fn id(&self) -> Uuid {
        self.id
    }

    /// Original wire value, including the full path and query.
    pub fn exact_url(&self) -> &str {
        &self.exact_url
    }
}

#[derive(Default)]
pub(super) struct ResourceRegistrations(BTreeMap<String, RegisteredHttpResource>);

impl ResourceRegistrations {
    fn replace(
        &mut self,
        resources: &[(&str, &str)],
    ) -> Result<Vec<RegisteredHttpResource>, ResourceRegistrationError> {
        use ResourceRegistrationError::Invalid;

        if resources.len() > MAX_REGISTRATIONS {
            return Err(Invalid);
        }
        let mut next = BTreeMap::new();
        let mut registrations = Vec::with_capacity(resources.len());
        for &(key, url) in resources {
            if key.is_empty()
                || key.len() > MAX_VALUE_BYTES
                || key.chars().any(char::is_control)
                || next.contains_key(key)
                || !RegisteredHttpResource::supports_url(url)
            {
                return Err(Invalid);
            }
            let registration = self
                .0
                .get(key)
                .filter(|previous| previous.exact_url() == url)
                .cloned()
                .unwrap_or_else(|| RegisteredHttpResource {
                    id: Uuid::new_v4(),
                    exact_url: url.into(),
                });
            next.insert(key.to_owned(), registration.clone());
            registrations.push(registration);
        }
        self.0 = next;
        Ok(registrations)
    }

    fn resolve(&self, id: Uuid) -> Result<&RegisteredHttpResource, ResourceRegistrationError> {
        self.0
            .values()
            .find(|resource| resource.id == id)
            .ok_or(ResourceRegistrationError::Stale)
    }
}

fn owns_resource_registrations(running: &Running, subject: &Subject) -> bool {
    running.subject == *subject
        && subject.is_live()
        && running
            .manifest
            .as_ref()
            .is_some_and(|manifest| manifest.resource_review == Some(ResourceReview::V1))
}

impl Core {
    /// Replace the host-verified registrations for the active installation.
    /// Inputs are host-local keys and exact HTTPS URLs. Outputs retain input
    /// order and stable IDs for unchanged entries. A successful empty update
    /// removes every entry. This operation creates no authority to read.
    ///
    /// # Errors
    /// Rejects old, foreign, retired or undeclared installations and invalid
    /// snapshots. A rejected snapshot leaves all previous registrations intact.
    pub fn replace_http_resource_registrations(
        &mut self,
        subject: &Subject,
        resources: &[(&str, &str)],
    ) -> Result<Vec<RegisteredHttpResource>, ResourceRegistrationError> {
        self.running
            .get_mut(subject.app())
            .filter(|running| owns_resource_registrations(running, subject))
            .ok_or(ResourceRegistrationError::Denied)?
            .owner
            .resource_registrations
            .replace(resources)
    }

    /// Resolve an opaque ID in the original active installation.
    ///
    /// # Errors
    /// Rejects foreign or retired subjects and missing or replaced registration IDs.
    pub fn registered_http_resource(
        &self,
        subject: &Subject,
        id: Uuid,
    ) -> Result<&RegisteredHttpResource, ResourceRegistrationError> {
        self.running
            .get(subject.app())
            .filter(|running| owns_resource_registrations(running, subject))
            .ok_or(ResourceRegistrationError::Denied)?
            .owner
            .resource_registrations
            .resolve(id)
    }
}

impl SourceGeneration {
    /// Replace resource candidates for this verified signed installation.
    /// The host supplies keys and exact HTTPS URLs in the same contract as
    /// [Core::replace_http_resource_registrations].
    ///
    /// # Errors
    /// Rejects undeclared or retired installations, session-only sources and invalid snapshots.
    pub fn replace_http_resource_registrations(
        &mut self,
        resources: &[(&str, &str)],
    ) -> Result<Vec<RegisteredHttpResource>, ResourceRegistrationError> {
        if !self.declares_resource_review_v1() {
            return Err(ResourceRegistrationError::Denied);
        }
        self.resource_registrations.replace(resources)
    }

    /// Resolve an ID in this exact active signed generation.
    ///
    /// # Errors
    /// Rejects retired or undeclared sources and missing or replaced registration IDs.
    pub fn registered_http_resource(
        &self,
        id: Uuid,
    ) -> Result<&RegisteredHttpResource, ResourceRegistrationError> {
        if !self.declares_resource_review_v1() {
            return Err(ResourceRegistrationError::Denied);
        }
        self.resource_registrations.resolve(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{execution::ConfirmedReadError, package::Manifest};

    const A: &str = "https://example.org/resource?condition=a";
    const B: &str = "https://example.org/resource?condition=b";

    fn install(core: &mut Core, app: &str, enabled: bool) -> Subject {
        let mut manifest = Manifest::new(app, "local-test", if enabled { 3 } else { 2 }, 1);
        manifest.capabilities.push("file.picker".into());
        if enabled {
            manifest.resource_review = Some(ResourceReview::V1);
        }
        let bytes = manifest.pack(b"isolated installed resource registration").unwrap();
        core.import_package(&bytes, &cavetto_install::sha256(&bytes))
            .unwrap();
        core.activate(app, |_| Ok(())).unwrap()
    }

    #[test]
    fn individual_candidate_checks_match_registration_without_changing_the_registry() {
        let root = tempfile::tempdir().unwrap();
        let mut core = Core::open(root.path()).unwrap();
        let owner = install(&mut core, "resource-owner", true);
        let current = core.replace_http_resource_registrations(&owner, &[("current", A)]).unwrap();
        for (url, expected) in [
            (A, true),
            (B, true),
            ("http://example.org/resource", false),
            ("https://example.org/path%2Fmore", false),
            ("https://example.org/resource#fragment", false),
            ("https://example.org/resource?value=one two", false),
        ] {
            assert_eq!(RegisteredHttpResource::supports_url(url), expected);
            assert_eq!(core.registered_http_resource(&owner, current[0].id()).unwrap().exact_url(), A);
        }
        assert!(core.review_http_read(&owner, A).is_err());
        for url in [A, B, "https://example.org/path%2Fmore"] {
            let offered = RegisteredHttpResource::supports_url(url);
            assert_eq!(core.replace_http_resource_registrations(&owner, &[("key", url)]).is_ok(), offered);
        }
    }

    #[test]
    fn registrations_are_exact_atomic_and_live_generation_bound() {
        use ResourceRegistrationError::{Denied, Invalid, Stale};

        let root = tempfile::tempdir().unwrap();
        let mut core = Core::open(root.path()).unwrap();
        let subject = install(&mut core, "resource-owner", true);
        let other = install(&mut core, "other-resource-owner", true);
        let old = install(&mut core, "legacy-owner", false);
        assert_eq!(
            core.replace_http_resource_registrations(&old, &[("source", A)]).unwrap_err(),
            Denied
        );

        let initial = core
            .replace_http_resource_registrations(&subject, &[("source", A), ("other-key", A)])
            .unwrap();
        let [first, unchanged] = initial.as_slice() else {
            panic!("expected two registered resources in input order");
        };
        assert_ne!(first.id(), unchanged.id());
        assert_eq!(first.exact_url(), A);
        assert!(!format!("{first:?}").contains("condition="));
        assert_eq!(
            core.review_http_read(&subject, A).unwrap_err(),
            ConfirmedReadError::Denied
        );
        assert_eq!(core.registered_http_resource(&other, first.id()).unwrap_err(), Stale);

        for rejected in [
            [("source", B), ("source", A)],
            [("source", B), ("invalid", "http://example.org/resource")],
            [("source", B), ("invalid", "https://user:pass@example.org/resource")],
            [("source", B), ("invalid", "https://example.org/resource#fragment")],
        ] {
            assert_eq!(
                core.replace_http_resource_registrations(&subject, &rejected).unwrap_err(),
                Invalid
            );
            assert_eq!(
                core.registered_http_resource(&subject, first.id()).unwrap().exact_url(),
                A
            );
        }

        let same = core
            .replace_http_resource_registrations(&subject, &[("source", A), ("other-key", A)])
            .unwrap()
            .remove(0);
        assert_eq!(first.id(), same.id());
        let changed = core
            .replace_http_resource_registrations(&subject, &[("source", B), ("other-key", A)])
            .unwrap()
            .remove(0);
        assert_eq!(
            core.registered_http_resource(&subject, unchanged.id()).unwrap().exact_url(),
            A
        );
        assert_ne!(first.id(), changed.id());
        assert_eq!(core.registered_http_resource(&subject, first.id()).unwrap_err(), Stale);
        assert_eq!(core.registered_http_resource(&subject, changed.id()).unwrap().exact_url(), B);

        let restored = core
            .replace_http_resource_registrations(&subject, &[("source", A)])
            .unwrap()
            .remove(0);
        assert_ne!(restored.id(), first.id());
        assert_eq!(core.registered_http_resource(&subject, changed.id()).unwrap_err(), Stale);
        assert!(core.replace_http_resource_registrations(&subject, &[]).unwrap().is_empty());
        assert_eq!(core.registered_http_resource(&subject, restored.id()).unwrap_err(), Stale);

        let before_reload = core
            .replace_http_resource_registrations(&subject, &[("source", A)])
            .unwrap()
            .remove(0);
        let next = core.reload(&subject, |_| Ok(())).unwrap();
        assert_eq!(
            core.registered_http_resource(&subject, before_reload.id()).unwrap_err(),
            Denied
        );
        assert_eq!(
            core.registered_http_resource(&next, before_reload.id()).unwrap_err(),
            Stale
        );
    }
}
