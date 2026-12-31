//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
//! Shell projection and one-shot requests. Package handles, storage paths, task
//! receipts and installation authority remain in their owning host or provider.
use super::{
    storage, Action, Core, HostEvent, Receipt, Runtime, Status, Target, Workspace, APPS, FILES, HOME,
    READER, SELECTED, SHELL, VIDEO,
};
use cavetto_core::app::{validate_declarations, validate_release};
use cavetto_core::tasks::{SaveError, Snapshot};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::PathBuf};

const PREF_LIMIT: u64 = 1024;
const DENIED: &str = "operation denied for this provider or task state";

/// Public, verified installation data supplied by the trusted desktop host.
/// No key material, installation paths, grants or runtime handles cross into JS.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct InstalledSummary {
    pub id: String,
    pub label: String,
    pub version: u64,
    pub enabled: bool,
    /// A direct child of this workspace is active, never a global process probe.
    pub running: bool,
    /// Lowercase SHA-256 of the publisher key pinned by Core, if available.
    pub publisher: Option<String>,
    /// Verified manifest declarations. They convey no runtime grants.
    pub capabilities: Vec<String>,
    /// Digest of the signed package selected for this application.
    pub digest: Option<String>,
    /// A single user-selected policy snapshot. Never a grant or a review handle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access: Option<InstalledAccess>,
}

/// Display-only result for the bundled desktop's permission review.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct InstalledAccess {
    /// One capability declared by the selected release.
    pub capability: String,
    /// PermissionState wire value, or checking/unavailable during a read.
    pub state: &'static str,
}

impl InstalledSummary {
    fn can_review(&self, capability: &str) -> bool {
        self.enabled
            && !self.running
            && self.publisher.is_some()
            && self.digest.is_some()
            && matches!(capability, "storage.app" | "file.picker")
            && self.capabilities.iter().any(|item| item == capability)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRelease {
    pub tag: String,
    pub name: String,
    pub assets: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageReview {
    pub name: String,
    pub id: String,
    pub label: String,
    pub version: u64,
    pub publisher: String,
    pub capabilities: Vec<String>,
    pub previous_version: Option<u64>,
    pub repair: bool,
}

/// Capabilities and installed applications visible in this workspace.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DesktopContext {
    pub platform: String,
    pub control_available: bool,
    pub manager_available: bool,
    /// This workspace already owns a manager window.
    pub manager_open: bool,
    /// The first trusted catalog scan has not returned yet.
    pub catalog_loading: bool,
    /// Some entries could not be read or verified. Only valid rows are exposed.
    pub catalog_incomplete: bool,
    /// Set by a trusted host capable of distinguishing OS input from RPCs.
    pub provider_access_available: bool,
    /// Preflight for offering an optional role update. Grants no authority.
    pub file_picker_available: bool,
    pub installed: Vec<InstalledSummary>,
    pub package_imports: Vec<String>,
    pub package_review: Option<PackageReview>,
    pub source_releases: Vec<SourceRelease>,
}

impl DesktopContext {
    fn validate(&self) -> Result<(), String> {
        if self.platform.len() > 64 || self.platform.chars().any(char::is_control) {
            return Err("invalid platform label".into());
        }
        let mut seen = BTreeSet::new();
        let mut reviewing = false;
        for entry in &self.installed {
            if let Some(access) = &entry.access {
                if reviewing
                    || !self.manager_available
                    || self.manager_open
                    || self.catalog_loading
                    || !entry.can_review(&access.capability)
                {
                    return Err("invalid installed access selection".into());
                }
                reviewing = true;
            }
            validate_release(&entry.id, entry.version).map_err(|e| e.to_string())?;
            validate_declarations(&entry.label, &entry.capabilities).map_err(|e| e.to_string())?;
            if !seen.insert(&entry.id) {
                return Err("duplicate installed application".into());
            }
            for digest in entry.publisher.iter().chain(entry.digest.iter()) {
                if digest.len() != 64
                    || !digest
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                {
                    return Err("invalid application fingerprint".into());
                }
            }
        }
        let mut names = BTreeSet::new();
        for name in &self.package_imports {
            if name.is_empty() || name.chars().count() > 96
                || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\'))
                || !names.insert(name)
            {
                return Err("invalid package import name".into());
            }
        }
        if let Some(review) = &self.package_review {
            if review.name.is_empty()
                || review.name.chars().count() > 128
                || review.name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\'))
                || review.publisher.len() != 64
                || !review.publisher.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err("invalid package review".into());
            }
            validate_release(&review.id, review.version).map_err(|e| e.to_string())?;
            validate_declarations(&review.label, &review.capabilities).map_err(|e| e.to_string())?;
        }
        if self.source_releases.len() > 64 {
            return Err("too many source releases".into());
        }
        for release in &self.source_releases {
            if release.tag.len() > 256 || release.name.len() > 256
                || release.tag.chars().any(char::is_control)
                || release.name.chars().any(char::is_control)
                || release.assets.len() > 32
                || release.assets.iter().any(|name| name.is_empty() || name.len() > 256 || name.chars().any(char::is_control))
            {
                return Err("invalid source release".into());
            }
        }
        Ok(())
    }
}

/// A request from a matching click, never an authorization to execute a package.
/// The receiver must check the current catalog and publisher again before launch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DesktopRequest {
    ManageApps,
    ReviewPackage {
        name: String,
    },
    ConfirmPackage {
        name: String,
    },
    CancelPackage,
    LoadSource {
        input: String,
    },
    FetchRelease {
        release: usize,
    },
    /// Read one verified declaration. The receiver must recheck the release.
    ReviewInstalledAccess {
        id: String,
        capability: String,
    },
    ApplyInstalledAccess {
        id: String,
        capability: String,
        allow: bool,
    },
    Launch {
        id: String,
    },
    SetAppEnabled {
        id: String,
        enabled: bool,
    },
    RollbackApp {
        id: String,
    },
    UninstallApp {
        id: String,
        delete_data: bool,
    },
    ProviderAccess(super::ProviderAccessRequest),
    Reader(super::FeedRequest),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Section {
    #[default]
    Home,
    Apps,
    Activity,
    Control,
    Settings,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(super) enum Locale {
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-CN")]
    ZhCn,
}

impl Default for Locale {
    fn default() -> Self {
        Self::environment()
    }
}

impl Locale {
    fn from_tag(tag: &str) -> Option<Self> {
        let tag = tag.trim().to_lowercase().replace('_', "-");
        if tag == "zh" || tag.starts_with("zh-") {
            Some(Self::ZhCn)
        } else if tag == "en" || tag.starts_with("en-") {
            Some(Self::En)
        } else {
            None
        }
    }

    fn environment() -> Self {
        for name in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
            if let Ok(value) = std::env::var(name) {
                for tag in value.split(':') {
                    if let Some(locale) = Self::from_tag(tag) {
                        return locale;
                    }
                }
            }
        }
        Self::En
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhCn => "zh-CN",
        }
    }
}

#[derive(Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
struct Preferences {
    #[serde(default)]
    theme: Theme,
}

#[derive(Default, Serialize)]
pub(super) struct ActivityWatch {
    pub(super) selected: Option<String>,
    pub(super) updated: bool,
    pub(super) error: bool,
    #[serde(skip)]
    pub(super) pending: bool,
}

#[derive(Default)]
pub(super) struct Dashboard {
    pub(super) section: Section,
    pub(super) activity: ActivityWatch,
    prefs: Preferences,
    locale: Locale,
    control_port: u16,
    prefs_error: bool,
    context: DesktopContext,
    // Primary, explicit navigation only. Bind entries to their live worker
    // so a reinstall or reload cannot inherit the previous session history.
    recent: Vec<(usize, Target)>,
    pub(super) pending: Option<DesktopRequest>,
}

fn preference_path(core: &Core) -> PathBuf {
    core.spaces()
        .system_root
        .join("presentation/workspace.json")
}

const DEFAULT_CONTROL_PORT: u16 = 8686;

fn control_port_path(core: &Core) -> PathBuf {
    core.spaces()
        .system_root
        .join("presentation/control-port")
}

fn read_control_port(core: &Core) -> u16 {
    std::fs::read_to_string(control_port_path(core))
        .ok()
        .and_then(|text| text.trim().parse::<u16>().ok())
        .filter(|port| *port >= 1024)
        .unwrap_or(DEFAULT_CONTROL_PORT)
}

fn read_preferences(core: &Core) -> Result<Preferences, String> {
    storage::read_index(&preference_path(core), PREF_LIMIT)
        .map_err(|e| e.to_string())?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(|e| e.to_string()))
        .transpose()
        .map(Option::unwrap_or_default)
}

impl Dashboard {
    pub(super) fn has_native_picker(&self) -> bool {
        self.context.file_picker_available
    }

    pub(super) fn provider_management(&self) -> bool {
        self.context.provider_access_available
    }

    pub(super) fn load(core: &Core) -> Self {
        match read_preferences(core) {
            Ok(prefs) => Self {
                prefs,
                locale: Locale::environment(),
                control_port: read_control_port(core),
                ..Self::default()
            },
            Err(_) => Self {
                prefs_error: true,
                ..Self::default()
            },
        }
    }

    pub(super) fn reset_navigation(&mut self) {
        self.section = Section::Home;
        self.pending = None;
    }

    pub(super) fn theme(&self) -> Theme {
        self.prefs.theme
    }

    pub(super) fn locale(&self) -> Locale {
        self.locale
    }

    pub(super) fn control_port(&self) -> u16 {
        self.control_port
    }

    pub(super) fn clear_request(&mut self) {
        self.pending = None;
    }
}

/// A previously selected package may still start on Reader. A new Shell
/// requires a complete Home and must fail staging before replacing live workers.
pub(super) fn initial_app(runtime: &Runtime, shell: Target, home: Target) -> Result<usize, String> {
    let shell = runtime.scene(shell)?;
    if shell.find_by_public_id("nav-apps").is_none() {
        return Ok(READER);
    }
    let home = runtime.scene(home)?;
    if !["nav-reader", "nav-files", "nav-board"].iter().all(|id| {
        home.find_by_public_id(id)
            .is_some_and(|node| home.has_listener(node, "click"))
    }) {
        return Err("Home is missing the workspace launchers".into());
    }
    Ok(HOME)
}

// The Shell receives a summary, never a task handle, file name, content hash
// or diagnostic text. File receipts remain exclusively in the Files provider.
fn task_summary(snapshot: &Snapshot) -> Value {
    let phase = match &snapshot.status {
        Status::Succeeded(_) => "saved",
        Status::Cancelled => "cancelled",
        Status::Failed(SaveError::Conflict) => "conflict",
        Status::Failed(SaveError::UnknownOutcome) => "unknown",
        Status::Failed(SaveError::Io) => "failed",
        _ => super::task_phase_name(snapshot),
    };
    let id: String = snapshot.id.as_str().chars().take(8).collect();
    json!({
        "id": id,
        "phase": phase,
        "bytes": snapshot.total,
        "prepared": snapshot.completed,
        "revision": snapshot.revision,
    })
}

fn result_summary(receipt: &Receipt) -> Value {
    match receipt {
        Receipt::Saved { bytes, .. } => json!({"status":"saved", "bytes":bytes}),
        Receipt::Recovered { bytes, .. } => json!({"status":"recovered", "bytes":bytes}),
        Receipt::Conflict { .. } => json!({"status":"conflict"}),
        Receipt::Cancelled => json!({"status":"cancelled"}),
        Receipt::Unknown => json!({"status":"unknown"}),
        Receipt::Failed { .. } => json!({"status":"failed"}),
    }
}

impl Workspace {
    /// The installed catalog is only projected while this section is visible.
    pub fn apps_visible(&self) -> bool {
        self.dashboard.section == Section::Apps
    }

    /// Only the bundled desktop's dedicated Apps review pane displays policy.
    #[must_use]
    pub fn installed_access_visible(&self) -> bool {
        self.apps_visible()
            && self.dashboard.context.manager_available
            && self
                .scene
                .find_by_public_id("access-declarations")
                .is_some()
    }

    /// Publish a short user message already classified by the trusted host.
    /// Never pass diagnostic text, local paths or credentials.
    ///
    /// # Errors
    /// A malformed message or a failed scene publication is rejected.
    pub fn report_desktop_error(
        &mut self,
        runtime: &mut Runtime,
        message: &str,
    ) -> Result<(), String> {
        if message.trim().is_empty() || message.len() > 512 || message.chars().any(char::is_control)
        {
            return Err("invalid workspace notice".into());
        }
        self.status = message.to_owned();
        self.publish(runtime)
    }

    /// Replace the trusted catalog and capability projection. A replacement
    /// invalidates unconsumed gestures, even when an application ID is reused.
    ///
    /// # Errors
    /// Rejects malformed or duplicate identities and publication failures.
    pub fn set_desktop_context(
        &mut self,
        runtime: &mut Runtime,
        context: DesktopContext,
    ) -> Result<(), String> {
        if self.dashboard.context == context {
            return Ok(());
        }
        self.dashboard.clear_request();
        self.access.dismiss();
        context.validate()?;
        let previous = std::mem::replace(&mut self.dashboard.context, context);
        let current = &self.dashboard.context;
        // A background child exit or late scan must not replace a frame
        // or invalidate an in-progress click in a different workspace tab.
        if !self.apps_visible()
            && previous.manager_available == current.manager_available
            && previous.control_available == current.control_available
            && previous.provider_access_available == current.provider_access_available
            && previous.file_picker_available == current.file_picker_available
            && previous.platform == current.platform
        {
            return Ok(());
        }
        if previous.provider_access_available != current.provider_access_available
            || previous.file_picker_available != current.file_picker_available
        {
            if self.feed.busy()
                && (!current.provider_access_available || !current.file_picker_available)
            {
                self.feed.dismiss();
            }
            if let Err(error) = self.refresh_reader_appearance(runtime) {
                self.dashboard.context = previous;
                return Err(error);
            }
        }
        if let Err(error) = self.publish(runtime) {
            self.dashboard.context = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Consume the request synchronously after dispatch, at most once.
    pub fn take_desktop_request(&mut self) -> Option<DesktopRequest> {
        self.dashboard.pending.take()
    }

    pub(super) fn desktop_request(
        &mut self,
        owner: usize,
        event: &HostEvent,
        action: &Action,
    ) -> Result<Option<DesktopRequest>, String> {
        if let Some(request) = self.reader_request(owner, event, action)? {
            return Ok(Some(DesktopRequest::Reader(request)));
        }
        if let Action::FollowActivityTask { id, .. } = action {
            let button = format!("activity-follow-{id}");
            if owner != SHELL
                || self.dashboard.section != Section::Activity
                || event.event_type != "click"
                || event.phase != cavetto_scene_mutation::contract::EventPhase::Target
                || event.origin_node_id.is_some()
                || self.scene.find_by_public_id(&button) != Some(event.target_node_id)
            {
                return Err(DENIED.into());
            }
            return Ok(None);
        }
        let context = &self.dashboard.context;
        let (button, request) = match action {
            Action::ProviderAccess { capability, change } => {
                let (button, request) = self.provider_request(*capability, *change)?;
                (button, DesktopRequest::ProviderAccess(request))
            }
            Action::ManageApps {} if context.manager_available && !context.manager_open => {
                ("apps-manage".into(), DesktopRequest::ManageApps)
            }
            Action::ReviewPackage { name } => {
                let index = context.package_imports.iter().position(|item| item == name).ok_or(DENIED)?;
                (
                    format!("packages-review-{index}"),
                    DesktopRequest::ReviewPackage { name: name.clone() },
                )
            }
            Action::ConfirmPackage { name } => {
                let review = context.package_review.as_ref().filter(|item| &item.name == name).ok_or(DENIED)?;
                let _ = review;
                ("packages-confirm".into(), DesktopRequest::ConfirmPackage { name: name.clone() })
            }
            Action::CancelPackage => ("packages-cancel".into(), DesktopRequest::CancelPackage),
            Action::LoadSource { input } => {
                if input.trim().is_empty() || input.len() > 512 || input.chars().any(char::is_control) {
                    return Err(DENIED.into());
                }
                ("packages-source-browse".into(), DesktopRequest::LoadSource { input: input.clone() })
            }
            Action::FetchRelease { release } => {
                if *release >= context.source_releases.len() {
                    return Err(DENIED.into());
                }
                (format!("packages-release-{release}"), DesktopRequest::FetchRelease { release: *release })
            }
            Action::ApplyInstalledAccess { id, capability, allow } => {
                if !self.installed_access_visible()
                    || context.manager_open
                    || context.catalog_loading
                    || !matches!(capability.as_str(), "storage.app" | "file.picker")
                {
                    return Err(DENIED.into());
                }
                let index = context
                    .installed
                    .iter()
                    .position(|row| &row.id == id && row.can_review(capability))
                    .ok_or(DENIED)?;
                let kind = if capability == "storage.app" { "storage" } else { "feed" };
                (
                    format!("access-apply-{kind}-{index}"),
                    DesktopRequest::ApplyInstalledAccess {
                        id: id.clone(),
                        capability: capability.clone(),
                        allow: *allow,
                    },
                )
            }
            Action::ReviewInstalledAccess { id, capability } => {
                if !self.installed_access_visible()
                    || context.manager_open
                    || context.catalog_loading
                {
                    return Err(DENIED.into());
                }
                let index = context
                    .installed
                    .iter()
                    .position(|row| &row.id == id && row.can_review(capability))
                    .ok_or(DENIED)?;
                let kind = if capability == "storage.app" {
                    "storage"
                } else {
                    "feed"
                };
                (
                    format!("access-{kind}-{index}"),
                    DesktopRequest::ReviewInstalledAccess {
                        id: id.clone(),
                        capability: capability.clone(),
                    },
                )
            }
            Action::LaunchInstalled { id } => {
                let index = context
                    .installed
                    .iter()
                    .position(|entry| {
                        &entry.id == id
                            && entry.enabled
                            && !entry.running
                            && !context.catalog_loading
                            && entry.publisher.is_some()
                            && entry.digest.is_some()
                    })
                    .ok_or(DENIED)?;
                (
                    format!("apps-launch-{index}"),
                    DesktopRequest::Launch { id: id.clone() },
                )
            }
            Action::SetAppEnabled { id, enabled } => {
                let index = context
                    .installed
                    .iter()
                    .position(|entry| {
                        &entry.id == id
                            && entry.enabled != *enabled
                            && !entry.running
                            && !context.catalog_loading
                    })
                    .ok_or(DENIED)?;
                (
                    format!("apps-enabled-{index}"),
                    DesktopRequest::SetAppEnabled {
                        id: id.clone(),
                        enabled: *enabled,
                    },
                )
            }
            Action::RollbackApp { id } => {
                let index = context
                    .installed
                    .iter()
                    .position(|entry| &entry.id == id && !entry.running && !context.catalog_loading)
                    .ok_or(DENIED)?;
                (
                    format!("apps-rollback-{index}"),
                    DesktopRequest::RollbackApp { id: id.clone() },
                )
            }
            Action::UninstallApp { id, delete_data } => {
                let index = context
                    .installed
                    .iter()
                    .position(|entry| &entry.id == id && !entry.running && !context.catalog_loading)
                    .ok_or(DENIED)?;
                (
                    format!("apps-uninstall-{index}"),
                    DesktopRequest::UninstallApp {
                        id: id.clone(),
                        delete_data: *delete_data,
                    },
                )
            }
            Action::ManageApps {} => return Err(DENIED.into()),
            _ => return Ok(None),
        };
        let actual = self.scene.node(event.target_node_id).ok_or(DENIED)?;
        if owner != SHELL
            || self.dashboard.section != Section::Apps
            || event.event_type != "click"
            || event.phase != cavetto_scene_mutation::contract::EventPhase::Target
            || event.origin_node_id.is_some()
            || self.scene.find_by_public_id(&button) != Some(event.target_node_id)
            || actual.attrs.get("disabled").and_then(Value::as_bool) == Some(true)
            || actual.attrs.get("id").and_then(Value::as_str) != Some(button.as_str())
        {
            return Err(DENIED.into());
        }
        Ok(Some(request))
    }

    pub(super) fn open_section(&mut self, section: Section) -> Result<(), String> {
        if section == Section::Home {
            return self.open_app(HOME);
        }
        self.stop_playback()?;
        if self.picker.is_some() {
            self.cancel();
        }
        self.dashboard.section = section;
        if section == Section::Activity {
            self.restore_activity_row();
        }
        Ok(())
    }

    pub(super) fn open_app(&mut self, next: usize) -> Result<(), String> {
        if !self
            .apps
            .get(&next)
            .is_some_and(|app| app.subject.is_live())
        {
            self.status = format!("{} is unavailable", APPS[next]);
            // A previously selected release without the Apps section must
            // keep its current provider mounted and usable.
            return if self.scene.find_by_public_id("nav-apps").is_some() {
                self.open_section(Section::Apps)
            } else {
                Ok(())
            };
        }
        if next != VIDEO {
            self.stop_playback()?;
        }
        if self.picker.is_some() {
            self.cancel();
        }
        if next != HOME && next != SHELL {
            let recent = &mut self.dashboard.recent;
            recent.retain(|&(index, _)| index != next);
            recent.insert(0, (next, self.apps[&next].target));
            recent.truncate(3);
        }
        self.active = next;
        self.dashboard.reset_navigation();
        Ok(())
    }

    pub(super) fn open_launcher(&mut self, app: &str) -> Result<(), String> {
        if self.active != HOME || self.dashboard.section != Section::Home {
            return Err(DENIED.into());
        }
        let index = SELECTED
            .iter()
            .position(|&name| name == app)
            .filter(|&role| role != SHELL && role != HOME)
            .ok_or(DENIED)?;
        self.open_app(index)
    }

    pub(super) fn set_appearance(
        &mut self,
        runtime: &mut Runtime,
        theme: Theme,
    ) -> Result<(), String> {
        if self.dashboard.section != Section::Settings {
            return Err(DENIED.into());
        }
        let prefs = Preferences { theme };
        // Refuse to overwrite a damaged or externally changed preference.
        let current = read_preferences(&self.core);
        if !current.is_ok_and(|current| current.theme == self.dashboard.theme())
            || storage::write_private(
                &preference_path(&self.core),
                &serde_json::to_vec(&prefs).map_err(|e| e.to_string())?,
            )
            .is_err()
        {
            self.dashboard.prefs_error = true;
            self.status = "Appearance could not be saved. Check the profile directory.".into();
            return Ok(());
        }
        self.dashboard.prefs = prefs;
        self.dashboard.prefs_error = false;
        self.status = "Appearance saved".into();
        self.refresh_reader_appearance(runtime)
    }

    pub(super) fn set_locale(
        &mut self,
        runtime: &mut Runtime,
        locale: Locale,
    ) -> Result<(), String> {
        if self.dashboard.section != Section::Settings {
            return Err(DENIED.into());
        }
        self.dashboard.locale = locale;
        self.refresh_reader_appearance(runtime)
    }

    pub(super) fn set_control_port(&mut self, port: u16) -> Result<(), String> {
        if self.dashboard.section != Section::Settings {
            return Err(DENIED.into());
        }
        if port < 1024 {
            self.status = "Control port must be between 1024 and 65535".into();
            return Ok(());
        }
        if storage::write_private(&control_port_path(&self.core), format!("{port}").as_bytes()).is_err() {
            self.status = "Control port could not be saved. Check the profile directory.".into();
            return Ok(());
        }
        self.dashboard.control_port = port;
        self.status = "Control port saved. Restart the app to apply.".into();
        Ok(())
    }

    pub(super) fn refresh_reader_appearance(
        &mut self,
        runtime: &mut Runtime,
    ) -> Result<(), String> {
        self.publish_reader(runtime, None)
    }

    pub(super) fn publish_reader(
        &mut self,
        runtime: &mut Runtime,
        open_article: Option<&str>,
    ) -> Result<(), String> {
        let blocked = !self.provider_allowed(super::provider_access::Link::Collect);
        let reader = &self.apps[&READER];
        let progress = super::Position::load(&self.core.data_dir(&reader.subject)?, &self.articles, self.feed.session_only());
        let mut state = super::reading::reader_state(&self.articles, progress);
        state["value"]["theme"] = json!(self.dashboard.theme());
        state["value"]["locale"] = json!(self.dashboard.locale().as_str());
        state["value"]["collectBlocked"] = json!(blocked || self.projections.board_denied);
        state["value"]["boardStorageDenied"] = json!(self.projections.board_denied);
        state["value"]["feed"] = self.feed_state();
        if let Some(id) = open_article {
            state["value"]["openArticle"] = json!(id);
        }
        runtime.message(reader.target, &state).map(|_| ())
    }

    pub(super) fn workspace_state(&mut self, runtime: &Runtime) -> Value {
        let active = self.dashboard.section == Section::Home;
        let companion = self.companion();
        let apps: Vec<_> = self.apps.iter().map(|(&index, app)| {
            // Core's bundled role version describes the inter-provider
            // contract. Show the running VM's release, including after a
            // signed upgrade, rather than that independent protocol number.
            let source = runtime.subject(app.target).ok();
            let release = source.filter(|s| s.app().ends_with(":release"));
            json!({
                "name": if index == SHELL { app.subject.app() } else { SELECTED[index] },
                "version": release.map_or(0, |s| s.version()),
                "bundled": release.is_some_and(|s| s.version() == 0),
                "generation": source.map(|s| s.generation().chars().take(8).collect::<String>()),
                "running": app.subject.is_live() && source.is_some(),
                "visible": index == SHELL || (active && (index == self.active || companion == Some(index))),
            })
        }).collect();
        let activity = self.dashboard.section == Section::Activity;
        // Only the primary dashboard and Activity display save summaries.
        // Keep the current receipt exclusive to Activity and Files.
        let tasks = if activity || self.primary_home() {
            self.core
                .tasks()
                .history(&self.apps[&FILES].subject)
                .ok()
                .map(|history| {
                    let watch = &self.dashboard.activity;
                    if activity && watch.pending && history.iter().any(|task| {
                        task.is_terminal() && task.id.as_str().get(..8) == watch.selected.as_deref()
                    }) {
                        self.restore_activity_row();
                    }
                    history
                        .iter()
                        .take(if activity { 50 } else { 3 })
                        .map(task_summary)
                        .collect::<Vec<_>>()
                })
        } else {
            Some(Vec::new())
        };
        let latest = self
            .receipt
            .as_ref()
            .filter(|_| activity)
            .map(result_summary);
        let blocked_connection = self.blocked_connection();
        let access = self.apps_visible().then(|| self.provider_state());
        let context = &self.dashboard.context;
        let mut filtered;
        let installed = if !self.apps_visible() {
            &[][..]
        } else if !self.installed_access_visible()
            && context.installed.iter().any(|entry| entry.access.is_some())
        {
            filtered = context.installed.clone();
            for entry in &mut filtered {
                entry.access = None;
            }
            &filtered[..]
        } else {
            context.installed.as_slice()
        };
        json!({
            "section": self.dashboard.section,
            "platform": if context.platform.is_empty() { std::env::consts::OS } else { &context.platform },
            "managerAvailable": context.manager_available,
            "packageImports": context.package_imports,
            "packageReview": context.package_review,
            "sourceReleases": context.source_releases,
            "managerOpen": self.apps_visible() && context.manager_open,
            "catalogLoading": self.apps_visible() && context.catalog_loading,
            "catalogIncomplete": self.apps_visible() && context.catalog_incomplete,
            "controlAvailable": context.control_available,
            "installed": installed,
            "access": access,
            "blockedConnection": blocked_connection,
            "revision": self.scene.revision().saturating_add(1),
            "apps": apps,
            "tasks": tasks,
            "activityWatch": activity.then_some(&self.dashboard.activity),
            "latestSave": latest,
            "theme": self.dashboard.theme(),
            "locale": self.dashboard.locale().as_str(),
            "controlPort": self.dashboard.control_port(),
            "prefsError": self.dashboard.prefs_error,
            "engine": runtime.engine_version(),
        })
    }

    pub(super) fn primary_home(&self) -> bool {
        let current_shell = self
            .core
            .presentation_state()
            .scene(self.apps[&SHELL].mount);
        self.active == HOME
            && self.dashboard.section == Section::Home
            && current_shell.is_ok_and(|scene| scene.find_by_public_id("nav-apps").is_some())
    }

    pub(super) fn home_state(&self) -> Value {
        let mut value = self.home.payload();
        let primary = self.primary_home();
        value["primary"] = json!(primary);
        if primary {
            let recent = self.dashboard.recent.iter().filter_map(|&(index, target)| {
                let app = self.apps.get(&index)?;
                (app.target == target && app.subject.is_live()).then(|| SELECTED[index])
            });
            value["recent"] = json!(recent.collect::<Vec<_>>());
            value["skin"] = json!(self.skin().as_str());
        }
        value
    }
}
