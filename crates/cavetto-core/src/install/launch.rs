//! A verified JS launch owns the store lease through its VM lifetime. It must
//! not overlap a second launch or a storage mutation for the same application.
use super::{Health, InstallStore, Revision};
use crate::{
    app::{self, AppError, AppInfo, Result},
    package::Manifest,
};
use std::{io, sync::Arc};

pub(crate) struct AppLease {
    id: String,
    _lock: Arc<cavetto_install::Lease>,
}

impl InstallStore {
    pub(super) fn ensure_idle(&self, app: &str) -> io::Result<()> {
        if self
            .launched
            .get(app)
            .is_some_and(|lease| lease.strong_count() != 0)
        {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "application busy, stop its host before changing this installation",
            ));
        }
        Ok(())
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
        .map_err(AppError::Store)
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

    pub(crate) fn start_app(&mut self, app: &str) -> Result<(Arc<AppLease>, bool)> {
        self.ensure_idle(app)?;
        let needs_confirmation = self.start_activation(app, true).map_err(AppError::Store)?;
        let lease = Arc::new(AppLease {
            id: app.to_owned(),
            _lock: Arc::clone(&self.lock),
        });
        self.launched.retain(|_, lease| lease.strong_count() > 0);
        self.launched.insert(app.to_owned(), Arc::downgrade(&lease));
        Ok((lease, needs_confirmation))
    }

    pub(crate) fn confirm_app(&mut self, lease: &Arc<AppLease>) -> Result<()> {
        let own = self
            .launched
            .get(&lease.id)
            .and_then(|weak| weak.upgrade())
            .is_some_and(|live| Arc::ptr_eq(&live, lease));
        if !own {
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
        let info = app::verify(&bytes, &key)?;
        if info.id != id || info.version != self.version || info.publisher != publisher {
            return Err(AppError::Invalid("installed package identity mismatch"));
        }
        Ok(info)
    }
}
