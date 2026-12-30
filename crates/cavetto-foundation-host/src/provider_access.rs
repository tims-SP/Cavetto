//! Spec: docs/specs/runtime-and-core.md (CON-EXCHANGE-LEASE, CTR-APP-ECOSYSTEM-ARCH)
//! Authority for the built-in v1 links, including separately reviewed Books sharing. The renderer sees descriptions,
//! never installation IDs, resource handles or the rights to grant access.
mod approval_origin;
mod selection;
use super::{
    generation::Applications, storage, workspace::Section, Core, Operation, Runtime, Subject,
    Workspace, APPS, BOARD, BOOKS, FILES, READER,
};
use selection::SaveBinding;
use crate::{generation::Mounted, save_mounts::{MountedSaveInputs, SaveReview, SaveSurface}};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{io, path::PathBuf};

const VERSION: u32 = 1;
const POLICY_VERSION: u32 = 3;
const DENIED: &str = "provider access request expired or unavailable";
const POLICY_LIMIT: u64 = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Link {
    Collect,
    Save,
    #[serde(rename = "books_collect")]
    BooksCollect,
}

impl Link {
    const ALL: [Self; 3] = [Self::Collect, Self::Save, Self::BooksCollect];

    fn operation(self) -> Operation {
        match self {
            Self::Collect | Self::BooksCollect => Operation::Collect,
            Self::Save => Operation::Save,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Collect => "collect",
            Self::BooksCollect => "books_collect",
            Self::Save => "save",
        }
    }

    fn roles(self) -> (usize, usize) {
        match self {
            Self::Collect => (READER, BOARD),
            Self::BooksCollect => (BOOKS, BOARD),
            Self::Save => (BOARD, FILES),
        }
    }

    fn resolve(
        self,
        core: &Core,
        apps: &Applications,
        save: Option<&SaveBinding>,
    ) -> Result<Connection, String> {
        if self == Self::Save {
            return save.ok_or(DENIED)?.resolve(core, apps);
        }
        // Do not turn a registry change, fallback or a JS-provided application
        // name into an implicit change of recipient.
        let (from, to) = self.roles();
        let caller = &apps.get(&from).ok_or(DENIED)?.subject;
        let provider = core.resolve_dependency(caller, self.operation(), VERSION)?;
        if !caller.is_live()
            || provider != apps.get(&to).ok_or(DENIED)?.subject
            || caller.app() != APPS[from]
            || provider.app() != APPS[to]
        {
            return Err(DENIED.into());
        }
        Ok(Connection {
            link: self,
            caller: caller.clone(),
            provider,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Change {
    Allow,
    Select([u8; 32]),
    Confirm,
    Revoke,
}

impl Change {
    fn button(self, link: Link) -> String {
        let verb = match self {
            Self::Allow | Self::Select(_) => "allow",
            Self::Confirm => "confirm",
            Self::Revoke => "revoke",
        };
        format!("provider-{}-{verb}", link.name())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Connection {
    link: Link,
    caller: Subject,
    provider: Subject,
}

impl Connection {
    // A public correlation value, never a grant. Core generations identify
    // individual incarnations without exposing installation or instance IDs.
    fn choice(&self) -> [u8; 32] {
        Sha256::new()
            .chain_update(self.caller.generation())
            .chain_update(self.provider.generation())
            .finalize()
            .into()
    }

    fn exact_save(&self, core: &Core) -> Result<bool, String> {
        let manifest = core.manifest(self.caller.app())?;
        Ok(manifest.dependencies.iter().any(|dep| {
            dep.feature == super::Feature::new(Operation::Save, VERSION)
                && dep.provider == self.provider.app()
                && dep.alternatives.is_empty()
        }))
    }

    fn allowed(&self, core: &mut Core) -> bool {
        core.exchange()
            .has_grant(&self.caller, &self.provider, self.link.operation(), VERSION)
    }

    fn grant(&self, core: &mut Core) -> Result<(), String> {
        core.exchange()
            .grant(&self.caller, &self.provider, self.link.operation(), VERSION)
    }

    fn revoke(&self, core: &mut Core) {
        core.exchange()
            .revoke(&self.caller, &self.provider, self.link.operation(), VERSION);
    }
}

/// An exact input target and both live endpoints. Only a trusted desktop
/// dispatcher may consume this after verifying the OS input source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderAccessRequest {
    connection: Connection,
    change: Change,
    revision: u64,
}

impl ProviderAccessRequest {
    pub fn caller(&self) -> &str {
        self.connection.caller.app()
    }

    pub fn provider(&self) -> &str {
        self.connection.provider.app()
    }

    pub fn capability(&self) -> &'static str {
        self.connection.link.name()
    }

    /// True only for the final Save approval, after the separate review.
    pub fn confirms_save(&self) -> bool {
        self.connection.link == Link::Save && self.change == Change::Confirm
    }

    pub fn version(&self) -> u32 {
        VERSION
    }

    /// True for a request to review access or explicitly confirm it.
    pub fn allow(&self) -> bool {
        self.change != Change::Revoke
    }
}

// The VM binding includes the Foundation grant epoch. Its version is the
// installed release, independent of the application role's protocol version.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Installation {
    role: String,
    installation: String,
    role_version: u64,
    artifact: String,
    source: String,
    release: u64,
}

impl Installation {
    fn new(runtime: &Runtime, apps: &Applications, index: usize) -> Result<Self, String> {
        let app = &apps[&index];
        let subject = runtime.subject(app.target)?;
        let role = app.subject.app();
        let bundled = subject
            .app()
            .split_once(':')
            .is_some_and(|(name, _)| name == role);
        if !bundled && !app.shares_verified_generation(index, subject) {
            return Err(DENIED.into());
        }
        Ok(Self {
            role: role.into(),
            installation: app.subject.installation().into(),
            role_version: app.subject.version(),
            artifact: subject.app().into(),
            source: subject.installation().into(),
            release: subject.version(),
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
enum Rule {
    Revoked,
    Allowed(Box<[Installation; 2]>),
}

impl Rule {
    fn current(runtime: &Runtime, apps: &Applications, link: Link) -> Result<Self, String> {
        let (from, to) = link.roles();
        Ok(Self::Allowed(Box::new([
            Installation::new(runtime, apps, from)?,
            Installation::new(runtime, apps, to)?,
        ])))
    }
}

// Capture the Core caller generation when issuing an approval. Within that
// generation, each new Save approval advances the sequence.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SaveApproval {
    incarnation: String,
    sequence: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    version: u32,
    collect: Rule,
    save: Rule,
    // Retain the sequence even while Save is revoked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    save_approval: Option<SaveApproval>,
    #[serde(default = "revoked_rule")]
    books_collect: Rule,
}

fn revoked_rule() -> Rule { Rule::Revoked }

impl Policy {
    fn rule(&mut self, link: Link) -> &mut Rule {
        match link {
            Link::Collect => &mut self.collect,
            Link::Save => &mut self.save,
            Link::BooksCollect => &mut self.books_collect,
        }
    }

    fn issue_save_approval(&mut self, caller: &Subject) -> Result<(), String> {
        let incarnation = caller.generation();
        let sequence = self
            .save_approval
            .as_ref()
            .filter(|previous| previous.incarnation == incarnation)
            .map_or(Some(1), |previous| previous.sequence.checked_add(1))
            .ok_or(DENIED)?;
        self.save_approval = Some(SaveApproval {
            incarnation: incarnation.to_owned(),
            sequence,
        });
        Ok(())
    }

    fn path(core: &Core) -> PathBuf {
        core.spaces()
            .system_root
            .join("presentation/provider-access.json")
    }

    fn load(core: &Core) -> Result<Option<Self>, String> {
        let data =
            storage::read_index(&Self::path(core), POLICY_LIMIT).map_err(|e| e.to_string())?;
        let Some(bytes) = data else {
            return Ok(None);
        };
        let policy = serde_json::from_slice::<Self>(&bytes).map_err(|e| e.to_string())?;
        if !matches!(policy.version, 1 | 2 | POLICY_VERSION) {
            return Err(DENIED.into());
        }
        Ok(Some(policy))
    }

    fn commit(&self, core: &Core) -> Result<(), String> {
        let data = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if data.len() as u64 > POLICY_LIMIT {
            return Err(DENIED.into());
        }
        storage::write_private(&Self::path(core), &data).map_err(|e| e.to_string())
    }
}

struct LiveSaveApproval {
    connection: Connection,
    grant_epoch: [u8; 16],
    origin: [u8; 32],
}

#[derive(Default)]
enum SaveAdmission {
    #[default]
    Ordinary,
    MissingProof,
    Verified(Box<LiveSaveApproval>),
}

type VerifyLiveSave<'a> = dyn FnMut(&Subject, &Subject) -> io::Result<()> + 'a;

#[derive(Default)]
pub(super) struct ProviderAccess {
    policy: Option<Policy>,
    confirmation: Option<Connection>,
    mounted_review: Option<SaveReview>,
    save: Option<SaveBinding>,
    save_admission: SaveAdmission,
    // Keep the last verified policy for comparison only. Neither endpoint
    // nor the scope of the failed revocation may be supplied by the Shell.
    retry_revoke: Option<Connection>,
}

impl ProviderAccess {
    pub(super) fn requires_save_registration(&self) -> Option<bool> {
        match &self.save_admission {
            SaveAdmission::Ordinary => Some(false),
            SaveAdmission::MissingProof => None,
            SaveAdmission::Verified(_) => Some(true),
        }
    }

    pub(super) fn activate(
        core: &mut Core,
        runtime: &Runtime,
        apps: &Applications,
        fresh: bool,
    ) -> Result<Self, String> {
        Self::activate_inner(core, runtime, apps, fresh, None)
    }

    pub(super) fn activate_with_mounts(
        core: &mut Core,
        runtime: &Runtime,
        apps: &mut Applications,
        mounts: Option<&MountedSaveInputs>,
    ) -> Result<Self, String> {
        if let (Some(mounts), Ok(Some(policy))) = (mounts, Policy::load(core)) {
            for surface in mounts.candidates(core, runtime) {
                let mut candidate = apps.clone();
                candidate.insert(FILES, mounted(surface));
                if policy.save == Rule::current(runtime, &candidate, Link::Save)? {
                    *apps = candidate;
                    break;
                }
            }
        }
        Self::activate_inner(core, runtime, apps, false, mounts)
    }

    fn activate_inner(
        core: &mut Core,
        runtime: &Runtime,
        apps: &Applications,
        fresh: bool,
        mounts: Option<&MountedSaveInputs>,
    ) -> Result<Self, String> {
        // Core holds the exclusive profile lock. Only a new trio with no prior
        // policy receives the original built-in defaults. Missing records in
        // an existing installation never recreate grants.
        let Ok(previous) = Policy::load(core) else {
            return Ok(Self::default());
        };
        let initial = fresh && previous.is_none();
        let mut policy = previous.clone().unwrap_or(Policy {
            version: POLICY_VERSION,
            collect: Rule::Revoked,
            save: Rule::Revoked,
            save_approval: None,
            books_collect: Rule::Revoked,
        });
        policy.version = POLICY_VERSION;
        let save = match mounts {
            Some(mounts) => SaveBinding::capture_verified(core, apps, runtime, mounts),
            None => SaveBinding::capture(core, apps, runtime),
        }.ok();
        let mut grants = Vec::new();
        for link in Link::ALL {
            let connection = match link.resolve(core, apps, save.as_ref()) {
                Ok(connection) => connection,
                // An optional dependency can resolve to a provider without
                // a mounted receiver. Leave Reader and Board usable.
                Err(_) if link == Link::Save || link == Link::BooksCollect => {
                    *policy.rule(link) = Rule::Revoked;
                    continue;
                }
                Err(error) => return Err(error),
            };
            let expected = Rule::current(runtime, apps, link)?;
            let rule = policy.rule(link);
            let default_grant = initial && link != Link::BooksCollect && (link != Link::Save || connection.exact_save(core)?);
            if default_grant || *rule == expected {
                *rule = expected;
                if link == Link::Save && policy.save_approval.is_none() {
                    policy.issue_save_approval(&connection.caller)?;
                }
                grants.push(connection);
            } else {
                *rule = Rule::Revoked;
            }
        }
        if previous.as_ref() != Some(&policy) && policy.commit(core).is_err() {
            return Ok(Self::default());
        }
        for grant in grants {
            grant.grant(core)?;
        }
        Ok(Self {
            policy: Some(policy),
            confirmation: None,
            mounted_review: None,
            save,
            save_admission: SaveAdmission::Ordinary,
            retry_revoke: None,
        })
    }

    pub(super) fn reviewing(&self) -> bool {
        self.confirmation.is_some()
    }

    pub(super) fn dismiss(&mut self) {
        self.confirmation = None;
        self.mounted_review = None;
    }

    pub(super) fn save_approved(&self, core: &mut Core, apps: &Applications) -> bool {
        Link::Save.resolve(core, apps, self.save.as_ref())
            .is_ok_and(|connection| connection.allowed(core))
    }
}

fn mounted(surface: SaveSurface<'_>) -> Mounted {
    Mounted { target: surface.target, subject: surface.subject.clone(), mount: surface.mount }
}

impl Workspace {
    fn connection(&self, link: Link) -> Result<Connection, String> {
        link.resolve(&self.core, &self.apps, self.access.save.as_ref())
    }

    pub(super) fn mounted_save_recipient(&self, board: &Subject) -> Result<Subject, String> {
        let connection = self.connection(Link::Save)?;
        if *board != connection.caller {
            return Err(DENIED.into());
        }
        Ok(connection.provider)
    }

    pub(super) fn provider_allowed(&mut self, link: Link) -> bool {
        self.connection(link)
            .is_ok_and(|connection| connection.allowed(&mut self.core))
    }

    pub(super) fn save_recovery_approval(&mut self) -> Option<SaveApproval> {
        let connection = self.connection(Link::Save).ok()?;
        self.live_save_policy(&connection)?.save_approval
    }

    /// Read the committed, explicit approval for the exact live Save endpoints.
    /// The trusted Host supplies authenticated subjects. Use the resulting
    /// generation as the durable approval check for D02 task continuation.
    /// Starting a recoverable save also requires a current launch check.
    pub fn read_confirmed_save_approval(
        &mut self,
        caller: &Subject,
        provider: &Subject,
    ) -> Option<[u8; 32]> {
        let connection = self.connection(Link::Save).ok()?;
        if connection.caller != *caller || connection.provider != *provider {
            return None;
        }
        let policy = self.live_save_policy(&connection)?;
        approval_origin::read(&self.core, &policy)
    }

    pub(super) fn read_live_save_approval(
        &mut self,
        caller: &Subject,
        provider: &Subject,
        verify_live: impl FnOnce(&Subject, &Subject) -> io::Result<()>,
    ) -> Option<[u8; 32]> {
        let SaveAdmission::Verified(current) = &self.access.save_admission else { return None };
        if current.connection.caller != *caller
            || current.connection.provider != *provider
            || !caller.is_live()
            || !provider.is_live()
        {
            return None;
        }
        let (epoch, origin) = (current.grant_epoch, current.origin);
        verify_live(caller, provider).ok()?;
        if self.core.exchange().save_epoch(caller, provider) != Some(epoch) {
            return None;
        }
        self.read_confirmed_save_approval(caller, provider)
            .filter(|approved| *approved == origin)
    }

    fn live_save_policy(&mut self, connection: &Connection) -> Option<Policy> {
        if !connection.allowed(&mut self.core) {
            return None;
        }
        let policy = self.access.policy.as_ref()?;
        let stored = Policy::load(&self.core).ok()??;
        if !matches!(policy.save, Rule::Allowed(_))
            || policy.save != stored.save
            || policy.save_approval != stored.save_approval
        {
            return None;
        }
        Some(stored)
    }

    // Mobile hosts can expose built-in article links independently of desktop role management.
    // Use the same list for navigation, Apps controls and request admission.
    fn reviewable_connections(&self) -> &'static [Link] {
        if self.dashboard.android_connections() || self.dashboard.ios_connections() {
            &[Link::Collect, Link::Save]
        } else if self.dashboard.provider_management() {
            &Link::ALL
        } else {
            &[]
        }
    }

    // Only suggest a connection the user can review here. Keep identities
    // and confirmation state inside Apps, even when Board is mounted on Home.
    pub(super) fn blocked_connection(&mut self) -> Option<Link> {
        if self.dashboard.section != Section::Home
            || self.access.policy.is_none()
            || self.access.retry_revoke.is_some()
        {
            return None;
        }
        let board = self.active == BOARD || self.companion() == Some(BOARD);
        self.reviewable_connections().iter().copied().find(|&link| {
            ((board && link != Link::BooksCollect) || (link == Link::Collect && self.active == READER) || (link == Link::BooksCollect && self.active == BOOKS))
                && self
                    .connection(link)
                    .is_ok_and(|connection| !connection.allowed(&mut self.core))
        })
    }

    pub(super) fn provider_state(&mut self) -> Value {
        let mut rows = Vec::new();
        let mut review_visible = false;
        let mut retry = None;
        let controls = self.reviewable_connections();
        for link in Link::ALL {
            if !controls.is_empty() && !controls.contains(&link) {
                continue;
            }
            if let (Link::Save, Some(mounts)) = (link, &self.signed_save) {
                let mut links =
                    mounts.held_access_links(&mut self.core, self.access.mounted_review.as_ref());
                if let Some(pending) = self.access.retry_revoke.as_ref().filter(|pending| pending.link == link) {
                    // The existing retry control is shown only for a single exact endpoint.
                    links.retain(|row| row.provider == pending.provider.app());
                    if controls.contains(&link) && self.connection(link).as_ref() == Ok(pending)
                        && links.len() == 1
                    {
                        retry = Some(link);
                    }
                }
                review_visible |= links.iter().any(|row| row.confirming);
                rows.extend(links.into_iter().map(|row| json!(row)));
                continue;
            }
            let Ok(connection) = self.connection(link) else {
                continue;
            };
            if controls.contains(&link)
                && self.access.retry_revoke.as_ref() == Some(&connection)
            {
                retry = Some(link);
            }
            let allowed = connection.allowed(&mut self.core);
            let confirming = !allowed && self.access.confirmation.as_ref() == Some(&connection);
            review_visible |= confirming;
            let mut row = json!({
                "capability": link,
                "version": VERSION,
                "caller": connection.caller.app(),
                "provider": connection.provider.app(),
                "allowed": allowed,
                "confirming": confirming,
            });
            if link == Link::Save {
                row["choice"] = json!(connection.choice());
            }
            rows.push(row);
        }
        // A disappearing endpoint must not leave a hidden review blocking
        // Find or resurrect the confirmation when it registers again.
        if self.access.reviewing() && !review_visible {
            self.access.dismiss();
            self.status = "Connection changed. Review access again.".into();
        }
        json!({
            "links": rows,
            "available": !controls.is_empty() && self.access.policy.is_some()
                && self.access.retry_revoke.is_none(),
            "unreadable": self.access.policy.is_none(),
            "retryRevoke": retry,
        })
    }

    pub(super) fn provider_request(
        &mut self,
        link: Link,
        change: Change,
    ) -> Result<(String, ProviderAccessRequest), String> {
        if !self.reviewable_connections().contains(&link) || self.access.policy.is_none() {
            return Err(DENIED.into());
        }
        if link == Link::Save && self.signed_save.is_some() {
            return self.mounted_save_request(change);
        }
        // Expire an observed withdrawal even if a new frame has not yet
        // replaced the old confirmation control.
        let current = self.connection(link);
        if let Some(review) = &self.access.confirmation {
            if review.link == link && current.as_ref().ok() != Some(review) {
                self.access.dismiss();
            }
        }
        let connection = current?;
        match change {
            Change::Select(choice) if link != Link::Save || choice != connection.choice() => {
                return Err(DENIED.into());
            }
            // Legacy Shells can open a review only for an exact dependency.
            Change::Allow if link == Link::Save && !connection.exact_save(&self.core)? => {
                return Err(DENIED.into());
            }
            _ => {}
        }
        let allowed = connection.allowed(&mut self.core);
        let confirming = self.access.confirmation.as_ref() == Some(&connection);
        if let Some(pending) = &self.access.retry_revoke {
            if change != Change::Revoke || pending != &connection || allowed {
                return Err(DENIED.into());
            }
        } else if allowed != (change == Change::Revoke)
            || (!allowed && confirming != (change == Change::Confirm))
        {
            return Err(DENIED.into());
        }
        let revision = self.scene.revision().checked_add(1).ok_or(DENIED)?;
        Ok((
            change.button(link),
            ProviderAccessRequest {
                connection,
                change,
                revision,
            },
        ))
    }

    fn mounted_save_request(&mut self, change: Change) -> Result<(String, ProviderAccessRequest), String> {
        let mounts = self.signed_save.as_ref().ok_or(DENIED)?;
        let link = Link::Save;
        let connection = match change {
            Change::Allow => return Err(DENIED.into()),
            Change::Select(_) | Change::Confirm
                if self.saving() || self.picker.is_some() || self.library.request.is_some()
                    || self.access.retry_revoke.is_some() => return Err(DENIED.into()),
            Change::Select(choice) => {
                if self.access.reviewing() { return Err(DENIED.into()); }
                let review = mounts.begin_held_review(&mut self.core, choice)?;
                let provider = mounts.held_review_subject(&mut self.core, &review)?;
                Connection { link, caller: self.apps[&BOARD].subject.clone(), provider }
            }
            Change::Confirm => {
                let review = self.access.mounted_review.as_ref().ok_or(DENIED)?;
                let provider = mounts.held_review_subject(&mut self.core, review)?;
                let connection = Connection { link, caller: self.apps[&BOARD].subject.clone(), provider };
                if self.access.confirmation.as_ref() != Some(&connection) { return Err(DENIED.into()); }
                connection
            }
            Change::Revoke => {
                let connection = self.connection(link)?;
                if let Some(pending) = &self.access.retry_revoke {
                    if pending != &connection || connection.allowed(&mut self.core) {
                        return Err(DENIED.into());
                    }
                } else if !connection.allowed(&mut self.core) {
                    return Err(DENIED.into());
                }
                connection
            }
        };
        let revision = self.scene.revision().checked_add(1).ok_or(DENIED)?;
        Ok((change.button(link), ProviderAccessRequest { connection, change, revision }))
    }

    /// Apply one physical Apps-page press, verified by the trusted host.
    /// Allow opens the disclosure. A separate, matching physical confirmation
    /// is required to grant access. Revocation takes effect on the first press.
    ///
    /// # Errors
    /// Rejects stale gestures, changed endpoints, unavailable storage and
    /// requests outside the active Apps section.
    pub fn apply_provider_access(
        &mut self,
        runtime: &mut Runtime,
        request: ProviderAccessRequest,
    ) -> Result<(), String> {
        self.apply_provider_access_inner(runtime, request, None)
    }

    /// Consume one physical desktop press. Only signed Save confirmation
    /// binds the two current VM owners for recoverable tasks.
    ///
    /// # Errors
    /// Rejects stale clicks, mismatched mounts and unavailable launches.
    pub fn apply_desktop_provider_access(
        &mut self,
        runtime: &mut Runtime,
        request: ProviderAccessRequest,
    ) -> Result<(), String> {
        let Some(mounts) = self.signed_save.as_ref().filter(|_| request.confirms_save()) else {
            return self.apply_provider_access(runtime, request);
        };
        let board = mounts.board(&self.core, runtime)?.subject.clone();
        let files = mounts.resolve(&self.core, runtime, &request.connection.provider)?.subject.clone();
        self.confirm_save_with_live_subjects(runtime, request, |caller, provider| {
            if caller != &board || provider != &files || !board.is_live() || !files.is_live() {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        })
    }

    /// Confirm Save with the trusted launch owner checking the exact Core
    /// subjects resolved for this click. The verifier must check ownership
    /// and liveness of their signed launches. It may not infer a match from an
    /// app ID, installation or release name.
    ///
    /// # Errors
    /// Rejects other actions, stale reviews and missing or retired launches.
    pub fn confirm_save_with_live_subjects(
        &mut self,
        runtime: &mut Runtime,
        request: ProviderAccessRequest,
        mut verify_live: impl FnMut(&Subject, &Subject) -> io::Result<()>,
    ) -> Result<(), String> {
        if !request.confirms_save() {
            return Err(DENIED.into());
        }
        self.apply_provider_access_inner(runtime, request, Some(&mut verify_live))
    }

    fn apply_provider_access_inner(
        &mut self,
        runtime: &mut Runtime,
        request: ProviderAccessRequest,
        verify_live: Option<&mut VerifyLiveSave<'_>>,
    ) -> Result<(), String> {
        let link = request.connection.link;
        if self.dashboard.section != Section::Apps
            || request.revision != self.scene.revision()
            || self.provider_request(link, request.change)?.1.connection != request.connection
        {
            return Err(DENIED.into());
        }
        let mut policy = self.access.policy.clone().ok_or(DENIED)?;
        let retry = self.access.retry_revoke.is_some();
        if retry && *policy.rule(link) != Rule::current(runtime, &self.apps, link)? {
            return Err(DENIED.into());
        }
        // write_private can fail syncing the directory after replacement.
        // Accept only our original snapshot or that exact one-link denial.
        let current = Policy::load(&self.core);
        if retry {
            *policy.rule(link) = Rule::Revoked;
        }
        if !current.is_ok_and(|stored| {
            stored == self.access.policy || (retry && stored.as_ref() == Some(&policy))
        }) {
            self.suspend_access();
            self.refresh_connections(runtime)?;
            self.status = "App access changed. Reopen Cavetto to check this profile.".into();
            self.publish(runtime)?;
            return Err(DENIED.into());
        }
        if matches!(request.change, Change::Allow | Change::Select(_)) {
            if let (Change::Select(choice), Some(mounts)) = (request.change, &self.signed_save) {
                self.access.mounted_review = Some(mounts.begin_review(&mut self.core, runtime, choice)?);
            }
            self.access.confirmation = Some(request.connection);
            self.status = "Review this connection before allowing access.".into();
            return self.publish(runtime);
        }
        let grant = request.allow();
        let switch = if grant && link == Link::Save {
            if let Some(mounts) = &self.signed_save {
                let surface = mounts.resolve(&self.core, runtime, &request.connection.provider)?;
                let mut candidate = self.apps.clone();
                candidate.insert(FILES, mounted(surface));
                let rule = Rule::current(runtime, &candidate, Link::Save)?;
                let binding = SaveBinding::capture_verified(&self.core, &candidate, runtime, mounts)?;
                Some((candidate, rule, binding))
            } else { None }
        } else { None };
        let live_save = if let Some(verify) = verify_live {
            let Connection { caller, provider, .. } = &request.connection;
            if !caller.is_live() || !provider.is_live() {
                return Err(DENIED.into());
            }
            verify(caller, provider).map_err(|_| DENIED)?;
            if !caller.is_live() || !provider.is_live() {
                return Err(DENIED.into());
            }
            true
        } else {
            false
        };
        self.access.dismiss();
        if link == Link::Save {
            self.access.save_admission = if live_save || !grant {
                SaveAdmission::MissingProof
            } else {
                SaveAdmission::Ordinary
            };
        }
        if grant && link == Link::Save {
            policy.issue_save_approval(&request.connection.caller)?;
        }
        *policy.rule(link) = if grant {
            if let Some((_, rule, _)) = &switch {
                rule.clone()
            } else {
                Rule::current(runtime, &self.apps, link)?
            }
        } else {
            request.connection.revoke(&mut self.core);
            self.cancel_transfer(Some(link));
            Rule::Revoked
        };
        if policy.commit(&self.core).is_err() {
            let previous = self.access.policy.take();
            self.suspend_access();
            if !grant {
                self.access.policy = previous;
                self.access.retry_revoke = Some(request.connection);
            }
            self.refresh_connections(runtime)?;
            self.status = if grant {
                "Access suspended. The change could not be saved. Check profile access."
            } else {
                "Connections paused for this session. Access may return on restart. Check storage and retry revocation."
            }.into();
            self.publish(runtime)?;
            return Err(DENIED.into());
        }
        self.access.policy = Some(policy);
        self.access.retry_revoke = None;
        if grant {
            if let Some((candidate, _, binding)) = switch {
                let changed = self.apps[&FILES].subject != request.connection.provider;
                if changed {
                    self.revoke_mounted_save();
                    self.reconnected_save = None;
                    self.recovered_task = None;
                    self.receipt = None;
                    self.snapshot = None;
                    self.last_task_rev = 0;
                    self.active_source = None;
                    self.library.cancel();
                    self.dashboard.activity = Default::default();
                }
                self.apps = candidate;
                self.access.save = Some(binding);
                if changed {
                    let provider = &request.connection.provider;
                    if let Ok(dir) = self.core.data_dir(provider) {
                        if let Ok((receipt, _)) = super::reconcile_startup_receipt(
                            &self.root, &dir, &mut self.core, provider,
                        ) {
                            self.receipt = receipt;
                        }
                    }
                }
            }
            request.connection.grant(&mut self.core)?;
            if link == Link::Save && request.change == Change::Confirm {
                // The original policy was durably committed above. Persist
                // separate evidence of that confirmation without changing
                // the ordinary permission if this optional record fails.
                if let Some(policy) = self.access.policy.as_ref() {
                    let origin = approval_origin::record(&self.core, policy);
                    if let Some(origin) = origin.filter(|_| live_save) {
                        let Connection { caller, provider, .. } = &request.connection;
                        if let Some(grant_epoch) = self.core.exchange().save_epoch(caller, provider) {
                            self.access.save_admission = SaveAdmission::Verified(Box::new(LiveSaveApproval {
                                connection: request.connection.clone(),
                                grant_epoch,
                                origin,
                            }));
                        }
                    }
                }
            }
            self.status = if live_save && self.access.requires_save_registration().is_none() {
                "Connection allowed, but save confirmation could not be recorded. Check storage, revoke access and allow it again."
            } else {
                "Access allowed for the current installation."
            }.into();
        } else if retry {
            self.status = "Revocation saved. Other paused connections may return on restart.".into();
        } else {
            self.status = "Access revoked. Previously saved copies are unchanged.".into();
        }
        self.refresh_connections(runtime)?;
        self.publish(runtime)
    }

    pub(super) fn refresh_connections(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        // The Board VM can remain mounted off screen. Retire its projection of
        // Reader titles immediately, without waiting for the next navigation.
        if let Some(mut state) = self.board_provider_payload(runtime)? {
            state["theme"] = json!(self.dashboard.theme());
            self.update(runtime, BOARD, state)?;
        }
        if self.apps.contains_key(&BOOKS) {
            if let Some(mut state) = self.provider_payload(BOOKS)? {
                state["theme"] = json!(self.dashboard.theme());
                self.update(runtime, BOOKS, state)?;
            }
        }
        self.refresh_reader_appearance(runtime)
    }

    fn cancel_transfer(&mut self, changed: Option<Link>) {
        #[cfg(target_os = "linux")]
        self.remote.cancel_pending_for(changed);
        if changed.is_none() || changed == Some(Link::Save) {
            // Invalidating a receipt cannot authorize a different task or
            // predecessor pair. A new picker clears these constraints.
            if self.reconnected_save.is_some() || self.recovered_task.is_some() {
                self.receipt = Some(super::Receipt::Unknown);
                self.snapshot = None;
            }
        }
        let affected = |origin: Option<Link>| changed.is_none() || changed == Some(Link::Save) || origin.is_none() || changed == origin;
        if self.picker.as_ref().is_some_and(|picker| affected(Some(picker.link))) {
            self.cancel();
        }
        if self.active_task.is_some() {
            if !affected(self.active_source) {return;}
            // An already committed copy stays in Home. Revoke can still
            // stop work before commit, and cannot grant access to a new copy.
            let _ = self.stop_active_save();
        }
    }

    fn revoke_mounted_save(&mut self) {
        self.core.exchange().revoke(
            &self.apps[&BOARD].subject,
            &self.apps[&FILES].subject,
            Operation::Save,
            VERSION,
        );
    }

    fn suspend_access(&mut self) {
        self.access.dismiss();
        self.access.policy = None;
        self.access.save_admission = SaveAdmission::MissingProof;
        self.access.retry_revoke = None;
        for link in Link::ALL {
            if link == Link::Save && self.signed_save.is_some() {
                self.revoke_mounted_save();
            } else if let Ok(connection) = self.connection(link) {
                connection.revoke(&mut self.core);
            }
        }
        self.cancel_transfer(None);
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod live_save_approval_tests {
    use super::*;
    use crate::{permissions::{dashboard_sources, gesture}, Action, DesktopContext, DesktopRequest};
    use std::{fs, time::Duration};

    fn press(
        workspace: &mut Workspace,
        runtime: &mut Runtime,
        action: &str,
    ) -> Result<ProviderAccessRequest, String> {
        let event = gesture(workspace, &format!("provider-save-{action}"), json!({
            "action": "provider_access", "capability": "save", "change": action,
        }));
        workspace.dispatch(runtime, &[event])?;
        match workspace.take_desktop_request() {
            Some(DesktopRequest::ProviderAccess(request)) => Ok(request),
            _ => Err("missing trusted desktop request".into()),
        }
    }

    #[test]
    fn bundled_desktop_confirmation_uses_one_ordinary_save_without_mounts() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut runtime = Runtime::new(temp.path().into(), Duration::from_secs(30))?;
        let mut app = Workspace::start(&mut runtime, dashboard_sources(), temp.path().join("home"))?;
        app.set_desktop_context(&mut runtime, DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        })?;
        assert!(app.signed_save.is_none());
        let board = app.apps[&BOARD].subject.clone();
        let files = app.apps[&FILES].subject.clone();
        app.open_section(Section::Apps)?;
        app.publish(&mut runtime)?;
        for action in ["revoke", "allow", "confirm"] {
            let request = press(&mut app, &mut runtime, action)?;
            assert_eq!(request.confirms_save(), action == "confirm");
            app.apply_desktop_provider_access(&mut runtime, request)?;
            assert_eq!(app.provider_allowed(Link::Save), action == "confirm");
        }
        assert_eq!(app.access.requires_save_registration(), Some(false));
        assert!(app.register_pending_save(&runtime, &board, &files)?.is_none());
        assert!(app.core.tasks().history(&files)?.is_empty());
        app.open_section(Section::Home)?;
        let id = app.articles[0].id.clone();
        app.apply(&mut runtime, READER, Action::Collect { id: id.clone() })?;
        app.apply(&mut runtime, BOARD, Action::SaveAs { id })?;
        assert!(app.picker.is_some());
        app.apply(&mut runtime, FILES, Action::Documents)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while app.saving() {
            assert!(std::time::Instant::now() < deadline);
            app.poll(&mut runtime)?;
            std::thread::sleep(Duration::from_millis(10));
        }
        let Some(crate::Receipt::Saved { file, .. }) = &app.receipt else {
            return Err("expected a bundled save receipt".into());
        };
        assert!(app.root.join(file).is_file());
        assert_eq!(app.core.tasks().history(&files)?.len(), 1);
        assert!(app.picker.is_none());
        app.close(&mut runtime);
        Ok(())
    }

    #[test]
    fn verified_or_incomplete_save_without_mounts_never_uses_ordinary_history() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut runtime = Runtime::new(temp.path().into(), Duration::from_secs(30))?;
        let mut app = Workspace::start(&mut runtime, dashboard_sources(), temp.path().join("home"))?;
        app.set_desktop_context(&mut runtime, DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        })?;
        let board = app.apps[&BOARD].subject.clone();
        let files = app.apps[&FILES].subject.clone();
        assert!(app.signed_save.is_none());
        assert!(app.register_pending_save(&runtime, &board, &files)?.is_none());
        for obstruct in [false, true] {
            app.open_section(Section::Apps)?;
            app.publish(&mut runtime)?;
            for action in ["revoke", "allow"] {
                let request = press(&mut app, &mut runtime, action)?;
                app.apply_provider_access(&mut runtime, request)?;
            }
            let confirm = press(&mut app, &mut runtime, "confirm")?;
            if obstruct {
                let origin = Policy::path(&app.core).with_file_name("provider-approval-origin-v1.bin");
                fs::remove_file(&origin).unwrap();
                fs::create_dir(&origin).unwrap();
            }
            app.confirm_save_with_live_subjects(&mut runtime, confirm, |a, b| {
                assert_eq!((a, b), (&board, &files));
                Ok(())
            })?;
            assert_eq!(app.access.requires_save_registration(), (!obstruct).then_some(true));
            assert!(app.provider_allowed(Link::Save));
            app.open_section(Section::Home)?;
            let id = app.articles[0].id.clone();
            app.apply(&mut runtime, READER, Action::Collect { id: id.clone() })?;
            app.apply(&mut runtime, BOARD, Action::SaveAs { id })?;
            assert!(app.picker.is_some());
            app.apply(&mut runtime, FILES, Action::Documents)?;
            assert!(
                matches!(app.receipt, Some(crate::Receipt::Failed { .. })),
                "a live approval without signed mounts must not publish an ordinary save"
            );
            assert!(app.picker.is_none() && !app.saving());
            assert!(app.core.tasks().history(&files)?.is_empty());
            assert!(!app.root.join("Documents").exists() || fs::read_dir(app.root.join("Documents")).unwrap().next().is_none());
        }
        app.close(&mut runtime);
        Ok(())
    }

    #[test]
    fn recoverable_save_requires_the_same_committed_approval_and_live_subjects() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut runtime = Runtime::new(temp.path().into(), Duration::from_secs(30))?;
        let mut app = Workspace::start(&mut runtime, dashboard_sources(), temp.path().join("home"))?;
        app.set_desktop_context(&mut runtime, DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        })?;
        app.open_section(Section::Apps)?;
        app.publish(&mut runtime)?;
        for action in ["revoke", "allow"] {
            let request = press(&mut app, &mut runtime, action)?;
            assert!(!request.confirms_save());
            app.apply_provider_access(&mut runtime, request)?;
        }

        let board = app.apps[&BOARD].subject.clone();
        let files = app.apps[&FILES].subject.clone();
        let wrong_mount = runtime.subject(app.apps[&FILES].target)?.clone();
        assert_ne!(files, wrong_mount);
        let deny = |_: &Subject, _: &Subject| Err(io::ErrorKind::PermissionDenied.into());
        let verify = |caller: &Subject, provider: &Subject| {
            assert_eq!(caller, &board);
            assert_eq!(provider, &files);
            Ok(())
        };
        assert!(app.read_live_save_approval(&board, &files, verify).is_none());

        let confirm = press(&mut app, &mut runtime, "confirm")?;
        assert!(confirm.confirms_save());
        let policy = Policy::path(&app.core);
        let before = fs::read(&policy).unwrap();
        assert!(app.confirm_save_with_live_subjects(&mut runtime, confirm.clone(), deny).is_err());
        assert_eq!(fs::read(&policy).unwrap(), before);
        assert!(!app.provider_allowed(Link::Save));

        app.confirm_save_with_live_subjects(&mut runtime, confirm, verify)?;
        let approval = app.read_live_save_approval(&board, &files, verify)
            .ok_or("missing verified approval after commit")?;
        assert_eq!(app.read_confirmed_save_approval(&board, &files), Some(approval));
        assert!(app.read_live_save_approval(&board, &wrong_mount, |_, _| {
            panic!("a different mount reached launch verification")
        }).is_none());
        assert!(app.read_pending_verified_save_approval(&board, &files, verify).is_none());

        app.open_section(Section::Home)?;
        let id = app.articles[0].id.clone();
        app.apply(&mut runtime, READER, Action::Collect { id: id.clone() })?;
        app.apply(&mut runtime, BOARD, Action::SaveAs { id })?;
        assert_eq!(app.read_pending_verified_save_approval(&board, &files, verify), Some(approval));
        assert!(app.read_pending_verified_save_approval(&board, &files, deny).is_none());
        assert!(app.picker.is_some() && !app.saving());

        let exchange = app.core.exchange();
        exchange.revoke(&board, &files, Operation::Save, VERSION);
        exchange.grant(&board, &files, Operation::Save, VERSION)?;
        assert!(app.read_live_save_approval(&board, &files, verify).is_none());
        assert!(app.read_pending_verified_save_approval(&board, &files, verify).is_none());

        let origin = policy.with_file_name("provider-approval-origin-v1.bin");
        fs::remove_file(&origin).unwrap();
        fs::create_dir(&origin).unwrap();
        app.open_section(Section::Apps)?;
        app.publish(&mut runtime)?;
        for action in ["revoke", "allow"] {
            let request = press(&mut app, &mut runtime, action)?;
            app.apply_provider_access(&mut runtime, request)?;
        }
        let confirm = press(&mut app, &mut runtime, "confirm")?;
        app.confirm_save_with_live_subjects(&mut runtime, confirm, verify)?;
        assert!(app.provider_allowed(Link::Save));
        assert!(app.read_live_save_approval(&board, &files, verify).is_none());
        app.close(&mut runtime);
        Ok(())
    }
}
