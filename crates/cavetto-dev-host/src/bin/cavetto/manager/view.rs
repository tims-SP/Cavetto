//! Spec: docs/specs/rune-backend.md. Only host-defined controls enter
//! this Scene. Package-supplied values are text, never actions or styles.
use super::{
    model::{Change, Draft, Entry, Pending, Permission, RequestChanges, Review},
    registry, Action, Confirmation, FileDialog, InstallationFile, Manager, Page, RuneUiBackend,
};
use cavetto_core::{
    app::{AccessChange, AppInfo},
    storage::UninstallLevel,
};
use cavetto_scene_mutation::Scene;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const INK: &str = "#FAFAFA";
const DIM: &str = "#B8B8C1";
const MUTED: &str = "#A1A1AA";
const ALERT: &str = "#FFA4A4";
const SUCCESS: &str = "#64E2B5";

// Preserve the exact signed sequence, including spaces, joiners and marks.
// Spaces between ASCII tokens allow the review card to wrap at narrow widths.
#[cfg(target_os = "linux")]
fn signed_name_code_points(name: &str) -> String {
    name.chars()
        .map(|ch| format!("U+{:04X}", u32::from(ch)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn request_changes(changes: Option<&RequestChanges>) -> Vec<String> {
    let Some(changes) = changes else {
        return vec!["Could not verify the installed app to compare requests.".into()];
    };
    let mut lines = Vec::new();
    for (label, requests) in [
        ("New requests", &changes.added),
        ("No longer requested", &changes.removed),
    ] {
        if !requests.is_empty() {
            lines.push(format!("{label}  ·  {}", requests.join(", ")));
        }
    }
    lines
}

enum Tone {
    Normal,
    Primary,
    Danger,
}

struct Tree {
    batch: Vec<Value>,
    next: u64,
    actions: BTreeMap<u64, Action>,
}

impl Tree {
    fn element(&mut self, parent: u64, tag: &str, attrs: Value) -> u64 {
        let id = self.next;
        self.next += 1;
        self.batch.push(json!(["create", id, "element", tag, ""]));
        if let Value::Object(attrs) = attrs {
            for (key, value) in attrs {
                self.batch.push(json!(["attr", id, key, value]));
            }
        }
        self.batch.push(json!(["insert", parent, id, null]));
        id
    }

    fn text(&mut self, parent: u64, value: &str, size: u32, color: &str) {
        self.element(
            parent,
            "label",
            json!({
                "label": value, "color":color, "fontSize":size,
                "fontWeight": if size>=17 { "semibold" } else { "normal" },
                "width":"full", "flexShrink":0,
            }),
        );
    }

    fn row(&mut self, parent: u64) -> u64 {
        self.element(
            parent,
            "row",
            json!({
                "width":"full", "flexWrap":true, "align":"center", "gap":8, "flexShrink":0,
            }),
        )
    }

    fn card(&mut self, parent: u64) -> u64 {
        self.element(
            parent,
            "column",
            json!({
                "width":"full","padding":16,"gap":10,"flexShrink":0,
                "background":"#151517","borderColor":"#303034","borderWidth":1,"radius":14,
            }),
        )
    }

    fn button(&mut self, parent: u64, label: &str, action: Action, tone: Tone) {
        let (bg, text, hover, pressed) = match tone {
            Tone::Normal => ("#29292D", INK, "#3A3A40", "#46464E"),
            Tone::Primary => (INK, "#0B0B0D", "#DEDEE3", "#C4C4CC"),
            Tone::Danger => ("#5F2027", "#FFF4F4", "#81252D", "#9A303A"),
        };
        let control = self.element(
            parent,
            "button",
            json!({
                "label":label,"name":label,"height":38,"minWidth":76,"padding":{"left":14,"right":14},
                "flexShrink":0,"background":bg,"color":text,"fontSize":14,"radius":9,
                "stateRecipes":{"hover":{"background":hover},"pressed":{"background":pressed}}
            }),
        );
        self.batch.push(json!(["event", control, "click", true]));
        self.actions.insert(control, action);
    }

    fn app_name(&mut self, parent: u64, name: &str, size: u32) {
        // The manager worker holds no UI lock. Resolve the size-limited name
        // (capped at 80 characters by Core) before publishing any actions.
        RuneUiBackend::prewarm_label(name, size, 600);
        self.text(parent, name, size, INK);
    }

    fn identity(&mut self, parent: u64, info: &AppInfo) {
        self.app_name(parent, &info.name, 20);
        self.identity_details(parent, info);
    }

    fn review_identity(&mut self, parent: u64, review: &Review) {
        let info = review.app();
        #[cfg(target_os = "linux")]
        if !info.name.is_ascii() {
            use cavetto_rune_host_renderer::LabelCoverage;

            match RuneUiBackend::review_label(&info.name, 20, 600) {
                LabelCoverage::Default => self.text(parent, &info.name, 20, INK),
                LabelCoverage::Installed(family) => {
                    self.element(
                        parent,
                        "label",
                        json!({
                            "label": &info.name, "color": INK, "fontSize": 20,
                            "fontWeight": "semibold", "width": "full", "flexShrink": 0,
                            "data-review-family": family,
                        }),
                    );
                }
                LabelCoverage::Unresolved => {
                    self.text(parent, &info.name, 20, INK);
                    self.text(
                        parent,
                        "Some characters in the signed app name may be missing. Compare the Unicode code points below with a trusted record of the name. Check the app ID and the full publisher fingerprint.",
                        14,
                        ALERT,
                    );
                    self.text(parent, &signed_name_code_points(&info.name), 14, INK);
                }
            }
            self.text(
                parent,
                "If you can't read the full app name, cancel, install a font for its language, and reopen Cavetto.",
                14,
                DIM,
            );
            self.identity_details(parent, info);
            return;
        }
        self.identity(parent, info);
    }

    fn identity_details(&mut self, parent: u64, info: &AppInfo) {
        self.text(
            parent,
            &format!("{}   ·   Version {}", info.id, info.version),
            14,
            DIM,
        );
        self.text(parent, "Publisher key fingerprint   ·   SHA-256", 13, MUTED);
        // Group hex pairs to allow wrapping on narrow windows without
        // truncating or abbreviating either end of the pinned key.
        let fingerprint = info
            .publisher
            .as_bytes()
            .chunks(8)
            .map(String::from_utf8_lossy)
            .collect::<Vec<_>>()
            .join(" ");
        self.text(parent, &fingerprint, 15, INK);
        let requested = if info.capabilities.is_empty() {
            "No additional capabilities requested.".to_owned()
        } else {
            format!(
                "Requested capabilities  ·  {}",
                info.capabilities.join(", ")
            )
        };
        self.text(parent, &requested, 14, DIM);
        if Permission::Storage.declared(info) {
            self.text(
                parent,
                "Unless denied, this app can read and write its private storage on launch, including any retained data. This does not include Home files.",
                13,
                MUTED,
            );
        }
        if cfg!(target_os = "linux") && Permission::Clipboard.declared(info) {
            self.text(
                parent,
                "This app requests access to read and replace system clipboard text. After its first launch, close the app and choose Manage to review access.",
                13,
                MUTED,
            );
        }
        if cfg!(target_os = "linux") && Permission::Notifications.declared(info) {
            self.text(
                parent,
                "This app requests desktop notifications. After its first launch, close the app and choose Manage to review access.",
                13,
                MUTED,
            );
        }
        if Permission::Feed.declared(info) {
            self.text(
                parent,
                "Unless blocked, this app can read the contents of an RSS or Atom feed you select in the system dialog (up to 2 MiB). You choose each time. It does not receive a path.",
                13,
                MUTED,
            );
        }
        self.text(
            parent,
            "Capabilities that need your permission still require approval.",
            13,
            MUTED,
        );
    }

    fn library(&mut self, parent: u64, manager: &Manager) {
        let row = self.row(parent);
        let chooser = FileDialog::can_select_for_installation();
        if chooser {
            let label = if manager.unavailable == 0 {
                "Install or update"
            } else {
                "Install, update or repair"
            };
            self.button(row, label, Action::Add, Tone::Primary);
        }
        self.button(row, "Refresh", Action::Library, Tone::Normal);
        if chooser {
            self.button(row, "Browse registry", Action::Browse, Tone::Normal);
        } else {
            self.text(parent, "A system file chooser is unavailable. Open Cavetto with --install and --publisher-key to review a package.", 14, DIM);
        }
        if manager.unavailable > 0 {
            let card = self.card(parent);
            self.text(
                card,
                &format!("Unavailable installations: {}", manager.unavailable),
                18,
                ALERT,
            );
            self.text(card, "Refresh to try again. To repair a missing or damaged app file, select the original signed package and its publisher’s public key. If the installation record is damaged, restore from a trusted backup.", 15, INK);
        } else if manager.library.is_empty() {
            let card = self.card(parent);
            self.text(card, "No installed apps", 18, INK);
            if chooser {
                self.text(card, "Choose Install or update for a signed package. If you have a local registry access file, choose Browse registry.", 15, INK);
            }
            self.text(card, "Always get the publisher’s public key and fingerprint from a separate, trusted source.", 15, DIM);
        }
        for (index, entry) in manager.library.iter().enumerate() {
            let card = self.card(parent);
            let status = &entry.status;
            let name = entry.info.as_ref().map_or(status.id.as_str(), |a| &a.name);
            self.app_name(card, name, 18);
            let running = manager.children.contains_key(&status.id);
            let state = if !status.installed {
                "Uninstalled · private data kept"
            } else if entry.info.is_none() {
                "Verification failed"
            } else if running {
                "Open"
            } else if !status.enabled {
                "Disabled"
            } else if status.needs_confirmation {
                "Awaiting first launch"
            } else {
                "Enabled"
            };
            let version = status
                .version
                .map(|v| format!("   ·   v{v}"))
                .unwrap_or_default();
            self.text(
                card,
                &format!("{}{version}   ·   {state}", status.id),
                14,
                if status.installed && entry.info.is_none() {
                    ALERT
                } else {
                    DIM
                },
            );
            let row = self.row(card);
            if status.enabled && entry.info.is_some() && !running {
                self.button(row, "Open", Action::Open(index), Tone::Primary);
            }
            self.button(row, "Manage", Action::Details(index), Tone::Normal);
        }
    }

    fn registry(&mut self, parent: u64, browser: &registry::Browser, library: &[Entry]) {
        use registry::Action as Browse;
        if let Some(address) = browser.address() {
            self.text(
                parent,
                &format!("On this computer  ·  http://{address}"),
                15,
                DIM,
            );
        }
        if browser.busy() {
            let progress = if browser.choice().is_some() {
                "Downloading and checking the selected release…"
            } else {
                "Getting the app list…"
            };
            self.text(parent, progress, 16, INK);
            let row = self.row(parent);
            self.button(
                row,
                "Cancel",
                Action::Registry(Browse::Cancel),
                Tone::Normal,
            );
            return;
        }
        if let Some(offer) = browser.choice() {
            let card = self.card(parent);
            self.text(card, "Unverified listing", 14, DIM);
            self.listing(card, offer, library);
            if !browser.eligible() {
                self.text(
                    parent,
                    "This release is no longer an available update.",
                    15,
                    DIM,
                );
                let row = self.row(parent);
                self.button(row, "Back", Action::Registry(Browse::Back), Tone::Normal);
                return;
            }
            self.text(parent, "Get the publisher’s public key from an independent source. Never choose a private signing key.", 15, DIM);
            if browser.has_key() {
                self.text(
                    parent,
                    "Public key selected. Check its fingerprint after download.",
                    15,
                    INK,
                );
            }
            let row = self.row(parent);
            self.button(row, "Back", Action::Registry(Browse::Back), Tone::Normal);
            self.button(
                row,
                "Choose public key",
                Action::Select(InstallationFile::PublisherKey),
                Tone::Normal,
            );
            if browser.has_key() {
                self.button(
                    row,
                    "Download and verify",
                    Action::Registry(Browse::Download),
                    Tone::Primary,
                );
            }
            return;
        }
        let list = browser.list();
        if list.is_none() {
            let prompt = if browser.address().is_some() {
                "Confirm this address with the operator. Connect sends the temporary read credential to this address only."
            } else {
                "Choose the private desktop access file from your local registry operator. Keep it private. Access expires when the service stops."
            };
            self.text(parent, prompt, 15, DIM);
        }
        let row = self.row(parent);
        self.button(row, "Back", Action::Library, Tone::Normal);
        self.button(
            row,
            "Choose access file",
            Action::Select(InstallationFile::RegistryAccess),
            Tone::Normal,
        );
        if browser.address().is_some() {
            let label = if list.is_some() {
                "Refresh catalog"
            } else {
                "Connect"
            };
            self.button(row, label, Action::Registry(Browse::Connect), Tone::Primary);
        }
        let Some(list) = list else { return };
        if list.is_empty() {
            self.text(
                parent,
                "No releases are available in this registry.",
                16,
                DIM,
            );
            return;
        }
        if browser.updates_only() || library.iter().any(|entry| entry.info.is_some()) {
            let label = if browser.updates_only() {
                "All releases"
            } else {
                "Show updates"
            };
            self.button(row, label, Action::ToggleUpdates, Tone::Normal);
        }
        let count = browser.count();
        if count == 0 {
            self.text(
                parent,
                "No newer versions listed for verified installed apps.",
                16,
                DIM,
            );
            return;
        }
        let hint = if browser.updates_only() {
            "Newer versions for installed apps. These listings are unverified. Check the publisher key independently."
        } else {
            "These listings are unverified. Check a release with an independent publisher key."
        };
        self.text(parent, hint, 15, DIM);
        let start = browser.start();
        let end = (start + registry::PAGE_SIZE).min(count);
        if count > registry::PAGE_SIZE {
            let row = self.row(parent);
            if start > 0 {
                self.button(
                    row,
                    "Previous",
                    Action::Registry(Browse::Previous),
                    Tone::Normal,
                );
            }
            if end < count {
                self.button(row, "Next", Action::Registry(Browse::Next), Tone::Normal);
            }
            // Share a line with page controls where space allows. The
            // wrapping row keeps the page count legible on narrow screens.
            self.element(
                row,
                "label",
                json!({
                    "label":format!("Releases {}–{end} of {count}", start + 1),
                    "fontSize":14, "color":DIM, "flexShrink":0,
                }),
            );
        }
        for (index, offer) in browser.page() {
            let card = self.card(parent);
            self.listing(card, offer, library);
            let row = self.row(card);
            self.button(
                row,
                &format!("Choose v{}", offer.version),
                Action::Registry(Browse::Choose(index)),
                Tone::Normal,
            );
        }
    }

    fn listing(&mut self, card: u64, offer: &cavetto_registry_client::Entry, library: &[Entry]) {
        self.app_name(card, &offer.name, 18);
        let installed = library
            .iter()
            .find(|entry| entry.status.id == offer.id)
            .and_then(|entry| entry.status.version);
        // A single wrapping label keeps short IDs beside their versions.
        // Long IDs and smaller windows retain every character in the scroll view.
        let mut description = format!("{}   ·   Listed version {}", offer.id, offer.version);
        if let Some(version) = installed {
            description.push_str(&format!("   ·   Installed version {version}"));
        }
        self.text(card, &description, 14, INK);
    }

    fn package(&mut self, parent: u64, draft: &Draft, running: bool) {
        if let Some(review) = draft.review() {
            let card = self.card(parent);
            self.text(
                card,
                "Signature verified with the selected key",
                14,
                SUCCESS,
            );
            self.review_identity(card, review);
            if let Some(origin) = draft.origin() {
                self.text(card, &format!("Downloaded from http://{origin}"), 14, DIM);
            }
            if let Review::Select {
                previous: Some(previous),
                changes,
                ..
            } = review
            {
                let previous = previous.status();
                if let Some(version) = previous.version {
                    self.text(
                        card,
                        &format!("This replaces version {version}. Private app data is kept."),
                        14,
                        DIM,
                    );
                    for line in request_changes(changes.as_ref()) {
                        self.text(card, &line, 14, INK);
                    }
                } else if previous.sandbox_retained {
                    self.text(
                        card,
                        "Reinstalling keeps the private data retained for this publisher.",
                        14,
                        DIM,
                    );
                }
            } else if matches!(review, Review::Repair(_)) {
                self.text(card, "Restore the exact installed file. This keeps the selected version, settings and private data.", 14, INK);
            }
            self.text(parent, "Check the full fingerprint against a source you trust before continuing. A valid signature alone cannot identify a publisher.", 15, INK);
            if running {
                self.text(parent, super::CLOSE_APP, 15, DIM);
                let row = self.row(parent);
                self.button(row, "Cancel", Action::Library, Tone::Normal);
                return;
            }
            let row = self.row(parent);
            self.button(row, "Cancel", Action::Library, Tone::Normal);
            let label = match review {
                Review::Repair(_) => "Repair app",
                Review::Select {
                    previous: Some(entry),
                    ..
                } if entry.status().installed => "Trust and update",
                Review::Select { .. } => "Trust and install",
            };
            self.button(row, label, Action::Approve, Tone::Primary);
            return;
        }
        let card = self.card(parent);
        self.text(card, "Signed package", 18, INK);
        self.text(
            card,
            draft
                .package_name()
                .unwrap_or("Choose the signed app file you received from the publisher."),
            14,
            DIM,
        );
        if FileDialog::can_select_for_installation() {
            let row = self.row(card);
            self.button(
                row,
                "Choose package",
                Action::Select(InstallationFile::Package),
                Tone::Normal,
            );
        }
        let card = self.card(parent);
        self.text(card, "Publisher’s public key", 18, INK);
        self.text(
            card,
            draft.key_name().unwrap_or(
                "Obtain the public key independently. Never select a private signing key.",
            ),
            14,
            DIM,
        );
        if FileDialog::can_select_for_installation() {
            let row = self.row(card);
            self.button(
                row,
                "Choose public key",
                Action::Select(InstallationFile::PublisherKey),
                Tone::Normal,
            );
        }
        let row = self.row(parent);
        self.button(row, "Cancel", Action::Library, Tone::Normal);
        if draft.package_name().is_some() && draft.key_name().is_some() {
            self.button(row, "Verify package", Action::Verify, Tone::Primary);
        }
    }

    fn details(
        &mut self,
        parent: u64,
        entry: &Entry,
        pending: Option<&Confirmation<Pending>>,
        running: bool,
    ) {
        let status = &entry.status;
        let card = self.card(parent);
        if let Some(info) = &entry.info {
            self.identity(card, info);
        } else {
            self.text(card, &status.id, 18, INK);
            if status.installed {
                self.text(
                    card,
                    "The selected package could not be verified. It cannot be launched.",
                    14,
                    ALERT,
                );
            } else {
                self.text(card, "Uninstalled. Private app data was kept.", 14, DIM);
            }
        }
        if running {
            self.text(parent, super::CLOSE_APP, 15, DIM);
            let row = self.row(parent);
            self.button(row, "Back", Action::Library, Tone::Primary);
            return;
        }
        if let Some(review) = pending {
            let change = review.reviewed().change;
            self.text(parent, change.label(status), 18, INK);
            let message = match change {
                Change::Access(Permission::Storage, AccessChange::Block) => "Storage is allowed. Block this app from reading or \
                    writing its private data? Existing data will be kept.".into(),
                Change::Access(Permission::Storage, AccessChange::Restore) => "Storage is blocked. Allow this app to read and write \
                    its private data again?".into(),
                Change::Access(Permission::Clipboard, AccessChange::Restore) => "Allow this app to read and replace system clipboard text while running, including text copied from other apps? It can do this without asking again until you block access.".into(),
                Change::Access(Permission::Clipboard, AccessChange::Block) => "Block this app from reading and replacing clipboard text? This keeps the current clipboard contents.".into(),
                Change::Access(Permission::Notifications, AccessChange::Restore) => "Allow this app to send desktop notifications through Cavetto until you block them? Their text may appear on the lock screen.".into(),
                Change::Access(Permission::Notifications, AccessChange::Block) => "Block future notifications from this app? Delivered notifications stay on your desktop. You can block access even when the service is unavailable.".into(),
                Change::Access(Permission::Feed, AccessChange::Block) => "This app can ask you to choose a feed. Block future requests to open a feed file?".into(),
                Change::Access(Permission::Feed, AccessChange::Restore) => "Feed requests are blocked. Allow this app to ask again? You still choose a file each time.".into(),
                Change::Availability if status.enabled => "The app will be unavailable until re-enabled. No files will be deleted.".into(),
                Change::Availability => "The app can be opened again. No permissions will be granted.".into(),
                Change::Rollback => format!("Restore version {} and keep the app’s private data. The current release will no longer be selected.", status.previous.unwrap_or_default()),
                Change::Remove(UninstallLevel::RetainAppData) => "Revoke access and uninstall the app. Its private data will be kept for the same publisher.".into(),
                _ => "This permanently deletes private app data. You cannot undo it. Files exported to Cavetto Home will be kept.".into(),
            };
            self.text(
                parent,
                &message,
                15,
                if change.destructive() { ALERT } else { DIM },
            );
            let row = self.row(parent);
            self.button(
                row,
                "Cancel",
                Action::CancelReview(review.id()),
                Tone::Normal,
            );
            self.button(
                row,
                change.label(status),
                Action::Confirm(review.id()),
                if change.destructive() {
                    Tone::Danger
                } else {
                    Tone::Primary
                },
            );
            return;
        }
        let row = self.row(parent);
        self.button(row, "Back", Action::Library, Tone::Primary);
        if status.installed {
            if entry.info.is_some() {
                self.button(
                    row,
                    Change::Availability.label(status),
                    Action::Request(Change::Availability),
                    Tone::Normal,
                );
            }
            if status.previous.is_some() {
                self.button(
                    row,
                    "Restore previous version",
                    Action::Request(Change::Rollback),
                    Tone::Normal,
                );
            }
            for (permission, label) in [
                (Permission::Storage, "Storage access"),
                (Permission::Feed, "Feed requests"),
                (Permission::Notifications, "Notifications"),
                (Permission::Clipboard, "Clipboard"),
            ] {
                if entry.can_manage(permission) {
                    self.button(row, label, Action::Access(permission), Tone::Normal);
                }
            }
            let row = self.row(parent);
            for level in [UninstallLevel::RetainAppData, UninstallLevel::DeleteAppData] {
                let change = Change::Remove(level);
                self.button(
                    row,
                    change.label(status),
                    Action::Request(change),
                    if change.destructive() {
                        Tone::Danger
                    } else {
                        Tone::Normal
                    },
                );
            }
        } else if status.sandbox_retained {
            self.button(
                row,
                "Delete retained data",
                Action::Request(Change::Purge),
                Tone::Danger,
            );
        }
    }
}

pub(super) fn render(manager: &Manager) -> Result<(Scene, BTreeMap<u64, Action>), String> {
    let mut tree = Tree {
        batch: vec![json!(["create", 1, "fragment", "", ""])],
        next: 2,
        actions: BTreeMap::new(),
    };
    let root = tree.element(
        1,
        "scroll",
        json!({
            "width":"full", "height":"full", "background":"#0B0B0D", "color":INK,
            "padding":24, "gap":16,
        }),
    );
    let title = match manager.page {
        Page::Library | Page::Unavailable => "Manage apps",
        Page::Registry(_) => "Local registry",
        Page::Review(_) if manager.unavailable > 0 => "Install, update or repair",
        Page::Review(_) => "Install or update",
        Page::Details { .. } => "App settings",
    };
    tree.text(root, title, 26, INK);
    if !manager.notice.is_empty() {
        tree.text(
            root,
            &manager.notice,
            15,
            if manager.error { ALERT } else { SUCCESS },
        );
    }
    if manager.dialog.is_some() {
        tree.text(root, "Choose a file in the system dialog.", 15, DIM);
        let row = tree.row(root);
        tree.button(row, "Cancel", Action::Cancel, Tone::Normal);
    } else {
        match &manager.page {
            Page::Library => tree.library(root, manager),
            Page::Registry(browser) => tree.registry(root, browser, &manager.library),
            Page::Unavailable => {
                if let Some(receipt) = manager.pending_uninstall_receipt {
                    tree.text(root, receipt, 15, SUCCESS);
                }
                tree.text(root, "The application list could not be loaded.", 15, DIM);
                let row = tree.row(root);
                tree.button(row, "Try again", Action::Library, Tone::Primary);
            }
            Page::Review(draft) => tree.package(
                root,
                draft,
                draft
                    .review()
                    .is_some_and(|review| manager.children.contains_key(&review.app().id)),
            ),
            Page::Details { index, pending } => {
                let entry = manager.library.get(*index).ok_or("missing selection")?;
                tree.details(
                    root,
                    entry,
                    pending.as_ref(),
                    manager.children.contains_key(&entry.status.id),
                )
            }
        }
    }
    let mut scene = Scene::default();
    scene.apply_batch(&tree.batch)?;
    Ok((scene, tree.actions))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn signed_name_codes_preserve_every_scalar_in_order() {
        assert_eq!(
            signed_name_code_points("A \u{20000}e\u{301}\u{200D}\u{1F4D8}"),
            "U+0041 U+0020 U+20000 U+0065 U+0301 U+200D U+1F4D8"
        );
        let codes = signed_name_code_points(&"\u{20000}".repeat(80));
        assert_eq!(codes.split(' ').count(), 80);
        assert!(codes.split(' ').all(|code| code == "U+20000"));
    }

    #[test]
    fn compare_only_verified_requests_regardless_of_order() {
        let old = ["storage.app".to_owned(), "file.picker".to_owned()];
        let next = [old[1].clone(), old[0].clone()];
        assert_eq!(
            request_changes(Some(&RequestChanges::between(&old[..1], &next[..1]))),
            [
                "New requests  ·  file.picker",
                "No longer requested  ·  storage.app"
            ]
        );
        assert!(request_changes(Some(&RequestChanges::between(&old, &next))).is_empty());
        assert_eq!(
            request_changes(Some(&RequestChanges::between(&[], &next[..1]))),
            ["New requests  ·  file.picker"]
        );
        assert_eq!(
            request_changes(None),
            ["Could not verify the installed app to compare requests."]
        );
    }
}
