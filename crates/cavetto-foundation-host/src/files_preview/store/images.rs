//! One bounded private PNG per Board item. The same directory lock protects
//! the count, the chosen name, and the single-file commit or removal.
use super::{io, AsRawFd, File, Index, Path};

const PREFIX: &str = "board-image-";

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(at, byte)| {
            if matches!(at, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')
            }
        })
}

fn ids(directory: &File) -> io::Result<Vec<String>> {
    let mut rows = Vec::new();
    for entry in std::fs::read_dir(format!("/proc/self/fd/{}", directory.as_raw_fd()))? {
        let entry = entry?;
        let name = entry.file_name();
        if !name.as_encoded_bytes().starts_with(PREFIX.as_bytes()) {
            continue;
        }
        let id = name
            .to_str()
            .and_then(|name| name.strip_prefix(PREFIX))
            .and_then(|name| name.strip_suffix(".png"))
            .filter(|id| valid_id(id))
            .ok_or_else(invalid)?;
        if rows.len() >= 32 || !entry.file_type()?.is_file() {
            return Err(invalid());
        }
        rows.push(id.to_owned());
    }
    rows.sort_unstable();
    Ok(rows)
}

impl Index {
    pub(in crate::files_preview) fn image(
        root: &Path,
        id: &str,
        writable: bool,
    ) -> io::Result<Self> {
        if !valid_id(id) {
            return Err(invalid());
        }
        let name = format!("{PREFIX}{id}.png");
        Self::open(
            root,
            &name,
            cavetto_host_images::INLINE_PNG_LIMIT as u64,
            writable,
        )
    }

    pub(in crate::files_preview) fn list_images(root: &Path) -> io::Result<Vec<String>> {
        let directory = crate::storage::lock_private_directory(root, false)?;
        let rows = ids(directory.file())?;
        crate::storage::verify_private_directory(root, &directory)?;
        Ok(rows)
    }

    pub(in crate::files_preview) fn image_ids(&self) -> io::Result<Vec<String>> {
        self.check_directory()?;
        let rows = ids(self.directory.file())?;
        self.check_directory()?;
        Ok(rows)
    }

    pub(in crate::files_preview) fn remove_image(
        &self,
        displayed: &Self,
        authorized: impl Fn() -> bool,
    ) -> io::Result<()> {
        if !self.writable
            || self.previous.is_none()
            || self.path.file_name() != displayed.path.file_name()
            || !self.same_revision(displayed)
            || !authorized()
        {
            return Err(invalid());
        }
        std::fs::remove_file(&self.path)?;
        self.directory.file().sync_all()?;
        self.check_directory()?;
        if !self
            .path
            .symlink_metadata()
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            || !authorized()
        {
            return Err(invalid());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Index;
    use crate::storage;
    use std::io;

    #[test]
    fn removal_is_bound_to_the_open_file_and_current_approval() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let a = "00000000-0000-4000-8000-000000000001";
        let b = "00000000-0000-4000-8000-000000000002";
        let data = b"same bytes";
        Index::image(root, b, true)?.commit(data.to_vec(), || true)?;
        let opened = Index::image(root, a, true)?.commit_displayed(data.to_vec(), || true)?;
        assert!(opened.same_revision(&Index::image(root, a, false)?));
        assert_eq!(Index::list_images(root)?, [a, b]);
        let sibling = Index::image(root, b, true)?;
        assert!(sibling.remove_image(&opened, || true).is_err());
        drop(sibling);

        let current = Index::image(root, a, true)?;
        assert!(current.remove_image(&opened, || false).is_err());
        drop(current);
        storage::write_private(&root.join(format!("board-image-{a}.png")), data)?;
        let replacement = Index::image(root, a, true)?;
        assert!(!opened.same_revision(&replacement));
        assert!(replacement.remove_image(&opened, || true).is_err());
        drop(replacement);
        assert_eq!(Index::list_images(root)?, [a, b]);

        let fresh = Index::image(root, a, false)?.displayed()?;
        Index::image(root, a, true)?.remove_image(&fresh, || true)?;
        assert_eq!(Index::list_images(root)?, [b]);
        assert_eq!(Index::image(root, b, false)?.bytes(), Some(data.as_slice()));
        Ok(())
    }
}
