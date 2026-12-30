//! Spec: docs/specs/runtime-and-core.md (CON-PRESENTATION-MOUNT, CTR-APP-ECOSYSTEM-ARCH)
//! Trusted Host side of Surface composition. The Host supplies consent, resolves
//! the eligible shell and hit-tests with its actual layout. Never expose this
//! object, another root's Scene, or a synthetic input route to an application.
use crate::Subject;
use cavetto_scene_mutation::{Mutation, Scene};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use uuid::Uuid;

/// A fresh, short-lived identity even if a provider remounts the same Scene.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MountId(Uuid);

struct Root {
    owner: Subject,
    scene: Scene,
    home: bool,
}

impl Root {
    fn input_target(&self, mut node: u64) -> bool {
        if self
            .scene
            .node(node)
            .and_then(|n| n.attrs.get("disabled"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            return false;
        }
        while let Some(n) = self.scene.node(node) {
            if n.attrs.get("hidden").and_then(Value::as_bool) == Some(true)
                || n.attrs.get("display").and_then(Value::as_str) == Some("none")
            {
                return false;
            }
            if Some(node) == self.scene.root_id() {
                return true;
            }
            let Some(parent) = n.parent else {
                break;
            };
            node = parent;
        }
        false
    }
}

/// Open replaceable Skin identity. Built-in defaults are `"columns"`, `"rows"`, and
/// `"deck"`, while any installed shell/skin package may register its own identifier.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize)]
pub struct Skin(String);

impl<'de> Deserialize<'de> for Skin {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Skin::new(raw).map_err(serde::de::Error::custom)
    }
}

impl Default for Skin {
    fn default() -> Self {
        Self::columns()
    }
}

impl std::fmt::Display for Skin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Skin {
    pub fn columns() -> Self {
        Self("columns".to_string())
    }

    pub fn rows() -> Self {
        Self("rows".to_string())
    }

    pub fn deck() -> Self {
        Self("deck".to_string())
    }

    pub fn new(id: impl Into<String>) -> Result<Self, String> {
        let raw = id.into();
        let trimmed = raw.trim();
        let normalized = match trimmed {
            "Columns" => "columns".to_string(),
            "Rows" => "rows".to_string(),
            "Deck" => "deck".to_string(),
            other => other.to_ascii_lowercase(),
        };
        if normalized.is_empty()
            || normalized.len() > 64
            || !normalized
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err(format!("invalid skin identifier '{raw}'"));
        }
        Ok(Self(normalized))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A restart suggestion only. Never persist a Subject or a mount grant.
#[derive(Serialize, Deserialize)]
struct Selection {
    app: String,
    installation: String,
    skin: Skin,
}

// Only compose_active publishes input ownership. Namespace zero is the shell.
struct PublishedInputs {
    revision: u64,
    roots: BTreeMap<u16, MountId>,
}

impl PublishedInputs {
    fn contains(&self, id: MountId) -> bool {
        self.roots.values().any(|mount| *mount == id)
    }
}

#[derive(Default)]
pub struct Presentation {
    published: Option<PublishedInputs>,
    roots: BTreeMap<MountId, Root>,
    // Most recent focus per root. Pop back to the previous live focus on detach.
    focus: Vec<(MountId, u64)>,
    capture: Option<(MountId, u64)>,
    shell: Option<Subject>,
    recovery_shell: Option<Subject>,
    selection: Option<Selection>,
    settings: Option<PathBuf>,
}

impl crate::Core {
    /// Resolve a saved layout against the current installation before the
    /// host starts its shell worker. A hint cannot select a new installation.
    /// A startup quarantine suppresses only the visual preference. Launch,
    /// repair and installation checks continue to reject the blocked entry.
    /// The caller still decides which shell it trusts and probes its surface.
    ///
    /// # Errors
    /// Returns an error if a referenced installation cannot be verified.
    pub fn installed_skin(&self, shell: &str) -> Result<Option<Skin>, String> {
        if self.presentation.preferred().map(|(app, _)| app) != Some(shell) {
            return Ok(None);
        }
        let installation = self
            .enabled_installation(shell, self.presentation.shell().is_none())
            .map_err(|e| e.to_string())?;
        Ok(installation.and_then(|id| self.presentation.skin_for(shell, &id)))
    }

    /// The trusted Host designates a verified, running generation as its
    /// fallback. Never derive this choice from an application request or a
    /// saved preference. Registration conveys no provider grants.
    pub fn register_recovery_shell(&mut self, shell: &Subject) -> Result<(), String> {
        self.gateway(shell)?;
        if self.presentation.recovery_shell.is_some() {
            return Err("recovery shell already registered".into());
        }
        self.presentation.recovery_shell = Some(shell.clone());
        Ok(())
    }
}

impl Presentation {
    /// Start in the bundled recovery layout, even when a preference exists.
    /// The Host must resolve and probe the installed application before switching.
    pub fn open(root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let path = root.join("shell.json");
        let selection = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        Ok(Self {
            settings: Some(path),
            selection,
            ..Self::default()
        })
    }

    /// Discovery hint only. Use `desired_skin` after resolving the installation.
    pub fn preferred(&self) -> Option<(&str, &Skin)> {
        self.selection.as_ref().map(|s| (s.app.as_str(), &s.skin))
    }

    pub fn desired_skin(&self, shell: &Subject) -> Option<Skin> {
        if !shell.is_live() {
            return None;
        }
        self.skin_for(shell.app(), shell.installation())
    }

    fn skin_for(&self, app: &str, installation: &str) -> Option<Skin> {
        self.selection
            .as_ref()
            .filter(|s| s.app == app && s.installation == installation)
            .map(|s| s.skin.clone())
    }

    pub fn shell(&self) -> Option<&Subject> {
        self.shell.as_ref().filter(|s| s.is_live())
    }

    pub fn skin(&self) -> Skin {
        self.shell()
            .and_then(|s| self.desired_skin(s))
            .unwrap_or_default()
    }

    /// The trusted Host calls this for a selected eligible App. Keep the existing
    /// shell and all input state until activation and publication both succeed.
    pub fn switch_skin(
        &mut self,
        shell: &Subject,
        skin: Skin,
        probe: impl FnOnce(&Skin) -> Result<(), String>,
    ) -> Result<(), String> {
        if !shell.is_live() {
            return Err("retired shell".into());
        }
        probe(&skin)?;
        if !shell.is_live() {
            return Err("shell retired during activation".into());
        }
        let selection = Selection {
            app: shell.app().to_owned(),
            installation: shell.installation().to_owned(),
            skin,
        };
        if let Some(path) = &self.settings {
            let temp = NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
            serde_json::to_writer(temp.as_file(), &selection).map_err(|e| e.to_string())?;
            temp.as_file().sync_all().map_err(|e| e.to_string())?;
            temp.persist(path).map_err(|e| e.to_string())?;
        }
        self.detach_shell();
        self.shell = Some(shell.clone());
        self.selection = Some(selection);
        Ok(())
    }

    /// Trusted reset also works without executing the failing shell. If disk
    /// cleanup fails, the in-memory fallback is still immediately available.
    pub fn recover(&mut self) -> Result<(), String> {
        self.detach_shell();
        self.selection = None;
        if let Some(path) = &self.settings {
            match fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => {}
            }
        }
        Ok(())
    }

    fn detach_shell(&mut self) {
        self.shell = None;
        self.roots.retain(|_, root| !root.home);
        // Home chrome has a shorter lifetime than independent provider roots.
        // Release capture only when its owning mount disappeared; an unrelated
        // provider's active gesture stays intact across a shell skin switch.
        self.capture = self.captured();
        self.restore_focus();
    }

    /// Mount provider content after the Host accepts the user's placement.
    /// This does not grant the shell an operation or access to provider data.
    pub fn mount(
        &mut self,
        provider: &Subject,
        scene: Scene,
        consent: bool,
    ) -> Result<MountId, String> {
        if !consent {
            return Err("mount denied".into());
        }
        self.insert(provider, scene, false)
    }

    /// Home chrome has a shorter lifetime than independent provider content.
    pub fn mount_home(&mut self, shell: &Subject, scene: Scene) -> Result<MountId, String> {
        if self.shell() != Some(shell) || self.selection.is_none() {
            return Err("not the active shell".into());
        }
        self.insert(shell, scene, true)
    }

    /// After startup or recovery, mount the verified default without writing
    /// a user preference. Do not replace a selected shell, even if it is offline.
    pub fn mount_recovery_home(
        &mut self,
        shell: &Subject,
        scene: Scene,
    ) -> Result<MountId, String> {
        if self.shell.is_some()
            || self.selection.is_some()
            || self.recovery_shell.as_ref() != Some(shell)
        {
            return Err("recovery home is unavailable for this shell".into());
        }
        let id = self.insert(shell, scene, true)?;
        self.shell = Some(shell.clone());
        Ok(id)
    }

    fn insert(&mut self, owner: &Subject, scene: Scene, home: bool) -> Result<MountId, String> {
        if !owner.is_live() {
            return Err("retired provider".into());
        }
        let root = scene.root_id().and_then(|id| scene.node(id));
        if !root.is_some_and(|node| node.parent.is_none()) {
            return Err("expected a top-level Scene fragment".into());
        }
        let id = MountId(Uuid::new_v4());
        self.roots.insert(
            id,
            Root {
                owner: owner.clone(),
                scene,
                home,
            },
        );
        Ok(id)
    }

    fn root(&self, id: MountId) -> Result<&Root, String> {
        self.roots
            .get(&id)
            .filter(|r| r.owner.is_live())
            .ok_or_else(|| "expired mount".into())
    }

    pub fn scene(&self, id: MountId) -> Result<&Scene, String> {
        Ok(&self.root(id)?.scene)
    }

    pub fn commit(
        &mut self,
        provider: &Subject,
        id: MountId,
        batch: &[Value],
    ) -> Result<(), String> {
        let root = self.roots.get_mut(&id).ok_or("expired mount")?;
        if &root.owner != provider || !provider.is_live() {
            return Err("wrong or retired provider".into());
        }
        if batch.is_empty() {
            return Ok(());
        }
        let mutations = batch
            .iter()
            .map(Mutation::from_json)
            .collect::<Result<Vec<_>, _>>()?;
        if mutations
            .iter()
            .any(|m| matches!(m, Mutation::Insert { id, .. } if Some(*id) == root.scene.root_id()))
        {
            return Err("cannot reparent mounted root".into());
        }
        root.scene.apply_mutations(&mutations)?;
        // A text or motion update must not interrupt a drag. A removed target
        // or a replaced listener must not inherit the rest of the gesture.
        if let Some((mount, node)) = self.capture {
            if mount == id && (!root.input_target(node) || mutations.iter().any(|m| {
                matches!(m, Mutation::Event { id, .. } | Mutation::EventV2 { id, .. } if *id == node)
            })) {
                self.capture = None;
            }
        }
        self.restore_focus();
        Ok(())
    }

    /// Synchronizes an externally committed provider `Scene` (e.g. from a worker VM)
    /// into an existing live `MountId`, keeping focus/capture on surviving elements.
    pub fn sync_scene(
        &mut self,
        provider: &Subject,
        id: MountId,
        scene: Scene,
    ) -> Result<(), String> {
        let root = self.roots.get_mut(&id).ok_or("expired mount")?;
        if &root.owner != provider || !provider.is_live() {
            return Err("wrong or retired provider".into());
        }
        if scene.root_id().is_none() {
            return Err("empty scene".into());
        }
        let same_producer = root.scene.same_producer(&scene);
        if !same_producer {
            self.focus.retain(|(mount, _)| *mount != id);
        }
        if let Some((mount, node)) = self.capture {
            // Worker synchronization supplies complete scenes, not the mutation
            // batch seen by commit(). Compare the listener identity here too.
            if mount == id
                && (!same_producer
                    || !root
                        .scene
                        .node(node)
                        .zip(scene.node(node))
                        .is_some_and(|(old, new)| {
                            old.name == new.name
                                && old.parent == new.parent
                                && old.listeners == new.listeners
                                && (!old.listeners.contains_key("input")
                                    || root.scene.same_input_binding(&scene, node))
                        }))
            {
                self.capture = None;
            }
        }
        root.scene = scene;
        if self
            .capture
            .is_some_and(|(mount, node)| mount == id && !root.input_target(node))
        {
            self.capture = None;
        }
        self.restore_focus();
        Ok(())
    }

    // Hidden roots remain available for worker updates, never for input.
    fn input_root(&self, id: MountId) -> Result<&Root, String> {
        let root = self.root(id)?;
        if self.published.as_ref().is_some_and(|p| !p.contains(id)) {
            return Err("inactive input mount".into());
        }
        Ok(root)
    }

    /// Resolve a Host event from the specific revision used to build the
    /// listener. A replacement listener cannot inherit an old pending event.
    pub fn route(
        &self,
        id: MountId,
        revision: u64,
        node: u64,
        event: &str,
    ) -> Result<&Subject, String> {
        let root = self.input_root(id)?;
        if root.scene.revision() != revision
            || !root.input_target(node)
            || !root.scene.has_listener(node, event)
        {
            return Err("stale or absent listener".into());
        }
        Ok(&root.owner)
    }

    pub fn focus(&mut self, id: MountId, node: u64) -> Result<(), String> {
        if !self.input_root(id)?.input_target(node) {
            return Err("unavailable focus target".into());
        }
        self.focus.retain(|(m, _)| *m != id);
        self.focus.push((id, node));
        Ok(())
    }

    pub fn focused(&self) -> Option<(MountId, u64)> {
        self.focus
            .iter()
            .rev()
            .copied()
            .find(|(id, _)| self.root(*id).is_ok())
    }

    fn restore_focus(&mut self) {
        self.focus.retain(|(id, node)| {
            self.roots
                .get(id)
                .is_some_and(|r| r.owner.is_live() && r.input_target(*node))
        });
    }

    /// One mouse pointer per Host window. A crossing into a second root
    /// cannot steal an active gesture.
    pub fn capture(&mut self, id: MountId, revision: u64, node: u64) -> Result<(), String> {
        let root = self.input_root(id)?;
        if root.scene.revision() != revision || !root.input_target(node) {
            return Err("stale pointer target".into());
        }
        if self.captured().is_some_and(|target| target != (id, node)) {
            return Err("pointer already captured".into());
        }
        self.capture = Some((id, node));
        Ok(())
    }

    pub fn captured(&self) -> Option<(MountId, u64)> {
        self.capture.filter(|(id, _)| self.root(*id).is_ok())
    }

    pub fn release_capture(&mut self) -> Option<(MountId, u64)> {
        let captured = self.captured();
        self.capture = None;
        captured
    }

    pub fn unmount(&mut self, id: MountId) -> bool {
        if self.capture.is_some_and(|(m, _)| m == id) {
            self.capture = None;
        }
        self.focus.retain(|(m, _)| *m != id);
        self.roots.remove(&id).is_some()
    }

    pub fn retire(&mut self, provider: &Subject) {
        if self.recovery_shell.as_ref() == Some(provider) {
            self.recovery_shell = None;
        }
        self.roots.retain(|_, root| &root.owner != provider);
        if self.shell.as_ref() == Some(provider) {
            self.detach_shell();
        } else {
            self.capture = self.captured();
            self.restore_focus();
        }
    }

    /// Composes a home shell MountId and one or more provider MountIds into a single
    /// snapshot while preserving namespace isolation and independent private scenes.
    pub fn compose(
        &self,
        home: MountId,
        mounts: &[(&str, MountId, u16)],
        revision: u64,
    ) -> Result<Scene, String> {
        let home_root = self.root(home)?;
        if !home_root.home || self.shell() != Some(&home_root.owner) {
            return Err("home mount must belong to active shell".into());
        }
        let mut specs = Vec::with_capacity(mounts.len());
        for &(slot, mid, ns) in mounts {
            let root = self.root(mid)?;
            specs.push((slot, &root.scene, ns));
        }
        home_root.scene.mount_surfaces(&specs, revision)
    }

    /// Publish a composition and retire input state for previously visible
    /// roots that no longer participate. Hidden VMs may keep their business
    /// state but cannot hold capture or regain a stale focus on the next visit.
    ///
    /// # Errors
    /// A failed composition leaves input ownership intact. Within one home,
    /// changing namespace ownership requires a newer composition revision.
    pub fn compose_active(
        &mut self,
        home: MountId,
        mounts: &[(&str, MountId, u16)],
        revision: u64,
    ) -> Result<Scene, String> {
        let scene = self.compose(home, mounts, revision)?;
        let mut roots = BTreeMap::from([(0, home)]);
        roots.extend(mounts.iter().map(|&(_, id, ns)| (ns, id)));
        if self.published.as_ref().is_some_and(|p| {
            p.roots.get(&0) == Some(&home)
                && (revision < p.revision || (revision == p.revision && roots != p.roots))
        }) {
            return Err("stale composed scene revision".into());
        }
        let published = PublishedInputs { revision, roots };
        self.focus.retain(|(id, _)| published.contains(*id));
        self.capture = self.capture.filter(|(id, _)| published.contains(*id));
        self.published = Some(published);
        Ok(scene)
    }

    /// Resolves a composed node ID `(namespace << 32) | local_id` back to its owning
    /// live provider Subject, MountId, and local node ID for target/bubble routing.
    pub fn route_slot(
        &self,
        home: MountId,
        mounts: &[(&str, MountId, u16)],
        target_node_id: u64,
        composed_revision: u64,
        expected_composed_revision: u64,
        event: &str,
    ) -> Result<(&Subject, MountId, u64), String> {
        if composed_revision != expected_composed_revision {
            return Err("stale composed scene revision".into());
        }
        let ns = u16::try_from(target_node_id >> 32)
            .map_err(|_| "invalid surface namespace".to_owned())?;
        let local_id = target_node_id & u64::from(u32::MAX);
        let mount_id = if ns == 0 {
            home
        } else {
            mounts
                .iter()
                .find(|(_, _, slot_ns)| *slot_ns == ns)
                .map(|(_, id, _)| *id)
                .ok_or_else(|| "inactive or unmounted surface slot".to_string())?
        };
        if let Some(published) = &self.published {
            if published.revision != composed_revision
                || published.roots.get(&0) != Some(&home)
                || published.roots.get(&ns) != Some(&mount_id)
            {
                return Err("stale composed input binding".into());
            }
        }
        if !self.root(home)?.home {
            return Err("invalid home mount".into());
        }
        let root = self.root(mount_id)?;
        let owner = self.route(mount_id, root.scene.revision(), local_id, event)?;
        Ok((owner, mount_id, local_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn button() -> Scene {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["insert", 1, 2, null]),
                json!(["event", 2, "click", true, {"listenerId":"save","generation":1}]),
            ])
            .unwrap();
        scene
    }

    #[test]
    fn overlapping_nodes_and_duplicate_placements_keep_independent_listeners() {
        let a = Subject::test("a");
        let b = Subject::test("b");
        let mut host = Presentation::default();
        assert!(host.mount(&a, button(), false).is_err());
        assert!(host.mount(&a, Scene::default(), true).is_err());
        let left = host.mount(&a, button(), true).unwrap();
        let right = host.mount(&b, button(), true).unwrap();
        let other = host.mount(&a, button(), true).unwrap();
        let replace = [json!(["event",2,"click",true,{"listenerId":"save","generation":2}])];
        assert!(host.commit(&b, left, &replace).is_err());
        assert_eq!(host.route(left, 1, 2, "click").unwrap(), &a);
        host.commit(&a, left, &replace).unwrap();
        assert!(host.route(left, 1, 2, "click").is_err());
        assert!(host.route(left, 2, 2, "keydown").is_err());
        assert_eq!(host.route(left, 2, 2, "click").unwrap(), &a);
        assert_eq!(host.route(other, 1, 2, "click").unwrap(), &a);
        assert_eq!(host.route(right, 1, 2, "click").unwrap(), &b);
        host.retire(&a);
        assert!(host.scene(other).is_err());
        assert!(host.route(left, 2, 2, "click").is_err());
        assert_eq!(host.route(right, 1, 2, "click").unwrap(), &b);
    }

    fn two_slots() -> Scene {
        let mut chrome = button();
        chrome
            .apply_batch(&[
                json!(["attr", 2, "id", "left"]),
                json!(["create", 3, "element", "column", ""]),
                json!(["attr", 3, "id", "right"]),
                json!(["insert", 1, 3, null]),
            ])
            .unwrap();
        chrome
    }

    #[test]
    fn dismissed_root_cannot_reclaim_input_or_receive_a_reused_slot() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = crate::Core::open(dir.path()).unwrap();
        let mut activate = |name: &str| {
            let bytes = name.as_bytes();
            core.install(
                name,
                "publisher",
                1,
                1,
                bytes,
                &cavetto_install::sha256(bytes),
            )
            .unwrap();
            core.activate(name, |_| Ok(())).unwrap()
        };
        let shell = activate("shell");
        let a = activate("alpha");
        let b = activate("beta");
        let host = core.presentation();
        host.switch_skin(&shell, Skin::deck(), |_| Ok(())).unwrap();
        let home = host.mount_home(&shell, two_slots()).unwrap();
        let left = host.mount(&a, button(), true).unwrap();
        let right = host.mount(&b, button(), true).unwrap();
        let old = [("left", left, 1), ("right", right, 2)];
        let current = [("left", right, 1)];
        let target = (1u64 << 32) | 2;
        host.compose_active(home, &old, 1).unwrap();
        host.focus(right, 2).unwrap();
        host.focus(left, 2).unwrap();
        host.capture(left, 1, 2).unwrap();
        let first = host.route_slot(home, &old, target, 1, 1, "click").unwrap();
        assert_eq!(first, (&a, left, 2));

        assert!(host.compose_active(home, &current, 1).is_err());
        assert_eq!(host.captured(), Some((left, 2)));
        assert!(host
            .route_slot(home, &current, target, 1, 1, "click")
            .is_err());
        host.compose_active(home, &current, 2).unwrap();
        assert_eq!(host.focused(), Some((right, 2)));
        assert_eq!(host.captured(), None);
        assert!(host.scene(left).is_ok());
        assert!(host.route_slot(home, &old, target, 2, 2, "click").is_err());
        assert!(host
            .route_slot(home, &current, target, 1, 1, "click")
            .is_err());
        assert!(host.route(left, 1, 2, "click").is_err());
        assert!(host.focus(left, 2).is_err());
        assert!(host.capture(left, 1, 2).is_err());
        host.capture(right, 1, 2).unwrap();
        assert!(host.unmount(left));
        assert_eq!(host.focused(), Some((right, 2)));
        assert_eq!(host.captured(), Some((right, 2)));
        assert_eq!(
            host.route_slot(home, &current, target, 2, 2, "click")
                .unwrap(),
            (&b, right, 2)
        );

        // Regrant A a fresh placement, then retire its running generation.
        host.release_capture();
        let fresh = host.mount(&a, button(), true).unwrap();
        let both = [("left", right, 1), ("right", fresh, 2)];
        host.compose_active(home, &both, 3).unwrap();
        host.focus(fresh, 2).unwrap();
        host.capture(fresh, 1, 2).unwrap();
        assert!(core.close("alpha"));
        let host = core.presentation();
        assert_eq!(host.focused(), Some((right, 2)));
        assert_eq!(host.captured(), None);
        assert!(host.route(fresh, 1, 2, "click").is_err());
        assert!(host.route(left, 1, 2, "click").is_err());
        host.capture(right, 1, 2).unwrap();
        let live = host.route_slot(home, &both, target, 3, 3, "click").unwrap();
        assert_eq!(live, (&b, right, 2));
    }

    #[test]
    fn only_visible_roots_retain_input_after_a_successful_composition() {
        let shell = Subject::test("shell");
        let left = Subject::test("left");
        let right = Subject::test("right");
        let mut host = Presentation::default();
        host.switch_skin(&shell, Skin::deck(), |_| Ok(())).unwrap();
        let home = host.mount_home(&shell, two_slots()).unwrap();
        let a = host.mount(&left, button(), true).unwrap();
        let b = host.mount(&right, button(), true).unwrap();
        let slots = [("left", a, 1), ("right", b, 2)];
        host.compose_active(home, &slots, 1).unwrap();
        host.focus(a, 2).unwrap();
        host.focus(b, 2).unwrap();
        host.capture(b, 1, 2).unwrap();
        let alias = (1u64 << 48) | (2u64 << 32) | 2;
        assert!(host.route_slot(home, &slots, alias, 1, 1, "click").is_err());
        assert!(host.compose_active(home, &[("absent", a, 1)], 2).is_err());
        assert_eq!(host.focused(), Some((b, 2)));
        assert_eq!(host.captured(), Some((b, 2)));
        host.compose_active(home, &slots[..1], 2).unwrap();
        assert_eq!(host.focused(), Some((a, 2)));
        assert_eq!(host.captured(), None);
        host.compose_active(home, &slots, 3).unwrap();
        assert_eq!(host.focused(), Some((a, 2)));
        host.capture(a, 1, 2).unwrap();
        host.compose_active(home, &[], 4).unwrap();
        assert_eq!(host.focused(), None);
        assert_eq!(host.captured(), None);
        assert!(host.scene(a).is_ok() && host.scene(b).is_ok());
    }

    #[test]
    fn synchronizing_workers_cannot_transfer_input_to_a_rebound_control() {
        let mut host = Presentation::default();
        let app = Subject::test("reader");
        let mut scene = button();
        let mount = host.mount(&app, scene.clone(), true).unwrap();
        host.focus(mount, 2).unwrap();
        host.capture(mount, 1, 2).unwrap();
        scene
            .apply_batch(&[json!(["attr", 2, "label", "Progress"])])
            .unwrap();
        host.sync_scene(&app, mount, scene.clone()).unwrap();
        assert_eq!(host.captured(), Some((mount, 2)));
        scene
            .apply_batch(&[json!(["event", 2, "click", true,
                                  {"listenerId":"save","generation":2}])])
            .unwrap();
        host.sync_scene(&app, mount, scene.clone()).unwrap();
        assert_eq!(host.captured(), None);
        assert_eq!(host.focused(), Some((mount, 2)));
        host.capture(mount, scene.revision(), 2).unwrap();
        host.sync_scene(&app, mount, button()).unwrap();
        assert_eq!(host.focused(), None);
        assert_eq!(host.captured(), None);
    }

    #[test]
    fn capture_cannot_move_to_other_roots_or_survive_remount() {
        let provider = Subject::test("a");
        let mut host = Presentation::default();
        let a = host.mount(&provider, button(), true).unwrap();
        let b = host.mount(&provider, button(), true).unwrap();
        host.focus(a, 2).unwrap();
        host.focus(b, 2).unwrap();
        host.capture(b, 1, 2).unwrap();
        assert!(host.capture(a, 1, 2).is_err());
        assert_eq!(host.captured(), Some((b, 2)));
        assert!(host.unmount(b));
        assert_eq!(host.focused(), Some((a, 2)));
        assert_eq!(host.release_capture(), None);
        let fresh = host.mount(&provider, button(), true).unwrap();
        assert_ne!(fresh, b);
        assert!(host.route(b, 1, 2, "click").is_err());
        assert!(host.commit(&provider, b, &[]).is_err());
        host.capture(fresh, 1, 2).unwrap();
        host.retire(&provider);
        assert_eq!(host.captured(), None);
        assert_eq!(host.focused(), None);
    }

    #[test]
    fn capture_tracks_the_control_across_cosmetic_updates() {
        let app = Subject::test("provider");
        let mut host = Presentation::default();
        let id = host.mount(&app, button(), true).unwrap();
        host.focus(id, 2).unwrap();
        host.capture(id, 1, 2).unwrap();
        host.commit(&app, id, &[json!(["attr", 2, "label", "Saving"])])
            .unwrap();
        assert_eq!(host.captured(), Some((id, 2)));
        host.commit(
            &app,
            id,
            &[json!(["event", 2, "click", true, {"generation":2}])],
        )
        .unwrap();
        assert_eq!(host.captured(), None);
        host.capture(id, 3, 2).unwrap();
        host.commit(&app, id, &[json!(["attr", 2, "disabled", true])])
            .unwrap();
        assert_eq!(host.focused(), None);
        assert_eq!(host.captured(), None);
        assert!(host.route(id, 4, 2, "click").is_err());
    }

    #[test]
    fn hidden_ancestor_releases_input_ownership() {
        let app = Subject::test("provider");
        let mut host = Presentation::default();
        let id = host.mount(&app, button(), true).unwrap();
        host.focus(id, 2).unwrap();
        host.capture(id, 1, 2).unwrap();
        host.commit(&app, id, &[json!(["attr", 1, "display", "none"])])
            .unwrap();
        assert_eq!(host.focused(), None);
        assert_eq!(host.captured(), None);
        assert!(host.route(id, 2, 2, "click").is_err());
    }

    #[test]
    fn only_a_successful_commit_changes_input_state() {
        let app = Subject::test("provider");
        let mut host = Presentation::default();
        let id = host.mount(&app, button(), true).unwrap();
        host.focus(id, 2).unwrap();
        host.capture(id, 1, 2).unwrap();
        assert!(host
            .commit(
                &app,
                id,
                &[json!(["remove", 1, 2]), json!(["insert", 3, 1, null])]
            )
            .is_err());
        assert_eq!(host.focused(), Some((id, 2)));
        assert_eq!(host.captured(), Some((id, 2)));
        host.commit(
            &app,
            id,
            &[
                json!(["create", 3, "element", "column", ""]),
                json!(["insert", 3, 2, null]),
            ],
        )
        .unwrap();
        assert_eq!(host.focused(), None);
        assert_eq!(host.captured(), None);
        assert!(host.route(id, 2, 2, "click").is_err());
        assert!(host.capture(id, 2, 2).is_err());
        assert!(host.focus(id, 2).is_err());
    }

    #[test]
    fn shell_switch_and_provider_retirement_release_only_affected_roots() {
        let a = Subject::test("home");
        let b = Subject::test("alt-home");
        let reader = Subject::test("reader");
        let board = Subject::test("board");
        let mut host = Presentation::default();
        host.switch_skin(&a, Skin::columns(), |_| Ok(())).unwrap();
        let home = host.mount_home(&a, button()).unwrap();
        let reader_root = host.mount(&reader, button(), true).unwrap();
        let board_root = host.mount(&board, button(), true).unwrap();
        host.focus(home, 2).unwrap();
        host.focus(reader_root, 2).unwrap();
        host.focus(board_root, 2).unwrap();
        host.capture(reader_root, 1, 2).unwrap();

        // Switching the shell replaces only home chrome. Surviving provider
        // focus and capture remain owned by their original roots.
        host.switch_skin(&b, Skin::rows(), |_| Ok(())).unwrap();
        assert!(host.scene(home).is_err());
        assert_eq!(host.focused(), Some((board_root, 2)));
        assert_eq!(host.captured(), Some((reader_root, 2)));
        assert_eq!(host.route(reader_root, 1, 2, "click").unwrap(), &reader);

        // Retiring an unrelated provider never revokes the surviving provider.
        host.retire(&a);
        assert_eq!(host.focused(), Some((board_root, 2)));
        assert_eq!(host.captured(), Some((reader_root, 2)));

        // Retiring the capture owner releases capture and falls focus back to
        // the surviving live root.
        host.retire(&reader);
        assert_eq!(host.captured(), None);
        assert_eq!(host.focused(), Some((board_root, 2)));
        assert!(host.scene(reader_root).is_err());

        // A home root captured on the active shell is released by the next
        // valid shell switch because that home mount is replaced.
        let c = Subject::test("third-home");
        host.switch_skin(&c, Skin::columns(), |_| Ok(())).unwrap();
        let new_home = host.mount_home(&c, button()).unwrap();
        host.capture(new_home, 1, 2).unwrap();
        host.switch_skin(&b, Skin::rows(), |_| Ok(())).unwrap();
        assert_eq!(host.captured(), None);
        assert_eq!(host.focused(), Some((board_root, 2)));
    }

    #[test]
    fn shell_activation_persists_only_after_probe_and_releases_old_chrome() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Presentation::open(dir.path()).unwrap();
        let a = Subject::test("home");
        let b = Subject::test("alt");
        host.switch_skin(&a, Skin::columns(), |_| Ok(())).unwrap();
        let app_root = host.mount(&a, button(), true).unwrap();
        let chrome = host.mount_home(&a, button()).unwrap();
        assert!(host.mount_home(&b, button()).is_err());
        host.focus(app_root, 2).unwrap();
        host.focus(chrome, 2).unwrap();
        host.capture(chrome, 1, 2).unwrap();
        assert!(host
            .switch_skin(&b, Skin::rows(), |_| Err("probe rejected".into()))
            .is_err());
        assert_eq!(host.captured(), Some((chrome, 2)));
        assert_eq!(host.shell(), Some(&a));
        assert_eq!(
            Presentation::open(dir.path()).unwrap().desired_skin(&a),
            Some(Skin::columns())
        );

        host.switch_skin(&b, Skin::rows(), |_| Ok(())).unwrap();
        assert!(host.scene(chrome).is_err());
        assert_eq!(host.focused(), Some((app_root, 2)));
        assert_eq!(host.captured(), None);
        assert_eq!(host.skin(), Skin::rows());
        let mut restart = Presentation::open(dir.path()).unwrap();
        assert_eq!(restart.desired_skin(&b), Some(Skin::rows()));
        assert_eq!(restart.desired_skin(&a), None);
        assert_eq!(restart.shell(), None);
        assert!(restart.scene(app_root).is_err());
        host.retire(&b);
        assert_eq!(host.skin(), Skin::columns());
        assert_eq!(host.route(app_root, 1, 2, "click").unwrap(), &a);
        restart.recover().unwrap();
        assert_eq!(Presentation::open(dir.path()).unwrap().preferred(), None);
        fs::write(dir.path().join("shell.json"), b"{").unwrap();
        assert_eq!(Presentation::open(dir.path()).unwrap().preferred(), None);
    }

    #[test]
    fn reload_retires_input_and_reinstall_requires_new_shell_selection() {
        use crate::{install::DataPolicy, Core};
        use sha2::{Digest, Sha256};

        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path()).unwrap();
        let install = |core: &mut Core| {
            let bytes = b"rows";
            let digest = format!("{:x}", Sha256::digest(bytes));
            core.install("shell", "publisher", 1, 1, bytes, &digest)
                .unwrap();
            core.activate("shell", |_| Ok(())).unwrap()
        };
        let old = install(&mut core);
        let host = core.presentation();
        host.switch_skin(&old, Skin::rows(), |_| Ok(())).unwrap();
        let id = host.mount_home(&old, button()).unwrap();
        host.focus(id, 2).unwrap();
        host.capture(id, 1, 2).unwrap();

        assert_eq!(core.installed_skin("shell").unwrap(), Some(Skin::rows()));
        assert_eq!(core.installed_skin("another").unwrap(), None);
        let current = core.reload(&old, |_| Ok(())).unwrap();
        let host = core.presentation();
        assert!(host.route(id, 1, 2, "click").is_err());
        assert!(host.mount(&old, button(), true).is_err());
        assert!(host.switch_skin(&old, Skin::rows(), |_| Ok(())).is_err());
        assert_eq!(host.shell(), None);
        assert_eq!(host.focused(), None);
        assert_eq!(host.captured(), None);
        assert_eq!(host.desired_skin(&current), Some(Skin::rows()));
        host.switch_skin(&current, Skin::rows(), |_| Ok(())).unwrap();
        let new_id = host.mount_home(&current, button()).unwrap();
        assert!(host
            .commit(&old, new_id, &[json!(["remove", 1, 2])])
            .is_err());
        assert_eq!(host.route(new_id, 1, 2, "click").unwrap(), &current);

        core.uninstall("shell", DataPolicy::Retain).unwrap();
        assert_eq!(core.installed_skin("shell").unwrap(), None);
        drop(core);
        let mut core = Core::open(dir.path()).unwrap();
        let reinstalled = install(&mut core);
        assert_eq!(core.installed_skin("shell").unwrap(), None);
        assert_eq!(core.presentation().desired_skin(&reinstalled), None);
        assert_eq!(core.presentation().skin(), Skin::columns());
    }

    #[test]
    fn custom_skin_and_multi_slot_composition_isolate_provider_roots() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Presentation::open(dir.path()).unwrap();
        let shell_sub = Subject::test("shell-deck");
        let reader_sub = Subject::test("feed-reader");
        let board_sub = Subject::test("staging-board");

        let custom = Skin::new("deck-split").unwrap();
        assert!(Skin::new("bad/skin").is_err());
        host.switch_skin(&shell_sub, custom.clone(), |_| Ok(()))
            .unwrap();
        assert_eq!(host.skin(), custom);

        let mut home_scene = Scene::default();
        home_scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "row", ""]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "column", ""]),
                json!(["attr", 3, "id", "app-surface"]),
                json!(["insert", 2, 3, null]),
                json!(["create", 4, "element", "column", ""]),
                json!(["attr", 4, "id", "aux-surface"]),
                json!(["insert", 2, 4, null]),
            ])
            .unwrap();
        let home_id = host.mount_home(&shell_sub, home_scene).unwrap();
        let reader_id = host.mount(&reader_sub, button(), true).unwrap();
        let board_id = host.mount(&board_sub, button(), true).unwrap();

        let bindings = [("app-surface", reader_id, 1), ("aux-surface", board_id, 2)];
        let composed = host.compose(home_id, &bindings, 10).unwrap();
        let (owner1, mount1, local1) = host
            .route_slot(home_id, &bindings, (1u64 << 32) | 2, 10, 10, "click")
            .unwrap();
        assert_eq!(owner1, &reader_sub);
        assert_eq!(mount1, reader_id);
        assert_eq!(local1, 2);

        let (owner2, mount2, local2) = host
            .route_slot(home_id, &bindings, (2u64 << 32) | 2, 10, 10, "click")
            .unwrap();
        assert_eq!(owner2, &board_sub);
        assert_eq!(mount2, board_id);
        assert_eq!(local2, 2);
        assert!(composed.node((1u64 << 32) | 2).is_some());
        assert!(composed.node((2u64 << 32) | 2).is_some());
        assert!(host
            .route_slot(home_id, &bindings, (3u64 << 32) | 2, 10, 10, "click")
            .is_err());
    }
}
