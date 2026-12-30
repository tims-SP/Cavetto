//! Spec: docs/specs/runtime-and-core.md (CON-INSTALL-TRUST).
//! One trusted user gesture per connection, release choice and download.
//! No request can select a key, write a file, open Core or commit an app.
#[cfg(all(test, target_os = "linux"))]
mod tests;

use super::{
    model::{self, Draft},
    FileDialog, InstallationFile,
};
use anyhow::{bail, ensure, Context, Result};
use cavetto_core::app;
use cavetto_registry_client::{Client, Download, Entry};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::Path,
    sync::Arc,
    thread::{self, JoinHandle},
};
use tokio::sync::oneshot;

pub(super) const PAGE_SIZE: usize = 3;

#[derive(Clone, Copy)]
pub(super) enum Action {
    Connect,
    Previous,
    Next,
    Choose(usize),
    Back,
    Download,
    Cancel,
}

#[derive(Default)]
pub(super) struct Browser {
    client: Option<Arc<Client>>,
    catalog: Option<Vec<Entry>>,
    updates: Option<Vec<usize>>,
    start: usize,
    selected: Option<usize>,
    key: Option<Vec<u8>>,
    work: Option<Work>,
}

impl Browser {
    pub fn address(&self) -> Option<SocketAddr> {
        self.client.as_ref().map(|client| client.address())
    }

    pub fn list(&self) -> Option<&[Entry]> {
        self.catalog.as_deref()
    }

    /// Whether the current catalog is restricted to potential updates.
    pub fn updates_only(&self) -> bool {
        self.updates.is_some()
    }

    /// Number of listings across the pages of the active filter.
    pub fn count(&self) -> usize {
        self.updates
            .as_ref()
            .map_or_else(|| self.list().map_or(0, <[Entry]>::len), Vec::len)
    }

    /// Return only visible rows, paired with the original catalog indices
    /// that identify the exact releases when a button is clicked.
    pub fn page(&self) -> impl Iterator<Item = (usize, &Entry)> {
        let list = self.list().unwrap_or_default();
        (self.start..self.count())
            .take(PAGE_SIZE)
            .map(move |offset| {
                let index = self.updates.as_ref().map_or(offset, |rows| rows[offset]);
                (index, &list[index])
            })
    }

    /// Switch between the full list and newer listings for verified installations.
    /// Resets the page locally without contacting the registry or selecting a key.
    ///
    /// # Errors
    /// Requires a loaded catalog with no selected release or pending request.
    pub fn toggle_updates(&mut self, installed: &[model::Entry]) -> Result<()> {
        if self.busy() || self.selected.is_some() {
            // The manager has already refreshed its inventory. Reject the
            // switch without leaving the active filter on the old inventory.
            if self.updates_only() {
                self.set_updates(installed, true)?;
            }
            bail!("Return to the catalog first.");
        }
        self.set_updates(installed, !self.updates_only())
    }

    pub(super) fn set_updates(&mut self, installed: &[model::Entry], enabled: bool) -> Result<()> {
        let list = self.list().context("Connect to the registry first.")?;
        let updates = if !enabled {
            None
        } else {
            // The listing only claims this identity. Review still verifies
            // the selected bytes with a separately chosen publisher key.
            let verified: BTreeMap<_, _> = installed
                .iter()
                .filter(|entry| entry.info.is_some())
                .map(|entry| (&entry.status.id, &entry.status))
                .collect();
            Some(
                list.iter()
                    .enumerate()
                    .filter_map(|(index, offer)| {
                        let status = verified.get(&offer.id)?;
                        (offer.version > status.version?
                            && model::check_release(status, &offer.publisher, offer.version)
                                .is_ok())
                        .then_some(index)
                    })
                    .collect(),
            )
        };
        // An unrelated app can close while a release is selected. Keep the
        // user's page when the same catalog rows are still eligible.
        if self.updates != updates {
            self.updates = updates;
            self.start = 0;
        }
        Ok(())
    }

    pub fn start(&self) -> usize {
        self.start
    }

    pub fn choice(&self) -> Option<&Entry> {
        self.list()?.get(self.selected?)
    }

    // Keep showing the original selection after an inventory refresh. Never
    // reinterpret its index as another row or download a retired update.
    pub fn eligible(&self) -> bool {
        self.selected.is_some_and(|index| {
            self.updates
                .as_ref()
                .is_none_or(|rows| rows.contains(&index))
        })
    }

    pub fn has_key(&self) -> bool {
        self.key.is_some()
    }

    pub fn busy(&self) -> bool {
        self.work.is_some()
    }

    pub fn accepts(&self, kind: InstallationFile) -> bool {
        !self.busy()
            && match kind {
                InstallationFile::RegistryAccess => self.selected.is_none(),
                InstallationFile::PublisherKey => self.eligible(),
                InstallationFile::Package => false,
            }
    }

    pub fn clear(&mut self, kind: InstallationFile) {
        match kind {
            InstallationFile::RegistryAccess => *self = Self::default(),
            InstallationFile::PublisherKey => self.key = None,
            InstallationFile::Package => {}
        }
    }

    pub fn select(&mut self, kind: InstallationFile, path: &Path) -> Result<()> {
        ensure!(self.accepts(kind), "Select the registry and release again.");
        self.clear(kind);
        let file = FileDialog::open_selected(path).map_err(anyhow::Error::msg)?;
        match kind {
            InstallationFile::RegistryAccess => {
                self.client = Some(Arc::new(Client::for_desktop(file)?))
            }
            InstallationFile::PublisherKey => {
                self.key = Some(
                    app::read_public_key_file(file).context("Choose a publisher’s public key.")?,
                );
            }
            InstallationFile::Package => bail!("Choose a registry access file."),
        }
        Ok(())
    }

    fn request(&mut self, request: Request) -> Result<()> {
        let client = self
            .client
            .as_ref()
            .context("Choose a registry access file.")?;
        self.work = Some(Work::start(Arc::clone(client), request)?);
        Ok(())
    }

    pub fn act(&mut self, action: Action) -> Result<()> {
        if self.busy() {
            ensure!(
                matches!(action, Action::Cancel),
                "Wait for the registry or cancel."
            );
            // Drop joins the worker before accepting another gesture. There
            // is no result queue to reattach to a new endpoint or key.
            self.work = None;
            return Ok(());
        }
        match action {
            Action::Connect if self.selected.is_none() => {
                // The busy view hides the previous page. Keep it intact if
                // the user cancels before accepting a refresh result.
                self.request(Request::List)?;
            }
            Action::Previous if self.selected.is_none() && self.start >= PAGE_SIZE => {
                self.start -= PAGE_SIZE
            }
            Action::Next if self.selected.is_none() && self.count() > self.start + PAGE_SIZE => {
                self.start += PAGE_SIZE
            }
            Action::Choose(index)
                if self.selected.is_none() && self.page().any(|(i, _)| i == index) =>
            {
                self.key = None;
                self.selected = Some(index);
            }
            Action::Back if self.selected.is_some() => {
                self.key = None;
                self.selected = None;
            }
            Action::Download => {
                ensure!(self.eligible(), "Select an available release.");
                let entry = self.choice().context("Select a release.")?.clone();
                let key = self
                    .key
                    .clone()
                    .context("Choose the independent public key.")?;
                self.request(Request::Download(entry, key))?;
            }
            _ => bail!("That release is no longer visible. Review the catalog again."),
        }
        Ok(())
    }

    pub fn poll(&mut self, root: &Path) -> Result<Update> {
        if !self.work.as_ref().is_some_and(Work::finished) {
            return Ok(Update::Pending);
        }
        let result = self
            .work
            .take()
            .context("Registry request expired.")?
            .finish();
        // Only a catalog request runs without a selection. Retire its old
        // rows on completion, including denials and invalid responses.
        if self.selected.is_none() {
            self.catalog = None;
            self.updates = None;
            self.start = 0;
        }
        match result? {
            Reply::List(mut list) => {
                list.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| b.version.cmp(&a.version)));
                self.catalog = Some(list);
                Ok(Update::Listed)
            }
            Reply::Download(download, key) => {
                ensure!(
                    self.eligible()
                        && self
                            .choice()
                            .is_some_and(|entry| entry.matches(&download.info))
                        && self.key.as_ref() == Some(&key),
                    "The selection changed. Download the release again."
                );
                let address = self.address().context("Choose a registry again.")?;
                Ok(Update::Review(Box::new(Draft::from_download(
                    root, download, key, address,
                )?)))
            }
        }
    }
}

pub(super) enum Update {
    Pending,
    Listed,
    Review(Box<Draft>),
}

enum Request {
    List,
    Download(Entry, Vec<u8>),
}

enum Reply {
    List(Vec<Entry>),
    Download(Download, Vec<u8>),
}

struct Work {
    cancel: Option<oneshot::Sender<()>>,
    handle: Option<JoinHandle<Result<Reply>>>,
}

impl Work {
    fn start(client: Arc<Client>, request: Request) -> Result<Self> {
        let (cancel, cancelled) = oneshot::channel();
        let handle=thread::Builder::new().name("cavetto-registry".into()).spawn(move || {
            let runtime=tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            match request {
                Request::List => runtime.block_on(async {
                    tokio::select! {
                        biased;
                        _ = cancelled => bail!("Registry request cancelled."),
                        list = client.list() => Ok(Reply::List(list?)),
                    }
                }),
                Request::Download(entry,key) => {
                    let release=entry.release()?;
                    let candidate=runtime.block_on(async {
                        tokio::select! {
                            biased;
                            _ = cancelled => bail!("Registry request cancelled."),
                            download = client.download(release) => download,
                        }
                    })?;
                    // Verify on this dedicated thread, outside the event
                    // loop. A catalog cannot supply its own trusted key.
                    let download=candidate.verify(&key).context(
                        "Package verification failed. Check the release and the independent public key."
                    )?;
                    ensure!(entry.matches(&download.info),
                        "The download differs from the listing. Refresh and review the release again.");
                    Ok(Reply::Download(download,key))
                }
            }
        }).context("Could not start the registry request.")?;
        Ok(Self {
            cancel: Some(cancel),
            handle: Some(handle),
        })
    }

    fn finished(&self) -> bool {
        self.handle.as_ref().is_some_and(JoinHandle::is_finished)
    }

    fn finish(mut self) -> Result<Reply> {
        self.handle
            .take()
            .context("Registry request already finished.")?
            .join()
            .map_err(|_| anyhow::anyhow!("Registry request stopped unexpectedly."))?
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            // Closing the sender wakes the cancellation branch, even
            // when the server has never produced a response.
            drop(self.cancel.take());
            // The user cancelled or closed the page. Discard even a result
            // that finished between the last poll and cancellation.
            drop(handle.join());
        }
    }
}
