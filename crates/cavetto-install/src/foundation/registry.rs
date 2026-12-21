use super::{hash, read, verify, write, Package, Result, MAX_PACKAGE, ROLES};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Revision {
    version: u64,
    digest: String,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct State {
    publisher: String,
    installation: String,
    grant_epoch: u64,
    highest: Option<Revision>,
    active: Option<Revision>,
    previous: Option<Revision>,
    pending: Option<Revision>,
    trial: Option<Revision>,
    recovery: Option<String>,
    // Old readers must reject incomplete deletions but can still read a
    // normal record once cleanup has finished.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    deletion_pending: bool,
}

fn valid_digest(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit())
}

fn load(root: &Path) -> Result<State> {
    let state: State = serde_json::from_slice(&read(&root.join("installation.json"), 16384)?)
        .map_err(|e| format!("invalid installation record: {e}"))?;
    if !valid_digest(&state.publisher) || !valid_digest(&state.installation) {
        return Err("invalid installation identity".into());
    }
    if state.deletion_pending
        && (state.active.is_some() || state.pending.is_some() || state.trial.is_some())
    {
        return Err("data deletion conflicts with a selected release".into());
    }
    if state.grant_epoch == 0
        || (state.pending.is_some() && state.trial.is_some())
        || (state.previous.is_some() && state.active.is_none())
    {
        return Err("invalid installation lifecycle".into());
    }
    for rev in [
        &state.highest,
        &state.active,
        &state.previous,
        &state.pending,
        &state.trial,
    ]
    .into_iter()
    .flatten()
    {
        if rev.version == 0 || !valid_digest(&rev.digest) {
            return Err("invalid release identity".into());
        }
    }
    for confirmed in state.active.iter().chain(&state.previous) {
        let highest = state
            .highest
            .as_ref()
            .ok_or("missing confirmed version pin")?;
        if confirmed.version > highest.version
            || (confirmed.version == highest.version && confirmed != highest)
        {
            return Err("inconsistent confirmed version pin".into());
        }
    }
    // A staged candidate below the pin is legal only for an explicit rollback.
    if let (Some(candidate), Some(highest)) = (
        state.pending.as_ref().or(state.trial.as_ref()),
        &state.highest,
    ) {
        if state.previous.as_ref() != Some(candidate) {
            crate::check_version(
                candidate.version,
                highest.version,
                state.active.is_none() && candidate == highest,
            )
            .map_err(|error| error.to_string())?;
        }
    }
    Ok(state)
}

pub fn status(root: &Path) -> Result<Value> {
    serde_json::to_value(load(root)?).map_err(|e| e.to_string())
}

struct Registry {
    root: PathBuf,
    public: Vec<u8>,
    state: State,
    _lease: crate::Lease,
}

impl Registry {
    fn open(root: &Path, public: Vec<u8>, create: bool) -> Result<Self> {
        if create {
            fs::create_dir_all(root).map_err(|e| e.to_string())?;
        }
        let lease =
            crate::Lease::acquire(&root.join(".lock")).map_err(|error| error.to_string())?;
        let publisher = hash(&public);
        let state = if create
            && !root
                .join("installation.json")
                .try_exists()
                .map_err(|e| e.to_string())?
        {
            let mut nonce = [0; 32];
            SystemRandom::new()
                .fill(&mut nonce)
                .map_err(|_| "failed to generate installation identity")?;
            State {
                publisher: publisher.clone(),
                installation: hash(&nonce),
                grant_epoch: 1,
                highest: None,
                active: None,
                previous: None,
                pending: None,
                trial: None,
                recovery: None,
                deletion_pending: false,
            }
        } else {
            load(root)?
        };
        if state.publisher != publisher {
            return Err("publisher pin mismatch".into());
        }
        Ok(Self {
            root: root.into(),
            public,
            state,
            _lease: lease,
        })
    }

    fn persist(&self, state: &State) -> Result<()> {
        let data = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
        write(&self.root.join("installation.json"), &data, true)
    }

    fn path(&self, rev: &Revision) -> Result<PathBuf> {
        if !valid_digest(&rev.digest) {
            return Err("invalid release digest".into());
        }
        Ok(self
            .root
            .join("releases")
            .join(format!("{}.cavetto", rev.digest)))
    }

    fn checked_archive(&self, rev: &Revision) -> Result<Vec<u8>> {
        let bytes = read(&self.path(rev)?, MAX_PACKAGE)?;
        if hash(&bytes) != rev.digest {
            return Err("installed release digest mismatch".into());
        }
        Ok(bytes)
    }

    fn verified(&self, rev: &Revision) -> Result<Package> {
        let bytes = self.checked_archive(rev)?;
        let package = verify(&self.public, &bytes)?;
        if package.version != rev.version {
            return Err("installed release version mismatch".into());
        }
        Ok(package)
    }

    fn remove_releases(&self) -> io::Result<u64> {
        let releases = self.root.join("releases");
        match fs::symlink_metadata(&releases) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error),
            Ok(meta) if !meta.is_dir() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid releases directory",
                ))
            }
            Ok(_) => {}
        }
        let mut removed = 0;
        for entry in fs::read_dir(&releases)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".cavetto")) else {
                continue;
            };
            if !valid_digest(id)
                || !entry.file_type()?.is_file()
                || entry.metadata()?.len() > MAX_PACKAGE
            {
                continue;
            }
            let bytes = read(&entry.path(), MAX_PACKAGE).map_err(io::Error::other)?;
            if hash(&bytes) == id && verify(&self.public, &bytes).is_ok() {
                fs::remove_file(entry.path())?;
                removed += 1;
            }
        }
        #[cfg(unix)]
        fs::File::open(releases)?.sync_all()?;
        Ok(removed)
    }

    fn stage(&mut self, rev: Revision) -> Result<Value> {
        self.state.pending = Some(rev);
        self.state.trial = None;
        self.state.recovery = None;
        self.persist(&self.state)?;
        status(&self.root)
    }
}

/// Prepare an immutable version without executing the package. No release
/// becomes active until a Host explicitly reports a usable initial frame.
pub fn stage(root: &Path, key: &Path, package: &Path) -> Result<Value> {
    let public = read(key, 32)?;
    let bytes = read(package, MAX_PACKAGE)?;
    let verified = verify(&public, &bytes)?;
    let rev = Revision {
        version: verified.version,
        digest: hash(&bytes),
    };
    let mut registry = Registry::open(root, public, true)?;
    if registry.state.deletion_pending {
        return Err("app data deletion incomplete, retry uninstall with delete-app-data".into());
    }
    if let Some(highest) = &registry.state.highest {
        let restore = registry.state.active.is_none() && *highest == rev;
        crate::check_version(rev.version, highest.version, restore)
            .map_err(|error| error.to_string())?;
    }
    let releases = root.join("releases");
    fs::create_dir_all(&releases).map_err(|e| e.to_string())?;
    if !releases
        .symlink_metadata()
        .map_err(|e| e.to_string())?
        .is_dir()
    {
        return Err("invalid releases directory".into());
    }
    let path = registry.path(&rev)?;
    if path.exists() {
        // An interrupted stage may already have published identical bytes.
        // Never reuse unverified bytes even when the filename matches.
        if read(&path, MAX_PACKAGE)? != bytes {
            return Err("conflicting bytes in the installed release store".into());
        }
    } else {
        write(&path, &bytes, false)?;
    }
    registry.stage(rev)
}

pub fn rollback(root: &Path, key: &Path) -> Result<Value> {
    let mut registry = Registry::open(root, read(key, 32)?, false)?;
    let rev = registry
        .state
        .previous
        .clone()
        .ok_or("no rollback release")?;
    registry.verified(&rev)?;
    registry.stage(rev)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UninstallPolicy {
    RetainAppData,
    DeleteAppData,
}

/// Stop selection first. Only packages signed by this publisher and bearing
/// their content-addressed filenames are eligible for cleanup. Data, receipts
/// and independent exports remain under the same installation identity when
/// `RetainAppData` is chosen; `DeleteAppData` reclaims app sandbox and cache
/// directories while preserving `Cavetto Home` (`Documents/`, `Archive/`, `Exports/`)
/// and the minimal publisher/version tombstone in `installation.json`.
pub fn uninstall(root: &Path, key: &Path) -> Result<Value> {
    uninstall_with_policy(root, key, UninstallPolicy::RetainAppData)
}

pub fn uninstall_with_policy(root: &Path, key: &Path, policy: UninstallPolicy) -> Result<Value> {
    let mut registry = Registry::open(root, read(key, 32)?, false)?;
    if registry.state.deletion_pending && policy != UninstallPolicy::DeleteAppData {
        return Err("app data deletion incomplete, retry uninstall with delete-app-data".into());
    }
    let deletion = if policy == UninstallPolicy::DeleteAppData {
        Some(
            super::cleanup::Deletion::inspect(
                root,
                &registry.state.installation,
                registry.state.grant_epoch,
            )
            .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    registry.state.pending = None;
    registry.state.trial = None;
    registry.state.active = None;
    registry.state.previous = None;
    if !registry.state.deletion_pending {
        registry.state.grant_epoch = registry
            .state
            .grant_epoch
            .checked_add(1)
            .ok_or("grant epoch exhausted")?;
    }
    registry.state.deletion_pending = deletion.is_some();
    registry.state.recovery = None;
    registry.persist(&registry.state)?;
    let removed = registry
        .remove_releases()
        .map_err(|error| error.to_string())?;
    let Some(deletion) = deletion else {
        return Ok(json!({
            "packages_removed": removed,
            "data_policy": "retain",
            "cavetto_home_preserved": true,
            "installation": registry.state.installation,
        }));
    };
    let (reclaimed_bytes, reclaimed_files) =
        deletion.reclaim().map_err(|error| error.to_string())?;
    registry.state.deletion_pending = false;
    registry.persist(&registry.state)?;
    Ok(json!({
        "packages_removed": removed,
        "data_policy": "delete",
        "app_data_deleted": true,
        "cavetto_home_preserved": true,
        "reclaimed_bytes": reclaimed_bytes,
        "reclaimed_files": reclaimed_files,
        "installation": registry.state.installation,
    }))
}

pub struct Session {
    registry: Registry,
    package: Package,
    confirmation: OnceLock<Result<()>>,
}

impl Session {
    /// Keep an exclusive process lease and use one verified in-memory snapshot
    /// for all eight installed applications, even across reloads.
    pub fn begin(root: &Path, key: &Path) -> Result<Self> {
        let mut registry = Registry::open(root, read(key, 32)?, false)?;
        if registry.state.trial.take().is_some() {
            // No other Host can hold a live trial when this lock is acquired.
            registry.state.recovery = Some("previous trial stopped before first frame".into());
            registry.persist(&registry.state)?;
        }
        let mut package = None;
        if let Some(candidate) = registry.state.pending.take() {
            match registry.verified(&candidate) {
                Ok(verified) => {
                    registry.state.trial = Some(candidate);
                    package = Some(verified);
                }
                Err(err) => registry.state.recovery = Some(err),
            }
            registry.persist(&registry.state)?;
        }
        let package = match package {
            Some(p) => p,
            None => {
                let active = registry
                    .state
                    .active
                    .as_ref()
                    .ok_or("no active release, stage a verified package")?;
                registry.verified(active)?
            }
        };
        Ok(Self {
            registry,
            package,
            confirmation: OnceLock::new(),
        })
    }

    pub fn id(&self) -> &str {
        &self.registry.state.installation
    }
    pub fn version(&self) -> u64 {
        self.package.version
    }
    /// User data survives an uninstall. Authority from an old installation
    /// must not silently return when the publisher is installed again.
    pub fn grants_path(&self) -> PathBuf {
        self.data_dir()
            .join(format!("grants-{}.json", self.registry.state.grant_epoch))
    }

    pub fn data_dir(&self) -> PathBuf {
        self.registry.root.join("data").join(self.id())
    }

    pub fn source(&self, role: &str) -> Result<(&str, String)> {
        let app = self
            .package
            .apps
            .iter()
            .find(|app| app.role == role)
            .ok_or("unknown installed application")?;
        let manifest = json!({"artifact_id":format!("{}:release",app.role),
            "installation":format!("{}:{}:{}", self.id(), self.registry.state.grant_epoch, app.role),
            "artifact_digest":app.sha256,"build_profile":"release","version":self.version()});
        Ok((&app.source, manifest.to_string()))
    }

    pub fn sources(&self) -> Result<Vec<(&str, String)>> {
        ROLES.iter().map(|role| self.source(role)).collect()
    }

    pub fn skin(&self, role: &str) -> Result<Option<(&str, String)>> {
        let Some(app) = self.package.skins.iter().find(|app| app.role == role) else {
            return Ok(None);
        };
        let manifest = json!({"artifact_id":format!("{}:release",app.role),
            "installation":format!("{}:{}:{}", self.id(), self.registry.state.grant_epoch, app.role),
            "artifact_digest":app.sha256,"build_profile":"release","version":self.version()});
        Ok(Some((&app.source, manifest.to_string())))
    }

    /// True while a first-frame confirmation attempt is still outstanding.
    /// The result, including a persistence failure, is returned by
    /// `confirm_first_frame`. Do not enqueue a new attempt on every Web frame.
    pub fn needs_confirmation(&self) -> bool {
        self.registry.state.trial.is_some() && self.confirmation.get().is_none()
    }

    pub fn confirm_first_frame(&self) -> Result<()> {
        self.confirmation
            .get_or_init(|| {
                let mut next = self.registry.state.clone();
                if let Some(trial) = next.trial.take() {
                    // The frame proves the in-memory snapshot worked. Publish only
                    // if the same signed bytes and trial still exist on disk.
                    let archive = self.registry.checked_archive(&trial).map(drop);
                    if load(&self.registry.root)? != self.registry.state {
                        return Err("installation changed during trial".into());
                    }
                    if let Err(error) = archive {
                        next.recovery = Some(error.clone());
                        self.registry.persist(&next)?;
                        return Err(error);
                    }
                    if next
                        .highest
                        .as_ref()
                        .is_none_or(|old| old.version < trial.version)
                    {
                        next.highest = Some(trial.clone());
                    }
                    next.previous = next.active.replace(trial);
                    self.registry.persist(&next)?;
                }
                Ok(())
            })
            .clone()
    }
}
