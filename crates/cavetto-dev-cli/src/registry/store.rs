//! The immutable package files are the index. Build metadata is derived
//! from independently verified bytes on every start, never from a side DB.
use super::{write_new, Release, Serve, CATALOG_LIMIT, STAGING};
use anyhow::{ensure, Context, Result};
use cavetto_core::app::{self, AppInfo};
use cavetto_install::Lease;
use cavetto_registry_client::MAX_RELEASES;
use hyper::StatusCode;
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const MAX_STORAGE: u64 = 512 * 1024 * 1024;

pub(super) struct Store {
    root: PathBuf,
    pins: BTreeMap<String, Vec<u8>>,
    entries: BTreeMap<Release, AppInfo>,
    unconfirmed: Option<Release>,
    used: u64,
    _lease: Lease,
}

fn directory(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(path)?;
    ensure!(
        path.symlink_metadata()?.is_dir(),
        "expected private registry directory"
    );
    Ok(())
}

fn filename(release: &Release) -> String {
    format!("app-{}-v{}.cavetto", release.id(), release.version())
}

fn from_filename(name: &str) -> Option<Release> {
    let (id, version) = name
        .strip_prefix("app-")?
        .strip_suffix(".cavetto")?
        .rsplit_once("-v")?;
    Release::parse(id, version)
}

impl Store {
    pub(super) fn open(options: &Serve) -> Result<Self> {
        let mut pins = BTreeMap::new();
        for entry in &options.trust {
            let (id, public) = entry
                .split_once('=')
                .context("expected APP_ID=PUBLIC_KEY_FILE")?;
            app::validate_release(id, 1)?;
            let public = app::read_public_key(Path::new(public))?;
            ensure!(
                pins.insert(id.to_owned(), public).is_none(),
                "duplicate application pin"
            );
        }
        ensure!(!pins.is_empty(), "at least one publisher pin is required");
        directory(&options.root)?;
        let lock = options.root.join("registry.lock");
        let lease = Lease::acquire(&lock)
            .map_err(|_| anyhow::anyhow!("registry store unavailable or busy"))?;
        let root = options.root.join("objects");
        directory(&root)?;
        let mut store = Self {
            root,
            pins,
            entries: BTreeMap::new(),
            unconfirmed: None,
            used: 0,
            _lease: lease,
        };
        for entry in fs::read_dir(&store.root)? {
            let file = entry?;
            let name = file
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("invalid registry filename"))?;
            ensure!(
                file.file_type()?.is_file(),
                "unexpected registry object type"
            );
            if name.strip_prefix(STAGING).is_some_and(|suffix| {
                suffix.len() == 16 && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
            }) {
                // Ignore interrupted staging during discovery, but count
                // its space. Unexpected user files never authorize deletion.
                store.used = store
                    .used
                    .checked_add(file.metadata()?.len())
                    .filter(|size| *size <= MAX_STORAGE)
                    .context("registry storage limit exceeded")?;
                continue;
            }
            let release = from_filename(&name).context("invalid registry filename")?;
            store.index_object(release, &file.path())?;
        }
        Ok(store)
    }

    fn index_object(&mut self, release: Release, path: &Path) -> Result<()> {
        let bytes = app::read_package(path)?;
        ensure!(self.has_capacity(&bytes), "registry storage limit exceeded");
        let public = self
            .pins
            .get(release.id())
            .context("missing publisher pin for stored application")?;
        let info = release
            .verify(&bytes, public)
            .context("stored release failed verification")?;
        self.used += bytes.len() as u64;
        self.entries.insert(release, info);
        Ok(())
    }

    // Writes are serialized under the store lease. Resolve the previous
    // uncertain write before allocating space, even for a different release.
    fn reconcile(&mut self, requested: &Release) -> Result<()> {
        let release = self.unconfirmed.as_ref().unwrap_or(requested);
        let path = self.root.join(filename(release));
        if path.try_exists()? {
            // persist_noclobber may have succeeded before directory sync failed.
            #[cfg(unix)]
            fs::File::open(&self.root)?.sync_all()?;
            self.index_object(release.clone(), &path)?;
        }
        self.unconfirmed = None;
        Ok(())
    }

    fn has_capacity(&self, bytes: &[u8]) -> bool {
        self.entries.len() < MAX_RELEASES && self.used + bytes.len() as u64 <= MAX_STORAGE
    }

    pub(super) fn list(&self) -> Result<Vec<u8>> {
        let applications: Vec<_> = self.entries.values().collect();
        let body = serde_json::to_vec(&json!({ "applications": applications }))?;
        ensure!(body.len() <= CATALOG_LIMIT, "registry index too large");
        Ok(body)
    }

    pub(super) fn download(&self, release: &Release) -> Result<Vec<u8>, StatusCode> {
        let expected = self.entries.get(release).ok_or(StatusCode::NOT_FOUND)?;
        let bytes = app::read_package(&self.root.join(filename(release)))
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let pin = self.pins.get(release.id()).ok_or(StatusCode::FORBIDDEN)?;
        let actual = release
            .verify(&bytes, pin)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if actual != *expected {
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        Ok(bytes)
    }

    pub(super) fn publish(
        &mut self,
        release: Release,
        bytes: &[u8],
    ) -> Result<(StatusCode, String), StatusCode> {
        let pin = self.pins.get(release.id()).ok_or(StatusCode::FORBIDDEN)?;
        let info = release
            .verify(bytes, pin)
            .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
        if !self.entries.contains_key(&release) {
            self.reconcile(&release)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        }
        if let Some(existing) = self.entries.get(&release) {
            if existing != &info {
                return Err(StatusCode::CONFLICT);
            }
            // A lost upload response is safe to retry. Never acknowledge
            // an object which has disappeared or changed on disk.
            self.download(&release)?;
            return Ok((StatusCode::OK, info.digest));
        }
        if !self.has_capacity(bytes) {
            return Err(StatusCode::INSUFFICIENT_STORAGE);
        }
        if write_new(&self.root.join(filename(&release)), bytes).is_err() {
            self.unconfirmed = Some(release);
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        let digest = info.digest.clone();
        self.used += bytes.len() as u64;
        self.entries.insert(release, info);
        Ok((StatusCode::CREATED, digest))
    }
}

#[cfg(test)]
mod tests;
