//! Shared local library utilities. Do not follow links or include app-private state.
use gpui::{div, prelude::*, px, rgb, Context, Div, ElementId, SharedString};
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use tempfile::NamedTempFile;

pub const PANEL: u32 = 0x1c201e;
pub const MINT: u32 = 0xa4cbaf;
pub const MUTED: u32 = 0xb5bdb8;

pub fn row() -> Div {
    div().flex().flex_wrap().gap_2().items_center()
}
pub fn button<T: 'static>(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    cx: &Context<T>,
    action: impl Fn(&mut T, &mut Context<T>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .focusable()
        .tab_stop(true)
        .focus_visible(|s| s.bg(rgb(0x516c5b)))
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(0x303b34))
        .text_color(rgb(0xe4f0e8))
        .text_size(px(13.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x42594b)))
        .child(label.into())
        .on_click(cx.listener(move |this, _, _, cx| {
            action(this, cx);
            cx.notify();
        }))
}

pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[derive(Clone)]
pub struct Library {
    pub root: PathBuf,
    pub state: PathBuf,
    cache: PathBuf,
}

impl Library {
    pub fn new(state: PathBuf, root: PathBuf) -> Result<Self, String> {
        Self::build(state, root, None)
    }

    pub fn with_cache(state: PathBuf, root: PathBuf, cache: PathBuf) -> Result<Self, String> {
        Self::build(state, root, Some(cache))
    }

    fn build(state: PathBuf, root: PathBuf, cache: Option<PathBuf>) -> Result<Self, String> {
        fs::create_dir_all(&state).map_err(err)?;
        let root = root.canonicalize().map_err(err)?;
        let state = state.canonicalize().map_err(err)?;
        if !root.is_dir() || root.starts_with(&state) {
            return Err("Choose a library outside private storage".into());
        }
        let key = digest(root.as_os_str().as_encoded_bytes());
        let state = state.join(key.clone());
        fs::create_dir_all(&state).map_err(err)?;
        let cache = match cache {
            Some(cache) => {
                fs::create_dir_all(&cache).map_err(err)?;
                let cache = cache.canonicalize().map_err(err)?;
                let cache = cache.join(key);
                fs::create_dir_all(&cache).map_err(err)?;
                cache
            }
            None => state.clone(),
        };
        Ok(Self { root, state, cache })
    }

    pub fn scan(&self, extensions: &[&str]) -> Result<Vec<String>, String> {
        let mut files = vec![];
        let mut queue = vec![self.root.clone()];
        let private = self.state.parent().unwrap();
        let mut seen = 0;
        while let Some(dir) = queue.pop() {
            if dir == private {
                continue;
            }
            for entry in fs::read_dir(&dir).map_err(err)? {
                seen += 1;
                if seen > 50_000 {
                    return Err("Choose a smaller library (50,000 entries maximum)".into());
                }
                let entry = entry.map_err(err)?;
                let ty = entry.file_type().map_err(err)?;
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let path = entry.path();
                if ty.is_dir() {
                    queue.push(path);
                } else if ty.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|ext| extensions.iter().any(|e| ext.eq_ignore_ascii_case(e)))
                {
                    if let Some(name) = path.strip_prefix(&self.root).ok().and_then(Path::to_str) {
                        files.push(name.to_owned());
                    }
                }
            }
        }
        files.sort();
        Ok(files)
    }

    pub fn path(&self, name: &str) -> Result<PathBuf, String> {
        let mut path = self.root.clone();
        for part in Path::new(name).components() {
            let Component::Normal(segment) = part else {
                return Err("Invalid library path".into());
            };
            path.push(segment);
            if path.symlink_metadata().map_err(err)?.is_symlink() {
                return Err("Library links are not followed".into());
            }
        }
        if !path.is_file() || path.starts_with(self.state.parent().unwrap()) {
            return Err("Library item unavailable".into());
        }
        Ok(path)
    }

    pub fn open_file(&self, name: &str) -> Result<fs::File, String> {
        let path = self.path(name)?;
        // Bind each step to its already-open parent. A renamed child must not
        // redirect the subsequent read through a replacement symlink or FIFO.
        #[cfg(unix)]
        let file = {
            use rustix::fs::{open, openat, Mode, OFlags};
            let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
            let mut fd = open(&self.root, flags | OFlags::DIRECTORY, Mode::empty()).map_err(err)?;
            for item in path.strip_prefix(&self.root).map_err(err)?.components() {
                fd = openat(fd, item.as_os_str(), flags, Mode::empty()).map_err(err)?;
            }
            fs::File::from(fd)
        };
        #[cfg(not(unix))]
        let file = fs::File::open(path).map_err(err)?;
        if !file.metadata().map_err(err)?.is_file() {
            return Err("Expected regular file".into());
        }
        Ok(file)
    }

    pub fn read(&self, name: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        self.open_file(name)?
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(err)?;
        if bytes.len() as u64 > max_bytes {
            return Err("File exceeds library limit".into());
        }
        Ok(bytes)
    }

    pub fn load<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T, String> {
        match fs::File::open(self.state.join(name)) {
            Ok(f) => serde_json::from_reader(std::io::BufReader::new(f)).map_err(err),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(err(e)),
        }
    }

    pub fn load_cache<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T, String> {
        match fs::File::open(self.cache.join(name)) {
            Ok(f) => serde_json::from_reader(std::io::BufReader::new(f)).map_err(err),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(err(e)),
        }
    }

    pub fn store<T: Serialize>(&self, name: &str, value: &T) -> Result<(), String> {
        self.write_to(&self.state, name, value)
    }

    pub fn store_cache<T: Serialize>(&self, name: &str, value: &T) -> Result<(), String> {
        self.write_to(&self.cache, name, value)
    }

    fn write_to<T: Serialize>(&self, dir: &Path, name: &str, value: &T) -> Result<(), String> {
        let mut tmp = NamedTempFile::new_in(dir).map_err(err)?;
        {
            use std::io::Write;
            let mut writer = std::io::BufWriter::new(&mut tmp);
            serde_json::to_writer(&mut writer, value).map_err(err)?;
            writer.flush().map_err(err)?;
        }
        tmp.as_file().sync_all().map_err(err)?;
        tmp.persist(dir.join(name)).map_err(err)?;
        Ok(())
    }

    pub fn relative(&self, path: &Path, extensions: &[&str]) -> Result<String, String> {
        let name = path
            .strip_prefix(&self.root)
            .map_err(err)?
            .to_str()
            .ok_or("Expected UTF-8 name")?;
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| extensions.iter().any(|e| ext.eq_ignore_ascii_case(e)))
        {
            return Err("Unsupported library format".into());
        }
        self.path(name)?;
        Ok(name.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_excludes_links_and_private_state() {
        let tmp = tempfile::tempdir().unwrap();
        let library = Library::new(tmp.path().join("private"), tmp.path().into()).unwrap();
        fs::write(tmp.path().join("Book.TXT"), "story").unwrap();
        fs::write(library.state.join("not.txt"), "private").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path().join("Book.TXT"), tmp.path().join("link.txt"))
            .unwrap();
        assert_eq!(library.scan(&["txt"]).unwrap(), ["Book.TXT"]);
        for bad in ["../Book.TXT", "/Book.TXT", "link.txt"] {
            assert!(library.path(bad).is_err());
        }
        assert!(library.read("Book.TXT", 4).is_err());
        assert_eq!(library.read("Book.TXT", 5).unwrap(), b"story");
    }
}
