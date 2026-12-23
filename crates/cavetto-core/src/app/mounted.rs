//! Host-only verification of an installed envelope and registration of its live runtime.
use super::{AppInfo, InstalledApp};
use crate::{
    execution::SourceGeneration,
    package::{Manifest, Source},
    Core, RunningOrigin, SignedReleaseIdentity, Subject,
};
use cavetto_install::sha256;
use sha2::{Digest, Sha256};
use std::sync::Arc;

impl Core {
    /// Reverify a stopped, stable installation under the host's independent
    /// publisher pin and take its real launch lease. The host obtains the pin
    /// from its trusted policy before accepting the supplied envelope.
    ///
    /// # Errors
    /// Rejects digest-only trust, incompatible or mismatched selections,
    /// unavailable installations and leases already held by another launch.
    pub fn begin_verified_mount(
        &mut self,
        envelope: &[u8],
        source: Source<'_>,
    ) -> Result<Arc<InstalledApp>, String> {
        let Source::Ed25519 {
            signature,
            public_key,
            ..
        } = source
        else {
            return Err("mounted releases require an independent publisher signature".into());
        };
        let (manifest, payload) = Manifest::inspect(envelope, source)?;
        let id = &manifest.app;
        if self.running.contains_key(id) {
            return Err("app is already active".into());
        }
        let release = self.store.active(id)?;
        if self.manifest(id)? != manifest
            || release.publisher != manifest.publisher
            || release.version != manifest.version
            || release.schema != manifest.schema
            || release.artifact != payload
        {
            return Err("installed release does not match the verified envelope".into());
        }
        self.check_launch(&manifest)?;
        let script = std::str::from_utf8(payload).map_err(|_| "invalid installed JavaScript")?;
        let authority_root = self.store.data_dir(id)?;
        let source_digest = sha256(payload);
        let mut signed = Sha256::new();
        signed.update(envelope);
        signed.update(signature);
        let identity = SignedReleaseIdentity {
            publisher: sha256(public_key),
            digest: format!("{:x}", signed.finalize()),
            version: release.version,
        };
        let sidecar = serde_json::json!({
            "artifact_id": id,
            "artifact_digest": source_digest,
            "installation": release.installation,
            "version": release.version,
        })
        .to_string();
        let info = AppInfo {
            id: id.clone(),
            name: id.clone(),
            publisher: identity.publisher.clone(),
            version: identity.version,
            capabilities: manifest.capabilities,
            digest: identity.digest.clone(),
        };
        let lease = self
            .store
            .start_verified_mount(id, identity)
            .map_err(crate::install::err)?;
        let sandbox_dir = self.store.business_dir(id)?;
        Ok(Arc::new(InstalledApp {
            info,
            installation: release.installation,
            source: script.into(),
            sandbox_dir,
            authority_root,
            resource_review: manifest.resource_review,
            protected_profile: None,
            needs_confirmation: false,
            manifest: sidecar,
            lease,
        }))
    }

    /// Register the actual live generation produced by the host using this
    /// Core's verified launch lease. Core and the runtime share the generation
    /// and gateway. The host closes the runtime and Core registration together.
    /// Registration does not approve any cross-application operation.
    ///
    /// # Errors
    /// Rejects duplicate registration, foreign installations and leases,
    /// retired generations and mismatched declarations or selected bytes.
    pub fn register_verified_mount(
        &mut self,
        launch: &Arc<InstalledApp>,
        generation: &SourceGeneration,
    ) -> Result<Subject, String> {
        let subject = generation.subject();
        let app = subject.app();
        if self.running.contains_key(app) || !launch.owns_launch_subject(subject) {
            return Err("foreign, retired, or already registered runtime generation".into());
        }
        let release = self.store.active(app)?;
        let manifest = self.manifest(app)?;
        if subject.installation() != release.installation
            || subject.version() != release.version
            || generation.declarations() != manifest.capabilities
            || launch.source.as_bytes() != release.artifact
            || launch.sandbox_dir != self.store.business_dir(app)?
            || !self.store.claim_verified_mount(&launch.lease, subject)
        {
            return Err("runtime generation does not match this verified installation".into());
        }
        self.register_running(
            subject.clone(),
            generation.gateway(),
            Some(manifest),
            RunningOrigin::Runtime(launch.clone()),
        )
    }
}
