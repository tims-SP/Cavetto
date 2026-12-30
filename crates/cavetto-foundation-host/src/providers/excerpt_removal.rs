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
        let pinned = PathBuf::from(format!("/proc/self/fd/{}", directory.file().as_raw_fd()));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_one_slot_under_the_approved_index_and_keep_the_book_and_export() -> Result<(), String>
    {
        let root = tempfile::tempdir().unwrap();
        let core = Core::open(&root.path().join("system"))?;
        let business = root.path().join("business");
        fs::create_dir(&business).unwrap();
        core.write_home_file("Imports/book.txt", b"Next quotation\n")?;
        let mut books = BooksState::default();
        books.import(&business, core.home_root(), "Imports/book.txt")?;
        let record = books.shelf[0].clone();
        let quote = json!({"title":"Earliest","chapter":"First","passage":1,"text":"One","revision":"c".repeat(64)});
        books.excerpts = vec![quote.clone(); MAX_EXCERPTS];
        books.save(&business)?;
        let key = digest(&serde_json::to_vec(&quote).unwrap());
        let export = b"Earlier quotation\n";
        books.export_formatted(&core, &business, "books", export, |state| {
            state.check_export_snapshot(&business, 0, &quote)
        })?;
        let file = books.receipt.as_ref().unwrap()["file"]
            .as_str()
            .unwrap()
            .to_owned();
        let path = business.join(NAME);
        let initial = fs::read(&path).unwrap();
        let owner = ("books", 4);
        let epoch = || BooksState::excerpt_epoch(&business, owner.0, owner.1);
        let first = epoch()?;
        let remove = |books: &mut BooksState, epoch: &str| {
            books.remove_excerpt(&business, 0, &key, epoch, owner, || true)
        };
        assert!(books
            .remove_excerpt(&business, 0, "wrong", &first, owner, || true)
            .is_err());
        assert!(books
            .remove_excerpt(&business, 0, &key, &first, ("books", 5), || true)
            .is_err());
        let checks = std::cell::Cell::new(0);
        assert!(books
            .remove_excerpt(&business, 0, &key, &first, owner, || {
                checks.set(checks.get() + 1);
                checks.get() < 3
            })
            .is_err());
        assert_eq!(fs::read(&path).unwrap(), initial);
        storage::reject_next_replace(&path);
        assert!(remove(&mut books, &first).is_err());
        assert_eq!(fs::read(&path).unwrap(), initial);
        assert_eq!(books.excerpts.len(), MAX_EXCERPTS);

        storage::write_private(&path, &initial).unwrap();
        assert!(remove(&mut books, &first).is_err());
        let current = epoch()?;
        remove(&mut books, &current)?;
        assert!(remove(&mut books, &current).is_err());
        let mut reopened = BooksState::load(&business)?;
        assert_eq!(reopened.excerpts.len(), MAX_EXCERPTS - 1);
        assert!(reopened.has_excerpt_snapshot(&key, &quote));
        assert_eq!(reopened.current.as_deref(), Some(record.id.as_str()));
        reopened.append_excerpt(&business, &record.context, 0, MAX_EXCERPTS - 1)?;
        assert_eq!(BooksState::load(&business)?.excerpts.len(), MAX_EXCERPTS);
        assert_eq!(core.read_home_file(&file)?, export);
        assert_eq!(
            core.read_home_file("Imports/book.txt")?,
            b"Next quotation\n"
        );
        Ok(())
    }
}
