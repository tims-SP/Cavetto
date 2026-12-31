//! Host-owned local package inbox.
//!
//! A pending package is a `{stem}.cavetto` file paired with `{stem}.pub` in
//! one host-controlled directory. The UI only sees sanitized stem names; it
//! never receives paths, and the host verifies the pair before review.
use anyhow::{ensure, Result};
use cavetto_core::app;
use std::path::{Path, PathBuf};

const MAX_NAME_CHARS: usize = 96;

fn valid_stem(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\'))
}

fn entry_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_control() || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') { '\u{fffd}' } else { c })
        .take(MAX_NAME_CHARS)
        .collect()
}

/// List package candidates whose publisher key is present beside them.
pub fn scan(directory: &Path) -> Result<Vec<String>> {
    if !directory.exists() {
        return Ok(Vec::new());
    }
    ensure!(directory.is_dir(), "Package inbox is not a directory");
    let mut stems = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        let Some(stem) = file_name.strip_suffix(".cavetto") else {
            continue;
        };
        if !valid_stem(stem) {
            continue;
        }
        let package = directory.join(file_name);
        let key = directory.join(format!("{stem}.pub"));
        if !package.is_file() || !key.is_file() {
            continue;
        }
        // Symlinks could escape the host-owned inbox; ignore them.
        if package.is_symlink() || key.is_symlink() {
            continue;
        }
        stems.push(entry_name(stem));
    }
    stems.sort();
    Ok(stems)
}

fn checked_path(directory: &Path, file_name: &str) -> Result<PathBuf> {
    ensure!(valid_stem(file_name), "Invalid package inbox name");
    let path = directory.join(file_name);
    ensure!(path.is_file() && !path.is_symlink(), "Package inbox file is unavailable");
    Ok(path)
}

/// Read and validate one paired package/key pair for review by Core.
pub fn read(directory: &Path, stem: &str) -> Result<(Vec<u8>, Vec<u8>)> {
    ensure!(valid_stem(stem), "Invalid package inbox name");
    let package = checked_path(directory, &format!("{stem}.cavetto"))?;
    let key = checked_path(directory, &format!("{stem}.pub"))?;
    Ok((app::read_package(&package)?, app::read_public_key(&key)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_only_complete_safe_pairs() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cavetto-inbox-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("app.cavetto"), b"p")?;
        std::fs::write(dir.join("app.pub"), b"k")?;
        std::fs::write(dir.join("lonely.cavetto"), b"p")?;
        std::fs::write(dir.join("other.pub"), b"k")?;
        assert_eq!(scan(&dir)?, vec!["app".to_string()]);
        assert!(read(&dir, "../app").is_err());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
