//! Spec: docs/specs/dev-runtime-control-plane.md (CON-DEV-RUNTIME).
//! Runtime owns file policy. Only L2 knows how to safely open and publish.
use base64::Engine as _;
use serde_json::Value;
use std::{
    ffi::OsStr,
    io,
    path::{Component, Path, PathBuf},
};

#[cfg(any(unix, windows))]
use cavetto_host_files::scoped::Directory;

#[cfg(not(any(unix, windows)))]
#[path = "fixtures/unsupported.rs"]
mod unsupported;
#[cfg(not(any(unix, windows)))]
use unsupported::Directory;

#[cfg(all(test, any(unix, windows)))]
#[path = "fixtures/tests.rs"]
mod tests;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Png,
    Manifest,
    Bundle,
}

impl Kind {
    fn limit(self) -> usize {
        match self {
            // Full RGBA capture pixel limit plus PNG framing.
            Self::Png => 68 * 1024 * 1024,
            Self::Manifest => 1024 * 1024,
            Self::Bundle => 16 * 1024 * 1024,
        }
    }

    fn accepts(self, path: &Path) -> bool {
        let ext = path.extension().and_then(OsStr::to_str).unwrap_or("");
        match self {
            Self::Png => ext.eq_ignore_ascii_case("png"),
            Self::Manifest => ext.eq_ignore_ascii_case("json"),
            Self::Bundle => ext.eq_ignore_ascii_case("js") || ext.eq_ignore_ascii_case("mjs"),
        }
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

pub(super) fn failure(default: &'static str, err: io::Error) -> (&'static str, String, bool) {
    let code = match err.kind() {
        io::ErrorKind::Unsupported => "UNSUPPORTED_CAPABILITY",
        io::ErrorKind::PermissionDenied => "PERMISSION_DENIED",
        _ => default,
    };
    (code, format!("local fixture: {err}"), false)
}

/// Capture the host's choice once, at bind time. A bad override never falls
/// back to a wider directory. In-memory operations remain available.
pub(super) struct Files {
    root: PathBuf,
    dir: io::Result<Directory>,
}

impl Default for Files {
    fn default() -> Self {
        match std::env::var_os("CAVETTO_DEV_GOLDEN_DIR") {
            Some(path) => Self::selected(path.into()),
            None => Self::selected(std::env::current_dir().unwrap_or_default()),
        }
    }
}

impl Files {
    fn selected(root: PathBuf) -> Self {
        Self {
            dir: Directory::open_selected(&root),
            root,
        }
    }

    pub fn resolve(&self, input: &str, kind: Kind) -> io::Result<Fixture> {
        let dir = self.dir.as_ref().map_err(|err| {
            io::Error::new(
                err.kind(),
                "select an accessible absolute fixture directory below the filesystem root",
            )
        })?;
        let path = Path::new(input);
        let relative = if path.is_absolute() {
            path.strip_prefix(&self.root).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "path is outside the fixture directory",
                )
            })?
        } else {
            path
        };
        Fixture::resolve(dir, path, relative, kind)
    }

    /// JSON null is an absent optional CLI field. Malformed, duplicated or
    /// conflicting selectors must never silently choose the host fallback.
    fn input(
        &self,
        params: &Value,
        kind: Kind,
        path: &str,
        base64: &[&str],
    ) -> io::Result<Option<Vec<u8>>> {
        let mut keys = std::iter::once(path)
            .chain(base64.iter().copied())
            .filter(|key| !params[*key].is_null());
        let Some(key) = keys.next() else {
            return Ok(None);
        };
        if keys.next().is_some() {
            return Err(invalid("choose only one file or base64 input"));
        }
        let value = params[key]
            .as_str()
            .ok_or_else(|| invalid("expected a string input"))?;
        if key == path {
            return self.resolve(value, kind)?.read().map(Some);
        }
        if value.len() > kind.limit().div_ceil(3) * 4 {
            return Err(invalid("encoded input exceeds byte limit"));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(value)
            .map_err(|_| invalid("invalid base64 input"))?;
        if bytes.len() > kind.limit() {
            return Err(invalid("decoded input exceeds byte limit"));
        }
        Ok(Some(bytes))
    }

    pub fn bundle(&self, params: &Value) -> io::Result<Option<Vec<u8>>> {
        self.input(
            params,
            Kind::Bundle,
            "bundlePath",
            &["bundleBytesBase64", "bundleBase64"],
        )
    }

    pub fn png(&self, params: &Value, path: &str, base64: &str) -> io::Result<Option<Vec<u8>>> {
        self.input(params, Kind::Png, path, &[base64])
    }
}

/// Keep the API portable. In particular, a manifest must not be able to
/// address drive-relative paths or NTFS streams after checkout on Windows.
pub(super) fn valid_leaf(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 255
        && !name.ends_with(['.', ' '])
        && !name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        && !name.chars().any(|ch| {
            ch.is_control()
                || matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

pub(super) struct Fixture {
    path: PathBuf,
    dir: Directory,
    name: String,
    kind: Kind,
}

impl Fixture {
    pub fn valid_relative(path: &Path, kind: Kind) -> bool {
        kind.accepts(path)
            && path.components().count() <= 64
            && path.components().all(|c| match c {
                Component::CurDir => true,
                Component::Normal(part) => part.to_str().is_some_and(valid_leaf),
                _ => false,
            })
    }

    fn resolve(base: &Directory, display: &Path, path: &Path, kind: Kind) -> io::Result<Self> {
        let subdir = path
            .parent()
            .ok_or_else(|| invalid("a relative file is required"))?;
        if !Self::valid_relative(path, kind) {
            return Err(invalid("invalid fixture path or file type"));
        }
        let name = path
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(|| invalid("invalid file name"))?
            .to_owned();
        Ok(Self {
            path: display.to_owned(),
            dir: base.child(subdir)?,
            name,
            kind,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn png(&self, name: &str) -> io::Result<Self> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| invalid("missing manifest directory"))?;
        Self::resolve(&self.dir, &parent.join(name), Path::new(name), Kind::Png)
    }

    pub fn read(&self) -> io::Result<Vec<u8>> {
        self.dir.read(&self.name, self.kind.limit())
    }

    pub fn check_size(&self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > self.kind.limit() {
            return Err(invalid("fixture is too large"));
        }
        Ok(())
    }

    pub fn publish(&self, previous: Option<&[u8]>, bytes: &[u8]) -> io::Result<()> {
        self.check_size(bytes)?;
        self.dir.publish(&self.name, previous, bytes)
    }
}
