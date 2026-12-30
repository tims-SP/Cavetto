//! Publication and independent read-back of Files' create-only saves.

use super::MAX_BYTES;
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::path::Path;

fn same_file(expected: &Metadata, actual: &Metadata) -> bool {
    if !actual.is_file() || actual.len() != expected.len() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        expected.nlink() == 1
            && actual.nlink() == 1
            && actual.dev() == expected.dev()
            && actual.ino() == expected.ino()
            && actual.ctime() == expected.ctime()
            && actual.ctime_nsec() == expected.ctime_nsec()
    }
    #[cfg(not(unix))]
    true
}

/// Reopen the published name. The writer's handle establishes identity only,
/// never the bytes used to issue a receipt.
pub(super) fn verify(
    path: &Path,
    expected_sha256: &str,
    published: Option<&File>,
) -> io::Result<u64> {
    let entry = path.symlink_metadata()?;
    if !entry.is_file() || entry.len() > MAX_BYTES as u64 {
        return Err(io::Error::other("invalid save target"));
    }
    if let Some(writer) = published {
        if !same_file(&writer.metadata()?, &entry) {
            return Err(io::Error::other("published save changed"));
        }
    }
    #[cfg(target_os = "linux")]
    let file = {
        use rustix::fs::{open, Mode, OFlags};
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        File::from(open(path, flags, Mode::empty())?)
    };
    #[cfg(not(target_os = "linux"))]
    let file = File::open(path)?;
    if !same_file(&entry, &file.metadata()?) {
        return Err(io::Error::other("save changed before verification"));
    }
    let mut hash = Sha256::new();
    let bytes = io::copy(&mut (&file).take(entry.len() + 1), &mut hash)?;
    if bytes != entry.len()
        || format!("{:x}", hash.finalize()) != expected_sha256
        || !same_file(&entry, &path.symlink_metadata()?)
    {
        return Err(io::Error::other("saved content failed verification"));
    }
    Ok(bytes)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn matching_bytes_at_another_inode_cannot_confirm_the_publication() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("article.txt");
        let digest = format!("{:x}", Sha256::digest(b"draft"));
        fs::write(&path, b"draft").unwrap();
        let published = File::open(&path).unwrap();
        assert_eq!(verify(&path, &digest, Some(&published)).unwrap(), 5);
        fs::rename(&path, dir.path().join("old")).unwrap();
        fs::write(&path, b"draft").unwrap();
        assert!(verify(&path, &digest, Some(&published)).is_err());
        assert_eq!(verify(&path, &digest, None).unwrap(), 5);
        fs::hard_link(&path, dir.path().join("alias")).unwrap();
        assert!(verify(&path, &digest, None).is_err());
    }
}
