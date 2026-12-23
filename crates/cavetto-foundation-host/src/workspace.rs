//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
//! Shell projection and one-shot requests. Package handles, storage paths, task
//! receipts and installation authority remain in their owning host or provider.
use super::{
    storage, Action, Core, HostEvent, Receipt, Runtime, Status, Subject, Target, Workspace, APPS,
    FILES, HOME, READER, SELECTED, SHELL, VIDEO,
};
use cavetto_core::app::{validate_declarations, validate_release};
use cavetto_core::execution::{
    HttpReadReview, HttpResponseData, PendingConfirmedHttpRead, PendingRegisteredHttpRead,
    RegisteredHttpResource,
};
use cavetto_core::{
    exchange::{Lease, Operation},
    tasks::{
        ConsumerAuthority, SaveError, Snapshot, TaskConsumer, TaskCursor, TaskDelivery, TaskId, Tasks,
    },
};
use cavetto_spidermonkey::MessagePort;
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
    /// Embedded Android Foundation can review its article links with verified native input.
    pub android_connections_available: bool,
    /// The bundled iOS workspace can review its built-in article links.
    pub ios_connections_available: bool,
    /// Preflight for offering an optional role update. Grants no authority.
    pub file_picker_available: bool,
    pub installed: Vec<InstalledSummary>,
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
        Ok(())
    }
}

/// A request from a matching click, never an authorization to execute a package.
/// The receiver must check the current catalog and publisher again before launch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DesktopRequest {
    ManageApps,
    /// Read one verified declaration. The receiver must recheck the release.
    ReviewInstalledAccess {
        id: String,
        capability: String,
    },
    Launch {
        id: String,
    },
    ProviderAccess(super::ProviderAccessRequest),
    Reader(super::FeedRequest),
    Books(super::BooksUpdateRequest),
    #[cfg(target_os = "android")]
    AndroidImagesCamera(super::AndroidImagesCameraUpdateRequest),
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

#[derive(Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
struct Preferences {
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

    pub(super) fn android_connections(&self) -> bool {
        self.context.platform == "android" && self.context.android_connections_available
    }

    pub(super) fn ios_connections(&self) -> bool {
        self.context.platform == "ios" && self.context.ios_connections_available
    }

    pub(super) fn provider_management(&self) -> bool {
        self.context.provider_access_available
    }

    pub(super) fn load(core: &Core) -> Self {
        match read_preferences(core) {
            Ok(prefs) => Self {
                prefs,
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

pub(super) enum RegisteredSaveSelection {
    Rejected,
    Unverified(TaskId),
    Verified {
        task: TaskId,
        destination: Option<storage::Folder>,
    },
}

impl RegisteredSaveSelection {
    fn task(&self) -> Option<&TaskId> {
        match self {
            Self::Rejected => None,
            Self::Unverified(task) | Self::Verified { task, .. } => Some(task),
        }
    }
}

/// One pending save bound to the host's registered launch and original task.
/// Keep this in the trusted host while the private process check is in flight.
pub struct RegisteredSave<Launch> {
    launch: Launch,
    task: TaskId,
    offer: Lease,
    approval: [u8; 32],
    consumer: RegisteredSaveConsumer,
    choice_delivery: Option<RegisteredSaveChoiceDelivery>,
}

enum RegisteredSaveChoiceDelivery {
    Opening(Target),
    Offered(Target),
    Confirmed(Target),
}

enum RegisteredSaveConsumer {
    Legacy,
    AwaitingInitial,
    Initial(TaskDelivery),
}

impl<Launch> std::fmt::Debug for RegisteredSave<Launch> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("RegisteredSave").finish_non_exhaustive()
    }
}

impl<Launch> RegisteredSave<Launch> {
    /// The original task for the trusted launch challenge and its reply.
    pub fn task_id(&self) -> &TaskId {
        &self.task
    }
}

impl Workspace {
    /// Reserve and bind the current offer to an already registered native launch.
    /// Call on the trusted host turn that receives the offer. The verifier
    /// must authenticate both workspace-resolved subjects in its live registry.
    /// Neither accepting the request nor delivering its bytes happens here.
    ///
    /// # Errors
    /// Denies absent or already-managed offers, missing current approval,
    /// a failed launch check, or an unsuccessful reservation. A denied managed
    /// offer cannot be used for an ordinary save.
    pub fn reserve_registered_save<Launch>(
        &mut self,
        launch: Launch,
        verify_registered: impl FnOnce(&Launch, &Subject, &Subject) -> std::io::Result<()>,
    ) -> Result<RegisteredSave<Launch>, String> {
        let picker = self.picker.as_mut().ok_or("No pending save offer")?;
        if picker.registered.is_some() {
            return Err("Save offer already uses the registered route".into());
        }
        let offer = picker.lease.clone();
        // Claim the managed route before checking the launch. A denial must not
        // leave the same picker eligible for ordinary acceptance.
        picker.registered = Some(RegisteredSaveSelection::Rejected);
        let caller = self.collect_provider()?;
        let provider = self.mounted_save_recipient(&caller)?;
        let approval = self
            .read_pending_verified_save_approval(&caller, &provider, |owner, receiver| {
                verify_registered(&launch, owner, receiver)
            })
            .ok_or("Registered save launch or approval is unavailable")?;
        let epoch = self
            .core
            .exchange()
            .save_epoch(&caller, &provider)
            .ok_or("Save access expired or denied")?;
        let verify_epoch = |owner: &Subject, receiver: &Subject| {
            (owner == &caller && receiver == &provider).then_some(epoch)
        };
        let task = match self
            .core
            .tasks()
            .reserve_admission(&caller, &provider, &verify_epoch)
        {
            Ok(task) => task,
            Err(error) => {
                // A directory sync can fail after publication of the reservation.
                // Retire this offer so a retry cannot reserve a second ID for it.
                self.cancel();
                return Err(error);
            }
        };
        let picker = self.picker.as_mut().ok_or("No pending save offer")?;
        picker.registered = Some(RegisteredSaveSelection::Verified {
            task: task.clone(),
            destination: None,
        });
        Ok(RegisteredSave {
            launch,
            task,
            offer,
            approval,
            consumer: RegisteredSaveConsumer::AwaitingInitial,
            choice_delivery: None,
        })
    }

    /// Release an unaccepted reservation when the trusted host abandons its
    /// launch challenge. Close the picker only if it still holds this offer.
    ///
    /// # Errors
    /// Denies a binding superseded for the same task, an absent reservation,
    /// a different caller installation, or storage failure.
    /// An admitted task must use its own explicit Stop path.
    pub fn abandon_registered_save<Launch>(
        &mut self,
        binding: &RegisteredSave<Launch>,
    ) -> Result<(), String> {
        let close_picker = if let Some(picker) = self.picker.as_ref() {
            let same_offer = picker.lease == binding.offer;
            let same_task = picker
                .registered
                .as_ref()
                .and_then(RegisteredSaveSelection::task)
                == Some(binding.task_id());
            if same_offer != same_task {
                return Err("Registered save request changed".into());
            }
            same_offer
        } else {
            false
        };
        let caller = self.collect_provider()?;
        self.core
            .tasks()
            .discard_admission(binding.task_id(), &caller)?;
        if close_picker {
            self.cancel();
        }
        Ok(())
    }

    /// Bind the current Save offer to an already registered native launch and
    /// the original, still-unaccepted task. The trusted host verifies both
    /// exact subjects against its live launch registry.
    ///
    /// Once a host starts a registered save, its offer can only use that route.
    /// This operation neither accepts the task nor consumes the pending offer.
    pub fn bind_registered_save<Launch>(
        &mut self,
        launch: Launch,
        task: &TaskId,
        verify_registered: impl FnOnce(&Launch, &Subject, &Subject) -> std::io::Result<()>,
    ) -> Option<RegisteredSave<Launch>> {
        let picker = self.picker.as_mut()?;
        let offer = picker.lease.clone();
        let selection = picker
            .registered
            .get_or_insert_with(|| RegisteredSaveSelection::Unverified(task.clone()));
        if !matches!(selection, RegisteredSaveSelection::Unverified(bound) if bound == task) {
            return None;
        }
        let approval = self.pending_save_task_approval(task, |caller, provider| {
            verify_registered(&launch, caller, provider)
        })?;
        self.picker.as_mut()?.registered = Some(RegisteredSaveSelection::Verified {
            task: task.clone(),
            destination: None,
        });
        Some(RegisteredSave {
            launch,
            task: task.clone(),
            offer,
            approval,
            consumer: RegisteredSaveConsumer::Legacy,
            choice_delivery: None,
        })
    }

    /// Recheck the same offer, original task, and explicit approval through
    /// the current live registry. Use this in both native challenge callbacks.
    /// After the verified reply, recheck and consume the offer on the same
    /// workspace turn as admission, serialized with revocation.
    pub fn read_registered_save_approval<Launch>(
        &mut self,
        binding: &RegisteredSave<Launch>,
        task: &TaskId,
        verify_registered: impl FnOnce(&Launch, &Subject, &Subject) -> std::io::Result<()>,
    ) -> Option<[u8; 32]> {
        let picker = self.picker.as_ref()?;
        if task != &binding.task
            || picker.lease != binding.offer
            || !matches!(
                picker.registered.as_ref(),
                Some(RegisteredSaveSelection::Verified { task: bound, .. }) if bound == task
            )
        {
            return None;
        }
        self.pending_save_task_approval(task, |caller, provider| {
            verify_registered(&binding.launch, caller, provider)
        })
        .filter(|approval| approval == &binding.approval)
    }

    pub(super) fn check_registered_save_gesture(
        &self,
        owner: usize,
        event: &HostEvent,
        action: &Action,
    ) -> Result<(), String> {
        let button = match action {
            Action::Documents => "save-documents",
            Action::Archive => "save-archive",
            _ => return Ok(()),
        };
        if owner == FILES
            && self.picker.as_ref().is_some_and(|picker| picker.registered.is_some())
            && (event.event_type != "click"
                || event.phase != cavetto_scene_mutation::contract::EventPhase::Target
                || event.origin_node_id.is_some()
                || !self.scene.matches_surface_control(
                    event.target_node_id, button, event.scene_revision,
                )
                || !self.scene.node(event.target_node_id).is_some_and(|node| {
                    node.name == "button"
                        && node.attrs.get("disabled").and_then(Value::as_bool) != Some(true)
                }))
        {
            return Err(DENIED.into());
        }
        Ok(())
    }

    pub(super) fn select_registered_save_destination(
        &mut self,
        folder: storage::Folder,
    ) -> Result<bool, String> {
        let Some(selection) = self.picker.as_mut().and_then(|picker| picker.registered.as_mut()) else {
            return Ok(false);
        };
        let RegisteredSaveSelection::Verified { destination, .. } = selection else {
            return Err("Registered save requires verified signed launches".into());
        };
        if destination.is_some() {
            return Err("Registered save destination already selected".into());
        }
        *destination = Some(folder);
        self.status = "Waiting for save verification…".into();
        Ok(true)
    }

    /// Whether this original task has a destination selected in Files. The
    /// native host can defer its one-use reply until there is a real choice.
    pub fn registered_save_destination_selected(&self, task: &TaskId) -> bool {
        self.registered_save_destination(task).is_some()
    }

    fn registered_save_destination(&self, task: &TaskId) -> Option<storage::Folder> {
        match self.picker.as_ref()?.registered.as_ref()? {
            RegisteredSaveSelection::Verified {
                task: bound,
                destination,
            } if bound == task => *destination,
            _ => None,
        }
    }

    /// Obtain the initial delivery for this offer's exact Files consumer.
    /// Keep the binding while obtaining the live consumer's acknowledgement.
    /// Repeated preparation returns the same delivery and never writes it.
    ///
    /// # Errors
    /// Rejects legacy bindings, changed approvals, retired launches or an
    /// invalid reservation.
    pub fn prepare_registered_save_consumer_initial<'a, Launch>(
        &mut self,
        binding: &'a mut RegisteredSave<Launch>,
        verify_registered: impl FnOnce(&Launch, &Subject, &Subject) -> std::io::Result<()>,
    ) -> Result<&'a TaskDelivery, String> {
        self.read_registered_save_approval(binding, binding.task_id(), verify_registered)
            .ok_or("Registered save request or approval changed")?;
        let task = &binding.task;
        match &mut binding.consumer {
            RegisteredSaveConsumer::Legacy => {
                return Err("Save does not use a consumer subscription".into());
            }
            RegisteredSaveConsumer::AwaitingInitial => {
                let delivery = self.with_registered_save_consumer(|tasks, consumer| {
                    tasks.prepare_consumer_initial(consumer, task)
                })?;
                binding.consumer = RegisteredSaveConsumer::Initial(delivery);
            }
            RegisteredSaveConsumer::Initial(_) => {}
        }
        match &binding.consumer {
            RegisteredSaveConsumer::Initial(delivery) => Ok(delivery),
            _ => Err("Registered save initial delivery unavailable".into()),
        }
    }

    /// Open a host message turn for the selected, signed Files consumer.
    /// The callback receives the initial delivery held by the original binding.
    /// Obtaining or sending the delivery does not acknowledge it or write it.
    ///
    /// # Errors
    /// Rejects a missing choice, an unsigned or replaced Files mount, or a
    /// changed offer, launch or approval. A provider or transport error leaves
    /// the subscription available for the same authorized offer.
    pub fn with_registered_save_consumer_initial<Launch, T>(
        &mut self,
        runtime: &mut Runtime,
        binding: &mut RegisteredSave<Launch>,
        verify_registered: impl FnOnce(&Launch, &Subject, &Subject) -> std::io::Result<()>,
        deliver: impl FnOnce(&TaskId, &TaskDelivery, &mut MessagePort<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let task = binding.task_id().clone();
        self.registered_save_destination(&task)
            .ok_or("Registered save requires a verified Files destination")?;
        let target = self.signed_save_consumer_target(runtime)?;
        let delivery = self.prepare_registered_save_consumer_initial(binding, verify_registered)?;
        let [mut port] = runtime.message_ports([target])?;
        deliver(&task, delivery, &mut port)
    }

    /// Give the signed Files mount the original binding before choosing a
    /// destination, then verify its explicit reply after the native choice.
    /// The callback receives no destination on the offer turn and the
    /// workspace-selected folder on confirmation. Return success only for a
    /// matching explicit Files reply to that turn.
    ///
    /// # Errors
    /// Rejects an unexpected turn, a missing or changed signed mount, a stale
    /// offer or approval, or a failed reply. No checkpoint is written here.
    pub fn with_registered_save_consumer_choice<Launch>(
        &mut self,
        runtime: &mut Runtime,
        binding: &mut RegisteredSave<Launch>,
        verify_registered: impl FnOnce(&Launch, &Subject, &Subject) -> std::io::Result<()>,
        exchange: impl FnOnce(
            &TaskId,
            &TaskDelivery,
            Option<&'static str>,
            &mut MessagePort<'_>,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        let task = binding.task_id().clone();
        let destination = self.registered_save_destination(&task);
        let expected_target = match (&binding.choice_delivery, destination) {
            (None, None) => None,
            (Some(RegisteredSaveChoiceDelivery::Opening(target)), None)
            | (Some(RegisteredSaveChoiceDelivery::Offered(target)), Some(_)) => Some(*target),
            _ => return Err("Unexpected registered save consumer choice turn".into()),
        };
        let target = self.signed_save_consumer_target(runtime)?;
        if expected_target.is_some_and(|expected| expected != target) {
            return Err("Registered save Files mount changed".into());
        }

        let delivery = self.prepare_registered_save_consumer_initial(binding, verify_registered)?;
        let reply = runtime.message_ports([target]).and_then(|[mut port]| {
            exchange(
                &task,
                delivery,
                destination.map(storage::Folder::name),
                &mut port,
            )
        });
        // A transport error may follow delivery. Keep the same subscription and
        // target for retry, and require an explicit offer reply before choosing.
        binding.choice_delivery = Some(match (destination.is_some(), reply.is_ok()) {
            (false, false) => RegisteredSaveChoiceDelivery::Opening(target),
            (false, true) | (true, false) => RegisteredSaveChoiceDelivery::Offered(target),
            (true, true) => RegisteredSaveChoiceDelivery::Confirmed(target),
        });
        reply
    }

    fn signed_save_consumer_target(&self, runtime: &Runtime) -> Result<Target, String> {
        let caller = self.collect_provider()?;
        let provider = self.mounted_save_recipient(&caller)?;
        let files = self.apps.get(&FILES).ok_or(DENIED)?;
        let surface = self
            .signed_save
            .as_ref()
            .ok_or("Registered save requires a signed Files mount")?
            .resolve(&self.core, runtime, &provider)?;
        if files.subject != *surface.subject
            || files.target != surface.target
            || files.mount != surface.mount
        {
            return Err(DENIED.into());
        }
        Ok(surface.target)
    }

    /// Complete the selected offer after the live Files consumer confirms
    /// the exact initial delivery and Core commits that acknowledgement.
    /// The host must verify a real consumer acknowledgement in this callback.
    ///
    /// # Errors
    /// Rejects an absent delivery or Files choice, changed request or approval,
    /// a failed consumer acknowledgement or checkpoint write. Once execution
    /// consumes the offer, errors refer to reconciliation of this original ID.
    pub fn finish_registered_save_with_consumer_ack<Launch>(
        &mut self,
        binding: &RegisteredSave<Launch>,
        verify_registered: impl Fn(&Launch, &Subject, &Subject) -> std::io::Result<()>,
        acknowledge: impl FnOnce(&Launch, &Subject, &TaskDelivery) -> std::io::Result<()>,
    ) -> Result<super::RegisteredSaveActivity, String> {
        let RegisteredSaveConsumer::Initial(delivery) = &binding.consumer else {
            return Err("Registered save initial delivery unavailable".into());
        };
        let task = binding.task_id();
        self.read_registered_save_approval(binding, task, &verify_registered)
            .ok_or("Registered save request or approval changed")?;
        let folder = self
            .registered_save_destination(task)
            .ok_or("Registered save requires a verified Files destination")?;
        match binding.choice_delivery {
            None => {}
            Some(RegisteredSaveChoiceDelivery::Confirmed(target))
                if self.apps.get(&FILES).is_some_and(|files| files.target == target) => {}
            _ => {
                return Err("Registered save requires confirmation from the selected Files mount".into());
            }
        }
        let cursor = self.with_registered_save_consumer(|tasks, consumer| {
            let ConsumerAuthority::Live(verify) = consumer.authority else {
                return Err("Registered save requires a live consumer".into());
            };
            let cursor = tasks.admission_cursor(
                consumer.requester, task, consumer.caller, consumer.provider, verify,
            )?;
            acknowledge(&binding.launch, consumer.requester, delivery)
                .map_err(|error| error.to_string())?;
            tasks.commit_consumer_checkpoint(consumer, task, delivery.subscription(), delivery)?;
            Ok(cursor)
        })?;
        self.execute_registered_save(binding, task, folder.name(), &cursor, verify_registered)
    }

    fn with_registered_save_consumer<T>(
        &mut self,
        action: impl FnOnce(&mut Tasks, &TaskConsumer<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let caller = self.collect_provider()?;
        let provider = self.mounted_save_recipient(&caller)?;
        let exchange = self.core.exchange();
        let epoch = exchange
            .save_epoch(&caller, &provider)
            .filter(|_| exchange.has_grant(&caller, &provider, Operation::Save, 1))
            .ok_or("Save access expired or denied")?;
        let verify = |owner: &Subject, receiver: &Subject| {
            (owner == &caller && receiver == &provider).then_some(epoch)
        };
        let consumer = TaskConsumer {
            requester: &provider,
            caller: &caller,
            provider: &provider,
            authority: ConsumerAuthority::Live(&verify),
        };
        action(self.core.tasks(), &consumer)
    }

    /// Execute a verified native reply for the legacy pre-reserved path.
    /// Return the original activity to the host, which retains it and polls
    /// the result with the consumer's durable cursor.
    ///
    /// # Errors
    /// Rejects a stale task, offer, approval, cursor or absent Files choice.
    pub fn finish_registered_save<Launch>(
        &mut self,
        binding: &RegisteredSave<Launch>,
        task: &TaskId,
        committed_cursor: &TaskCursor,
        verify_registered: impl FnOnce(&Launch, &Subject, &Subject) -> std::io::Result<()>,
    ) -> Result<super::RegisteredSaveActivity, String> {
        if !matches!(binding.consumer, RegisteredSaveConsumer::Legacy) {
            return Err("Registered save requires a committed consumer acknowledgement".into());
        }
        let picker = self.picker.as_ref().ok_or("Registered save request changed")?;
        if task != &binding.task || picker.lease != binding.offer {
            return Err("Registered save request changed".into());
        }
        let folder = self
            .registered_save_destination(task)
            .ok_or("Registered save requires a verified Files destination")?;
        self.execute_registered_save(
            binding,
            task,
            folder.name(),
            committed_cursor,
            verify_registered,
        )
    }

    pub(super) fn track_queued_save(
        &mut self,
        provider: &Subject,
        source: super::provider_access::Link,
        queued: (TaskId, String),
    ) -> Result<(), String> {
        let snapshot = self.core.tasks().snapshot(provider, &queued.0)?;
        self.active_task = Some(queued);
        self.active_source = Some(source);
        self.status = "Saving…".into();
        self.last_task_rev = snapshot.revision;
        self.snapshot = Some(super::task_to_json(&snapshot));
        Ok(())
    }

    fn pending_save_task_approval(
        &mut self,
        task: &TaskId,
        verify_live: impl FnOnce(&Subject, &Subject) -> std::io::Result<()>,
    ) -> Option<[u8; 32]> {
        let caller = self.collect_provider().ok()?;
        let provider = self.mounted_save_recipient(&caller).ok()?;
        let exchange = self.core.exchange();
        if !exchange.has_grant(&caller, &provider, Operation::Save, 1) {
            return None;
        }
        let epoch = exchange.save_epoch(&caller, &provider)?;
        let verify_epoch = |owner: &Subject, receiver: &Subject| {
            (owner == &caller && receiver == &provider).then_some(epoch)
        };
        self.core
            .tasks()
            .admission_cursor(&caller, task, &caller, &provider, &verify_epoch)
            .ok()?;
        self.read_pending_verified_save_approval(&caller, &provider, verify_live)
    }

    fn mounted_resource_owner(&self, target: Target) -> Result<&Subject, String> {
        self.apps
            .values()
            .find(|app| app.target == target && app.subject.is_live())
            .map(|app| &app.subject)
            .ok_or_else(|| DENIED.into())
    }

    /// Resolve the current Core owner and Runtime recipient for native
    /// resource actions on a saved mount target.
    ///
    /// The native receiver owns confirmation and read IDs and decides when a
    /// trusted follow-up may run. This lookup creates no grant or read.
    ///
    /// # Errors
    /// Rejects a stale or retired mount or recipient.
    pub fn with_mounted_http_resource_context<T>(
        &self,
        runtime: &Runtime,
        target: Target,
        receive: impl FnOnce(&Core, &Subject, &Subject) -> Result<T, String>,
    ) -> Result<T, String> {
        let owner = self.mounted_resource_owner(target)?;
        let recipient = runtime.subject(target)?;
        receive(&self.core, owner, recipient)
    }

    /// Hand the original registration to the native review receiver after the
    /// caller checks OS input provenance. Returns `None` for local Reader
    /// requests, which still use [Self::apply_feed_request].
    ///
    /// # Errors
    /// Rejects a changed scene, inactive Reader, retired mount, replaced
    /// registration, or an error from the native receiver.
    pub fn with_feed_resource_review<T>(
        &self,
        runtime: &Runtime,
        request: &super::FeedRequest,
        receive: impl FnOnce(Target, &Core, &Subject, &Subject, &RegisteredHttpResource) -> Result<T, String>,
    ) -> Result<Option<T>, String> {
        let Some((target, caller, revision, source_id)) = request.http_review() else {
            return Ok(None);
        };
        if revision != self.scene.revision() || !self.reader_active() || self.feed.session_only() {
            return Err(DENIED.into());
        }
        self.with_mounted_http_resource_context(runtime, target, |core, owner, recipient| {
            if caller != owner {
                return Err(DENIED.into());
            }
            let registered = core
                .registered_http_resource(owner, source_id.parse().map_err(|_| DENIED)?)
                .map_err(|_| DENIED)?;
            receive(target, core, owner, recipient, registered)
        })
        .map(Some)
    }

    /// Replace resource candidates for a live, mounted installation. The native
    /// caller supplies verified keys and exact URLs from its current directory.
    ///
    /// # Errors
    /// Rejects a stale target, an installation without v1, or invalid input.
    pub fn replace_mounted_http_resource_registrations(
        &mut self,
        runtime: &Runtime,
        target: Target,
        resources: &[(&str, &str)],
    ) -> Result<Vec<RegisteredHttpResource>, String> {
        runtime.subject(target)?;
        let owner = self.mounted_resource_owner(target)?.clone();
        self.core
            .replace_http_resource_registrations(&owner, resources)
            .map_err(|error| error.to_string())
    }

    /// Resolve the opaque ID as the current mounted installation, before
    /// sending a candidate to trusted native approval.
    ///
    /// # Errors
    /// Rejects a stale target, unknown ID or undeclared installation.
    pub fn mounted_http_resource(
        &self,
        runtime: &Runtime,
        target: Target,
        source_id: &str,
    ) -> Result<&RegisteredHttpResource, String> {
        runtime.subject(target)?;
        let owner = self.mounted_resource_owner(target)?;
        self.core
            .registered_http_resource(owner, source_id.parse().map_err(|_| DENIED)?)
            .map_err(|error| error.to_string())
    }

    /// Prepare the current installation and exact resource for a native
    /// confirmation of one read. Only the trusted native review receiver
    /// should call this after accepting the mounted review request.
    ///
    /// Core uses the mounted installation's Gateway and its existing
    /// HostLocked decision. The application VM, registration and input event
    /// cannot supply that decision. Keep the registration ID with the review
    /// and resolve it again before accepting approval.
    ///
    /// # Errors
    /// Rejects stale or unregistered mounts and missing or mismatched upstream grants.
    pub fn review_mounted_http_resource(
        &self,
        runtime: &Runtime,
        target: Target,
        source_id: &str,
    ) -> Result<(Subject, RegisteredHttpResource, HttpReadReview), String> {
        runtime.subject(target)?;
        let owner = self.mounted_resource_owner(target)?;
        let resource = self
            .core
            .registered_http_resource(owner, source_id.parse().map_err(|_| DENIED)?)
            .map_err(|error| error.to_string())?;
        let review = self
            .core
            .review_http_read(owner, resource.exact_url())
            .map_err(|error| error.to_string())?;
        Ok((owner.clone(), resource.clone(), review))
    }

    /// Accept an already dispatched read from native approval and retain its
    /// original registration and recipient VM for a later host turn.
    ///
    /// # Errors
    /// Rejects a stale VM, a changed registration or a pending read for another owner.
    pub fn bind_mounted_http_read(
        &self,
        runtime: &Runtime,
        target: Target,
        source_id: &str,
        pending: PendingConfirmedHttpRead,
    ) -> Result<PendingRegisteredHttpRead, String> {
        let receiver = runtime.subject(target)?;
        let owner = self.mounted_resource_owner(target)?;
        let registration_id = source_id.parse().map_err(|_| DENIED)?;
        self.core
            .bind_registered_http_read(owner, receiver, registration_id, pending)
            .map_err(|error| error.to_string())
    }

    /// Return raw response data to the trusted caller on its original host turn.
    ///
    /// # Errors
    /// Rejects a stale VM, a changed registration, and retired approval.
    pub fn try_take_mounted_http_read(
        &self,
        runtime: &Runtime,
        target: Target,
        pending: &mut PendingRegisteredHttpRead,
    ) -> Result<Option<HttpResponseData>, String> {
        let receiver = runtime.subject(target)?;
        let owner = self.mounted_resource_owner(target)?;
        self.core
            .try_take_registered_http_read(owner, receiver, pending)
            .map_err(|error| error.to_string())
    }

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
            && previous.android_connections_available == current.android_connections_available
            && previous.ios_connections_available == current.ios_connections_available
            && previous.file_picker_available == current.file_picker_available
            && previous.platform == current.platform
        {
            return Ok(());
        }
        if !current.provider_access_available { self.books_update_review = None; }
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
        #[cfg(target_os = "android")]
        if let Some(request) = self.images_camera_update_request(owner, event, action)? {
            return Ok(Some(DesktopRequest::AndroidImagesCamera(request)));
        }
        if let Some(request) = self.books_update_request(owner, event, action)? {
            return Ok(Some(DesktopRequest::Books(request)));
        }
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

#[cfg(all(test, target_os = "linux"))]
mod resource_review_tests {
    use super::*;
    use cavetto_core::{execution::ConfirmedReadError, package::ResourceReview, storage::StorageSpaces};
    use std::time::Duration;

    #[test]
    fn mounted_review_uses_the_installed_owners_existing_host_lock() -> Result<(), String> {
        const EXACT: &str = "https://review.example.invalid/registered?one-shot=1";
        let profile = tempfile::tempdir().unwrap();
        let spaces = StorageSpaces::unified(profile.path());
        {
            let mut core = Core::open_spaces(spaces.clone())?;
            let mut manifest = crate::bundled_manifest(APPS[READER])?;
            manifest.version += 1;
            manifest.resource_review = Some(ResourceReview::V1);
            let bytes = manifest.pack(b"isolated mounted review fixture")?;
            core.import_package(&bytes, &crate::sha256_hex(&bytes))?;
        }

        let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
        let mut workspace = Workspace::start_with_spaces(
            &mut runtime,
            crate::permissions::dashboard_sources(),
            spaces,
        )?;
        let mounted = &workspace.apps[&READER];
        let target = mounted.target;
        let owner = mounted.subject.clone();
        let other = workspace.apps[&crate::BOARD].subject.clone();
        let registrations = workspace.replace_mounted_http_resource_registrations(
            &runtime,
            target,
            &[("local-candidate", EXACT)],
        )?;
        let source_id = registrations[0].id().to_string();
        let denied = ConfirmedReadError::Denied.to_string();

        assert_eq!(
            workspace.review_mounted_http_resource(&runtime, target, &source_id).unwrap_err(),
            denied
        );
        // Isolated trusted Gateway fixture. Workspace has no grant-writing path.
        let scope = |host: &str| {
            serde_json::from_value(json!({"kind":"host_locked","hosts":[host]})).unwrap()
        };
        workspace
            .core
            .gateway(&other)?
            .grant(other.generation(), "network.http", scope("review.example.invalid"))?;
        assert_eq!(
            workspace.review_mounted_http_resource(&runtime, target, &source_id).unwrap_err(),
            denied
        );
        let gateway = workspace.core.gateway(&owner)?;
        gateway.grant(owner.generation(), "network.http", scope("another.example.invalid"))?;
        assert_eq!(
            workspace.review_mounted_http_resource(&runtime, target, &source_id).unwrap_err(),
            denied
        );

        gateway.grant(owner.generation(), "network.http", scope("review.example.invalid"))?;
        let (reviewed_owner, registered, review) =
            workspace.review_mounted_http_resource(&runtime, target, &source_id)?;
        assert_eq!(reviewed_owner, owner);
        assert_ne!(&reviewed_owner, runtime.subject(target)?);
        assert_eq!(registered.id(), registrations[0].id());
        assert_eq!(registered.exact_url(), EXACT);
        assert_eq!(review.resource(), EXACT);
        drop(review);
        assert_eq!(gateway.permissions().generation_handle_count(owner.generation()), 0);
        workspace.close(&mut runtime);
        Ok(())
    }
}


#[cfg(test)]
mod registered_save_tests {
    use super::*;
    use crate::{
        permissions::{dashboard_sources, gesture},
        BOARD,
    };
    use std::{io, sync::Arc, time::Duration};

    #[test]
    #[ignore = "requires the matching Files debug bundle"]
    fn files_choice_for_registered_save_never_uses_ordinary_admission() -> Result<(), String> {
        check_files_choice_for_registered_save(&[
            "consumer-initial", "rejected-reservation", "unverified", "unsigned", "ordinary",
        ])
    }

    #[test]
    #[ignore = "requires the matching Files debug bundle"]
    fn confirmation_without_first_turn_does_not_publish_or_consume() -> Result<(), String> {
        check_files_choice_for_registered_save(&["missing-offer-turn"])
    }

    fn check_files_choice_for_registered_save(modes: &[&str]) -> Result<(), String> {
        let dist = PathBuf::from(std::env::var("CAVETTO_TEST_REGISTERED_FILES_DIST")
            .map_err(|error| error.to_string())?);
        let manifest = std::fs::read_to_string(dist.join("file-manager.debug.js.manifest.json"))
            .map_err(|error| error.to_string())?;
        let script = std::fs::read_to_string(dist.join("file-manager.debug.js"))
            .map_err(|error| error.to_string())?;

        for &mode in modes {
            let profile = tempfile::tempdir().unwrap();
            let home = profile.path().join("home");
            let mut sources = dashboard_sources();
            sources.bundles[FILES] = crate::Bundle::from_trusted_manifest(&manifest, script.clone())?;
            let mut runtime = Runtime::new(profile.path().join("vm"), Duration::from_secs(30))?;
            let mut app = Workspace::start(&mut runtime, sources, home.clone())?;
            app.set_desktop_context(
                &mut runtime,
                DesktopContext {
                    platform: "linux".into(),
                    provider_access_available: true,
                    ..DesktopContext::default()
                },
            )?;
            let caller = app.apps[&BOARD].subject.clone();
            let provider = app.apps[&FILES].subject.clone();
            let verify_pair = |owner: &Subject, receiver: &Subject| {
                if owner == &caller && receiver == &provider {
                    Ok(())
                } else {
                    Err(io::ErrorKind::PermissionDenied.into())
                }
            };
            app.open_section(Section::Apps)?;
            app.publish(&mut runtime)?;
            for change in ["revoke", "allow", "confirm"] {
                let event = gesture(
                    &app,
                    &format!("provider-save-{change}"),
                    json!({"action":"provider_access", "capability":"save", "change":change}),
                );
                app.dispatch(&mut runtime, &[event])?;
                let Some(DesktopRequest::ProviderAccess(review)) = app.take_desktop_request() else {
                    return Err("missing Save approval gesture".into());
                };
                if review.confirms_save() {
                    app.confirm_save_with_live_subjects(&mut runtime, review, verify_pair)?;
                } else {
                    app.apply_provider_access(&mut runtime, review)?;
                }
            }

            let unrelated_imports = ["browse-a.vtt", "browse-b.vtt"];
            let browse_bytes = b"WEBVTT\n\n";
            if mode == "missing-offer-turn" {
                std::fs::create_dir_all(home.join("Imports")).unwrap();
                for name in unrelated_imports {
                    std::fs::write(home.join("Imports").join(name), browse_bytes).unwrap();
                }
            }
            app.open_section(Section::Home)?;
            let article = app.articles[0].id.clone();
            app.apply(&mut runtime, READER, Action::Collect { id: article.clone() })?;
            app.apply(&mut runtime, BOARD, Action::SaveAs { id: article.clone() })?;
            app.publish(&mut runtime)?;

            if mode == "missing-offer-turn" {
                let verify_live = |_: &(), owner: &Subject, receiver: &Subject| {
                    verify_pair(owner, receiver)
                };
                let mut binding = app.reserve_registered_save((), verify_live)?;
                let task = binding.task_id().clone();
                let epoch = app.core.exchange().save_epoch(&caller, &provider).unwrap();
                let verify_epoch = |owner: &Subject, receiver: &Subject| {
                    verify_pair(owner, receiver).ok().map(|()| epoch)
                };
                let cursor = app.core.tasks().admission_cursor(
                    &provider, &task, &caller, &provider, &verify_epoch,
                )?;
                let revision = app.scene().revision();
                let click = gesture(&app, "save-archive", Value::Null);
                let error = app
                    .dispatch_with_before_publish(&mut runtime, &[click], |app, runtime| {
                        assert_eq!(
                            app.registered_save_destination(&task).map(storage::Folder::name),
                            Some("Archive"),
                        );
                        app.with_registered_save_consumer_choice(
                            runtime,
                            &mut binding,
                            verify_live,
                            |_, _, _, _| panic!("confirmation reached a port before the offer"),
                        )
                    })
                    .unwrap_err();
                assert_eq!(error, "Unexpected registered save consumer choice turn");
                assert_eq!(app.scene().revision(), revision);

                let refresh = |app: &mut Workspace, runtime: &mut Runtime| {
                    let event = gesture(app, "shell", Value::Null);
                    app.dispatch(runtime, &[event])
                };
                let browse = gesture(&app, "file-scope-archive", Value::Null);
                if let Err(error) = app.dispatch(&mut runtime, &[browse]) {
                    assert_eq!(error, "stale input snapshot");
                    assert_eq!(app.scene().revision(), revision);
                    eprintln!("Files browse rejected against the unpublished snapshot");
                    refresh(&mut app, &mut runtime)
                        .map_err(|error| format!("cannot refresh after rejected confirmation: {error}"))?;
                    let browse = gesture(&app, "file-scope-archive", Value::Null);
                    app.dispatch(&mut runtime, &[browse])
                        .map_err(|error| format!("cannot browse the refreshed Files view: {error}"))?;
                }
                assert!(app.scene().revision() > revision);
                let different_destination = gesture(&app, "save-documents", Value::Null);
                assert_eq!(
                    app.dispatch(&mut runtime, &[different_destination]).unwrap_err(),
                    "Registered save destination already selected",
                );
                assert_eq!(
                    app.registered_save_destination(&task).map(storage::Folder::name),
                    Some("Archive"),
                );
                assert!(app.receipt.is_none());
                assert!(binding.choice_delivery.is_none());
                assert!(matches!(binding.consumer, RegisteredSaveConsumer::AwaitingInitial));
                assert!(app.picker.as_ref().is_some_and(|picker| picker.lease == binding.offer));
                assert_eq!(
                    app.core.tasks().admission_cursor(
                        &provider, &task, &caller, &provider, &verify_epoch,
                    )?,
                    cursor,
                );
                assert!(!app.core.spaces().system_root.join("tasks/consumer-checkpoints").exists());
                assert!(app.active_task.is_none());
                assert!(app.core.tasks().history(&provider)?.is_empty());
                assert!(!home.join("Archive").exists());
                assert!(!home.join("Documents").exists());
                assert!(!app.core.data_dir(&provider)?.join("last-save.json").exists());
                for name in unrelated_imports {
                    assert_eq!(std::fs::read(home.join("Imports").join(name)).unwrap(), browse_bytes);
                }

                refresh(&mut app, &mut runtime)
                    .map_err(|error| format!("cannot refresh after rejected destination: {error}"))?;
                let cancel = gesture(&app, "save-cancel", Value::Null);
                app.dispatch(&mut runtime, &[cancel])
                    .map_err(|error| format!("cannot cancel the rejected choice: {error}"))?;
                assert!(matches!(app.receipt, Some(Receipt::Cancelled)));
                app.abandon_registered_save(&binding)?;
                assert!(app.core.tasks().admission_cursor(
                    &provider, &task, &caller, &provider, &verify_epoch,
                ).is_err());
                app.apply(&mut runtime, BOARD, Action::SaveAs { id: article })?;
                let retry = app.reserve_registered_save((), verify_live)?;
                assert_ne!(retry.task_id(), &task);
                assert!(!app.registered_save_destination_selected(retry.task_id()));
                assert!(app.read_registered_save_approval(&binding, &task, verify_live).is_none());
                assert!(app.read_registered_save_approval(&retry, retry.task_id(), verify_live).is_some());
                app.close(&mut runtime);
                continue;
            }

            if mode == "consumer-initial" {
                let verify_live = |_: &(), owner: &Subject, receiver: &Subject| {
                    verify_pair(owner, receiver)
                };
                let mut binding = app.reserve_registered_save((), verify_live)?;
                let task = binding.task_id().clone();
                let checkpoint_root = app.core.spaces().system_root.join("tasks/consumer-checkpoints");
                assert!(app
                    .finish_registered_save_with_consumer_ack(&binding, verify_live, |_, _, _| {
                        panic!("no delivery was prepared")
                    })
                    .is_err());
                let subscription = app
                    .prepare_registered_save_consumer_initial(&mut binding, verify_live)?
                    .subscription();
                assert_eq!(
                    app.prepare_registered_save_consumer_initial(&mut binding, verify_live)?
                        .subscription(),
                    subscription,
                );
                assert!(!checkpoint_root.exists());
                assert_eq!(
                    app.with_registered_save_consumer_choice(
                        &mut runtime,
                        &mut binding,
                        verify_live,
                        |_, _, _, _| panic!("unsigned Files received the choice binding"),
                    )
                    .err()
                    .as_deref(),
                    Some("Registered save requires a signed Files mount"),
                );

                let click = gesture(&app, "save-archive", Value::Null);
                app.dispatch(&mut runtime, &[click])?;
                assert_eq!(
                    app.with_registered_save_consumer_initial(
                        &mut runtime,
                        &mut binding,
                        verify_live,
                        |_, _, _| -> Result<(), String> {
                            panic!("unsigned Files received an initial delivery")
                        },
                    )
                    .err()
                    .as_deref(),
                    Some("Registered save requires a signed Files mount"),
                );
                assert!(!checkpoint_root.exists());
                assert_eq!(
                    app.with_registered_save_consumer_choice(
                        &mut runtime,
                        &mut binding,
                        verify_live,
                        |_, _, _, _| panic!("choice confirmation reached an unstaged offer"),
                    )
                    .err()
                    .as_deref(),
                    Some("Unexpected registered save consumer choice turn"),
                );
                let target = app.apps[&FILES].target;
                for incomplete in [
                    RegisteredSaveChoiceDelivery::Opening(target),
                    RegisteredSaveChoiceDelivery::Offered(target),
                ] {
                    binding.choice_delivery = Some(incomplete);
                    assert_eq!(
                        app.finish_registered_save_with_consumer_ack(
                            &binding,
                            verify_live,
                            |_, _, _| panic!("unconfirmed choice reached consumption"),
                        )
                        .err()
                        .as_deref(),
                        Some("Registered save requires confirmation from the selected Files mount"),
                    );
                    assert!(!checkpoint_root.exists());
                }
                binding.choice_delivery = None;
                let epoch = app.core.exchange().save_epoch(&caller, &provider).unwrap();
                let cursor = app.core.tasks().admission_cursor(
                    &provider, &task, &caller, &provider, &|owner, receiver| {
                        verify_pair(owner, receiver).ok().map(|()| epoch)
                    },
                )?;
                assert_eq!(
                    app.finish_registered_save(&binding, &task, &cursor, verify_live)
                        .err().as_deref(),
                    Some("Registered save requires a committed consumer acknowledgement"),
                );
                assert!(app
                    .finish_registered_save_with_consumer_ack(
                        &binding,
                        |_, _, _| Err(io::ErrorKind::PermissionDenied.into()),
                        |_, _, _| panic!("retired launch reached consumption"),
                    )
                    .is_err());
                assert!(app
                    .finish_registered_save_with_consumer_ack(&binding, verify_live, |_, _, _| {
                        Err(io::ErrorKind::PermissionDenied.into())
                    })
                    .is_err());
                assert!(!checkpoint_root.exists());
                assert!(app.registered_save_destination_selected(&task));

                std::fs::write(&checkpoint_root, b"not a directory").unwrap();
                let confirm = |_: &(), consumer: &Subject, delivery: &TaskDelivery| {
                    assert_eq!(consumer, &provider);
                    assert_eq!(delivery.subscription(), subscription);
                    assert!(delivery.snapshot().is_none());
                    Ok(())
                };
                assert!(app
                    .finish_registered_save_with_consumer_ack(&binding, verify_live, confirm)
                    .is_err());
                assert!(app.registered_save_destination_selected(&task));
                assert!(app.active_task.is_none());
                assert!(!home.join("Archive").exists());

                std::fs::remove_file(&checkpoint_root).unwrap();
                // This fixture has no signed launch. The old executor rejects
                // activation independently, after the real checkpoint commit.
                assert_eq!(
                    app.finish_registered_save_with_consumer_ack(&binding, verify_live, confirm)
                        .err().as_deref(),
                    Some("Recoverable save was not accepted; reconcile the original task"),
                );
                assert!(checkpoint_root.join(task.as_str())
                    .join(format!("{subscription}.initial")).is_file());
                assert!(app.active_task.is_none());
                assert!(!home.join("Archive").exists());
                app.close(&mut runtime);
                continue;
            }

            if mode == "rejected-reservation" {
                assert!(app
                    .read_pending_verified_save_approval(&caller, &provider, verify_pair)
                    .is_some());
                let mut checked_launch = false;
                assert!(app
                    .reserve_registered_save((), |_, owner, receiver| {
                        verify_pair(owner, receiver)?;
                        checked_launch = true;
                        Err(io::ErrorKind::PermissionDenied.into())
                    })
                    .is_err());
                assert!(checked_launch);
                let denied_offer = app
                    .picker
                    .as_ref()
                    .ok_or("missing denied offer")?
                    .lease
                    .clone();
                for button in ["save-archive", "save-documents"] {
                    app.publish(&mut runtime)?;
                    let click = gesture(&app, button, Value::Null);
                    assert_eq!(
                        app.dispatch(&mut runtime, &[click]).unwrap_err(),
                        "Registered save requires verified signed launches",
                    );
                    assert!(app.picker.as_ref().is_some_and(|picker| picker.lease == denied_offer));
                    assert!(app.active_task.is_none());
                }
                assert!(app.core.tasks().history(&provider)?.is_empty());
                assert!(!home.join("Archive").exists());
                assert!(!home.join("Documents").exists());

                app.publish(&mut runtime)?;
                let cancel = gesture(&app, "save-cancel", Value::Null);
                app.dispatch(&mut runtime, &[cancel])?;
                assert!(app.picker.is_none());

                app.apply(&mut runtime, BOARD, Action::SaveAs { id: article })?;
                assert!(app.picker.as_ref().is_some_and(|picker| picker.lease != denied_offer));
                app.publish(&mut runtime)?;
                let save = gesture(&app, "save-documents", Value::Null);
                app.dispatch(&mut runtime, &[save])?;
                let (task, path) = app.active_task.clone().ok_or("missing ordinary save")?;
                assert!(path.starts_with("Documents/"));
                let mut watch = app.core.tasks().watch(&provider, &task)?;
                let mut snapshot = watch.recv_timeout(Duration::from_secs(3))?;
                while !snapshot.is_terminal() {
                    snapshot = watch.recv_timeout(Duration::from_secs(3))?;
                }
                assert!(matches!(snapshot.status, Status::Succeeded(_)));
                app.poll(&mut runtime)?;
                assert!(matches!(app.receipt, Some(Receipt::Saved { .. })));
                assert!(!std::fs::read(home.join(path)).unwrap().is_empty());
                assert_eq!(app.core.tasks().history(&provider)?.len(), 1);
                app.close(&mut runtime);
                continue;
            }

            let epoch = app.core.exchange().save_epoch(&caller, &provider).unwrap();
            let verify_epoch = |owner: &Subject, receiver: &Subject| {
                verify_pair(owner, receiver).ok().map(|()| epoch)
            };
            let task = app.core.tasks().reserve_admission(&caller, &provider, &verify_epoch)?;
            let initial = app.core.tasks().admission_cursor(
                &provider, &task, &caller, &provider, &verify_epoch,
            )?;
            let wrong_cursor = app.core.tasks().admission_cursor(
                &caller, &task, &caller, &provider, &verify_epoch,
            )?;
            let verify_registered = |_: &(), owner: &Subject, receiver: &Subject| {
                if mode == "unverified" {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                // Exercise the real Core admission independently of transport.
                // This fixture deliberately has no signed launch.
                verify_pair(owner, receiver)
            };
            let binding = (mode != "ordinary")
                .then(|| app.bind_registered_save((), &task, verify_registered))
                .flatten();
            let click = gesture(&app, "save-archive", Value::Null);
            match mode {
                "unverified" => {
                    assert!(binding.is_none());
                    assert_eq!(
                        app.dispatch(&mut runtime, &[click]).unwrap_err(),
                        "Registered save requires verified signed launches",
                    );
                    assert!(!app.registered_save_destination_selected(&task));
                }
                "unsigned" => {
                    let binding = binding.ok_or("fixture binding")?;
                    assert!(app
                        .finish_registered_save(&binding, &task, &initial, verify_registered)
                        .is_err());
                    assert!(app.picker.is_some());
                    app.dispatch(&mut runtime, &[click])?;
                    assert!(app.registered_save_destination_selected(&task));
                    assert!(app.picker.is_some());
                    assert!(app.active_task.is_none());
                    assert!(!home.join("Archive").exists());
                    assert_eq!(
                        app.finish_registered_save(&binding, &task, &wrong_cursor, verify_registered)
                            .err().as_deref(),
                        Some("Save cursor does not match the original task"),
                    );
                    assert!(app.picker.is_some());
                    assert_eq!(
                        app.core.tasks().admission_cursor(
                            &provider, &task, &caller, &provider, &verify_epoch,
                        )?,
                        initial,
                    );
                    assert_eq!(
                        app.finish_registered_save(&binding, &task, &initial, verify_registered)
                            .err().as_deref(),
                        Some("Recoverable save was not accepted; reconcile the original task"),
                    );
                    assert!(app
                        .finish_registered_save(&binding, &task, &initial, verify_registered)
                        .is_err());
                }
                "ordinary" => {
                    app.dispatch(&mut runtime, &[click])?;
                    assert_ne!(&app.active_task.as_ref().ok_or("missing ordinary save")?.0, &task);
                }
                _ => unreachable!(),
            }
            if mode != "ordinary" {
                assert!(app.active_task.is_none());
                assert!(app.core.tasks().history(&provider)?.is_empty());
                assert!(!home.join("Archive").exists());
                assert!(!home.join(".save.lock").exists());
                assert!(!app.core.data_dir(&provider)?.join("last-save.json").exists());
                assert_eq!(
                    app.core.tasks().admission_cursor(&provider, &task, &caller, &provider, &verify_epoch)?,
                    initial,
                );
            }
            app.close(&mut runtime);
        }
        Ok(())
    }

    #[test]
    fn managed_binding_requires_the_original_task_offer_and_live_approval() -> Result<(), String> {
        let profile = tempfile::tempdir().unwrap();
        let home = profile.path().join("home");
        let mut runtime = Runtime::new(profile.path().into(), Duration::from_secs(30))?;
        let mut workspace = Workspace::start(&mut runtime, dashboard_sources(), home.clone())?;
        workspace.set_desktop_context(
            &mut runtime,
            DesktopContext {
                platform: "linux".into(),
                provider_access_available: true,
                ..DesktopContext::default()
            },
        )?;
        workspace.open_section(Section::Apps)?;
        workspace.publish(&mut runtime)?;
        let original_caller = workspace.apps[&BOARD].subject.clone();
        let original_provider = workspace.apps[&FILES].subject.clone();
        let verify_pair = |caller: &Subject, provider: &Subject| -> io::Result<()> {
            if caller == &original_caller && provider == &original_provider {
                Ok(())
            } else {
                Err(io::ErrorKind::PermissionDenied.into())
            }
        };
        let reservations = workspace.core.spaces().system_root.join("tasks/admissions");
        assert!(workspace
            .reserve_registered_save((), |_, _, _| panic!("no offer is pending"))
            .is_err());
        workspace.open_section(Section::Home)?;
        let article = workspace.articles[0].id.clone();
        workspace.apply(&mut runtime, READER, Action::Collect { id: article.clone() })?;
        workspace.apply(&mut runtime, BOARD, Action::SaveAs { id: article.clone() })?;
        assert!(workspace.picker.is_some());
        assert!(workspace
            .reserve_registered_save((), |_, caller, provider| verify_pair(caller, provider))
            .is_err());
        assert!(!reservations.exists());
        workspace.apply(&mut runtime, FILES, Action::Cancel)?;
        workspace.open_section(Section::Apps)?;
        workspace.publish(&mut runtime)?;
        for change in ["revoke", "allow", "confirm"] {
            let event = gesture(
                &workspace,
                &format!("provider-save-{change}"),
                json!({"action":"provider_access", "capability":"save", "change":change}),
            );
            workspace.dispatch(&mut runtime, &[event])?;
            let Some(DesktopRequest::ProviderAccess(review)) = workspace.take_desktop_request()
            else {
                return Err("missing Save approval gesture".into());
            };
            if review.confirms_save() {
                workspace.confirm_save_with_live_subjects(&mut runtime, review, verify_pair)?;
            } else {
                workspace.apply_provider_access(&mut runtime, review)?;
            }
        }

        workspace.open_section(Section::Home)?;
        workspace.apply(&mut runtime, BOARD, Action::SaveAs { id: article.clone() })?;
        assert!(workspace
            .reserve_registered_save((), |_, _, _| Err(io::ErrorKind::PermissionDenied.into()))
            .is_err());
        assert!(!reservations.exists());

        // Open a new offer before exercising a failed reservation write.
        workspace.apply(&mut runtime, BOARD, Action::SaveAs { id: article.clone() })?;
        std::fs::write(&reservations, b"not a directory").unwrap();
        assert!(workspace
            .reserve_registered_save((), |_, caller, provider| verify_pair(caller, provider))
            .is_err());
        assert!(workspace.picker.is_none());
        assert!(workspace
            .reserve_registered_save((), |_, _, _| panic!("failed offer was retired"))
            .is_err());
        std::fs::remove_file(&reservations).unwrap();
        workspace.apply(&mut runtime, BOARD, Action::SaveAs { id: article.clone() })?;

        let registered = Arc::new(());
        let verify_launch = |observed: &Arc<()>, caller: &Subject, provider: &Subject| {
            if !Arc::ptr_eq(observed, &registered) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            verify_pair(caller, provider)
        };
        let binding =
            workspace.reserve_registered_save(Arc::clone(&registered), verify_launch)?;
        let original = binding.task_id().clone();
        let other = TaskId::new("wrong task");
        assert!(workspace
            .reserve_registered_save(Arc::clone(&registered), |_, _, _| {
                panic!("a duplicate reservation must not reach launch verification")
            })
            .is_err());
        assert_eq!(std::fs::read_dir(&reservations).unwrap().count(), 1);
        let approval = workspace
            .read_confirmed_save_approval(&original_caller, &original_provider)
            .ok_or("missing explicit approval")?;
        assert_eq!(
            workspace.read_registered_save_approval(&binding, &original, verify_launch),
            Some(approval),
        );
        assert_eq!(
            workspace.read_registered_save_approval(&binding, &other, verify_launch),
            None,
        );
        let replacement = Arc::new(());
        assert!(workspace
            .read_registered_save_approval(&binding, &original, |observed, caller, provider| {
                if !Arc::ptr_eq(observed, &replacement) {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                verify_pair(caller, provider)
            })
            .is_none());

        workspace.apply(&mut runtime, FILES, Action::Cancel)?;
        workspace.apply(&mut runtime, BOARD, Action::SaveAs { id: article.clone() })?;
        assert_eq!(
            workspace.read_pending_verified_save_approval(
                &original_caller, &original_provider, verify_pair,
            ),
            Some(approval),
        );
        assert!(workspace
            .read_registered_save_approval(&binding, &original, |_, _, _| {
                panic!("a replaced offer must not reach native launch verification")
            })
            .is_none());

        let rebound = workspace
            .bind_registered_save(Arc::clone(&replacement), &original, |_, caller, provider| {
                verify_pair(caller, provider)
            })
            .ok_or("missing replacement binding")?;
        assert!(workspace.abandon_registered_save(&binding).is_err());
        assert_eq!(std::fs::read_dir(&reservations).unwrap().count(), 1);
        assert_eq!(
            workspace.read_registered_save_approval(&rebound, &original, |_, caller, provider| {
                verify_pair(caller, provider)
            }),
            Some(approval),
        );

        workspace.apply(&mut runtime, FILES, Action::Cancel)?;
        workspace.apply(&mut runtime, BOARD, Action::SaveAs { id: article })?;
        let current = workspace.reserve_registered_save(replacement, |_, caller, provider| {
            verify_pair(caller, provider)
        })?;
        assert_ne!(current.task_id(), &original);
        assert_eq!(std::fs::read_dir(&reservations).unwrap().count(), 2);
        workspace.abandon_registered_save(&rebound)?;
        assert_eq!(std::fs::read_dir(&reservations).unwrap().count(), 1);
        assert_eq!(
            workspace.read_registered_save_approval(
                &current,
                current.task_id(),
                |_, caller, provider| verify_pair(caller, provider),
            ),
            Some(approval),
        );
        let exchange = workspace.core.exchange();
        exchange.revoke(&original_caller, &original_provider, Operation::Save, 1);
        exchange.grant(&original_caller, &original_provider, Operation::Save, 1)?;
        assert!(workspace
            .read_registered_save_approval(&current, current.task_id(), |_, caller, provider| {
                verify_pair(caller, provider)
            })
            .is_none());
        assert!(workspace.picker.is_some() && !workspace.saving());
        assert!(!home.join("Documents").exists());
        assert!(!home.join("Archive").exists());
        assert!(workspace.core.tasks().history(&original_provider)?.is_empty());
        workspace.abandon_registered_save(&current)?;
        assert!(workspace.picker.is_none());
        assert_eq!(std::fs::read_dir(&reservations).unwrap().count(), 0);
        workspace.close(&mut runtime);
        Ok(())
    }
}
