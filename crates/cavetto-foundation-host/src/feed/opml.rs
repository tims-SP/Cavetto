//! Native file/persistence boundary for the Reader-owned subscription directory.
use super::*;
use cavetto_host_feeds::directory::{self, Directory};

const FILE: &str = "reader-subscriptions.json";
const LIMIT: u64 = 256 * 1024;
#[derive(Default)]
pub(super) struct Opml {
    catalog: Directory,
    saved: Option<Vec<u8>>,
    preview: Option<Value>,
    unavailable: bool,
    status: String,
    selection: u64,
}
impl Opml {
    pub(super) fn restore(&mut self, dir: &Path) {
        self.preview = None;
        let restored = storage::read_index(&dir.join(FILE), LIMIT)
            .map_err(|_| ())
            .and_then(|bytes| {
                let catalog = bytes
                    .as_ref()
                    .map(|bytes| serde_json::from_slice::<Directory>(bytes))
                    .transpose()
                    .map_err(|_| ())?
                    .unwrap_or_default();
                catalog.cache().map_err(|_| ())?;
                Ok((bytes, catalog))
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
        self.preview = Some(
            json!({"token":format!("opml-{}",self.selection),"entries":parsed.entries,"skipped":parsed.skipped}),
        );
        self.status =
            "Review the proposed subscriptions. Nothing has been imported or fetched.".into();
        Ok(())
    }
    pub(super) fn cancel(&mut self) {
        self.preview = None;
        self.status = "Import cancelled. Subscriptions unchanged.".into();
    }
    pub(super) fn confirm(&mut self, dir: &Path, token: &str, value: Value) -> Result<(), String> {
        if self.unavailable
            || self.preview.as_ref().and_then(|p| p["token"].as_str()) != Some(token)
        {
            return Err("Preview the OPML file again.".into());
        }
        let catalog: Directory =
            serde_json::from_value(value).map_err(|_| "Invalid subscription directory")?;
        catalog.cache()?;
        let current = storage::read_index(&dir.join(FILE), LIMIT).map_err(|_| {
            self.unavailable = true;
            STORAGE
        })?;
        if current != self.saved {
            self.unavailable = true;
            self.preview = None;
            return Err("Subscriptions changed. Reopen Cavetto before importing.".into());
        }
        let bytes = serde_json::to_vec(&catalog).map_err(|_| STORAGE)?;
        if bytes.len() as u64 > LIMIT {
            return Err(STORAGE.into());
        }
        storage::write_private(&dir.join(FILE), &bytes).map_err(|_| {
            self.unavailable = true;
            STORAGE
        })?;
        self.saved = Some(bytes);
        self.catalog = catalog;
        self.preview = None;
        self.status =
            "Subscriptions saved. No feeds were fetched; the current article is unchanged.".into();
        Ok(())
    }
    pub(super) fn export(&mut self, dir: &Path, core: &Core, name: &str) -> Result<(), String> {
        if self.unavailable {
            return Err("Subscriptions are unavailable.".into());
        }
        if storage::read_index(&dir.join(FILE), LIMIT)
            .map_err(|_| "Could not check saved subscriptions")?
            != self.saved
        {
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
