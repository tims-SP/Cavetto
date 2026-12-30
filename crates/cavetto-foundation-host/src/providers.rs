//! Foundation provider state machines for Home, Images, Books and Video.
//! Pure state transitions and bounded local-file projections live here so the
//! Host remains a thin runtime adapter over Core and the L2 host providers.
use crate::storage;
use cavetto_core::{
    storage::{self as core_storage, HomeEntry},
    Core,
};
use cavetto_host_books::{Book, EXTENSIONS as BOOK_EXTENSIONS, LIMIT as BOOK_LIMIT};
use cavetto_host_home::{
    restore_with, validate_save, Edit, Layout, Placement, Provider as HomeProvider, Size,
    MAX_LAYOUT,
};
use cavetto_host_images::{
    export_png, metadata, Edits, Entry as ImageEntry, Preview, EXTENSIONS as IMAGE_EXTENSIONS,
    MAX_FILE as IMAGE_LIMIT,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Cursor,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::SystemTime,
};

#[cfg(target_os = "linux")]
mod excerpt_removal;
#[cfg(target_os = "linux")]
mod image_export;
#[cfg(target_os = "linux")]
mod media_export;
#[cfg(target_os = "linux")]
pub(crate) use media_export::recovery::{Library as ExportLibrary, Slot as ExportSlot};
#[cfg(target_os = "linux")]
pub(crate) use image_export::PngExport;

const MAX_IMAGES: usize = 200;
const MAX_BOOKS: usize = 64;
const MAX_VIDEOS: usize = 64;
const MAX_EXCERPTS: usize = 500;
const VIDEO_LIMIT: u64 = 512 * 1024 * 1024;
const HOME_FILE: &str = "home.json";
const HOME_PREVIOUS: &str = "home.previous.json";

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn short(bytes: &[u8]) -> String {
    digest(bytes).chars().take(16).collect()
}

fn err_msg(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn remove_if_present(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

fn open_regular(path: &Path, limit: u64) -> Result<File, String> {
    storage::open_regular(path, limit, false).map_err(err_msg)
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    storage::read_bounded(path, limit, false).map_err(err_msg)
}

fn library_path(
    root: &Path,
    rel: &str,
    extensions: &[&str],
    limit: u64,
) -> Result<(String, Vec<u8>), String> {
    let target = validate_existing_path(root, rel, extensions, limit)?;
    let data = read_bounded(&target, limit)?;
    Ok((rel.to_owned(), data))
}

fn validate_existing_path(
    root: &Path,
    rel: &str,
    extensions: &[&str],
    limit: u64,
) -> Result<PathBuf, String> {
    validate_media_name(rel, extensions)?;
    let canonical_root = root.canonicalize().map_err(err_msg)?;
    let mut target = canonical_root.clone();
    for component in rel.split('/') {
        target.push(component);
        let kind = fs::symlink_metadata(&target)
            .map_err(|_| "media file not found")?
            .file_type();
        if kind.is_symlink() {
            return Err("media links are not supported".into());
        }
    }
    let target = target.canonicalize().map_err(|_| "media file not found")?;
    if !target.starts_with(&canonical_root) || target == canonical_root {
        return Err("selected media escapes the library".into());
    }
    let meta = fs::symlink_metadata(&target).map_err(err_msg)?;
    if !meta.is_file() || meta.len() > limit {
        return Err("selected media is invalid or too large".into());
    }
    Ok(target)
}

fn validate_media_name(rel: &str, extensions: &[&str]) -> Result<(), String> {
    if rel.is_empty()
        || rel.len() > 512
        || rel.chars().any(char::is_control)
        || rel.starts_with('/')
        || rel.contains('\\')
        || Path::new(rel)
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        || rel
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == ".." || part.starts_with('.'))
    {
        return Err("invalid media path".into());
    }
    let ext = Path::new(rel)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !extensions.contains(&ext.as_str()) {
        return Err("unsupported media type".into());
    }
    Ok(())
}

fn scan_library(root: &Path, extensions: &[&str], limit: u64, max_results: usize) -> Vec<String> {
    fn walk(
        dir: &Path,
        root: &Path,
        extensions: &[&str],
        limit: u64,
        max_results: usize,
        depth: usize,
        out: &mut Vec<String>,
    ) {
        if depth > 2 || out.len() >= max_results {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if out.len() >= max_results {
                return;
            }
            if entry
                .file_name()
                .to_str()
                .is_none_or(|name| name.starts_with('.'))
            {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                walk(&path, root, extensions, limit, max_results, depth + 1, out);
            } else if kind.is_file() {
                let Some(rel) = path.strip_prefix(root).ok().and_then(Path::to_str) else {
                    continue;
                };
                let rel = rel.replace(std::path::MAIN_SEPARATOR, "/");
                if validate_media_name(&rel, extensions).is_ok()
                    && entry.metadata().is_ok_and(|meta| meta.len() <= limit)
                {
                    out.push(rel);
                }
            }
        }
    }
    let Ok(canonical) = root.canonicalize() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    walk(
        &canonical,
        &canonical,
        extensions,
        limit,
        max_results,
        0,
        &mut out,
    );
    out.sort();
    out
}

// Index files are metadata, never a place to stream arbitrary bytes. Account
// for up to 64 embedded subtitle files plus JSON escaping and playlist data.
fn index_limit(name: &str) -> u64 {
    match name {
        HOME_FILE | HOME_PREVIOUS => MAX_LAYOUT,
        "images.json" => 2 * 1024 * 1024,
        "books.json" | "videos.json" => 64 * 1024 * 1024,
        _ => 0,
    }
}

fn read_index(dir: &Path, name: &str) -> Result<Option<Vec<u8>>, String> {
    storage::read_index(&dir.join(name), index_limit(name)).map_err(err_msg)
}

fn encode_state<T: Serialize>(dir: &Path, file: &str, state: &T) -> Result<Vec<u8>, String> {
    storage::check_index(&dir.join(file), index_limit(file)).map_err(err_msg)?;
    let bytes = serde_json::to_vec_pretty(state).map_err(err_msg)?;
    if bytes.len() as u64 > index_limit(file) {
        return Err(format!("provider index size limit reached: {file}"));
    }
    Ok(bytes)
}

fn write_state<T: Serialize>(dir: &Path, file: &str, state: &T) -> Result<(), String> {
    let bytes = encode_state(dir, file, state)?;
    storage::write_private(&dir.join(file), &bytes).map_err(err_msg)
}

#[cfg(not(target_os = "linux"))]
fn write_export(core: &Core, file: &str, bytes: &[u8], saved: String) -> (String, Option<Value>) {
    export_result(file, saved, core.write_home_file(file, bytes))
}

fn export_result(
    file: &str,
    saved: String,
    result: Result<HomeEntry, String>,
) -> (String, Option<Value>) {
    let (status, receipt) = match result {
        Ok(entry) => (
            saved,
            json!({"status":"saved","file":entry.relative_path,"bytes":entry.bytes,"sha256":entry.sha256}),
        ),
        Err(error) if error.starts_with("conflict:") => (
            "Already exists. Existing file unchanged.".into(),
            json!({"status":"conflict","file":file}),
        ),
        Err(_) => (
            "Export failed".into(),
            json!({"status":"failed","reason":"write_failed"}),
        ),
    };
    (status, Some(receipt))
}

// The private index is written after Home has settled the export. Its failure
// cannot undo publication or turn a no-clobber conflict into a failed write.
fn finish_export(
    index: Result<(), String>,
    status: &mut String,
    receipt: Option<&mut Value>,
) -> Result<(), String> {
    if let Err(error) = index {
        let Some(result) =
            receipt.filter(|r| matches!(r["status"].as_str(), Some("saved" | "conflict" | "unknown")))
        else {
            return Err(error);
        };
        result["warning"] = json!("index_update_failed");
        status.push_str(" · Could not update the library index.");
    }
    Ok(())
}

fn load_state<T: for<'de> Deserialize<'de> + Default>(dir: &Path, file: &str) -> Result<T, String> {
    match read_index(dir, file)? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(err_msg),
        None => Ok(T::default()),
    }
}

fn validate_selection<'a>(
    ids: impl Iterator<Item = &'a str>,
    current: Option<&str>,
    limit: usize,
) -> Result<(), String> {
    let mut records = BTreeSet::new();
    for id in ids {
        if records.len() == limit || !records.insert(id) {
            return Err("duplicate or excessive media entries".into());
        }
    }
    if current.is_some_and(|id| !records.contains(id)) {
        return Err("selected media entry does not exist".into());
    }
    Ok(())
}

/// The index is persisted user data. Only the provider chooses the directory
/// and file format, even when a record predates the current release.
fn asset_path(dir: &Path, collection: &str, id: &str) -> Result<PathBuf, String> {
    if id.len() != 16
        || !id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("invalid media identifier".into());
    }
    let parent = dir.join(collection);
    let path = parent.join(format!("{id}.bin"));
    for (entry, is_dir) in [(&parent, true), (&path, false)] {
        match fs::symlink_metadata(entry) {
            Ok(meta) if (is_dir && meta.is_dir()) || (!is_dir && meta.is_file()) => {}
            Ok(_) => return Err("invalid private media storage".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(err_msg(e)),
        }
    }
    Ok(path)
}

fn write_owned(dir: &Path, collection: &str, id: &str, bytes: &[u8]) -> Result<(), String> {
    let path = asset_path(dir, collection, id)?;
    if path.try_exists().map_err(err_msg)? {
        if storage::read_bounded(&path, bytes.len() as u64, true).map_err(err_msg)? != bytes {
            return Err("private media file already exists with different content".into());
        }
        return Ok(());
    }
    fs::create_dir_all(dir.join(collection)).map_err(err_msg)?;
    storage::write_private(&path, bytes).map_err(err_msg)
}

/// Publish an index only after its private copy is ready. A directory sync
/// can fail after the rename, so only discard a new copy if the index can be
/// read back and demonstrably does not contain the new state.
fn commit_import<T: Serialize>(
    dir: &Path,
    collection: &str,
    id: &str,
    data: &[u8],
    next: &T,
) -> Result<(), String> {
    let index = format!("{collection}.json");
    let bytes = encode_state(dir, &index, next)?;
    let path = asset_path(dir, collection, id)?;
    let existed = path.try_exists().map_err(err_msg)?;
    write_owned(dir, collection, id, data)?;
    if let Err(error) = storage::write_private(&dir.join(&index), &bytes) {
        if !existed
            && read_index(dir, &index).is_ok_and(|saved| saved.as_deref() != Some(bytes.as_slice()))
        {
            remove_if_present(&path)?;
        }
        return Err(err_msg(error));
    }
    Ok(())
}

/// Commit the index first. An interrupted cleanup may leave an unreferenced
/// private copy, but cannot leave a live record pointing at deleted data.
fn commit_removal<T: Serialize>(
    business: &Path,
    index: &str,
    current: &mut T,
    next: T,
    asset: &Path,
) -> Result<(), String> {
    write_state(business, index, &next)?;
    if let Err(error) = remove_if_present(asset) {
        if write_state(business, index, current).is_err() {
            *current = next;
            return Err("media entry removed but private copy could not be cleaned up".into());
        }
        return Err(error);
    }
    *current = next;
    Ok(())
}

// ---------- Images ----------

#[derive(Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
struct ImageRecord {
    id: String,
    name: String,
    meta: String,
    stored: String,
    edits: Edits,
    favorite: bool,
    hidden: bool,
    tags: Vec<String>,
    #[cfg_attr(not(target_os = "linux"), serde(skip))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    collections: Vec<String>,
}

#[cfg(target_os = "linux")]
fn valid_image_collection(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}') == name
        && !name.chars().any(char::is_control)
}

impl ImageRecord {
    fn asset(&self, business: &Path) -> Result<PathBuf, String> {
        if self.stored != format!("images/{}.bin", self.id) {
            return Err("invalid image index".into());
        }
        asset_path(business, "images", &self.id)
    }

    fn read(&self, business: &Path) -> Result<Vec<u8>, String> {
        let data =
            storage::read_bounded(&self.asset(business)?, IMAGE_LIMIT, true).map_err(err_msg)?;
        if short(&data) != self.id {
            return Err("image content changed or corrupted".into());
        }
        Ok(data)
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct ImagesState {
    items: Vec<ImageRecord>,
    selected: Option<String>,
    pub status: String,
    receipt: Option<Value>,
    /// Only the selected image crosses the Scene boundary. Never persist these bytes.
    #[serde(skip)]
    preview: Option<Arc<str>>,
    #[cfg(target_os = "linux")]
    #[serde(skip)]
    export_view: media_export::View,
}

impl ImagesState {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let mut state: Self = load_state(dir, "images.json")?;
        validate_selection(
            state.items.iter().map(|item| item.id.as_str()),
            state.selected.as_deref(),
            MAX_IMAGES,
        )?;
        for item in &state.items {
            item.asset(dir)?;
            validate_media_name(&item.name, IMAGE_EXTENSIONS)?;
            #[cfg(target_os = "linux")]
            if item.collections.len() > 16
                || item.collections.iter().any(|name| !valid_image_collection(name))
                || item.collections.iter().collect::<BTreeSet<_>>().len() != item.collections.len()
            {
                return Err("invalid saved image collections".into());
            }
            if item.tags.len() > 16
                || item.tags.iter().any(|tag| {
                    tag.trim().is_empty() || tag.len() > 32 || tag.chars().any(char::is_control)
                })
                || !(-90..=90).contains(&item.edits.brightness)
                || item.edits.rotation >= 4
            {
                return Err("invalid saved image edits or tags".into());
            }
        }
        #[cfg(target_os = "linux")]
        state.retire_copy_offer();
        state.restore_preview(dir);
        Ok(state)
    }

    fn save(&self, dir: &Path) -> Result<(), String> {
        write_state(dir, "images.json", self)
    }

    fn find(&self, id: &str) -> Result<&ImageRecord, String> {
        self.items
            .iter()
            .find(|item| item.id == id)
            .ok_or_else(|| "image unavailable".to_string())
    }

    fn find_mut(&mut self, id: &str) -> Result<&mut ImageRecord, String> {
        self.items
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| "image unavailable".to_string())
    }

    fn entry(record: &ImageRecord) -> ImageEntry {
        ImageEntry {
            albums: Default::default(),
            collections: if cfg!(target_os = "linux") {
                record.collections.iter().cloned().collect()
            } else {
                Default::default()
            },
            tags: record.tags.iter().cloned().collect(),
            favorite: record.favorite,
            hidden: record.hidden,
            edits: record.edits.clone(),
            revision: String::new(),
        }
    }

    fn prepare_preview(
        record: &ImageRecord,
        data: &[u8],
        cache: Option<&Path>,
    ) -> Result<Arc<str>, String> {
        let image = Preview::new(data, &record.edits)?;
        if let Some(cache) = cache {
            fs::create_dir_all(cache).map_err(err_msg)?;
            storage::write_private(
                &cache.join(format!("{}.png", record.id)),
                &image.thumbnail()?,
            )
            .map_err(err_msg)?;
            storage::write_private(
                &cache.join(format!("{}-preview.png", record.id)),
                &image.png()?,
            )
            .map_err(err_msg)?;
        }
        image.inline().map(Arc::from)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn clear_selection(&mut self, business: &Path) -> Result<(), String> {
        let mut next = self.clone();
        next.selected = None;
        next.preview = None;
        next.status.clear();
        self.commit(business, next)
    }

    // The page already owns the edited pixels. Never reopen the original or
    // use a cache file as the content of a share approval.
    #[cfg(target_os = "linux")]
    pub(super) fn selected_preview(&self) -> Option<(&str, &Arc<str>)> {
        let id = self.selected.as_deref()?;
        self.find(id).ok()?;
        Some((id, self.preview.as_ref()?))
    }

    fn restore_preview(&mut self, business: &Path) {
        self.preview = None;
        let Some(id) = self.selected.as_deref() else {
            return;
        };
        let result = self
            .find(id)
            .and_then(|record| Self::prepare_preview(record, &record.read(business)?, None));
        match result {
            Ok(image) => self.preview = Some(image),
            Err(_) => self.status = "Image preview unavailable. Check the imported copy.".into(),
        }
    }

    fn replace_receipt(&mut self, receipt: Option<Value>) {
        #[cfg(target_os = "linux")]
        { self.export_view = Default::default(); }
        self.receipt = receipt;
    }

    fn commit(&mut self, business: &Path, mut next: Self) -> Result<(), String> {
        next.replace_receipt(None);
        next.save(business)?;
        *self = next;
        Ok(())
    }

    pub fn import(
        &mut self,
        business: &Path,
        cache: &Path,
        root: &Path,
        rel: &str,
    ) -> Result<(), String> {
        if self.items.len() >= MAX_IMAGES {
            return Err("image library supports up to 200 images".into());
        }
        let (rel, data) = library_path(root, rel, IMAGE_EXTENSIONS, IMAGE_LIMIT)?;
        let id = short(&data);
        if self.items.iter().any(|item| item.id == id) {
            self.replace_receipt(Some(json!({"status":"conflict","reason":"image already imported"})));
            self.status = "Image already imported".into();
            return Ok(());
        }
        let mut cursor = Cursor::new(&data);
        let meta = metadata(&mut cursor, data.len() as u64)?;
        let stored = format!("images/{id}.bin");
        let record = ImageRecord {
            id: id.clone(),
            name: rel,
            meta,
            stored,
            edits: Edits::default(),
            favorite: false,
            hidden: false,
            tags: Vec::new(),
            collections: Vec::new(),
        };
        let mut next = self.clone();
        next.preview = Some(Self::prepare_preview(&record, &data, Some(cache))?);
        next.items.push(record);
        next.selected = Some(id.clone());
        next.replace_receipt(None);
        next.status = "Image imported".into();
        commit_import(business, "images", &id, &data, &next)?;
        *self = next;
        Ok(())
    }

    pub fn select(&mut self, business: &Path, id: &str) -> Result<(), String> {
        let record = self.find(id)?;
        let mut next = self.clone();
        if self.selected.as_deref() != Some(id) || self.preview.is_none() {
            next.preview = Some(Self::prepare_preview(
                record,
                &record.read(business)?,
                None,
            )?);
        }
        next.selected = Some(id.to_owned());
        next.status = "Image selected".into();
        self.commit(business, next)
    }

    pub fn edit(
        &mut self,
        business: &Path,
        cache: &Path,
        id: &str,
        edit: &str,
    ) -> Result<(), String> {
        let mut next = self.clone();
        let record = next.find_mut(id)?;
        match edit {
            "rotate" => record.edits.rotation = record.edits.rotation.wrapping_add(1) % 4,
            "mirror" => record.edits.mirror = !record.edits.mirror,
            "monochrome" => record.edits.monochrome = !record.edits.monochrome,
            "square" => record.edits.square = !record.edits.square,
            "brightness_up" => {
                record.edits.brightness = record.edits.brightness.saturating_add(15).clamp(-90, 90)
            }
            "brightness_down" => {
                record.edits.brightness = record.edits.brightness.saturating_sub(15).clamp(-90, 90)
            }
            "favorite" => record.favorite = !record.favorite,
            "hidden" => record.hidden = !record.hidden,
            _ => return Err("unsupported image edit".into()),
        }
        if !matches!(edit, "favorite" | "hidden") || self.selected.as_deref() != Some(id) {
            next.preview = Some(Self::prepare_preview(
                record,
                &record.read(business)?,
                Some(cache),
            )?);
            next.selected = Some(id.to_owned());
        }
        if edit == "hidden" {
            let hidden = next.find(id)?.hidden;
            if let Some(other) = next.items.iter().find(|item| item.hidden != hidden) {
                next.selected = Some(other.id.clone());
                next.restore_preview(business);
            }
        }
        next.status = "Image updated".into();
        self.commit(business, next)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn set_collection(
        &mut self,
        business: &Path,
        id: &str,
        collection: &str,
        member: bool,
    ) -> Result<bool, String> {
        let names = &self.find(id)?.collections;
        if !valid_image_collection(collection) {
            return Err("invalid image collection name".into());
        }
        if names.iter().any(|name| name == collection) == member {
            return Ok(false);
        }
        if member && names.len() >= 16 {
            return Err("image supports up to 16 collections".into());
        }
        let mut next = self.clone();
        let names = &mut next.find_mut(id)?.collections;
        if member {
            names.push(collection.to_owned());
            next.status = "Image added to collection".into();
        } else {
            names.retain(|name| name != collection);
            next.status = "Image removed from collection".into();
        }
        next.save(business)?;
        *self = next;
        Ok(true)
    }

    pub fn tag(&mut self, business: &Path, id: &str, tag: &str) -> Result<(), String> {
        self.update_tag(business, id, tag, false).map(|_| ())
    }

    pub fn add_tag(&mut self, business: &Path, id: &str, tag: &str) -> Result<bool, String> {
        self.update_tag(business, id, tag, true)
    }

    fn update_tag(&mut self, business: &Path, id: &str, tag: &str, add_only: bool) -> Result<bool, String> {
        let tag = tag.trim();
        if tag.is_empty() || tag.len() > 32 || tag.chars().any(char::is_control) {
            return Err("tag must be 1-32 visible characters".into());
        }
        let mut next = self.clone();
        let record = next.find_mut(id)?;
        if let Some(index) = record.tags.iter().position(|item| item == tag) {
            if add_only {
                return Ok(false);
            }
            record.tags.remove(index);
        } else {
            if record.tags.len() >= 16 {
                return Err("image supports up to 16 tags".into());
            }
            record.tags.push(tag.to_owned());
        }
        next.status = "Image tags updated".into();
        self.commit(business, next)?;
        Ok(true)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn export(&mut self, core: &Core, business: &Path, id: &str) -> Result<(), String> {
        let record = self.find(id)?.clone();
        let data = record.read(business)?;
        let png = export_png(&data, &Self::entry(&record))?;
        let file = format!("Documents/images/image-{}.png", record.id);
        (self.status, self.receipt) =
            write_export(core, &file, &png, format!("Exported · {}", record.name));
        finish_export(self.save(business), &mut self.status, self.receipt.as_mut())
    }

    pub fn remove(&mut self, business: &Path, id: &str) -> Result<(), String> {
        let index = self
            .items
            .iter()
            .position(|item| item.id == id)
            .ok_or("image unavailable")?;
        let path = self.items[index].asset(business)?;
        let mut next = self.clone();
        next.items.remove(index);
        if next.items.iter().any(|item| item.id == id) {
            return Err("duplicate image identifier".into());
        }
        if next.selected.as_deref() == Some(id) {
            next.selected = next.items.first().map(|item| item.id.clone());
            next.restore_preview(business);
        }
        next.status = "Image removed".into();
        next.replace_receipt(None);
        commit_removal(business, "images.json", self, next, &path)
    }

    pub fn payload(&self, root: &Path) -> Value {
        let available = scan_library(root, IMAGE_EXTENSIONS, IMAGE_LIMIT, MAX_IMAGES);
        let items: Vec<_> = self
            .items
            .iter()
            .map(|item| {
                let entry = Self::entry(item);
                let mut payload = json!({
                    "id": item.id,
                    "name": item.name,
                    "meta": item.meta,
                    "preview": self.preview.as_deref().filter(|_| self.selected.as_deref() == Some(&item.id)),
                    "edits": item.edits,
                    "favorite": item.favorite,
                    "hidden": item.hidden,
                    "tags": item.tags,
                    "labels": entry.labels(),
                });
                if cfg!(target_os = "linux") {
                    payload["collections"] = json!(item.collections);
                }
                payload
            })
            .collect();
        let mut payload = json!({"items":items, "available":available, "selected":self.selected, "status":self.status, "receipt":self.receipt});
        if cfg!(target_os = "linux") {
            payload["canOrganizeCollections"] = json!(true);
        }
        #[cfg(target_os = "linux")]
        let payload = media_export::project(payload, &self.export_view);
        payload
    }
}

// ---------- Books ----------

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct BookRecord {
    id: String,
    name: String,
    title: String,
    author: String,
    revision: String,
    context: String,
    passages: usize,
    chapters: Vec<(usize, String)>,
}

/// Only the open book is cached. A changed or missing private copy must
/// pass the digest and parser again before publishing any text from it.
#[derive(Clone)]
struct Reading {
    id: String,
    modified: SystemTime,
    size: u64,
    book: Arc<Book>,
    context: String,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct BooksState {
    shelf: Vec<BookRecord>,
    current: Option<String>,
    positions: BTreeMap<String, usize>,
    bookmarks: BTreeMap<String, Vec<usize>>,
    annotations: BTreeMap<String, BTreeMap<usize, Value>>,
    excerpts: Vec<Value>,
    pub status: String,
    receipt: Option<Value>,
    #[serde(skip)]
    reading: OnceLock<Reading>,
    #[cfg(target_os = "linux")]
    #[serde(skip)]
    export_view: media_export::View,
}

// Hash the actual parser projection without copying a whole publication into
// a mailbox or allocating a second serialized book. Raw bytes retain their
// independent integrity digest in BookRecord::revision.
fn book_context(name: &str, revision: &str, book: &Book) -> Result<String, String> {
    struct HashWriter<'a>(&'a mut Sha256);
    impl std::io::Write for HashWriter<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> { self.0.update(bytes); Ok(bytes.len()) }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }
    let extension = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let format = match extension.as_str() { "md" | "markdown" => "markdown", "htm" | "html" => "html", other => other };
    let mut hash = Sha256::new();
    serde_json::to_writer(HashWriter(&mut hash), &("cavetto-book-rendered-v1", revision, format,
        &book.title, &book.author, &book.chapters, &book.passages)).map_err(err_msg)?;
    Ok(format!("{:x}", hash.finalize()))
}

impl BooksState {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let mut state: Self = load_state(dir, "books.json")?;
        validate_selection(
            state.shelf.iter().map(|item| item.id.as_str()),
            state.current.as_deref(),
            MAX_BOOKS,
        )?;
        for item in &state.shelf {
            asset_path(dir, "books", &item.id)?;
            validate_media_name(&item.name, BOOK_EXTENSIONS)?;
            if (!item.context.is_empty() && (item.context.len() != 64 ||
                    !item.context.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))))
                || item.revision.len() != 64
                || !item.revision.starts_with(&item.id)
                || !item.revision.bytes().all(|b| b.is_ascii_hexdigit())
                || item.passages == 0
                || state
                    .positions
                    .get(&item.id)
                    .is_some_and(|n| *n >= item.passages)
                || state
                    .bookmarks
                    .get(&item.id)
                    .is_some_and(|marks| marks.iter().any(|n| *n >= item.passages))
            {
                return Err("invalid saved publication or reading position".into());
            }
        }
        if state.annotations.iter().any(|(id, slots)| {
            let Some(record) = state.shelf.iter().find(|record| &record.id == id || &record.context == id) else { return true };
            slots.iter().any(|(position, value)| {
                *position >= record.passages || !value.is_object() ||
                    serde_json::to_vec(value).map_or(true, |bytes| bytes.len() > 8192)
            })
        }) { return Err("invalid saved annotation slots".into()); }
        if state.excerpts.len() > MAX_EXCERPTS {
            return Err("invalid saved excerpt count".into());
        }
        for excerpt in &mut state.excerpts {
            let fields = excerpt.as_object_mut().ok_or("invalid saved excerpt")?;
            let strings = ["title", "chapter", "revision", "text"];
            if strings.iter().any(|key| !fields.get(*key).is_some_and(Value::is_string))
                || fields.get("passage").and_then(Value::as_u64)
                    .and_then(|number| usize::try_from(number).ok()).is_none()
            {
                return Err("invalid saved excerpt".into());
            }
            // Accept historical index rows while projecting only the public fields.
            fields.retain(|key, _| key == "passage" || strings.contains(&key.as_str()));
        }
        Ok(state)
    }

    fn save(&self, dir: &Path) -> Result<(), String> {
        write_state(dir, "books.json", self)
    }

    fn replace_receipt(&mut self, receipt: Option<Value>) {
        #[cfg(target_os = "linux")]
        { self.export_view = Default::default(); }
        self.receipt = receipt;
    }

    fn commit(&mut self, business: &Path, mut next: Self) -> Result<(), String> {
        next.replace_receipt(None);
        next.save(business)?;
        *self = next;
        Ok(())
    }

    fn record(&self, id: &str) -> Result<BookRecord, String> {
        self.shelf
            .iter()
            .find(|book| book.id == id)
            .cloned()
            .ok_or_else(|| "book unavailable".to_string())
    }

    fn open(&self, business: &Path, id: &str) -> Result<(BookRecord, Arc<Book>, String), String> {
        let mut record = self.record(id)?;
        let path = asset_path(business, "books", &record.id)?;
        let metadata = fs::symlink_metadata(&path).map_err(err_msg)?;
        let modified = metadata.modified().ok();
        if let Some(active) = self.reading.get() {
            if active.id == id && Some(active.modified) == modified && active.size == metadata.len()
            {
                record.context = active.context.clone();
                return Ok((record, Arc::clone(&active.book), active.context.clone()));
            }
        }
        let data = storage::read_bounded(&path, BOOK_LIMIT, true).map_err(err_msg)?;
        if digest(&data) != record.revision {
            return Err("book content changed or corrupted".into());
        }
        let book = Arc::new(Book::parse(&record.name, &data)?);
        let context = book_context(&record.name, &record.revision, &book)?;
        if !record.context.is_empty() && record.context != context { return Err("book rendering context changed".into()); }
        record.context = context.clone();
        if let Some(modified) = modified {
            let _ = self.reading.set(Reading {
                id: id.into(),
                modified,
                size: data.len() as u64,
                book: Arc::clone(&book),
                context: context.clone(),
            });
        }
        Ok((record, book, context))
    }

    pub fn import(&mut self, business: &Path, root: &Path, rel: &str) -> Result<(), String> {
        let (rel, data) = library_path(root, rel, BOOK_EXTENSIONS, BOOK_LIMIT)?;
        let revision = digest(&data);
        let id = revision[..16].to_owned();
        for record in self.shelf.iter().filter(|book| book.name == rel) {
            if !Self::copy_missing(business, record)? {
                continue;
            }
            if record.revision != revision {
                return Err("original book required".into());
            }
            Self::restore_copy(business, record, &data)?;
            self.reading = OnceLock::new();
            self.replace_receipt(None);
            self.status = "Book copy restored".into();
            return Ok(());
        }
        if self.shelf.iter().any(|book| book.id == id) {
            self.replace_receipt(Some(json!({"status":"conflict","reason":"book already imported"})));
            self.status = "Book already imported".into();
            return Ok(());
        }
        if self.shelf.len() >= MAX_BOOKS {
            return Err("bookshelf supports up to 64 books".into());
        }
        let book = Book::parse(&rel, &data)?;
        let context = book_context(&rel, &revision, &book)?;
        let mut next = self.clone();
        next.shelf.push(BookRecord {
            id: id.clone(),
            name: rel,
            title: book.title.clone(),
            author: book.author.clone(),
            revision,
            context: context.clone(),
            passages: book.passages.len(),
            chapters: book.chapters.clone(),
        });
        next.current = Some(id.clone());
        next.positions.insert(id.clone(), 0);
        next.replace_receipt(None);
        next.status = "Book imported".into();
        commit_import(business, "books", &id, &data, &next)?;
        next.reading = OnceLock::new();
        if let Ok(modified) = asset_path(business, "books", &id).and_then(|path| {
            fs::symlink_metadata(path)
                .and_then(|meta| meta.modified())
                .map_err(err_msg)
        }) {
            let _ = next.reading.set(Reading {
                id,
                modified,
                size: data.len() as u64,
                book: Arc::new(book),
                context,
            });
        }
        *self = next;
        Ok(())
    }

    fn copy_missing(business: &Path, record: &BookRecord) -> Result<bool, String> {
        let path = asset_path(business, "books", &record.id)?;
        path.try_exists().map(|exists| !exists).map_err(err_msg)
    }

    // The index already owns this file. Publish only the missing bytes, never a new checkpoint.
    fn restore_copy(business: &Path, record: &BookRecord, data: &[u8]) -> Result<(), String> {
        use std::io::Write;

        let book = Book::parse(&record.name, data)?;
        if book.passages.len() != record.passages
            || (!record.context.is_empty()
                && book_context(&record.name, &record.revision, &book)? != record.context)
        {
            return Err("book rendering context changed".into());
        }
        let dir = business.join("books");
        fs::create_dir_all(&dir).map_err(err_msg)?;
        let path = asset_path(business, "books", &record.id)?;
        let mut tmp = tempfile::NamedTempFile::new_in(&dir).map_err(err_msg)?;
        tmp.write_all(data).map_err(err_msg)?;
        tmp.as_file().sync_all().map_err(err_msg)?;
        tmp.persist_noclobber(path).map_err(err_msg)?;
        #[cfg(unix)]
        File::open(dir).and_then(|dir| dir.sync_all()).map_err(err_msg)?;
        Ok(())
    }

    pub fn select(&mut self, business: &Path, id: &str) -> Result<(), String> {
        let mut next = self.clone();
        if self.current.as_deref() != Some(id) {
            next.reading = OnceLock::new();
        }
        let (_, book, _) = next.open(business, id)?;
        let position = self
            .positions
            .get(id)
            .copied()
            .unwrap_or(0)
            .min(book.passages.len().saturating_sub(1));
        next.current = Some(id.to_owned());
        next.positions.insert(id.to_owned(), position);
        next.status = "Book opened".into();
        self.commit(business, next)
    }

    /// Bounded transport of the existing parser projection; matching belongs to Books JS.
    pub fn read_passages(
        &self, business: &Path, id: &str, revision: &str, offset: usize, within: usize,
    ) -> Result<Value, String> {
        let (_, book, context) = self.open(business, id)?;
        if self.current.as_deref() != Some(id) || context != revision || offset >= book.passages.len() {
            return Err("stale book read".into());
        }
        let mut bytes = 0;
        let mut fragments = Vec::new();
        let mut position = offset;
        let mut cursor = within;
        while position < book.passages.len() && fragments.len() < 16 && bytes < 16 * 1024 {
            let passage = &book.passages[position];
            if cursor >= passage.len() || !passage.is_char_boundary(cursor) {
                return Err("invalid book read cursor".into());
            }
            let budget = (16 * 1024 - bytes).min(4096);
            let mut end = cursor;
            for character in passage[cursor..].chars() {
                if end - cursor + character.len_utf8() > budget { break; }
                end += character.len_utf8();
            }
            if end == cursor { break; }
            let finished = end == passage.len();
            fragments.push(json!({"position":position,"offset":cursor,"text":&passage[cursor..end],"end":finished}));
            bytes += end - cursor;
            cursor = end;
            if finished { position += 1; cursor = 0; }
        }
        Ok(json!({"offset":offset,"within":within,"total":book.passages.len(),
            "next":position,"nextWithin":cursor,"passages":fragments}))
    }

    pub fn locate(&mut self, business: &Path, id: &str, revision: &str, position: usize) -> Result<(), String> {
        let (_, book, context) = self.open(business, id)?;
        if self.current.as_deref() != Some(id) || context != revision || position >= book.passages.len() {
            return Err("stale book location".into());
        }
        let mut next = self.clone();
        next.positions.insert(id.to_owned(), position);
        next.status = format!("Passage {}", position + 1);
        self.commit(business, next)
    }

    pub fn page(&mut self, business: &Path, delta: i32) -> Result<(), String> {
        let id = self.current.clone().ok_or("select a book first")?;
        let (_, book, _) = self.open(business, &id)?;
        let current = self.positions.get(&id).copied().unwrap_or(0);
        let position = current
            .saturating_add_signed(delta as isize)
            .min(book.passages.len().saturating_sub(1));
        let mut next = self.clone();
        next.positions.insert(id, position);
        next.status = format!("Passage {}", position + 1);
        self.commit(business, next)
    }

    pub fn store_bookmarks(
        &mut self,
        business: &Path,
        id: &str,
        position: usize,
        bookmarks: Vec<usize>,
    ) -> Result<(), String> {
        if self.current.as_deref() != Some(id)
            || self.positions.get(id).copied().unwrap_or(0) != position
        {
            return Err("stale book position".into());
        }
        let (_, book, _) = self.open(business, id)?;
        let count = book.passages.len();
        let prior = self.bookmarks.get(id).map(Vec::as_slice).unwrap_or_default();
        // Reject stale snapshots that would overwrite edits at other passages.
        if position >= count
            || bookmarks.len() > count
            || bookmarks.iter().any(|&mark| mark >= count)
            || !bookmarks.windows(2).all(|pair| pair[0] < pair[1])
            || prior
                .iter()
                .filter(|&&mark| mark != position)
                .ne(bookmarks.iter().filter(|&&mark| mark != position))
        {
            return Err("invalid or stale bookmark update".into());
        }
        if prior == bookmarks.as_slice() {
            return Ok(());
        }
        let mut next = self.clone();
        next.bookmarks.insert(id.to_owned(), bookmarks);
        next.status = "Bookmark updated".into();
        self.commit(business, next)
    }

    /// Store one application-owned opaque slot against the observed value.
    pub fn store_annotation(
        &mut self, business: &Path, id: &str, revision: &str, position: usize, expected: Value, value: Value,
    ) -> Result<(), String> {
        let (_, book, context) = self.open(business, id)?;
        let current = self.annotations.get(&context).and_then(|slots| slots.get(&position)).unwrap_or(&Value::Null);
        if self.current.as_deref() != Some(id) || context != revision || position >= book.passages.len() ||
            self.positions.get(id).copied().unwrap_or(0) != position || current != &expected ||
            (!value.is_null() && !value.is_object()) || serde_json::to_vec(&value).map_err(err_msg)?.len() > 8192 {
            return Err("invalid or stale annotation slot".into());
        }
        let mut next = self.clone();
        let slots = next.annotations.entry(context.clone()).or_default();
        if value.is_null() { slots.remove(&position); } else { slots.insert(position, value); }
        if let Some(entry) = next.shelf.iter_mut().find(|entry| entry.id == id) { entry.context = context; }
        next.status = "Passage annotations saved".into();
        self.commit(business, next)
    }

    pub fn append_excerpt(
        &mut self,
        business: &Path,
        revision: &str,
        position: usize,
        index: usize,
    ) -> Result<(), String> {
        let id = self.current.as_deref().ok_or("select a book first")?;
        if index != self.excerpts.len()
            || index >= MAX_EXCERPTS
            || self.positions.get(id).copied().unwrap_or(0) != position
        {
            return Err("invalid or stale excerpt write".into());
        }
        let (_, book, context) = self.open(business, id)?;
        if context != revision || position >= book.passages.len() {
            return Err("stale excerpt source".into());
        }
        let mut next = self.clone();
        if let Some(entry) = next.shelf.iter_mut().find(|entry| entry.id == id) { entry.context = context; }
        next.excerpts.push(json!({
            "title": book.title,
            "chapter": book.chapters[book.chapter(position)].1,
            "passage": position + 1,
            "revision": revision,
            "text": book.passages[position],
        }));
        next.status = "Excerpt saved".into();
        self.commit(business, next)
    }

    pub(super) fn excerpt_snapshot(&self, index: usize, key: &str) -> Result<Value, String> {
        let value = self.excerpts.get(index).ok_or("excerpt unavailable")?;
        if digest(&serde_json::to_vec(value).map_err(err_msg)?) != key {
            return Err("excerpt changed".into());
        }
        Ok(value.clone())
    }

    pub(super) fn has_excerpt_snapshot(&self, key: &str, expected: &Value) -> bool {
        self.excerpts.iter().any(|excerpt| {
            excerpt == expected
                && serde_json::to_vec(excerpt).is_ok_and(|bytes| digest(&bytes) == key)
        })
    }

    pub(super) fn export_snapshot(&self, index: usize) -> Option<Value> {
        self.excerpts.get(index).cloned()
    }

    pub(super) fn check_export_snapshot(
        &self,
        business: &Path,
        index: usize,
        expected: &Value,
    ) -> Result<(), String> {
        if self.excerpts.get(index) != Some(expected)
            || Self::load(business)?.excerpts.get(index) != Some(expected)
        {
            return Err("excerpt changed".into());
        }
        Ok(())
    }

    pub(super) fn export_formatted(
        &mut self,
        core: &Core,
        business: &Path,
        _installation: &str,
        bytes: &[u8],
        check: impl Fn(&Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let name = format!("Documents/books/excerpt-{}.md", &digest(bytes)[..12]);
        #[cfg(target_os = "linux")]
        let proof = ExportSlot::begin(business, _installation, ExportLibrary::Books, || check(self))?;
        let mut rejection = None;
        let published = core_storage::write_home_file_if(core.home_root(), &name, bytes, || {
            match check(self) {
                Ok(()) => true,
                Err(error) => {
                    rejection = Some(error);
                    false
                }
            }
        });
        if let Some(error) = rejection {
            return Err(error);
        }
        #[cfg(target_os = "linux")]
        {
            self.export_view = media_export::View::default();
            (self.status, self.receipt) = match published {
                Ok((entry, sync)) if check(self).is_ok() => {
                    media_export::published(core, bytes, "Excerpt exported".into(), entry, sync)
                }
                Ok(_) => media_export::unconfirmed(),
                Err(error) => export_result(&name, String::new(), Err(error)),
            };
        }
        #[cfg(not(target_os = "linux"))]
        {
            let published = published.and_then(|(entry, sync)| sync.map(|()| entry).map_err(err_msg));
            (self.status, self.receipt) = export_result(&name, "Excerpt exported".into(), published);
        }
        #[cfg(target_os = "linux")]
        let saved = {
            let mut changed = false;
            let result = check(self).inspect_err(|_| changed = true).and_then(|()| {
                let bytes = encode_state(business, "books.json", self)?;
                storage::write_private_checked(&business.join("books.json"), &bytes, || {
                    check(self).map_err(|_| {
                        changed = true;
                        std::io::Error::from(std::io::ErrorKind::PermissionDenied)
                    })
                }).map_err(err_msg)
            });
            if changed && self.receipt.as_ref().is_some_and(|r| r["status"] == "saved") {
                (self.status, self.receipt) = media_export::unconfirmed();
                return Ok(());
            }
            result
        };
        #[cfg(not(target_os = "linux"))]
        let saved = check(self).and_then(|()| self.save(business));
        finish_export(saved, &mut self.status, self.receipt.as_mut())?;
        #[cfg(target_os = "linux")]
        if !proof.finish(self.receipt.as_ref(), || check(self).is_ok()) {
            self.status.push_str(" Could not keep the receipt. Check Files before retrying.");
        }
        Ok(())
    }

    pub fn remove(&mut self, business: &Path, id: &str) -> Result<(), String> {
        let index = self
            .shelf
            .iter()
            .position(|book| book.id == id)
            .ok_or("book unavailable")?;
        let path = asset_path(business, "books", id)?;
        if !self.shelf[index].revision.starts_with(id) {
            return Err("invalid book index".into());
        }
        let mut next = self.clone();
        next.shelf.remove(index);
        if next.shelf.iter().any(|book| book.id == id) {
            return Err("duplicate book identifier".into());
        }
        next.positions.remove(id);
        next.bookmarks.remove(id);
        next.annotations.remove(id);
        if let Some(record) = self.shelf.iter().find(|record| record.id == id) { next.annotations.remove(&record.context); }
        if next.current.as_deref() == Some(id) {
            next.current = next.shelf.first().map(|book| book.id.clone());
            next.reading = OnceLock::new();
        }
        next.replace_receipt(None);
        next.status = "Book removed".into();
        commit_removal(business, "books.json", self, next, &path)
    }

    pub fn payload(&self, root: &Path, business: &Path) -> Value {
        let available = scan_library(root, BOOK_EXTENSIONS, BOOK_LIMIT, 100);
        let shelf: Vec<_> = self
            .shelf
            .iter()
            .map(|book| json!({"id":book.id,
                "missingCopy":Self::copy_missing(business, book).unwrap_or(false),
                "context":self.reading.get().filter(|reading| reading.id == book.id).map_or(book.context.as_str(), |reading| reading.context.as_str()), "name":book.name, "title":book.title, "author":book.author, "passages":book.passages, "revision":book.revision}))
            .collect();
        let reading = self.current.as_deref().and_then(|id| self.open(business, id).ok());
        let current = reading.as_ref().map(|(record, book, context)| {
            let requested = self.positions.get(&record.id).copied().unwrap_or(0);
            let position = requested.min(book.passages.len().saturating_sub(1));
            let chapter = book.chapter(position);
            let chapter_title = book.chapters.get(chapter).map(|(_, title)| title.clone()).unwrap_or_default();
            // Project only neighboring offsets from the verified parse. A
            // large table of contents must not fill the provider mailbox.
            let offset = |index| book.chapters.get(index).map(|(start, _)| *start);
            let chapter_window = (book.chapters.len() > 1).then(|| json!({
                "previous": chapter.checked_sub(1).and_then(offset),
                "start": offset(chapter),
                "next": offset(chapter + 1),
            }));
            let mut current = json!({
                "id": record.id,
                "revision": context,
                "title": book.title,
                "author": book.author,
                "chapter": chapter_title,
                "chapterWindow": chapter_window,
                "position": position,
                "passages": book.passages.len(),
                "text": book.passages.get(position).cloned().unwrap_or_default(),
                "bookmarks": self.bookmarks.get(&record.id).cloned().unwrap_or_default(),
                "annotation": self.annotations.get(context.as_str()).and_then(|slots| slots.get(&position)).cloned().or_else(|| self.annotations.get(&record.id).and_then(|slots| slots.get(&position)).map(|_| json!({"legacyContextUnavailable":true}))),
                "annotationLegacy": self.annotations.get(context.as_str()).and_then(|slots| slots.get(&position)).is_none() &&
                    self.annotations.get(&record.id).and_then(|slots| slots.get(&position)).is_some(),
            });
            if cfg!(target_os = "linux") {
                if let Some(slots) = self.annotations.get(context.as_str()) {
                    let len = book.passages.len();
                    let previous = slots.range(..position.min(len)).next_back().map(|(&index, _)| index);
                    let next = slots.range(position.saturating_add(1).min(len)..len).next().map(|(&index, _)| index);
                    if previous.is_some() || next.is_some() {
                        current["annotationWindow"] = json!({"previous": previous, "next": next});
                    }
                }
            }
            current
        });
        let excerpts: Vec<_> = self
            .excerpts
            .iter()
            .enumerate()
            .map(|(index, excerpt)| {
                // The same bytes can produce different passages under a different parser.
                let matches = reading.as_ref().map(|(_, book, context)| {
                    excerpt["revision"].as_str() == Some(context.as_str())
                        && excerpt["passage"].as_u64()
                            .and_then(|number| usize::try_from(number).ok())
                            .and_then(|passage| passage.checked_sub(1))
                            .and_then(|position| book.passages.get(position))
                            .is_some_and(|text| excerpt["text"] == text.as_str())
                });
                let mut row = excerpt.clone();
                row["key"] = json!(digest(&serde_json::to_vec(excerpt).unwrap_or_default()));
                row["index"] = json!(index);
                row["matchesCurrent"] = json!(matches);
                row
            })
            .collect();
        let payload = json!({
            "shelf":shelf,
            "available":available,
            "current":current,
            "excerpts":excerpts,
            "status":if self.current.is_some() && current.is_none() {
                if self.status.starts_with("Cannot ") {
                    "Book unavailable. Cannot restore this copy. Check access, free space and the original file."
                } else {
                    "Book unavailable. Check the imported copy."
                }
            } else {
                &self.status
            },
            "receipt":self.receipt,
        });
        #[cfg(target_os = "linux")]
        let payload = media_export::project(payload, &self.export_view);
        payload
    }
}

// ---------- Video ----------

mod playback;

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct VideoRecord {
    id: String,
    name: String,
    path: String,
    title: String,
}

#[derive(Serialize, Deserialize, Default)]
pub struct VideosState {
    playlist: Vec<VideoRecord>,
    current: Option<String>,
    positions: BTreeMap<String, f64>,
    #[serde(skip)]
    session: Option<playback::Playback>,
    #[serde(skip)]
    playing: bool,
    subtitles: BTreeMap<String, String>,
    /// Older builds accepted arbitrary UTF-8 containing an arrow. Keep the
    /// original text private until the user clears or replaces that track.
    #[serde(skip)]
    invalid_subtitles: BTreeSet<String>,
    #[serde(skip)]
    pub status: String,
    receipt: Option<Value>,
}

impl VideosState {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let mut state: Self = load_state(dir, "videos.json")?;
        validate_selection(
            state.playlist.iter().map(|item| item.id.as_str()),
            state.current.as_deref(),
            MAX_VIDEOS,
        )?;
        for item in &state.playlist {
            validate_media_name(&item.path, &["mp4", "webm", "mkv"])?;
            if item.id != short(item.path.as_bytes()) || item.path != item.name {
                return Err("invalid saved video reference".into());
            }
        }
        for (id, position) in &state.positions {
            state.record(id)?;
            if !position.is_finite() || *position < 0.0 {
                return Err("invalid video position".into());
            }
        }
        for (id, captions) in &state.subtitles {
            state.record(id)?;
            if captions.len() > cavetto_host_video::CAPTION_LIMIT as usize {
                return Err("subtitle exceeds 512 KiB".into());
            }
            if cavetto_host_video::TimedCaptions::parse(captions).is_err() {
                state.invalid_subtitles.insert(id.clone());
            }
        }
        Ok(state)
    }

    pub(super) fn invalid_subtitle(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|id| self.invalid_subtitles.contains(id))
    }

    /// Only validated subtitles may reach the player.
    pub(super) fn active_subtitle(&self) -> Option<&str> {
        let id = self.current.as_ref()?;
        if self.invalid_subtitles.contains(id) {
            return None;
        }
        self.subtitles.get(id).map(String::as_str)
    }

    fn save(&self, dir: &Path) -> Result<(), String> {
        write_state(dir, "videos.json", self)
    }

    // Keep the live player attached until the new index is durable. Failed
    // operations leave both the visible state and the old session intact.
    fn draft(&self) -> Self {
        Self {
            playlist: self.playlist.clone(),
            current: self.current.clone(),
            positions: self.positions.clone(),
            subtitles: self.subtitles.clone(),
            invalid_subtitles: self.invalid_subtitles.clone(),
            ..Self::default()
        }
    }

    fn commit(&mut self, business: &Path, mut next: Self) -> Result<(), String> {
        if next.current != self.current {
            // Save the departing video's confirmed position atomically with
            // the new selection. Removal must also remove its checkpoint.
            if let Some((id, position)) = self
                .playback_checkpoint()
                .filter(|(id, _)| next.playlist.iter().any(|item| &item.id == id))
            {
                next.positions.insert(id, position);
            }
        }
        next.save(business)?;
        next.invalid_subtitles
            .retain(|id| next.subtitles.contains_key(id));
        if next.current == self.current {
            next.session = self.session.take();
            next.playing = self.playing;
        }
        *self = next;
        Ok(())
    }

    fn record(&self, id: &str) -> Result<VideoRecord, String> {
        self.playlist
            .iter()
            .find(|item| item.id == id)
            .cloned()
            .ok_or_else(|| "video unavailable".to_string())
    }

    fn checked_current(&self, root: &Path) -> Result<VideoRecord, String> {
        let id = self.current.as_deref().ok_or("select a video first")?;
        let record = self.record(id)?;
        validate_existing_path(root, &record.path, &["mp4", "webm", "mkv"], VIDEO_LIMIT)?;
        Ok(record)
    }

    pub fn import(&mut self, business: &Path, root: &Path, rel: &str) -> Result<(), String> {
        if self.playlist.len() >= MAX_VIDEOS {
            return Err("playlist supports up to 64 videos".into());
        }
        validate_existing_path(root, rel, &["mp4", "webm", "mkv"], VIDEO_LIMIT)?;
        let id = short(rel.as_bytes());
        if self.playlist.iter().any(|item| item.id == id) {
            self.receipt = Some(json!({"status":"conflict","reason":"video already in playlist"}));
            self.status = "Video already in playlist".into();
            return Ok(());
        }
        let title = rel.rsplit('/').next().unwrap_or(rel).to_owned();
        let mut next = self.draft();
        next.playlist.push(VideoRecord {
            id: id.clone(),
            name: rel.to_owned(),
            path: rel.to_owned(),
            title,
        });
        next.current = Some(id.clone());
        next.positions.insert(id, 0.0);
        next.status = "Video added".into();
        self.commit(business, next)
    }

    pub fn select(&mut self, business: &Path, id: &str) -> Result<(), String> {
        self.record(id)?;
        let mut next = self.draft();
        next.current = Some(id.to_owned());
        next.positions.entry(id.to_owned()).or_insert(0.0);
        next.status = "Video selected".into();
        self.commit(business, next)
    }

    pub fn seek(&mut self, business: &Path, root: &Path, position: f64) -> Result<(), String> {
        if !position.is_finite() || position < 0.0 || position > 86_400.0 {
            return Err("seek position must be a finite non-negative number".into());
        }
        let record = self.checked_current(root)?;
        if self.session.is_some() {
            // Keep the last confirmed checkpoint on disk until the decoder
            // returns a frame belonging to this seek.
            self.send_seek(position)?;
            self.status = "Seeking…".into();
            return Ok(());
        }
        let mut next = self.draft();
        next.positions.insert(record.id, position);
        next.status = "Seek target set".into();
        self.commit(business, next)
    }

    pub fn step(&mut self, business: &Path, delta: i32) -> Result<(), String> {
        let id = self.current.clone().ok_or("select a video first")?;
        let index = self
            .playlist
            .iter()
            .position(|item| item.id == id)
            .ok_or("video unavailable")?;
        let next =
            (index as i64 + i64::from(delta)).rem_euclid(self.playlist.len() as i64) as usize;
        let next_id = self.playlist[next].id.clone();
        self.select(business, &next_id)
    }

    pub fn subtitle(&mut self, business: &Path, text: &str) -> Result<(), String> {
        let id = self.current.clone().ok_or("select a video first")?;
        let parsed = cavetto_host_video::captions(text.as_bytes().to_vec())?;
        if parsed.len() > cavetto_host_video::CAPTION_LIMIT as usize {
            return Err("subtitle exceeds 512 KiB".into());
        }
        let mut next = self.draft();
        next.invalid_subtitles.remove(&id);
        next.subtitles.insert(id, parsed);
        next.status = "Subtitles loaded".into();
        self.commit(business, next)?;
        self.captions_changed();
        Ok(())
    }

    pub fn remove(&mut self, business: &Path, id: &str) -> Result<(), String> {
        let index = self
            .playlist
            .iter()
            .position(|item| item.id == id)
            .ok_or("video unavailable")?;
        let mut next = self.draft();
        next.playlist.remove(index);
        next.positions.remove(id);
        next.subtitles.remove(id);
        if next.current.as_deref() == Some(id) {
            next.current = next.playlist.first().map(|item| item.id.clone());
        }
        next.status = "Video removed".into();
        self.commit(business, next)
    }

    pub fn payload(&self, root: &Path) -> Value {
        let available = scan_library(root, &["mp4", "webm", "mkv"], VIDEO_LIMIT, 100);
        let id = self.current.as_deref();
        let position = id
            .and_then(|key| self.positions.get(key))
            .copied()
            .unwrap_or(0.0);
        let subtitle_loaded = id.is_some_and(|key| self.subtitles.contains_key(key));
        let playlist: Vec<_> = self
            .playlist
            .iter()
            .map(|item| json!({"id":item.id, "name":item.name, "title":item.title}))
            .collect();
        let mut payload = json!({
            "playlist":playlist,
            "available":available,
            "playback":if playback::LOCAL_PLAYBACK { "local" } else { "unsupported" },
            "surface":self.session.is_some(),
            "subtitle_capable":playback::LOCAL_PLAYBACK,
            "caption":self.session.as_ref().and_then(|s|s.caption.as_deref()),
            "audio_missing":self.session.as_ref().is_some_and(|s|s.audio_missing),
            "subtitle_files":scan_library(root, &["srt", "vtt"], cavetto_host_video::CAPTION_LIMIT, 100),
            "current":id,
            "position":position,
            "playing":self.playing,
            "opening":self.opening(),
            "pausing":self.pausing(),
            "subtitle_loaded":subtitle_loaded,
            "subtitle_invalid":self.invalid_subtitle(),
            "status":self.status,
            "receipt":self.receipt,
        });
        if cfg!(target_os = "linux") {
            payload["subtitle_visibility"] = json!(true);
            payload["seeking"] = json!(self.seeking());
        }
        payload
    }
}

// ---------- Home ----------

pub struct HomeState {
    pub layout: Layout,
    pub status: String,
    pub notice: String,
}

impl HomeState {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let read_layout = |name: &str| -> Result<Option<Layout>, String> {
            read_index(dir, name)?
                .as_deref()
                .map(Layout::decode)
                .transpose()
        };
        let (layout, notice) = restore_with(read_layout(HOME_FILE), || read_layout(HOME_PREVIOUS));
        Ok(Self {
            layout,
            status: if notice.is_empty() {
                "Ready".into()
            } else {
                notice.clone()
            },
            notice,
        })
    }

    fn save(&self, dir: &Path, next: &Layout) -> Result<Layout, String> {
        let previous_ok = validate_save(&self.layout, next)?;
        storage::check_index(&dir.join(HOME_FILE), MAX_LAYOUT).map_err(err_msg)?;
        let bytes = next.export_json()?;
        if previous_ok {
            write_state(dir, HOME_PREVIOUS, &self.layout)?;
        }
        storage::write_private(&dir.join(HOME_FILE), &bytes).map_err(err_msg)?;
        Ok(next.clone())
    }

    fn provider(raw: &str) -> Result<HomeProvider, String> {
        match raw.to_ascii_lowercase().as_str() {
            "news" => Ok(HomeProvider::News),
            "files" => Ok(HomeProvider::Files),
            _ => Err("unknown Home provider".into()),
        }
    }

    pub fn add(&mut self, dir: &Path, provider: &str) -> Result<(), String> {
        let provider = Self::provider(provider)?;
        let mut next = self.layout.clone();
        next.add(provider, Size::Standard)?;
        self.layout = self.save(dir, &next)?;
        self.notice.clear();
        self.status = "Widget added".into();
        Ok(())
    }

    pub fn edit(&mut self, dir: &Path, edit: &str, id: Option<u32>) -> Result<(), String> {
        let id = id.unwrap_or_default();
        let mut next = self.layout.clone();
        match edit {
            "duplicate" => next.edit(Edit::Duplicate(id))?,
            "resize" => next.edit(Edit::Resize(id))?,
            "hide" => next.edit(Edit::Hide(id))?,
            "remove" => next.edit(Edit::Remove(id))?,
            "remove_incompatible" => {
                let compatible = |p: &Placement| p.contract == cavetto_host_home::VERSION;
                if !next.placements.iter().any(|p| p.id == id && !compatible(p)) {
                    return Err("Incompatible widget was removed".into());
                }
                // Intermediate layouts would still fail validate_save.
                next.placements.retain(compatible);
            }
            "earlier" => next.edit(Edit::Earlier(id))?,
            "later" => next.edit(Edit::Later(id))?,
            _ => return Err("unknown Home edit".into()),
        }
        self.layout = self.save(dir, &next)?;
        self.notice.clear();
        self.status = if edit == "remove_incompatible" {
            "Incompatible widgets removed".into()
        } else {
            format!("Layout · {edit}")
        };
        Ok(())
    }

    pub fn reset(&mut self, dir: &Path) -> Result<(), String> {
        let next = Layout::default();
        self.layout = self.save(dir, &next)?;
        self.notice.clear();
        self.status = "Layout reset".into();
        Ok(())
    }

    pub fn payload(&self) -> Value {
        let placements: Vec<&Placement> = self.layout.placements.iter().collect();
        json!({
            "placements":placements,
            "next_id":self.layout.next_id,
            "status":self.status,
            "notice":self.notice,
            "providers":["news","files"],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn png_bytes() -> Vec<u8> {
        let mut image = image::RgbImage::new(4, 4);
        image.put_pixel(0, 0, image::Rgb([200, 220, 240]));
        let mut cursor = Cursor::new(Vec::new());
        image
            .write_to(&mut cursor, image::ImageFormat::Png)
            .unwrap();
        cursor.into_inner()
    }

    #[test]
    fn imported_names_cannot_hide_the_second_half_of_image_candidates() {
        let home = tempfile::tempdir().unwrap();
        for index in 0..=MAX_IMAGES {
            fs::write(home.path().join(format!("{index:03}.jpg")), b"x").unwrap();
        }
        #[cfg(unix)]
        fs::write(home.path().join("000\\hidden.jpg"), b"x").unwrap();
        let payload = ImagesState::default().payload(home.path());
        let available = payload["available"].as_array().unwrap();
        assert_eq!(available.len(), MAX_IMAGES);
        assert_eq!(available[100], "100.jpg");
        assert_eq!(available.last().unwrap(), "199.jpg");
    }

    #[test]
    fn provider_indexes_enforce_limits_on_both_reads_and_writes() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        for name in [
            "images.json",
            "videos.json",
            "books.json",
            HOME_FILE,
            HOME_PREVIOUS,
        ] {
            let path = dir.join(name);
            let size = index_limit(name) + 1;
            File::create(&path).unwrap().set_len(size).unwrap();
            assert!(read_index(dir, name).is_err());
            assert!(write_state(dir, name, &json!({})).is_err());
            assert_eq!(path.metadata().unwrap().len(), size);
        }
        let mut home = HomeState::load(dir).unwrap();
        assert!(!home.notice.is_empty());
        assert!(home.reset(dir).is_err());
        assert!(ImagesState::load(dir).is_err());
        assert!(VideosState::load(dir).is_err());
        assert!(BooksState::load(dir).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn provider_indexes_reject_links_and_do_not_replace_them_during_saves() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let source = dir.join("private.json");
        fs::write(&source, "{}").unwrap();
        for name in [
            "images.json",
            "videos.json",
            "books.json",
            HOME_FILE,
            HOME_PREVIOUS,
        ] {
            let path = dir.join(name);
            std::os::unix::fs::symlink(&source, &path).unwrap();
            assert!(read_index(dir, name).is_err());
            assert!(write_state(dir, name, &json!({})).is_err());
            assert!(path.is_symlink());
            fs::remove_file(&path).unwrap();
            fs::hard_link(&source, &path).unwrap();
            assert!(read_index(dir, name).is_err());
            assert!(write_state(dir, name, &json!({})).is_err());
            fs::remove_file(&path).unwrap();
        }
        std::os::unix::fs::symlink(&source, dir.join(HOME_PREVIOUS)).unwrap();
        let mut home = HomeState::load(dir).unwrap();
        assert!(home.add(dir, "news").is_err());
        assert!(!dir.join(HOME_FILE).exists());
        assert_eq!(fs::read(&source).unwrap(), b"{}");
    }

    #[test]
    fn book_fragment_reads_preserve_long_unicode_passages_and_revision_bound_locations() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let business = temp.path().join("business");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&business).unwrap();
        let text = format!("Start\n🙂{}needle\nLast", "\u{301}".repeat(10_000));
        fs::write(home.join("long.txt"), &text).unwrap();
        let mut books = BooksState::default();
        books.import(&business, &home, "long.txt").unwrap();
        let id = books.current.clone().unwrap();
        let revision = books.payload(&home, &business)["current"]["revision"].as_str().unwrap().to_owned();
        let (_, parsed, _) = books.open(&business, &id).unwrap();
        assert!(parsed.passages.iter().any(|text| text.len() > 4096));
        let mut recovered = vec![String::new(); parsed.passages.len()];
        let mut position = 0;
        let mut within = 0;
        while position < parsed.passages.len() {
            let chunk = books.read_passages(&business, &id, &revision, position, within).unwrap();
            let fragments = chunk["passages"].as_array().unwrap();
            assert!(!fragments.is_empty() && fragments.len() <= 16);
            let mut bytes = 0;
            for fragment in fragments {
                let text = fragment["text"].as_str().unwrap();
                assert!(text.len() <= 4096);
                bytes += text.len();
                recovered[fragment["position"].as_u64().unwrap() as usize].push_str(text);
            }
            assert!(bytes <= 16 * 1024);
            position = chunk["next"].as_u64().unwrap() as usize;
            within = chunk["nextWithin"].as_u64().unwrap() as usize;
        }
        assert_eq!(recovered, parsed.passages);
        assert!(books.read_passages(&business, &id, &"0".repeat(64), 0, 0).is_err());
        assert!(books.read_passages(&business, &id, &revision, 1, 1).is_err());
        books.locate(&business, &id, &revision, recovered.len() - 1).unwrap();
        assert_eq!(BooksState::load(&business).unwrap().positions[&id], recovered.len() - 1);
        let before = books.positions.clone();
        assert!(books.locate(&business, &id, &"0".repeat(64), 0).is_err());
        assert_eq!(books.positions, before);
        let position = recovered.len() - 1;
        let annotation = json!({"highlight":true,"note":"Discuss 🙂"});
        books.store_annotation(&business, &id, &revision, position, Value::Null, annotation.clone()).unwrap();
        let loaded = BooksState::load(&business).unwrap();
        assert_eq!(loaded.annotations[&revision][&position], annotation);
        assert!(books.store_annotation(&business, &id, &revision, position, Value::Null,
            json!({"highlight":false,"note":"stale"})).is_err());
        fs::rename(business.join("books.json"), business.join("saved-books.json")).unwrap();
        fs::create_dir(business.join("books.json")).unwrap();
        assert!(books.store_annotation(&business, &id, &revision, position, annotation.clone(),
            json!({"highlight":false,"note":"failed write"})).is_err());
        assert_eq!(books.annotations[&revision][&position], annotation);
        fs::remove_dir(business.join("books.json")).unwrap();
        fs::rename(business.join("saved-books.json"), business.join("books.json")).unwrap();
        assert_eq!(BooksState::load(&business).unwrap().annotations[&revision][&position], annotation);
    }

    #[test]
    fn book_rendered_context_matches_shared_web_fixture() {
        let fixture: Value = serde_json::from_str(include_str!("../../../tests/fixtures/book-context.json")).unwrap();
        let name = fixture["name"].as_str().unwrap();
        let bytes = fixture["source"].as_str().unwrap().as_bytes();
        let parsed = Book::parse(name, bytes).unwrap();
        assert_eq!(json!({"title":parsed.title,"author":parsed.author,"chapters":parsed.chapters,"passages":parsed.passages}), fixture["projection"]);
        let raw = digest(bytes);
        assert_eq!(raw, fixture["expectedRawRevision"]);
        assert_eq!(book_context(name, &raw, &parsed).unwrap(), fixture["expectedContext"]);
    }

    #[test]
    fn book_legacy_annotation_is_retained_and_explicitly_not_applied() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let business = temp.path().join("business");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&business).unwrap();
        fs::write(home.join("old.txt"), "An old passage").unwrap();
        let mut books = BooksState::default();
        books.import(&business, &home, "old.txt").unwrap();
        let id = books.current.clone().unwrap();
        let legacy = json!({"highlight":true,"note":"Keep this old note without guessing its format"});
        books.annotations.insert(id.clone(), BTreeMap::from([(0, legacy.clone())]));
        books.save(&business).unwrap();
        let restored = BooksState::load(&business).unwrap();
        assert_eq!(restored.annotations[&id][&0], legacy);
        let payload = restored.payload(&home, &business);
        assert_eq!(payload["current"]["annotationLegacy"], true);
        assert_eq!(payload["current"]["annotation"], json!({"legacyContextUnavailable":true}));
        assert_eq!(BooksState::load(&business).unwrap().annotations[&id][&0], legacy);
    }

    #[test]
    fn same_bytes_different_book_format_retires_old_context_actions_and_keeps_excerpts() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let business = temp.path().join("business");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&business).unwrap();
        let bytes = b"# Heading\n\nBody **bold** text.\n";
        fs::write(home.join("same.txt"), bytes).unwrap();
        fs::write(home.join("same.md"), bytes).unwrap();
        let mut books = BooksState::default();
        books.import(&business, &home, "same.txt").unwrap();
        let id = books.current.clone().unwrap();
        let payload = books.payload(&home, &business);
        let old_revision = payload["current"]["revision"].as_str().unwrap().to_owned();
        let old_text = payload["current"]["text"].clone();
        books.append_excerpt(&business, &old_revision, 0, 0).unwrap();
        let saved = books.excerpts[0].clone();
        let index_row = serde_json::to_vec(&saved).unwrap();
        books.remove(&business, &id).unwrap();
        books.import(&business, &home, "same.md").unwrap();
        assert_eq!(books.current.as_deref(), Some(id.as_str()));
        let replacement = books.payload(&home, &business);
        assert_ne!(replacement["current"]["text"], old_text);
        assert!(books.locate(&business, &id, &old_revision, 0).is_err(), "old TXT context located Markdown with identical bytes");
        assert!(books.store_annotation(&business, &id, &old_revision, 0, Value::Null,
            json!({"highlight":true,"note":"old TXT action"})).is_err());
        assert_eq!(serde_json::to_vec(&books.excerpts[0]).unwrap(), index_row);
        assert_eq!(books.excerpts[0], saved);
    }

    #[test]
    fn invalid_media_records_never_choose_a_private_delete_target() {
        let temp = tempfile::tempdir().unwrap();
        let business = temp.path().join("business");
        fs::create_dir(&business).unwrap();
        let untouched = temp.path().join("untouched.bin");
        fs::write(&untouched, b"still here").unwrap();

        let mut images = ImagesState {
            items: vec![ImageRecord {
                id: "0123456789abcdef".into(),
                stored: "../untouched.bin".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(images.remove(&business, "0123456789abcdef").is_err());
        assert_eq!(images.items.len(), 1);

        let bad_id = "../../untouched";
        let mut books = BooksState {
            shelf: vec![BookRecord {
                id: bad_id.into(),
                revision: bad_id.into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(books.remove(&business, bad_id).is_err());
        assert_eq!(books.shelf.len(), 1);
        assert_eq!(fs::read(untouched).unwrap(), b"still here");
    }

    #[cfg(unix)]
    #[test]
    fn media_rejects_links_in_both_library_and_private_collections() {
        let temp = tempfile::tempdir().unwrap();
        let business = temp.path().join("business");
        let home = temp.path().join("home");
        fs::create_dir(&business).unwrap();
        fs::create_dir(&home).unwrap();
        let id = "0123456789abcdef";
        let file = home.join(format!("{id}.bin"));
        fs::write(&file, b"still here").unwrap();
        std::os::unix::fs::symlink(&home, business.join("images")).unwrap();
        std::os::unix::fs::symlink(&file, home.join("link.png")).unwrap();
        assert!(asset_path(&business, "images", id).is_err());
        assert!(write_owned(&business, "images", id, b"new").is_err());
        assert!(library_path(&home, "link.png", IMAGE_EXTENSIONS, IMAGE_LIMIT).is_err());
        assert_eq!(fs::read(file).unwrap(), b"still here");
    }

    #[test]
    fn failed_index_update_preserves_selected_media_and_its_original() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let business = temp.path().join("business");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&business).unwrap();
        fs::write(home.join("book.txt"), b"Read me").unwrap();
        fs::write(home.join("photo.png"), png_bytes()).unwrap();
        let mut books = BooksState::default();
        let mut images = ImagesState::default();
        books.import(&business, &home, "book.txt").unwrap();
        images
            .import(&business, &temp.path().join("cache"), &home, "photo.png")
            .unwrap();
        let book_id = books.current.clone().unwrap();
        let image_id = images.selected.clone().unwrap();
        for index in ["books.json", "images.json"] {
            fs::remove_file(business.join(index)).unwrap();
            fs::create_dir(business.join(index)).unwrap();
        }
        assert!(books.remove(&business, &book_id).is_err());
        assert!(images.remove(&business, &image_id).is_err());
        let blocked = temp.path().join("cache");
        let before = books.payload(&home, &business);
        fs::write(home.join("next.txt"), "A second book").unwrap();
        assert!(books.page(&business, 1).is_err());
        assert!(books.store_bookmarks(&business, &book_id, 0, vec![0]).is_err());
        let revision = before["current"]["revision"].as_str().unwrap().to_owned();
        assert!(books.append_excerpt(&business, &revision, 0, 0).is_err());
        assert!(books.import(&business, &home, "next.txt").is_err());
        assert!(!asset_path(&business, "books", &short(b"A second book"))
            .unwrap()
            .exists());
        fs::remove_file(home.join("next.txt")).unwrap();
        assert_eq!(books.payload(&home, &business), before);
        let before = images.payload(&home);
        assert!(images
            .edit(&business, &blocked, &image_id, "rotate")
            .is_err());
        assert!(images.tag(&business, &image_id, "trip").is_err());
        assert_eq!(images.payload(&home), before);
        assert_eq!(books.current.as_ref(), Some(&book_id));
        assert_eq!(images.selected.as_ref(), Some(&image_id));
        assert_eq!(books.shelf.len(), 1);
        assert_eq!(images.items.len(), 1);
        assert_eq!(
            fs::read(asset_path(&business, "books", &book_id).unwrap()).unwrap(),
            b"Read me"
        );
        assert_eq!(images.items[0].read(&business).unwrap(), png_bytes());
        for index in ["books.json", "images.json"] {
            fs::remove_dir(business.join(index)).unwrap();
        }
        books.remove(&business, &book_id).unwrap();
        images.remove(&business, &image_id).unwrap();
        assert!(BooksState::load(&business).unwrap().shelf.is_empty());
        assert!(ImagesState::load(&business).unwrap().items.is_empty());
        assert!(home.join("book.txt").is_file() && home.join("photo.png").is_file());
    }

    #[test]
    fn incomplete_or_inconsistent_indexes_do_not_become_empty_libraries() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        for name in ["images.json", "books.json", "videos.json"] {
            fs::write(dir.join(name), "{}").unwrap();
        }
        assert!(ImagesState::load(dir).is_err());
        assert!(BooksState::load(dir).is_err());
        assert!(VideosState::load(dir).is_err());
        let images = ImagesState {
            selected: Some("missing".into()),
            ..Default::default()
        };
        images.save(dir).unwrap();
        let books = BooksState {
            current: Some("missing".into()),
            ..Default::default()
        };
        books.save(dir).unwrap();
        let video = VideosState {
            subtitles: BTreeMap::from([("unknown".into(), "cue --> cue".into())]),
            ..Default::default()
        };
        video.save(dir).unwrap();
        assert!(ImagesState::load(dir).is_err());
        assert!(BooksState::load(dir).is_err());
        assert!(VideosState::load(dir).is_err());
    }

    #[test]
    fn reading_cache_follows_selection_and_refuses_changed_copies() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let dir = temp.path().join("private");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&dir).unwrap();
        let mut books = BooksState::default();
        for (name, text) in [("a.txt", "A\nSecond page"), ("b.txt", "B\nAnother page")] {
            fs::write(home.join(name), text).unwrap();
            books.import(&dir, &home, name).unwrap();
        }
        let a = books.shelf[0].id.clone();
        let b = books.shelf[1].id.clone();
        books.select(&dir, &a).unwrap();
        let original = books.open(&dir, &a).unwrap().1;
        books.page(&dir, 1).unwrap();
        let current = books.open(&dir, &a).unwrap().1;
        assert!(Arc::ptr_eq(&original, &current));
        fs::write(asset_path(&dir, "books", &b).unwrap(), b"changed").unwrap();
        assert!(books.select(&dir, &b).is_err());
        assert_eq!(books.payload(&home, &dir)["current"]["text"], "Second page");
        let revision = books.payload(&home, &dir)["current"]["revision"].as_str().unwrap().to_owned();
        fs::write(asset_path(&dir, "books", &a).unwrap(), b"corrupt").unwrap();
        assert!(books.append_excerpt(&dir, &revision, 1, 0).is_err());
        let unavailable = books.payload(&home, &dir);
        assert!(unavailable["current"].is_null());
        assert!(unavailable["status"]
            .as_str()
            .unwrap()
            .contains("unavailable"));
        assert!(books.excerpts.is_empty());
    }

    #[test]
    fn images_state_machine_persists_and_respects_conflicts() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("sample.png"), png_bytes()).unwrap();
        let business = temp.path().join("business");
        fs::create_dir_all(&business).unwrap();
        let cache = temp.path().join("cache");
        let mut state = ImagesState::default();
        state
            .import(&business, &cache, &root, "sample.png")
            .unwrap();
        let id = state.selected.clone().unwrap();
        assert!(cache.join(format!("{id}.png")).is_file());
        let original = state.preview.clone().unwrap();
        assert!(original.starts_with("data:image/png;base64,"));
        assert!(!fs::read_to_string(business.join("images.json"))
            .unwrap()
            .contains("data:image/"));
        state.edit(&business, &cache, &id, "favorite").unwrap();
        assert!(Arc::ptr_eq(&original, state.preview.as_ref().unwrap()));
        state.edit(&business, &cache, &id, "rotate").unwrap();
        assert_ne!(state.preview.as_ref(), Some(&original));
        assert_eq!(
            state.payload(&root)["items"][0]["preview"].as_str(),
            state.preview.as_deref()
        );
        assert_eq!(ImagesState::load(&business).unwrap().preview, state.preview);
        state.tag(&business, &id, "trip").unwrap();
        assert!(state.edit(&business, &cache, &id, "unknown").is_err());
        assert!(ImagesState::load(&business).unwrap().items[0].favorite);
        assert!(library_path(&root, "../escape.png", IMAGE_EXTENSIONS, IMAGE_LIMIT).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn edited_png_copy_is_bound_to_the_conflict_and_never_replaces_home_files() -> Result<(), String> {
        use std::os::unix::fs::MetadataExt;
        let root = tempfile::tempdir().unwrap();
        let core = Core::open(&root.path().join("system"))?;
        let business = root.path().join("business");
        let cache = root.path().join("cache");
        fs::create_dir(&business).unwrap();
        core.write_home_file("Imports/art.png", &png_bytes())?;
        let mut images = ImagesState::default();
        images.import(&business, &cache, core.home_root(), "Imports/art.png")?;
        let id = images.selected.clone().unwrap();
        let export = |images: &mut ImagesState, mode| {
            images.export_png_file(&core, &business, "images-test", &id, mode, || true)
        };
        export(&mut images, PngExport::OfferCopy)?;
        let original = format!("Documents/images/image-{id}.png");
        let first = core.read_home_file(&original)?;
        export(&mut images, PngExport::OfferCopy)?;
        assert!(images.copy_digest(&id).is_none());
        assert!(export(&mut images, PngExport::Copy).is_err());

        images.edit(&business, &cache, &id, "rotate")?;
        export(&mut images, PngExport::OfferCopy)?;
        let hash = images.copy_digest(&id).unwrap().to_owned();
        let alternate = format!("Documents/images/image-{}.png", &hash[..16]);
        let path = core.home_root().join(&alternate);
        assert_ne!(alternate, original);
        assert!(ImagesState::load(&business)?.copy_digest(&id).is_none());
        let checks = std::cell::Cell::new(0);
        let denied = images.export_png_file(&core, &business, "images-test", &id, PngExport::Copy, || {
            checks.set(checks.get() + 1);
            checks.get() <= 3
        });
        assert!(denied.is_err() && !path.exists());
        assert!(images.copy_digest(&id).is_none());

        export(&mut images, PngExport::OfferCopy)?;
        export(&mut images, PngExport::Copy)?;
        let second = core.read_home_file(&alternate)?;
        assert_eq!(digest(&second), hash);
        assert_ne!(first, second);
        let receipt = images.receipt.clone().unwrap();
        assert_eq!(receipt["status"], "saved");
        assert_eq!(receipt["file"], alternate);
        assert_eq!(receipt["sha256"], hash);
        let mut reopened = ImagesState::load(&business)?;
        reopened.check_last_export(&core, Ok(None), || true);
        assert_eq!(reopened.payload(core.home_root())["receipt"]["status"], "saved");
        let published = File::open(&path).unwrap();
        export(&mut images, PngExport::OfferCopy)?;
        export(&mut images, PngExport::Copy)?;
        assert_eq!(images.receipt.as_ref(), Some(&receipt));
        assert_eq!(images.status, "Copy already saved.");
        assert_eq!(published.metadata().unwrap().ino(), fs::metadata(&path).unwrap().ino());

        let moved = root.path().join("saved-elsewhere.png");
        fs::rename(&path, &moved).unwrap();
        let mut missing = ImagesState::load(&business)?;
        missing.check_last_export(&core, Ok(None), || true);
        assert_eq!(missing.payload(core.home_root())["receipt"]["reason"], "prior_export_unverified");
        assert_eq!(missing.receipt.as_ref(), Some(&receipt));
        assert!(!path.exists());
        fs::rename(moved, &path).unwrap();
        missing.check_last_export(&core, Ok(None), || true);
        assert_eq!(missing.payload(core.home_root())["receipt"]["status"], "saved");
        let mut changed = second;
        changed[0] ^= 1;
        fs::write(&path, &changed).unwrap();
        let index_before = fs::read(business.join("images.json")).unwrap();
        let mut reopened = ImagesState::load(&business)?;
        reopened.check_last_export(&core, Ok(None), || true);
        assert_eq!(reopened.payload(core.home_root())["receipt"]["status"], "unknown");
        assert_eq!(reopened.receipt.as_ref(), Some(&receipt));
        assert_eq!(fs::read(business.join("images.json")).unwrap(), index_before);
        export(&mut images, PngExport::OfferCopy)?;
        export(&mut images, PngExport::Copy)?;
        assert_eq!(images.receipt, Some(json!({"status":"conflict","file":alternate})));
        assert_eq!(core.read_home_file(&alternate)?, changed);
        assert_eq!(core.read_home_file(&original)?, first);

        export(&mut images, PngExport::OfferCopy)?;
        let mut newer = ImagesState::load(&business)?;
        newer.edit(&business, &cache, &id, "mirror")?;
        let index = fs::read(business.join("images.json")).unwrap();
        export(&mut images, PngExport::Copy)?;
        assert!(images.receipt.is_none());
        assert_eq!(fs::read(business.join("images.json")).unwrap(), index);
        Ok(())
    }

    #[test]
    fn excerpt_projection_survives_same_bytes_reimported_as_markdown() {
        let temp = tempfile::tempdir().unwrap();
        let business = temp.path().join("business");
        let home = temp.path().join("home");
        fs::create_dir(&business).unwrap();
        fs::create_dir(&home).unwrap();
        for path in ["story.txt", "story.md"] {
            fs::write(home.join(path), "# North\n\nEast\n").unwrap();
        }
        let mut state = BooksState::default();
        state.import(&business, &home, "story.txt").unwrap();
        let revision = state.shelf[0].revision.clone();
        let first_context = state.payload(&home, &business)["current"]["revision"]
            .as_str().unwrap().to_owned();
        assert_ne!(first_context, revision);
        assert!(state.append_excerpt(&business, &revision, 0, 0).is_err());
        state.append_excerpt(&business, &first_context, 0, 0).unwrap();
        let first_excerpt = state.excerpts[0].clone();
        let first_index_row = serde_json::to_vec(&first_excerpt).unwrap();
        let id = state.current.clone().unwrap();
        state.remove(&business, &id).unwrap();
        state.import(&business, &home, "story.md").unwrap();
        assert_eq!(state.shelf[0].revision, revision);
        let second_context = state.payload(&home, &business)["current"]["revision"]
            .as_str().unwrap().to_owned();
        assert_ne!(first_context, second_context);
        assert!(state.append_excerpt(&business, &revision, 0, 1).is_err());
        assert!(state.append_excerpt(&business, &first_context, 0, 1).is_err());
        state.append_excerpt(&business, &second_context, 0, 1).unwrap();
        let restored = BooksState::load(&business).unwrap();
        let payload = restored.payload(&home, &business);
        assert_ne!(restored.excerpts[0]["text"], restored.excerpts[1]["text"]);
        assert_eq!(payload["excerpts"][0]["matchesCurrent"], false);
        assert_eq!(payload["excerpts"][1]["matchesCurrent"], true);
        assert_eq!(restored.excerpts[0], first_excerpt);
        assert_eq!(serde_json::to_vec(&restored.excerpts[0]).unwrap(), first_index_row);
        assert_eq!(restored.excerpts[0]["revision"], first_context);
        assert_eq!(restored.excerpts[1]["revision"], second_context);
    }

    #[test]
    fn books_restore_only_missing_bytes_and_keep_the_saved_checkpoint() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let dir = temp.path().join("private");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&dir).unwrap();
        let source = home.join("walk.txt");
        let text = "North\nSouth\nWest\n";
        fs::write(&source, text).unwrap();
        let mut books = BooksState::default();
        books.import(&dir, &home, "walk.txt").unwrap();
        let record = books.shelf[0].clone();
        let id = &record.id;
        books.page(&dir, 1).unwrap();
        books.store_bookmarks(&dir, id, 1, vec![1]).unwrap();
        books.append_excerpt(&dir, &record.context, 1, 0).unwrap();
        let index = dir.join("books.json");
        let checkpoint = fs::read(&index).unwrap();
        let path = asset_path(&dir, "books", id).unwrap();
        fs::remove_file(&path).unwrap();
        let missing = books.payload(&home, &dir);
        assert!(missing["current"].is_null());
        assert_eq!(missing["shelf"][0]["missingCopy"], true);
        fs::write(&source, "Another edition").unwrap();
        assert!(books.import(&dir, &home, "walk.txt").is_err());
        assert!(!path.exists());
        fs::write(&source, text).unwrap();

        // The raw digest still matches, but an index from a different rendering
        // must not authorize the replacement or change the saved checkpoint.
        let mut different_rendering = BooksState::load(&dir).unwrap();
        assert_ne!(record.context, record.revision);
        different_rendering.shelf[0].context = record.revision.clone();
        different_rendering.save(&dir).unwrap();
        let different_checkpoint = fs::read(&index).unwrap();
        let mut reopened = BooksState::load(&dir).unwrap();
        assert_eq!(
            reopened.import(&dir, &home, "walk.txt").unwrap_err(),
            "book rendering context changed",
        );
        assert!(!path.exists());
        assert_eq!(fs::read(&index).unwrap(), different_checkpoint);

        fs::write(&index, &checkpoint).unwrap();
        let mut books = BooksState::load(&dir).unwrap();
        books.import(&dir, &home, "walk.txt").unwrap();
        assert_eq!(fs::read(&index).unwrap(), checkpoint);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        let restored = BooksState::load(&dir).unwrap();
        let payload = restored.payload(&home, &dir);
        assert_eq!(payload["current"]["position"], 1);
        assert_eq!(payload["current"]["text"], "South");
        assert_eq!(payload["current"]["bookmarks"], json!([1]));
        assert_eq!(payload["excerpts"][0]["text"], "South");
        assert_eq!(payload["shelf"][0]["missingCopy"], false);
        fs::write(&path, "existing").unwrap();
        assert!(BooksState::restore_copy(&dir, &record, text.as_bytes()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "existing");
        assert_eq!(fs::read_to_string(&source).unwrap(), text);
    }

    #[test]
    fn adjacent_chapter_offsets_follow_the_reopened_publication() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let business = temp.path().join("business");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&business).unwrap();
        fs::write(
            root.join("multi.txt"),
            "Chapter One\nFirst.\nStill here.\nChapter Two\nHarbor.\nChapter Three\nLast.",
        ).unwrap();
        let mut state = BooksState::default();
        state.import(&business, &root, "multi.txt").unwrap();
        let current = |state: &BooksState| state.payload(&root, &business)["current"].clone();
        assert_eq!(current(&state)["chapterWindow"], json!({"previous":null,"start":0,"next":3}));
        state.page(&business, 4).unwrap();
        let mut reopened = BooksState::load(&business).unwrap();
        assert_eq!(current(&reopened)["text"], "Harbor.");
        assert_eq!(current(&reopened)["chapterWindow"], json!({"previous":0,"start":3,"next":5}));
        reopened.page(&business, 1).unwrap();
        assert_eq!(current(&reopened)["chapterWindow"], json!({"previous":3,"start":5,"next":null}));
    }

    #[test]
    fn books_state_machine_supports_pages_bookmarks_excerpts_and_restart() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("notes.txt"),
            "Chapter 1\nFirst passage line.\nSecond passage line.\n",
        )
        .unwrap();
        let business = temp.path().join("business");
        fs::create_dir_all(&business).unwrap();
        let mut state = BooksState::default();
        state.import(&business, &root, "notes.txt").unwrap();
        state.page(&business, 1).unwrap();
        let id = state.current.clone().unwrap();
        assert!(state.store_bookmarks(&business, "other", 1, vec![1]).is_err());
        assert!(state.store_bookmarks(&business, &id, 0, vec![0]).is_err());
        for invalid in [vec![1, 1], vec![usize::MAX], vec![0, 1]] {
            assert!(state.store_bookmarks(&business, &id, 1, invalid).is_err());
        }
        state.store_bookmarks(&business, &id, 1, vec![1]).unwrap();
        state.store_bookmarks(&business, &id, 1, vec![1]).unwrap();
        let revision = state.payload(&root, &business)["current"]["revision"].as_str().unwrap().to_owned();
        assert!(state.append_excerpt(&business, "other", 1, 0).is_err());
        assert!(state.append_excerpt(&business, &revision, 0, 0).is_err());
        assert!(state.append_excerpt(&business, &revision, 1, 1).is_err());
        state.append_excerpt(&business, &revision, 1, 0).unwrap();
        assert!(state.append_excerpt(&business, &revision, 1, 0).is_err());
        assert_eq!(state.shelf.len(), 1);
        assert_eq!(state.excerpts.len(), 1);
        let payload = state.payload(&root, &business);
        assert_eq!(payload["current"]["position"], 1);
        assert_eq!(payload["current"]["bookmarks"], json!([1]));
        assert_eq!(payload["current"]["revision"], revision);
        let mut restored = BooksState::load(&business).unwrap();
        assert_eq!(restored.current, state.current);
        assert_eq!(restored.bookmarks[&id], [1]);
        restored.store_bookmarks(&business, &id, 1, vec![]).unwrap();
        assert!(BooksState::load(&business).unwrap().bookmarks[&id].is_empty());
        restored.page(&business, -5).unwrap();
        assert_eq!(restored.positions[&restored.current.clone().unwrap()], 0);
        assert!(BooksState::default().page(&business, 1).is_err());
    }

    #[test]
    fn failed_playlist_writes_preserve_the_current_selection_and_position() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let business = temp.path().join("business");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&business).unwrap();
        for name in ["a.mp4", "b.mp4", "c.mp4"] {
            fs::write(home.join(name), b"playlist reference only").unwrap();
        }
        fs::write(
            home.join("clip.srt"),
            "1\n00:00:01,000 --> 00:00:03,000\nLocal caption\n",
        )
        .unwrap();
        let mut video = VideosState::default();
        video.import(&business, &home, "a.mp4").unwrap();
        video.import(&business, &home, "b.mp4").unwrap();
        video.seek(&business, &home, 9.0).unwrap();
        let before = video.payload(&home);
        let current = video.current.clone().unwrap();
        let blocked = temp.path().join("blocked");
        fs::create_dir_all(blocked.join("videos.json")).unwrap();
        assert!(video.import(&blocked, &home, "c.mp4").is_err());
        assert!(video.step(&blocked, 1).is_err());
        assert!(video.remove(&blocked, &current).is_err());
        assert!(video.seek(&blocked, &home, 13.0).is_err());
        assert!(video.subtitle_file(&blocked, &home, "clip.srt").is_err());
        assert_eq!(video.payload(&home), before);
        assert!(video
            .subtitle_file(&business, &home, "../clip.srt")
            .is_err());
        assert!(video.subtitle_file(&business, &home, "a.mp4").is_err());
        video.subtitle_file(&business, &home, "clip.srt").unwrap();
        let restored = VideosState::load(&business).unwrap();
        assert_eq!(restored.payload(&home)["position"], 9.0);
        assert_eq!(restored.payload(&home)["subtitle_loaded"], true);
        assert!(!restored.has_player());
        assert!(home.join("b.mp4").is_file());
    }

    #[test]
    fn invalid_legacy_subtitles_do_not_lock_the_playlist_or_reach_playback() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("home");
        let business = temp.path().join("business");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&business).unwrap();
        let mut state = VideosState::default();
        let good = "1\n00:00:01,000 --> 00:00:02,000\nHello";
        let legacy = "private text --> without timestamps";
        for name in ["one.mp4", "two.webm"] {
            fs::write(root.join(name), b"video reference").unwrap();
            state.import(&business, &root, name).unwrap();
        }
        let first = short(b"one.mp4");
        let second = short(b"two.webm");
        state.subtitle(&business, good).unwrap();
        state.select(&business, &first).unwrap();
        state.subtitles.insert(first.clone(), legacy.into());
        state.save(&business).unwrap();
        let index = business.join("videos.json");
        let before = fs::read(&index).unwrap();

        let mut state = VideosState::load(&business).unwrap();
        assert_eq!(fs::read(&index).unwrap(), before);
        assert!(state.invalid_subtitle());
        assert!(state.active_subtitle().is_none());
        let payload = state.payload(&root);
        assert_eq!(payload["subtitle_loaded"], true);
        assert_eq!(payload["subtitle_invalid"], true);
        assert!(!payload.to_string().contains(legacy));

        // Failed writes and malformed replacements leave the original intact.
        assert!(state.subtitle(&business, "malformed").is_err());
        assert!(state.subtitle(&index, good).is_err());
        assert!(state.clear_subtitle(&index).is_err());
        assert!(state.invalid_subtitle());
        assert_eq!(fs::read(&index).unwrap(), before);
        state.select(&business, &second).unwrap();
        assert_eq!(state.active_subtitle(), Some(good));
        assert!(!state.invalid_subtitle());
        let mut restored = VideosState::load(&business).unwrap();
        assert_eq!(restored.subtitles[&first], legacy);
        restored.select(&business, &first).unwrap();
        restored.subtitle(&business, good).unwrap();
        assert_eq!(restored.active_subtitle(), Some(good));
        assert!(!restored.invalid_subtitle());
        assert_eq!(
            VideosState::load(&business).unwrap().active_subtitle(),
            Some(good)
        );

        // Restore a legacy fixture to exercise explicit removal independently.
        restored.subtitles.insert(first.clone(), legacy.into());
        restored.save(&business).unwrap();
        let mut restored = VideosState::load(&business).unwrap();
        restored.clear_subtitle(&business).unwrap();
        assert!(!restored.invalid_subtitle());
        let mut restored = VideosState::load(&business).unwrap();
        assert!(!restored.subtitles.contains_key(&first));
        assert_eq!(restored.subtitles[&second], good);
        restored.subtitles.insert(
            first,
            "a".repeat(cavetto_host_video::CAPTION_LIMIT as usize + 1),
        );
        restored.save(&business).unwrap();
        assert!(VideosState::load(&business).is_err());
    }

    #[test]
    fn video_state_machine_validates_media_and_subtitles() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("clip.mp4"), b"not-a-real-video").unwrap();
        let business = temp.path().join("business");
        fs::create_dir_all(&business).unwrap();
        let mut state = VideosState::default();
        state.import(&business, &root, "clip.mp4").unwrap();
        // A playlist reference alone cannot prove that the decoder started.
        assert!(state.play(&business, &root).is_err());
        assert!(!state.has_player());
        assert_eq!(state.payload(&root)["playing"], false);
        let target = 16.15 - 10.0;
        state.seek(&business, &root, target).unwrap();
        let payload = state.payload(&root);
        assert_eq!(payload["status"], "Seek target set");
        assert_eq!(payload["position"], target);
        state.seek(&business, &root, 12.5).unwrap();
        assert!(state.seek(&business, &root, f64::NAN).is_err());
        state.pause(&business, &root).unwrap();
        state
            .subtitle(&business, "1\n00:00:01,000 --> 00:00:02,000\nHello\n")
            .unwrap();
        assert!(state.subtitle(&business, "plain text").is_err());
        assert_eq!(
            VideosState::load(&business)
                .unwrap()
                .positions
                .values()
                .next()
                .copied(),
            Some(12.5)
        );
        assert!(library_path(&root, "../clip.mp4", &["mp4"], VIDEO_LIMIT).is_err());
    }

    #[test]
    fn home_state_machine_saves_previous_and_recovers() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("home");
        fs::create_dir_all(&dir).unwrap();
        let mut state = HomeState::load(&dir).unwrap();
        let initial = state.layout.clone();
        state.add(&dir, "news").unwrap();
        state.edit(&dir, "hide", Some(1)).unwrap();
        state.add(&dir, "unknown").unwrap_err();
        assert!(dir.join(HOME_FILE).is_file());
        assert!(dir.join(HOME_PREVIOUS).is_file());
        let restored = HomeState::load(&dir).unwrap();
        assert_eq!(
            restored.layout.placements.len(),
            initial.placements.len() + 1
        );
        fs::write(dir.join(HOME_FILE), b"corrupt").unwrap();
        let mut recovered = HomeState::load(&dir).unwrap();
        assert!(!recovered.notice.is_empty());
        assert_eq!(
            recovered.layout.placements.len(),
            initial.placements.len() + 1
        );
        recovered.reset(&dir).unwrap();
        assert!(recovered.notice.is_empty(), "a successful reset must clear the old recovery notice");
        assert_eq!(recovered.status, "Layout reset");
        assert!(HomeState::load(&dir).unwrap().notice.is_empty());
    }
    #[test]
    fn home_recovery_notice_survives_failed_writes_and_clears_after_edits() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut state = HomeState::load(dir).unwrap();
        state.add(dir, "news").unwrap();
        fs::write(dir.join(HOME_FILE), b"corrupt").unwrap();
        let mut recovered = HomeState::load(dir).unwrap();
        let notice = recovered.notice.clone();
        assert!(!notice.is_empty());
        fs::remove_file(dir.join(HOME_FILE)).unwrap();
        fs::create_dir(dir.join(HOME_FILE)).unwrap();
        assert!(recovered.reset(dir).is_err());
        assert_eq!(recovered.notice, notice);
        fs::remove_dir(dir.join(HOME_FILE)).unwrap();
        recovered.add(dir, "files").unwrap();
        assert!(recovered.notice.is_empty());
        fs::write(dir.join(HOME_FILE), b"corrupt again").unwrap();
        let mut recovered = HomeState::load(dir).unwrap();
        assert!(!recovered.notice.is_empty());
        let id = recovered.layout.placements[0].id;
        recovered.edit(dir, "hide", Some(id)).unwrap();
        assert!(recovered.notice.is_empty());
        assert!(HomeState::load(dir).unwrap().notice.is_empty());
    }

    #[test]
    fn home_removes_incompatible_widgets_together_and_keeps_the_good_backup() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let current = dir.join(HOME_FILE);
        let backup = dir.join(HOME_PREVIOUS);
        let prior = Layout::default().export_json().unwrap();
        fs::write(&backup, &prior).unwrap();
        let mut mixed = Layout::default();
        mixed.add(HomeProvider::News, Size::Wide).unwrap();
        mixed.add(HomeProvider::Files, Size::Compact).unwrap();
        mixed.placements[0].contract = 2;
        mixed.placements[0].hidden = true;
        mixed.placements[1].contract = 0;
        mixed.placements[3].hidden = true;
        mixed.placements.swap(0, 3);
        let raw = serde_json::to_vec(&mixed).unwrap();
        fs::write(&current, &raw).unwrap();
        let mut state = HomeState::load(dir).unwrap();

        // Neither a partial removal nor a stale request may replace the layout.
        assert!(state.edit(dir, "remove", Some(2)).is_err());
        assert!(state.edit(dir, "remove_incompatible", Some(4)).is_err());
        assert_eq!(fs::read(&current).unwrap(), raw);
        assert_eq!(state.layout, mixed);

        #[cfg(unix)]
        {
            let blocked = dir.join("blocked");
            fs::hard_link(&current, &blocked).unwrap();
            assert!(state.edit(dir, "remove_incompatible", Some(2)).is_err());
            assert_eq!(state.layout, mixed);
            assert_eq!(fs::read(&current).unwrap(), raw);
            assert_eq!(fs::read(&backup).unwrap(), prior);
            fs::remove_file(blocked).unwrap();
        }

        state.edit(dir, "remove_incompatible", Some(2)).unwrap();
        let mut expected = mixed;
        expected.placements.remove(3);
        expected.placements.remove(1);
        assert_eq!(state.layout, expected);
        assert_eq!(HomeState::load(dir).unwrap().layout, expected);
        assert!(state.edit(dir, "remove_incompatible", Some(2)).is_err());
        assert_eq!(fs::read(&backup).unwrap(), prior);
    }
}
