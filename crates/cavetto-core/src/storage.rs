//! Spec: docs/specs/runtime-and-core.md (CON-THREE-SPACE-STORAGE, CTR-APP-ECOSYSTEM-ARCH)
//! Unified Three-Space Storage Container (`System`, `App Sandbox`, `Cavetto Home`).
//!
//! - `System`: Host/runtime metadata (install records, tasks, presentation,
//!   regenerable engine/asset caches, security tombstones). Apps never write
//!   directly here.
//! - `App Sandbox`: Strictly isolated per-app private container (`storage/`
//!   KV + secrets + grants, `business/` provider DBs, `cache/` regenerable
//!   app caches). Reclaimed cleanly on Level 2 (`DeleteAppData`) uninstall.
//! - `Cavetto Home`: User-owned files (`Documents/`, `Archive/`, `Exports/`),
//!   independent of any single app installation lifetime and preserved across
//!   all uninstall levels.
//! - Host-directory sync is explicitly deferred (`HOST_DIRECTORY_SYNC_SUPPORTED = false`)
//!   to avoid duplicated copies and stale reference inconsistencies.

use crate::install::sync_dir;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use tempfile::NamedTempFile;

pub const HOST_DIRECTORY_SYNC_SUPPORTED: bool = false;
pub const HOST_DIRECTORY_SYNC_NOTE: &str =
    "UNSUPPORTED_CAPABILITY: host-directory sync is deferred to avoid duplicate copies and stale references";

const MAX_HOME_FILE_BYTES: usize = 32 * 1024 * 1024;
const MAX_HOME_ENTRIES: usize = 4096;
const MAX_HOME_DEPTH: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageSpaceKind {
    System,
    AppSandbox,
    CavettoHome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UninstallLevel {
    /// Remove active release and revoke grants/leases, but keep App Sandbox
    /// business data and KV store for compatible reinstallation.
    RetainAppData,
    /// Remove active release, revoke grants/leases, and physically reclaim the
    /// entire App Sandbox (business, KV, secrets, grants, app cache). Keep
    /// System anti-downgrade/revocation tombstone and all Cavetto Home files.
    DeleteAppData,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum CleanupScope {
    SystemCaches,
    AppCaches { app: Option<String> },
    AllCaches,
    RetainedAppSandbox { app: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageSpaces {
    pub system_root: PathBuf,
    pub sandbox_root: PathBuf,
    pub home_root: PathBuf,
    pub legacy_inline_installs: bool,
}

impl StorageSpaces {
    pub fn unified(base: &Path) -> Self {
        Self {
            system_root: base.join("system"),
            sandbox_root: base.join("sandboxes"),
            home_root: base.join("home"),
            legacy_inline_installs: false,
        }
    }

    pub fn legacy(root: &Path) -> Self {
        Self {
            system_root: root.to_path_buf(),
            sandbox_root: root.join("installs"),
            home_root: root.join("home"),
            legacy_inline_installs: true,
        }
    }

    pub fn from_roots(
        system_root: PathBuf,
        sandbox_root: PathBuf,
        home_root: PathBuf,
    ) -> Result<Self, String> {
        let spaces = Self {
            system_root,
            sandbox_root,
            home_root,
            legacy_inline_installs: false,
        };
        spaces.ensure_layout()?;
        let sys = spaces.system_root.canonicalize().map_err(|e| e.to_string())?;
        let sbx = spaces.sandbox_root.canonicalize().map_err(|e| e.to_string())?;
        let home = spaces.home_root.canonicalize().map_err(|e| e.to_string())?;
        for (a, b) in [(&sys, &sbx), (&sys, &home), (&sbx, &home)] {
            if a == b || a.starts_with(b) || b.starts_with(a) {
                return Err(format!(
                    "storage spaces must be disjoint ({} vs {})",
                    a.display(),
                    b.display()
                ));
            }
        }
        Ok(spaces)
    }

    pub fn system_cache_dir(&self) -> PathBuf {
        self.system_root.join("cache")
    }

    pub fn system_evidence_dir(&self) -> PathBuf {
        self.system_root.join("evidence")
    }

    pub fn app_sandbox_dir(&self, app_digest: &str) -> PathBuf {
        if self.legacy_inline_installs {
            self.system_root.join("installs").join(app_digest).join("data")
        } else {
            self.sandbox_root.join(app_digest)
        }
    }

    pub fn ensure_layout(&self) -> Result<(), String> {
        for dir in [
            &self.system_root,
            &self.system_cache_dir(),
            &self.sandbox_root,
            &self.home_root,
        ] {
            create_private_dir(dir)?;
        }
        Ok(())
    }
}

fn create_private_dir(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeEntry {
    pub relative_path: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemUsage {
    pub root: String,
    pub metadata_bytes: u64,
    pub metadata_files: u64,
    pub cache_bytes: u64,
    pub cache_files: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSandboxUsage {
    pub app: String,
    pub install_state: String,
    pub sandbox_dir: String,
    pub business_bytes: u64,
    pub storage_bytes: u64,
    pub cache_bytes: u64,
    pub total_bytes: u64,
    pub file_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CavettoHomeUsage {
    pub root: String,
    pub total_bytes: u64,
    pub file_count: u64,
    pub entries: Vec<HomeEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageUsageReport {
    pub spaces: Vec<String>,
    pub system: SystemUsage,
    pub app_sandboxes: Vec<AppSandboxUsage>,
    pub cavetto_home: CavettoHomeUsage,
    pub host_directory_sync_supported: bool,
    pub host_directory_sync_note: String,
}

/// Metadata-only usage for an application-facing storage panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StorageTotals {
    /// Combined file lengths, without reading file contents.
    pub total_bytes: u64,
    /// Number of regular files.
    pub file_count: u64,
}

/// Storage totals without application identities, file names, paths or hashes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StorageSummary {
    /// Host metadata and caches.
    pub system: StorageTotals,
    /// Private application totals.
    pub app_sandboxes: Vec<StorageTotals>,
    /// User-owned library totals.
    pub cavetto_home: StorageTotals,
    /// Whether the current host supports directory synchronization.
    pub host_directory_sync_supported: bool,
}

impl crate::Core {
    /// Return path-free usage totals for the UI. Large media contribute their
    /// lengths without entering the bounded file read or export path.
    ///
    /// # Errors
    /// Returns an error for inaccessible or excessively large inventories.
    pub fn storage_summary(&self) -> Result<StorageSummary, String> {
        let system = self.store.system_usage()?;
        let app_sandboxes = self
            .store
            .sandbox_inventory()?
            .into_iter()
            .map(|usage| StorageTotals {
                total_bytes: usage.total_bytes,
                file_count: usage.file_count,
            })
            .collect();
        let mut home = StorageTotals {
            total_bytes: 0,
            file_count: 0,
        };
        visit_home_files(self.home_root(), |_, path| {
            let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
            if !meta.is_file() {
                return Err("Cavetto Home entry changed during scan".into());
            }
            home.total_bytes = home
                .total_bytes
                .checked_add(meta.len())
                .ok_or("home size overflow")?;
            home.file_count += 1;
            Ok(())
        })?;
        Ok(StorageSummary {
            system: StorageTotals {
                total_bytes: system.total_bytes,
                file_count: system.metadata_files.saturating_add(system.cache_files),
            },
            app_sandboxes,
            cavetto_home: home,
            host_directory_sync_supported: HOST_DIRECTORY_SYNC_SUPPORTED,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupReceipt {
    pub scope: String,
    pub reclaimed_bytes: u64,
    pub reclaimed_files: u64,
    pub cleared_paths: Vec<String>,
    pub cavetto_home_untouched: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UninstallReceipt {
    pub app: String,
    pub level: UninstallLevel,
    pub grants_revoked: bool,
    pub reclaimed_bytes: u64,
    pub reclaimed_files: u64,
    pub sandbox_retained: bool,
    pub cavetto_home_preserved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportReceipt {
    pub destination_dir: String,
    pub exported_files: Vec<HomeEntry>,
    pub total_bytes: u64,
    pub verified: bool,
}

pub fn validate_relative_home_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("invalid Cavetto Home relative path".into());
    }
    let rel = Path::new(trimmed);
    let mut normalized = PathBuf::new();
    let mut depth = 0usize;
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_str().ok_or("non-UTF8 filename")?;
                if s.is_empty() || s.starts_with('.') || s.contains('\\') || s.contains('/') {
                    return Err("invalid Cavetto Home path segment".into());
                }
                depth += 1;
                if depth > MAX_HOME_DEPTH {
                    return Err("Cavetto Home path exceeds max depth".into());
                }
                normalized.push(seg);
            }
            _ => return Err("Cavetto Home path must be relative with normal segments".into()),
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err("empty Cavetto Home path".into());
    }
    Ok(normalized)
}

pub fn dir_stats_no_follow(dir: &Path) -> Result<(u64, u64), String> {
    if !dir.try_exists().map_err(|e| e.to_string())? {
        return Ok((0, 0));
    }
    let meta = fs::symlink_metadata(dir).map_err(|e| e.to_string())?;
    if !meta.is_dir() {
        return Ok((0, 0));
    }
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        for entry in fs::read_dir(&cur).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let ft = entry.file_type().map_err(|e| e.to_string())?;
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file() {
                let len = fs::symlink_metadata(&path).map_err(|e| e.to_string())?.len();
                bytes = bytes.saturating_add(len);
                files = files.saturating_add(1);
            }
        }
    }
    Ok((bytes, files))
}

pub fn clear_directory_contents(dir: &Path) -> Result<(u64, u64), String> {
    if !dir.try_exists().map_err(|e| e.to_string())? {
        return Ok((0, 0));
    }
    let meta = fs::symlink_metadata(dir).map_err(|e| e.to_string())?;
    if !meta.is_dir() {
        return Ok((0, 0));
    }
    let (bytes, files) = dir_stats_no_follow(dir)?;
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        if ft.is_dir() {
            fs::remove_dir_all(entry.path()).map_err(|e| e.to_string())?;
        } else {
            fs::remove_file(entry.path()).map_err(|e| e.to_string())?;
        }
    }
    sync_dir(dir).map_err(|e| e.to_string())?;
    Ok((bytes, files))
}

fn visit_home_files(
    home_root: &Path,
    mut visit: impl FnMut(&Path, &Path) -> Result<(), String>,
) -> Result<(), String> {
    if !home_root.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    let canonical_root = home_root.canonicalize().map_err(|e| e.to_string())?;
    let mut entries = 0;
    let mut directories = 0;
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let dir = home_root.join(&rel);
        for item in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let item = item.map_err(|e| e.to_string())?;
            let name = item.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let ft = item.file_type().map_err(|e| e.to_string())?;
            if ft.is_symlink() {
                continue;
            }
            let next_rel = rel.join(&name);
            let abs = item.path();
            if ft.is_dir() {
                directories += 1;
                if directories > MAX_HOME_ENTRIES {
                    return Err("Cavetto Home directory limit exceeded".into());
                }
                stack.push(next_rel);
            } else if ft.is_file() {
                if entries >= MAX_HOME_ENTRIES {
                    return Err("Cavetto Home entry limit exceeded".into());
                }
                let canonical = abs.canonicalize().map_err(|e| e.to_string())?;
                if !canonical.starts_with(&canonical_root) {
                    return Err("Cavetto Home entry escapes home root".into());
                }
                visit(&next_rel, &canonical)?;
                entries += 1;
            }
        }
    }
    Ok(())
}

pub fn list_home_entries(home_root: &Path) -> Result<Vec<HomeEntry>, String> {
    let mut entries = Vec::new();
    visit_home_files(home_root, |relative, path| {
        let data = read_bounded_file(path, MAX_HOME_FILE_BYTES)?;
        entries.push(HomeEntry {
            relative_path: relative.to_string_lossy().replace('\\', "/"),
            bytes: data.len() as u64,
            sha256: sha256_hex(&data),
        });
        Ok(())
    })?;
    entries.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(entries)
}

pub fn write_home_file(
    home_root: &Path,
    relative_path: &str,
    bytes: &[u8],
) -> Result<HomeEntry, String> {
    if bytes.len() > MAX_HOME_FILE_BYTES {
        return Err("Cavetto Home file exceeds 32 MiB limit".into());
    }
    create_private_dir(home_root)?;
    let rel = validate_relative_home_path(relative_path)?;
    let target = home_root.join(&rel);
    let parent = target.parent().ok_or("missing parent directory")?;
    create_private_dir(parent)?;
    let canonical_root = home_root.canonicalize().map_err(|e| e.to_string())?;
    let canonical_parent = parent.canonicalize().map_err(|e| e.to_string())?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err("Cavetto Home target escapes root".into());
    }
    if target.try_exists().map_err(|e| e.to_string())? {
        return Err(format!(
            "conflict: '{}' already exists in Cavetto Home",
            rel.to_string_lossy()
        ));
    }
    let mut tmp = NamedTempFile::new_in(&canonical_parent).map_err(|e| e.to_string())?;
    tmp.write_all(bytes)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    tmp.persist_noclobber(&target)
        .map_err(|e| format!("persist Cavetto Home file: {e}"))?;
    sync_dir(&canonical_parent).map_err(|e| e.to_string())?;
    Ok(HomeEntry {
        relative_path: rel.to_string_lossy().replace('\\', "/"),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(bytes),
    })
}

pub fn read_home_file(home_root: &Path, relative_path: &str) -> Result<Vec<u8>, String> {
    let rel = validate_relative_home_path(relative_path)?;
    let target = home_root.join(&rel);
    let canonical_root = home_root.canonicalize().map_err(|e| e.to_string())?;
    let canonical = target.canonicalize().map_err(|e| e.to_string())?;
    if !canonical.starts_with(&canonical_root) {
        return Err("Cavetto Home read escapes home root".into());
    }
    let meta = fs::symlink_metadata(&canonical).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Cavetto Home target is not a regular file".into());
    }
    read_bounded_file(&canonical, MAX_HOME_FILE_BYTES)
}

pub fn export_home_to_destination(
    spaces: &StorageSpaces,
    relative_paths: Option<&[String]>,
    dest_dir: &Path,
) -> Result<ExportReceipt, String> {
    if !dest_dir.is_dir() {
        return Err("export destination must be an existing directory".into());
    }
    let canon_dest = dest_dir.canonicalize().map_err(|e| e.to_string())?;
    for protected in [&spaces.system_root, &spaces.sandbox_root, &spaces.home_root] {
        if protected.try_exists().map_err(|e| e.to_string())? {
            let canon_p = protected.canonicalize().map_err(|e| e.to_string())?;
            if canon_dest == canon_p || canon_dest.starts_with(&canon_p) || canon_p.starts_with(&canon_dest) {
                return Err("export destination must stay outside managed Cavetto storage spaces".into());
            }
        }
    }

    let requested: Vec<HomeEntry> = match relative_paths {
        Some(paths) => {
            let mut out = Vec::new();
            for raw in paths {
                let rel = validate_relative_home_path(raw)?;
                let data = read_home_file(&spaces.home_root, &rel.to_string_lossy())?;
                out.push(HomeEntry {
                    relative_path: rel.to_string_lossy().replace('\\', "/"),
                    bytes: data.len() as u64,
                    sha256: sha256_hex(&data),
                });
            }
            out
        }
        None => list_home_entries(&spaces.home_root)?,
    };

    let mut exported = Vec::with_capacity(requested.len());
    let mut total_bytes = 0u64;
    for entry in requested {
        let rel = validate_relative_home_path(&entry.relative_path)?;
        let bytes = read_home_file(&spaces.home_root, &entry.relative_path)?;
        if sha256_hex(&bytes) != entry.sha256 {
            return Err(format!("source digest changed during export: {}", entry.relative_path));
        }
        let target = canon_dest.join(&rel);
        let parent = target.parent().ok_or("missing export parent directory")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let canon_parent = parent.canonicalize().map_err(|e| e.to_string())?;
        if !canon_parent.starts_with(&canon_dest) {
            return Err("export destination parent escapes root".into());
        }
        if target.try_exists().map_err(|e| e.to_string())? {
            return Err(format!(
                "conflict: export target '{}' already exists",
                target.display()
            ));
        }
        let mut tmp = NamedTempFile::new_in(&canon_parent).map_err(|e| e.to_string())?;
        tmp.write_all(&bytes)
            .and_then(|_| tmp.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        tmp.persist_noclobber(&target)
            .map_err(|e| format!("persist export file: {e}"))?;
        sync_dir(&canon_parent).map_err(|e| e.to_string())?;
        let readback = read_bounded_file(&target, MAX_HOME_FILE_BYTES)?;
        if sha256_hex(&readback) != entry.sha256 || readback.len() != bytes.len() {
            return Err(format!("post-export verification failed for {}", entry.relative_path));
        }
        total_bytes = total_bytes.saturating_add(readback.len() as u64);
        exported.push(entry);
    }

    Ok(ExportReceipt {
        destination_dir: canon_dest.to_string_lossy().into_owned(),
        exported_files: exported,
        total_bytes,
        verified: true,
    })
}

fn read_bounded_file(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    File::open(path)
        .and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut out))
        .map_err(|e| e.to_string())?;
    if out.len() > limit {
        return Err(format!("file exceeds {limit}-byte safety limit"));
    }
    Ok(out)
}

#[cfg(test)]
mod summary_tests {
    use super::*;

    #[test]
    fn summary_counts_large_media_without_disclosing_paths_or_weakening_export_limits() {
        let temp = tempfile::tempdir().unwrap();
        let spaces = StorageSpaces::unified(temp.path());
        let core = crate::Core::open_spaces(spaces.clone()).unwrap();
        let private_name = "private-title";
        let home = spaces.home_root.join(private_name);
        fs::create_dir(&home).unwrap();
        fs::write(home.join("document"), b"abc").unwrap();
        fs::write(home.join(".internal"), b"ignored").unwrap();
        let regular = core.storage_usage().unwrap();
        let summary = core.storage_summary().unwrap();
        assert_eq!(
            summary.cavetto_home.total_bytes,
            regular.cavetto_home.total_bytes
        );
        assert_eq!(summary.cavetto_home.file_count, 1);
        assert_eq!(summary.system.total_bytes, regular.system.total_bytes);

        let media = home.join("film.mp4");
        let large = MAX_HOME_FILE_BYTES as u64 + 1;
        File::create(&media).unwrap().set_len(large).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&media, home.join("alias")).unwrap();
        let summary = core.storage_summary().unwrap();
        assert_eq!(summary.cavetto_home.file_count, 2);
        assert_eq!(summary.cavetto_home.total_bytes, large + 3);
        let json = serde_json::to_string(&summary).unwrap();
        assert!(!json.contains(private_name));
        assert!(!json.contains("root") && !json.contains("sha256") && !json.contains("entries"));
        assert!(core.read_home_file("private-title/film.mp4").is_err());
    }
}
