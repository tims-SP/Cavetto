//! All local names are relative to the user-selected directory. File operations
//! stay within the library root; no ambient working-directory or symlink fallback.
use std::io::{Error, Read, Result};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const PREVIEW: u64 = 8192;

#[derive(Default)]
pub struct Progress {
    pub stop: AtomicBool,
    pub bytes: AtomicU64,
}

impl Progress {
    pub fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(Error::other("Cancelled"));
        }
        Ok(())
    }
}

pub fn name(s: &str) -> Result<&str> {
    if s.trim().is_empty()
        || matches!(s, "." | "..")
        || s.len() > 255
        || s.contains(['/', '\\'])
        || s.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err(Error::other(
            "Use a single file name without separators or control characters",
        ));
    }
    Ok(s)
}

pub fn parts(path: &Path) -> Result<Vec<&str>> {
    path.components()
        .map(|c| match c {
            Component::Normal(n) => name(n.to_str().ok_or_else(|| Error::other("Non-UTF-8 name"))?),
            _ => Err(Error::other("Path must stay within the library")),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Revision {
    Local(u64, u64, i64, i64),
    Dav(Option<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub folder: bool,
    pub size: Option<u64>,
    pub revision: Revision,
}

impl Entry {
    pub fn name(&self) -> &str {
        self.path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub struct Listing {
    pub entries: Vec<Entry>,
    pub skipped: usize,
    pub partial: bool,
}

impl Listing {
    pub fn sort(&mut self) {
        self.entries
            .sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.path.cmp(&b.path)));
    }
}

pub fn preview(reader: impl Read) -> Result<String> {
    let mut bytes = vec![];
    reader.take(PREVIEW + 1).read_to_end(&mut bytes)?;
    if bytes.is_empty() {
        return Ok("Empty file".into());
    }
    let clipped = bytes.len() as u64 > PREVIEW;
    bytes.truncate(PREVIEW as usize);
    let text = String::from_utf8_lossy(&bytes);
    if text
        .chars()
        .take(256)
        .any(|c| c.is_control() && !c.is_whitespace())
    {
        return Ok(format!(
            "Binary · first {} bytes\n\n{}",
            bytes.len().min(128),
            bytes
                .chunks(8)
                .take(16)
                .map(|row| row
                    .iter()
                    .map(|n| format!("{n:02X}"))
                    .collect::<Vec<_>>()
                    .join(" "))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    Ok(format!(
        "{}{}",
        text,
        if clipped {
            "\n… Preview limited to 8 KiB"
        } else {
            ""
        }
    ))
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod unix;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub use unix::Local;
#[cfg(windows)]
pub(crate) mod windows;
#[cfg(windows)]
pub use windows::Local;
