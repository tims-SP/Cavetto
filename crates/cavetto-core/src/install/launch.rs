//! A live VM owns an app-specific OS lease. The shorter store lease
//! serializes selecting, starting and confirming releases across processes.
use super::{Health, InstallStore, Revision};
use crate::{
    app::{self, AppError, AppInfo, Result},
    package::Manifest,
    SignedReleaseIdentity,
};
use cavetto_install::{InstallError, Lease};
use std::{
    io,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub(crate) struct AppLease {
    id: String,
    mounted: Option<VerifiedMount>,
    _lock: Lease,
}

struct VerifiedMount {
    release: SignedReleaseIdentity,
    registered: AtomicBool,
}

fn busy() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "application busy, stop its host before changing this installation",
    )
}

fn acquire(path: &Path) -> io::Result<Lease> {
    Lease::acquire(path).map_err(|error| match error {
        InstallError::LeaseBusy => busy(),
        other => io::Error::other(other),
    })
}

impl InstallStore {
    fn runtime_lock(&self, app: &str) -> io::Result<std::path::PathBuf> {
        let dir = self.dir(app).map_err(io::Error::other)?;
        self.runtime_lock_in(app, &dir)
    }

    fn runtime_lock_in(&self, app: &str, dir: &Path) -> io::Result<std::path::PathBuf> {
        if self.has_live_launch(app) {
            return Err(busy());
        }
        super::private_dir(dir)?;
        Ok(dir.join("runtime.lock"))
    }

    pub(super) fn ensure_idle(&self, app: &str) -> io::Result<()> {
        let dir = self.dir(app).map_err(io::Error::other)?;
        self.ensure_idle_in(app, &dir)
    }

    // Repair verifies a blocked directory directly. It still needs the same
    // per-VM exclusion as updates to an intact installation.
    pub(super) fn ensure_idle_in(&self, app: &str, dir: &Path) -> io::Result<()> {
        let path = self.runtime_lock_in(app, dir)?;
        // A VM may stop, but a new one cannot start while this process
        // holds the profile lease. Probe without creating files in a new app.
        match path.symlink_metadata() {
            Ok(_) => acquire(&path).map(drop),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn install_app(
        &mut self,
        manifest: &Manifest,
        bytes: &[u8],
        public_key: &[u8],
    ) -> Result<()> {
        if self.spaces.legacy_inline_installs {
            return Err(AppError::Invalid("signed apps require an isolated profile"));
        }
        // Pin only the independently supplied verification key, atomically
        // with the selected revision. No package or network key is trusted.
        let key = public_key
            .try_into()
            .map_err(|_| AppError::Invalid("invalid publisher key"))?;
        self.select(
            &manifest.app,
            &manifest.publisher,
            Revision::packaged(manifest, bytes, Some(key)),
            bytes,
            None,
        )
    }

    pub(crate) fn app_key(&self, app: &str) -> Result<[u8; 32]> {
        let (_, _, record) = self.installed(app).map_err(AppError::Store)?;
        record
            .latest
            .publisher_key
            .ok_or(AppError::Invalid("no trusted publisher key for this app"))
    }

    pub(crate) fn app_info(&self, id: &str) -> Result<AppInfo> {
        let (dir, _, record) = self.installed(id).map_err(AppError::Store)?;
        let release = record
            .active
            .ok_or(AppError::Invalid("app is not installed"))?;
        release.verified_app(&dir, id, &record.publisher)
    }

    pub(crate) fn has_live_launch(&self, app: &str) -> bool {
        self.launched
            .get(app)
            .is_some_and(|lease| lease.strong_count() != 0)
    }

    pub(crate) fn start_app(&mut self, app: &str) -> Result<(Arc<AppLease>, bool)> {
        let lock = acquire(&self.runtime_lock(app)?)?;
        let needs_confirmation = self.start_activation(app, true).map_err(AppError::Store)?;
        Ok((self.remember_launch(app, lock, None), needs_confirmation))
    }

    pub(crate) fn start_verified_mount(
        &mut self,
        app: &str,
        release: SignedReleaseIdentity,
    ) -> Result<Arc<AppLease>> {
        let (_, _, record) = self.installed(app).map_err(AppError::Store)?;
        if record.disabled || record.health != Health::Stable || record.latest.signed_app() {
            return Err(AppError::Invalid(
                "expected an approved, stable mount installation",
            ));
        }
        let lock = acquire(&self.runtime_lock(app)?)?;
        let mounted = VerifiedMount {
            release,
            registered: AtomicBool::new(false),
        };
        Ok(self.remember_launch(app, lock, Some(mounted)))
    }

    fn remember_launch(
        &mut self,
        app: &str,
        lock: Lease,
        mounted: Option<VerifiedMount>,
    ) -> Arc<AppLease> {
        let lease = Arc::new(AppLease {
            id: app.to_owned(),
            mounted,
            _lock: lock,
        });
        self.launched.retain(|_, lease| lease.strong_count() > 0);
        self.launched.insert(app.to_owned(), Arc::downgrade(&lease));
        lease
    }

    fn owns_launch(&self, lease: &Arc<AppLease>) -> bool {
        self.launched
            .get(&lease.id)
            .and_then(|weak| weak.upgrade())
            .is_some_and(|live| Arc::ptr_eq(&live, lease))
    }

    pub(crate) fn claim_verified_mount(
        &self,
        lease: &Arc<AppLease>,
        subject: &crate::Subject,
    ) -> bool {
        self.owns_launch(lease)
            && lease.id == subject.app()
            && lease.mounted.as_ref().is_some_and(|mount| {
                subject.signed_release.as_ref() == Some(&mount.release)
                    && !mount.registered.swap(true, Ordering::Relaxed)
            })
    }

    pub(crate) fn confirm_app(&mut self, lease: &Arc<AppLease>) -> Result<()> {
        if !self.owns_launch(lease) {
            return Err(AppError::Invalid("foreign application launch"));
        }
        let (_, _, record) = self.installed(&lease.id).map_err(AppError::Store)?;
        match record.health {
            Health::Stable => Ok(()),
            Health::Activating => self.confirm_activation(&lease.id).map_err(AppError::Store),
            Health::Pending => Err(AppError::Invalid("app launch has not begun")),
        }
    }
}

impl Revision {
    // A rollback changes which bytes are executable, even when no new
    // network transfer occurs. Recheck the same local pin as for inspection.
    pub(super) fn verified_app(
        &self,
        dir: &std::path::Path,
        id: &str,
        publisher: &str,
    ) -> Result<AppInfo> {
        let key = self
            .publisher_key
            .ok_or(AppError::Invalid("no trusted publisher key for this app"))?;
        let bytes = self.verify(dir).map_err(AppError::Store)?;
        let manifest = self
            .manifest
            .as_ref()
            .ok_or(AppError::Invalid("missing installed package manifest"))?;
        let info = app::verify_installed(&bytes, &key, manifest)?;
        if info.id != id
            || info.version != self.version
            || info.publisher != publisher
            || manifest.schema != self.schema
        {
            return Err(AppError::Invalid("installed package identity mismatch"));
        }
        Ok(info)
    }
}
