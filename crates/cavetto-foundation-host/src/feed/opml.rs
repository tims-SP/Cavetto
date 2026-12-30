//! Native file/persistence boundary for the Reader-owned subscription directory.
use super::*;
use cavetto_host_feeds::directory::{self, Directory};

const FILE: &str = "reader-subscriptions.json";
const LIMIT: u64 = 256 * 1024;

#[derive(serde::Serialize)]
struct Preview {
    token: String,
    #[serde(flatten)]
    selection: directory::Preview,
}

#[derive(Default)]
pub(super) struct Opml {
    catalog: Directory,
    saved: Option<storage::PrivateSnapshot>,
    preview: Option<Preview>,
    unavailable: bool,
    status: String,
    selection: u64,
}
impl Opml {
    fn check_saved(&self, path: &Path) -> std::io::Result<()> {
        match &self.saved {
            Some(saved) => saved.check_at(path),
            None if storage::read_index(path, LIMIT)?.is_none() => Ok(()),
            None => Err(std::io::ErrorKind::AlreadyExists.into()),
        }
    }

    pub(super) fn current(&self, dir: &Path) -> bool {
        !self.unavailable && self.check_saved(&dir.join(FILE)).is_ok()
    }

    pub(super) fn addresses(&mut self, dir: &Path) -> Option<Vec<String>> {
        if !self.current(dir) {
            self.unavailable = true;
            self.preview = None;
            self.status = "Subscriptions changed. Reopen or choose a file to recheck the saved directory.".into();
            return None;
        }
        Some(self.catalog.entries.iter().map(|entry| entry.url.clone()).collect())
    }

    pub(super) fn restore(&mut self, dir: &Path) {
        self.preview = None;
        let restored = storage::PrivateSnapshot::read(&dir.join(FILE), LIMIT)
            .map_err(|_| ())
            .and_then(|saved| {
                let catalog = saved
                    .as_ref()
                    .map(|snapshot| serde_json::from_slice::<Directory>(snapshot.bytes()))
                    .transpose()
                    .map_err(|_| ())?
                    .unwrap_or_default();
                catalog.cache().map_err(|_| ())?;
                Ok((saved, catalog))
            });
        match restored {
            Ok((saved, catalog)) => {
                self.saved = saved;
                self.catalog = catalog;
                self.unavailable = false;
                self.status.clear();
            }
            Err(()) => {
                self.unavailable = true;
                self.status =
                    "Could not read subscriptions. Restore the saved directory and retry.".into();
            }
        }
    }
    pub(super) fn state(&self, available: bool) -> Value {
        json!({"available":available,"catalog":self.catalog,"preview":self.preview,
            "unavailable":self.unavailable,"status":self.status})
    }
    pub(super) fn preview(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.unavailable {
            return Err(
                "Saved subscriptions are unavailable. Restore the directory and retry.".into(),
            );
        }
        let parsed = directory::preview_with(bytes, &self.catalog)
            .map_err(|_| "Choose a valid UTF-8 OPML file up to 2 MiB.")?;
        self.selection = self
            .selection
            .checked_add(1)
            .ok_or("Preview counter exhausted")?;
        self.preview = Some(Preview { token: format!("opml-{}", self.selection), selection: parsed });
        self.status =
            "Review the proposed subscriptions. Nothing has been imported or fetched.".into();
        Ok(())
    }
    pub(super) fn cancel(&mut self) {
        self.preview = None;
        self.status = "Import cancelled. Subscriptions unchanged.".into();
    }
    pub(super) fn confirm(&mut self, dir: &Path, token: &str, value: Value) -> Result<(), String> {
        let preview = self.preview.as_ref()
            .filter(|p| !self.unavailable && p.token == token)
            .ok_or("Preview the OPML file again.")?;
        let catalog: Directory =
            serde_json::from_value(value).map_err(|_| "Invalid subscription directory")?;
        catalog.cache()?;
        // The application chooses the proposed additions and order. A token
        // from the picker covers only the exact entries it disclosed. It
        // cannot authorize a changed address, label or deletion.
        if !self.catalog.entries.iter().all(|row| catalog.entries.contains(row))
            || catalog.entries.iter().any(|row| {
                !self.catalog.entries.contains(row) && !preview.selection.entries.contains(row)
            })
        {
            return Err("Subscriptions do not match the selected file. Preview it again.".into());
        }
        self.persist(dir, catalog, || true)?;
        self.status =
            "Subscriptions saved. No feeds were fetched. The current article is unchanged.".into();
        Ok(())
    }

    fn persist(
        &mut self,
        dir: &Path,
        catalog: Directory,
        live: impl Fn() -> bool,
    ) -> Result<(), String> {
        if self.unavailable || !live() {
            return Err(STORAGE.into());
        }
        let bytes = serde_json::to_vec(&catalog).map_err(|_| STORAGE)?;
        if bytes.len() as u64 > LIMIT {
            return Err(STORAGE.into());
        }
        let path = dir.join(FILE);
        let committed = (|| -> std::io::Result<storage::PrivateSnapshot> {
            #[cfg(target_os = "linux")]
            let directory = storage::lock_private_directory(dir, true)?;
            self.check_saved(&path)?;
            let file = storage::write_private_checked_file(&path, &bytes, || {
                #[cfg(target_os = "linux")]
                storage::verify_private_directory(dir, &directory)?;
                self.check_saved(&path)?;
                if !live() {
                    return Err(std::io::ErrorKind::PermissionDenied.into());
                }
                Ok(())
            })?;
            let saved = storage::PrivateSnapshot::published(&path, file, bytes)?;
            #[cfg(target_os = "linux")]
            storage::verify_private_directory(dir, &directory)?;
            Ok(saved)
        })();
        let saved = committed.map_err(|error| {
            self.unavailable = true;
            self.preview = None;
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                "Subscriptions changed. Reopen Cavetto and review the directory."
            } else {
                "Could not save subscriptions. Reopen the directory before retrying."
            }
        })?;
        self.saved = Some(saved);
        self.catalog = catalog;
        self.preview = None;
        Ok(())
    }
    pub(super) fn export(&mut self, dir: &Path, core: &Core, name: &str) -> Result<(), String> {
        if self.unavailable {
            return Err("Subscriptions are unavailable.".into());
        }
        if self.check_saved(&dir.join(FILE)).is_err() {
            self.unavailable = true;
            return Err("Subscriptions changed. Preview again to recheck the directory.".into());
        }
        let (count, text) = self.catalog.cache()?.export_opml(name)?;
        core.write_home_file(name, text.as_bytes())
            .map_err(|_| "Could not export. Choose a new filename and check Files.")?;
        self.status = format!("Exported {count} subscriptions. Open Files to find {name}.");
        Ok(())
    }
    pub(super) fn fail(&mut self, message: String) {
        self.status = message;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_previously_saved_or_previewed_rows_can_be_confirmed() {
        let profile = tempfile::tempdir().unwrap();
        let dir = profile.path();
        let mut picker = Opml::default();
        let first = br#"<opml><body><outline text="North" xmlUrl="https://example.com/one"/></body></opml>"#;
        let second = br#"<opml><body><outline text="South" xmlUrl="https://example.com/two"/></body></opml>"#;
        picker.preview(first).unwrap();
        let row = picker.state(true)["preview"]["entries"][0].clone();
        let mut changed = row.clone();
        changed["url"] = json!("https://example.com/unseen");
        let single = |item: &Value| json!({"version":1,"entries":[item]});
        assert!(picker.confirm(dir, "opml-1", single(&changed)).is_err());
        assert!(!dir.join(FILE).exists());
        picker.confirm(dir, "opml-1", single(&row)).unwrap();
        let prior = std::fs::read(dir.join(FILE)).unwrap();
        picker.preview(second).unwrap();
        let added = picker.state(true)["preview"]["entries"][0].clone();
        assert!(picker.confirm(dir, "opml-2", single(&added)).is_err());
        let mut mislabeled = added.clone();
        mislabeled["title"] = row["title"].clone();
        assert!(picker.confirm(dir, "opml-2", json!({"version":1,"entries":[row,mislabeled]})).is_err());
        assert_eq!(std::fs::read(dir.join(FILE)).unwrap(), prior);
        let both = json!({"version":1,"entries":[row,added]});
        picker.confirm(dir, "opml-2", both.clone()).unwrap();
        assert_eq!(picker.state(true)["catalog"], both);
    }

    #[test]
    fn opml_cancel_confirm_reopen_export_and_conflict_keep_sources_separate() {
        let profile = tempfile::tempdir().unwrap();
        let data = profile.path().join("reader");
        std::fs::create_dir(&data).unwrap();
        let raw=br#"<opml><body><outline text="News" xmlUrl="https://example.com/feed"/></body></opml>"#;
        let mut state = Opml::default();
        state.restore(&data);
        state.preview(raw).unwrap();
        state.cancel();
        assert!(!data.join(FILE).exists());
        state.preview(raw).unwrap();
        let preview = state.state(true)["preview"].clone();
        let catalog = json!({"version":1,"entries":preview["entries"]});
        assert!(state.confirm(&data, "stale", catalog.clone()).is_err());
        state
            .confirm(&data, preview["token"].as_str().unwrap(), catalog.clone())
            .unwrap();
        let mut reopened = Opml::default();
        reopened.restore(&data);
        assert_eq!(reopened.state(true)["catalog"], catalog);
        let core = Core::open(&profile.path().join("core")).unwrap();
        reopened.export(&data, &core, "subscriptions.opml").unwrap();
        let bytes = core.read_home_file("subscriptions.opml").unwrap();
        assert_eq!(directory::preview(&bytes).unwrap().entries.len(), 1);
        assert!(reopened.export(&data, &core, "subscriptions.opml").is_err());
        assert_eq!(core.read_home_file("subscriptions.opml").unwrap(), bytes);
        reopened.preview(raw).unwrap();
        let preview = reopened.state(true)["preview"].clone();
        let external = serde_json::to_vec(&Directory::default()).unwrap();
        storage::write_private(&data.join(FILE), &external).unwrap();
        assert!(reopened
            .confirm(&data, preview["token"].as_str().unwrap(), catalog)
            .is_err());
        assert_eq!(std::fs::read(data.join(FILE)).unwrap(), external);
        storage::write_private(&data.join(FILE), b"corrupt").unwrap();
        reopened.restore(&data);
        assert_eq!(reopened.state(true)["unavailable"], true);
        storage::write_private(&data.join(FILE), &external).unwrap();
        reopened.restore(&data);
        assert_eq!(reopened.state(true)["unavailable"], false);
    }
}
