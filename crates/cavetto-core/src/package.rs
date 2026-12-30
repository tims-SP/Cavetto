//! Trusted local distribution. An independent host pin covers the complete
//! package, including publisher, release identity, declarations and payload.
//! The envelope contains no filesystem paths and extraction executes no code.
#[cfg(not(target_os = "wasi"))]
use crate::{migration::BusinessFiles, Core, Subject};
use crate::exchange::Operation;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
#[cfg(not(target_os = "wasi"))]
use std::io::Read;
#[cfg(not(target_os = "wasi"))]
use std::path::Path;

pub use cavetto_install::Source;

const MAGIC: &[u8; 8] = b"CAVETTO\x01";
const HEADER: usize = MAGIC.len() + 4;
const MAX_MANIFEST: usize = 64 * 1024;
pub(crate) const MAX_PACKAGE: usize = 32 * 1024 * 1024;
#[cfg(not(target_os = "wasi"))]
const MAX_PLAN: usize = 128;

pub(crate) fn validate_app(app: &str) -> Result<(), String> {
    if app.is_empty()
        || app.len() > 128
        || !app.as_bytes()[0].is_ascii_alphanumeric()
        || !app
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err("invalid app id".into());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feature {
    pub operation: Operation,
    pub version: u32,
}

impl Feature {
    pub fn new(operation: Operation, version: u32) -> Self {
        Self { operation, version }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Requirement {
    Required,
    Recommended,
    Optional,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Phase {
    Install,
    Launch,
    OnDemand,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub provider: String,
    /// Explicit order of permitted substitutes. Empty means exact provider.
    pub alternatives: Vec<String>,
    pub feature: Feature,
    pub requirement: Requirement,
    pub phase: Phase,
}

impl Dependency {
    pub fn new(provider: &str, feature: Feature, requirement: Requirement, phase: Phase) -> Self {
        Self {
            provider: provider.into(),
            alternatives: Vec::new(),
            feature,
            requirement,
            phase,
        }
    }

    fn candidates(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.provider).chain(&self.alternatives)
    }
}

/// Opt-in to asking a trusted host to review one exact resource.
/// The declaration carries neither a resource nor a grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ResourceReview {
    version: u32,
}

impl ResourceReview {
    /// The first resource-review declaration version.
    pub const V1: Self = Self { version: 1 };

    pub(crate) fn deserialize_present<'de, D: serde::Deserializer<'de>>(
        input: D,
    ) -> Result<Option<Self>, D::Error> {
        Self::deserialize(input).map(Some)
    }
}

impl<'de> Deserialize<'de> for ResourceReview {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        use serde::de::{value::MapAccessDeserializer, MapAccess, Visitor};

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            version: u32,
        }

        struct ReviewVisitor;

        impl<'de> Visitor<'de> for ReviewVisitor {
            type Value = ResourceReview;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a resourceReview object with version 1")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                let fields = Fields::deserialize(MapAccessDeserializer::new(map))?;
                if fields.version != ResourceReview::V1.version {
                    return Err(serde::de::Error::custom("unsupported resourceReview version"));
                }
                Ok(ResourceReview::V1)
            }
        }

        input.deserialize_map(ReviewVisitor)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub app: String,
    pub publisher: String,
    pub version: u64,
    pub schema: u32,
    pub provides: Vec<Feature>,
    pub dependencies: Vec<Dependency>,
    pub capabilities: Vec<String>,
    /// A request declaration, separate from ambient capabilities.
    #[serde(
        default,
        rename = "resourceReview",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "ResourceReview::deserialize_present"
    )]
    pub resource_review: Option<ResourceReview>,
}

impl Manifest {
    pub fn new(app: &str, publisher: &str, version: u64, schema: u32) -> Self {
        Self {
            app: app.into(),
            publisher: publisher.into(),
            version,
            schema,
            provides: Vec::new(),
            dependencies: Vec::new(),
            capabilities: Vec::new(),
            resource_review: None,
        }
    }

    fn validate(&self) -> Result<(), String> {
        validate_app(&self.app)?;
        if self.publisher.trim().is_empty() || self.publisher.len() > 256 || self.version == 0 {
            return Err("invalid package identity".into());
        }
        let mut provided = BTreeSet::new();
        for feature in &self.provides {
            if feature.version == 0 || !provided.insert(feature) {
                return Err("invalid or duplicate feature".into());
            }
        }
        let mut requested = BTreeSet::new();
        for dependency in &self.dependencies {
            if dependency.feature.version == 0 || !requested.insert(dependency.feature) {
                return Err("invalid or duplicate dependency".into());
            }
            let mut ids = BTreeSet::new();
            for id in dependency.candidates() {
                validate_app(id)?;
                if *id == self.app || !ids.insert(id) {
                    return Err("invalid or duplicate dependency provider".into());
                }
            }
        }
        #[cfg(not(target_os = "wasi"))]
        {
            use cavetto_capability_gateway::{CAP_HTTP_CREATE_REVIEW, CAP_NET_HTTP};
            if self.capabilities.iter().any(|id| id == CAP_HTTP_CREATE_REVIEW)
                && (self.resource_review.is_some() || self.capabilities.iter().any(|id| id == CAP_NET_HTTP))
            {
                return Err("host-reviewed transfers require a separate declaration".into());
            }
        }
        let mut capabilities = BTreeSet::new();
        for id in &self.capabilities {
            if id.trim().is_empty() || !capabilities.insert(id) {
                return Err("invalid or duplicate capability".into());
            }
        }
        Ok(())
    }

    pub fn pack(&self, payload: &[u8]) -> Result<Vec<u8>, String> {
        self.validate()?;
        let body = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if body.len() > MAX_MANIFEST
            || payload.is_empty()
            || payload.len() > MAX_PACKAGE - HEADER - body.len()
        {
            return Err("invalid package length".into());
        }
        let mut bytes = Vec::with_capacity(HEADER + body.len() + payload.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&(body.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&body);
        bytes.extend_from_slice(payload);
        Ok(bytes)
    }

    /// Inspect signed bytes by the same validation used at installation.
    /// The trusted Host supplies the pin independently of the input. This
    /// neither installs the package nor authorizes starting it.
    pub fn inspect<'a>(bytes: &'a [u8], source: Source<'_>) -> Result<(Self, &'a [u8]), String> {
        Self::unpack(bytes, source)
    }

    pub(crate) fn unpack<'a>(
        bytes: &'a [u8],
        source: Source<'_>,
    ) -> Result<(Self, &'a [u8]), String> {
        if bytes.len() < HEADER || bytes.len() > MAX_PACKAGE || !bytes.starts_with(MAGIC) {
            return Err("unsupported or untrusted package".into());
        }
        let publisher = source.verify(bytes).map_err(|error| error.to_string())?;
        let len = u32::from_be_bytes(bytes[MAGIC.len()..HEADER].try_into().unwrap()) as usize;
        if len > MAX_MANIFEST || HEADER + len >= bytes.len() {
            return Err("invalid package length".into());
        }
        let manifest: Self =
            serde_json::from_slice(&bytes[HEADER..HEADER + len]).map_err(|e| e.to_string())?;
        manifest.validate()?;
        if publisher.is_some_and(|id| id != manifest.publisher) {
            return Err("key is not trusted for the declared publisher".into());
        }
        Ok((manifest, &bytes[HEADER + len..]))
    }
}

#[cfg(not(target_os = "wasi"))]
impl Core {
    pub fn import_file(&mut self, path: &Path, trusted_sha256: &str) -> Result<Manifest, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        if !file.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("package must be a regular file".into());
        }
        let mut bytes = Vec::new();
        file.take(MAX_PACKAGE as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        self.import_package(&bytes, trusted_sha256)
    }

    pub fn import_package(
        &mut self,
        bytes: &[u8],
        trusted_sha256: &str,
    ) -> Result<Manifest, String> {
        self.import_from(bytes, Source::Sha256(trusted_sha256))
    }

    pub fn import_from(&mut self, bytes: &[u8], source: Source<'_>) -> Result<Manifest, String> {
        let (manifest, payload) = Manifest::unpack(bytes, source)?;
        self.plan(&manifest, Phase::Install)?;
        let result = self.store.install_package(&manifest, payload, None);
        self.reconcile(&manifest.app);
        result?;
        Ok(manifest)
    }

    /// Only a stopped provider may migrate its private business files. The
    /// trusted transformer receives an isolated snapshot, never a writable path.
    pub fn migrate_package(
        &mut self,
        bytes: &[u8],
        source: Source<'_>,
        transform: impl FnOnce(BusinessFiles) -> Result<BusinessFiles, String>,
    ) -> Result<Manifest, String> {
        let (manifest, payload) = Manifest::unpack(bytes, source)?;
        if self.running.contains_key(&manifest.app) {
            return Err("stop the application before migration".into());
        }
        self.plan(&manifest, Phase::Install)?;
        self.store
            .install_package(&manifest, payload, Some(Box::new(transform)))?;
        Ok(manifest)
    }

    /// Recheck a live, host-bound package against the complete known role
    /// before offering a declaration change. No executable bytes leave Core.
    ///
    /// # Errors
    /// Rejects stale callers and records that fail selection or integrity checks.
    pub fn matches_active_package(
        &self,
        subject: &Subject,
        expected: &Manifest,
        payload: &[u8],
    ) -> Result<bool, String> {
        self.gateway(subject)?;
        if expected.app != subject.app() || expected.version != subject.version() {
            return Ok(false);
        }
        let release = self.store.active(subject.app())?;
        Ok(release.installation == subject.installation()
            && release.version == subject.version()
            && release.publisher == expected.publisher
            && release.schema == expected.schema
            && release.artifact == payload
            && self.running[subject.app()].manifest.as_ref() == Some(expected)
            && self.manifest(subject.app())? == *expected)
    }

    pub fn manifest(&self, app: &str) -> Result<Manifest, String> {
        self.store
            .manifest(app)?
            .ok_or_else(|| "release has no package manifest".into())
    }

    /// Provider-first order for an explicit Host launch. Discovery never starts
    /// code or implicitly grants access. Optional edges do not block launching.
    pub fn activation_plan(&self, app: &str) -> Result<Vec<String>, String> {
        self.plan(&self.manifest(app)?, Phase::Launch)
    }

    pub(crate) fn plan(&self, root: &Manifest, phase: Phase) -> Result<Vec<String>, String> {
        // Explicit stack and bounded graph traversal also handle cyclic input.
        let mut stack = vec![(root.clone(), false)];
        let mut visiting = BTreeSet::new();
        let mut done = BTreeSet::new();
        let mut order = Vec::new();
        while let Some((manifest, exiting)) = stack.pop() {
            if exiting {
                visiting.remove(&manifest.app);
                done.insert(manifest.app.clone());
                order.push(manifest.app);
                continue;
            }
            if done.contains(&manifest.app) {
                continue;
            }
            if !visiting.insert(manifest.app.clone()) {
                return Err(format!("dependency cycle at {}", manifest.app));
            }
            if done.len() + visiting.len() > MAX_PLAN {
                return Err("dependency plan too large".into());
            }
            let mut children = Vec::new();
            for dep in &manifest.dependencies {
                if dep.requirement != Requirement::Required
                    || dep.phase == Phase::OnDemand
                    || (phase == Phase::Install && dep.phase == Phase::Launch)
                {
                    continue;
                }
                let provider = dep
                    .candidates()
                    .find_map(|id| {
                        let provider = if id == &root.app {
                            root.clone()
                        } else {
                            self.manifest(id).ok()?
                        };
                        provider.provides.contains(&dep.feature).then_some(provider)
                    })
                    .ok_or_else(|| {
                        format!(
                            "missing compatible provider {} for {:?}",
                            dep.provider, dep.feature
                        )
                    })?;
                if children.len() + stack.len() >= MAX_PLAN {
                    return Err("dependency plan too large".into());
                }
                children.push((provider, false));
            }
            stack.push((manifest, true));
            stack.extend(children);
        }
        Ok(order)
    }

    pub(crate) fn check_launch(&self, manifest: &Manifest) -> Result<(), String> {
        self.plan(manifest, Phase::Launch)?;
        for dep in &manifest.dependencies {
            if dep.requirement == Requirement::Required && dep.phase == Phase::Launch {
                self.live_provider(dep, None)?;
            }
        }
        Ok(())
    }

    fn live_provider(
        &self,
        dep: &Dependency,
        selected: Option<&Subject>,
    ) -> Result<Subject, String> {
        for id in dep.candidates() {
            if let Some(app) = self.running.get(id) {
                if selected.is_some_and(|subject| subject != &app.subject) {
                    continue;
                }
                if app
                    .manifest
                    .as_ref()
                    .is_some_and(|m| m.provides.contains(&dep.feature))
                {
                    return self.exchange.resolve(
                        dep.feature.operation,
                        dep.feature.version,
                        Some(&app.subject),
                    );
                }
            }
        }
        Err(format!(
            "no active compatible provider for {:?}",
            dep.feature
        ))
    }

    fn declared_dependency(
        &self,
        caller: &Subject,
        feature: Feature,
    ) -> Result<&Dependency, String> {
        let app = self
            .running
            .get(caller.app())
            .filter(|r| r.subject == *caller)
            .ok_or("foreign or retired generation")?;
        app.manifest
            .as_ref()
            .and_then(|m| m.dependencies.iter().find(|d| d.feature == feature))
            .ok_or_else(|| "undeclared dependency".into())
    }

    pub fn resolve_dependency(
        &self,
        caller: &Subject,
        operation: Operation,
        version: u32,
    ) -> Result<Subject, String> {
        let dep = self.declared_dependency(caller, Feature::new(operation, version))?;
        self.live_provider(dep, None)
    }

    /// Resolve only the generation selected by the Host, without granting access.
    ///
    /// # Errors
    /// Rejects stale subjects, undeclared candidates and unavailable contracts.
    /// Never substitutes another provider or a newer generation of the same app.
    pub fn resolve_selected_dependency(
        &self,
        caller: &Subject,
        operation: Operation,
        version: u32,
        selected: &Subject,
    ) -> Result<Subject, String> {
        let dep = self.declared_dependency(caller, Feature::new(operation, version))?;
        self.live_provider(dep, Some(selected))
    }
}
