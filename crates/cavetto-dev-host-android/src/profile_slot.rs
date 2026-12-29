//! Prevent overlapping startup against the same trusted Android data root.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub(crate) struct ProfileStarts(Mutex<BTreeSet<PathBuf>>);

impl ProfileStarts {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(BTreeSet::new()))
    }

    /// Reserve before opening any runtime service. This process guard does not
    /// replace the store's real file lease or authorize starting an installed app.
    pub(crate) fn reserve(&self, root: &Path) -> Option<ProfileReservation<'_>> {
        let mut active = self.0.lock().unwrap_or_else(|error| error.into_inner());
        active
            .insert(root.to_path_buf())
            .then(|| ProfileReservation {
                starts: self,
                root: root.to_path_buf(),
            })
    }
}

pub(crate) struct ProfileReservation<'a> {
    starts: &'a ProfileStarts,
    root: PathBuf,
}

impl Drop for ProfileReservation<'_> {
    fn drop(&mut self) {
        self.starts
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.root);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        fs::{self, DirBuilder, File},
        os::unix::fs::DirBuilderExt,
    };

    #[test]
    fn same_root_is_blocked_until_owner_cleanup_and_other_root_is_independent() {
        let starts = ProfileStarts::new();
        let root =
            std::env::temp_dir().join(format!("cavetto-profile-slot-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let profile_a = root.join("account-a").join("cavetto-dev-data-foundation");
        let profile_b = root.join("account-b").join("cavetto-dev-data-foundation");
        let store_a = profile_a.join("system/installs");
        let store_b = profile_b.join("system/installs");
        fs::create_dir_all(&store_a).unwrap();
        fs::create_dir_all(&store_b).unwrap();
        let marker_a = profile_a.join("saved");
        let marker_b = profile_b.join("saved");
        fs::write(&marker_a, b"original a").unwrap();
        fs::write(&marker_b, b"original b").unwrap();

        let old = starts.reserve(&profile_a).unwrap();
        let peer = starts.reserve(&profile_b).unwrap();
        let file_a = File::create_new(store_a.join("store.lock")).unwrap();
        let file_b = File::create_new(store_b.join("store.lock")).unwrap();
        file_a.try_lock().unwrap();
        file_b.try_lock().unwrap();
        let next_a = File::options()
            .read(true)
            .write(true)
            .open(store_a.join("store.lock"))
            .unwrap();
        assert!(matches!(
            next_a.try_lock(),
            Err(fs::TryLockError::WouldBlock)
        ));
        assert!(starts.reserve(&profile_a).is_none());

        // The startup slot still refuses a duplicate during the rest of the
        // old host's cleanup, even after its file descriptor was closed.
        drop(file_a);
        assert!(starts.reserve(&profile_a).is_none());
        drop(old);
        let next = starts.reserve(&profile_a).unwrap();
        next_a.try_lock().unwrap();
        assert!(starts.reserve(&profile_b).is_none());
        assert_eq!(fs::read(marker_a).unwrap(), b"original a");
        assert_eq!(fs::read(marker_b).unwrap(), b"original b");
        drop((next_a, next, file_b, peer));
    }
}
