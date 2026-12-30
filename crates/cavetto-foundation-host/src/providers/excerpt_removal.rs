//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! The source collection and an already delivered Board reference have
//! different owners. Only the private Books index can be changed here.
use super::*;
use std::{io, os::fd::AsRawFd};

const NAME: &str = "books.json";
const CHANGED: &str = "Saved excerpts changed";

impl BooksState {
    // The published key identifies the quotation. The index revision detects
    // an identical quotation saved later at the same position.
    pub(crate) fn excerpt_epoch(
        root: &Path,
        generation: &str,
        grant: u64,
    ) -> Result<String, String> {
        let index =
            storage::open_regular(&root.join(NAME), index_limit(NAME), true).map_err(err_msg)?;
        let revision = storage::private_revision(&index).map_err(err_msg)?;
        Ok(digest(
            &serde_json::to_vec(&(generation, grant, revision)).map_err(err_msg)?,
        ))
    }

    pub(crate) fn remove_excerpt(
        &mut self,
        root: &Path,
        index: usize,
        key: &str,
        epoch: &str,
        owner: (&str, u64),
        allowed: impl Fn() -> bool,
    ) -> Result<(), String> {
        if !allowed() {
            return Err(crate::provider_storage::DENIED.into());
        }
        self.excerpt_snapshot(index, key)?;
        let directory = storage::lock_private_directory(root, true).map_err(err_msg)?;
        let pinned = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
        let path = pinned.join(NAME);
        let current = || Self::excerpt_epoch(&pinned, owner.0, owner.1).is_ok_and(|id| id == epoch);
        if !current() || !allowed() {
            return Err(CHANGED.into());
        }
        let original = storage::PrivateSnapshot::read(&path, index_limit(NAME))
            .map_err(err_msg)?
            .ok_or(CHANGED)?;
        let mut next = Self::load(&pinned)?;
        if next.excerpts != self.excerpts {
            return Err(CHANGED.into());
        }
        next.excerpts.remove(index);
        next.replace_receipt(None);
        next.status = "Excerpt removed".into();
        let bytes = encode_state(&pinned, NAME, &next)?;
        storage::write_private_checked(&path, &bytes, || {
            original.check()?;
            storage::verify_private_directory(root, &directory)?;
            if !current() || !allowed() {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        })
        .map_err(err_msg)?;
        storage::verify_private_directory(root, &directory).map_err(err_msg)?;
        if !allowed() {
            return Err(crate::provider_storage::DENIED.into());
        }
        *self = next;
        Ok(())
    }
}
