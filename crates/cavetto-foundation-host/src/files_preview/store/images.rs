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
        let directory = Self::lock(root, false)?;
        let rows = ids(&directory)?;
        Self::verify_directory(root, &directory)?;
        Ok(rows)
    }

    pub(in crate::files_preview) fn image_ids(&self) -> io::Result<Vec<String>> {
        self.check_directory()?;
        let rows = ids(&self.directory)?;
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
        self.directory.sync_all()?;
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
